//! The names a message's mentions are drawn with: people and channels from the read model, user
//! groups by the handles of their workspace's list (`usergroups.list`, [`Command::Groups`]). A
//! workspace's list is asked for once, after the first frame that shows a group (its handle comes
//! before any label the sender wrote; a workspace whose messages name none asks for nothing) once that workspace has booted, and
//! kept in memory for the run. One that failed for the network or the request budget is asked
//! again, when such a group shows again, after [`RETRY_AFTER`] ([`RETRY_SOON`] for a busy or
//! offline backend, the pause Slack asked for when longer), each failure in a row twice as long,
//! at most [`BACKOFF_MAX`] (a busy or offline backend asked nothing of Slack, so it does not
//! count). One Slack refused (a missing scope, any of its own error codes) is not asked again
//! (its groups show their ids) until the workspace's live updates come back after a loss, or it
//! is signed in again ([`Groups::again`]): then the next frame that shows such a group asks once
//! more, the handles known meanwhile still drawn. Nothing of it is ever said in the status line.

use super::Model;
use crate::app::requests::Requests;
use crate::images::custom::BACKOFF_MAX;
use crate::images::{RETRY_AFTER, RETRY_SOON};
use crate::mrkdwn::Piece;
use slakio_core::backend::{Command, FailKind, Generation};
use slakio_core::model::{ConversationId, Target, UserId, WorkspaceId};
use slakio_core::sanitize::Remote;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

impl Model {
    /// The name the model knows for a person, channel or user group (its handle, without its
    /// `@`) a message of `ws` names (sanitised).
    pub fn named(&self, ws: &WorkspaceId, piece: &Piece) -> Option<String> {
        match piece {
            // A bot's author id of one name it posted as (`<bot>~<hash>`) is no person to
            // mention: a sender could make it name anyone.
            Piece::User { id, .. } if id.contains('~') => None,
            Piece::User { id, .. } => {
                self.person(ws, &UserId::new(id.as_str())).map(|u| u.display_name.line().into_string())
            }
            Piece::Channel { id, .. } => {
                let conversation = ConversationId::new(id.as_str());
                self.target(&Target::Conversation { workspace: ws.clone(), conversation })
                    .map(|c| c.name.line().into_string())
            }
            Piece::Group { id, .. } => self.groups.handle(ws, id),
            _ => None,
        }
    }

    /// After a frame: the user groups' lists it wanted are asked for, each booted workspace's
    /// once (a failed one once its wait is over, [`Groups`]). `true` when something was asked.
    pub fn ask_groups(&mut self, requests: &mut Requests, now: Instant) -> bool {
        let fresh = &self.fresh;
        self.groups.ask(requests, |ws| fresh.contains(ws), now)
    }
}

/// The workspaces' user groups: each one's handle by its id.
#[derive(Clone, Debug, Default)]
pub struct Groups {
    /// Each group's handle (sanitised, without its `@`), by workspace and id (the list came).
    handles: HashMap<WorkspaceId, HashMap<String, String>>,
    /// The workspaces whose list was asked for: on its way (its request), or settled (answered
    /// or refused: not asked again until [`Groups::again`]).
    asked: HashMap<WorkspaceId, Option<Generation>>,
    /// The workspaces whose list failed for a while, and when it may be asked for again.
    wait: HashMap<WorkspaceId, Instant>,
    /// How many times in a row each workspace's list failed for a while (busy or offline not
    /// counted).
    tries: HashMap<WorkspaceId, u32>,
    /// The workspaces a frame showed a group of, whose list is not asked for.
    seen: RefCell<Vec<WorkspaceId>>,
}

impl Groups {
    /// The handle of group `id` of workspace `ws`, when its list came and names it. While the
    /// list is not asked for, the frame notes that it is wanted.
    pub fn handle(&self, ws: &WorkspaceId, id: &str) -> Option<String> {
        if !self.asked.contains_key(ws) {
            let mut seen = self.seen.borrow_mut();
            if !seen.contains(ws) {
                seen.push(ws.clone());
            }
        }
        self.handles.get(ws)?.get(id).cloned()
    }

    /// After a frame at `now`: the lists it wanted of the workspaces `booted` are asked for, each
    /// once (a failed one once its wait is over). `true` when something was asked.
    fn ask(&mut self, requests: &mut Requests, booted: impl Fn(&WorkspaceId) -> bool, now: Instant) -> bool {
        let mut asked = false;
        for ws in self.seen.take() {
            let waiting = self.wait.get(&ws).is_some_and(|at| *at > now);
            if self.asked.contains_key(&ws) || waiting || !booted(&ws) {
                continue;
            }
            self.wait.remove(&ws);
            let id = requests.ask(Some(ws.clone()), Command::Groups);
            self.asked.insert(ws, Some(id));
            asked = true;
        }
        asked
    }

    /// The list of request `id` came with `groups`: `true` when it was one of these.
    pub fn answered(&mut self, id: Generation, groups: Vec<(String, Remote)>) -> bool {
        let Some(ws) = self.waiting(id) else { return false };
        let handles = groups.into_iter().map(|(id, h)| (id, h.line().into_string())).filter(|(_, h)| !h.is_empty());
        self.handles.insert(ws.clone(), handles.collect());
        self.tries.remove(&ws);
        self.asked.insert(ws, None);
        true
    }

    /// The list of request `id` failed (`kind`) at `now`: its groups show their ids meanwhile.
    /// One that failed for a while is asked again once its wait is over; one Slack refused not
    /// until [`Groups::again`]. `true` when it was one of these.
    pub fn failed(&mut self, id: Generation, kind: &FailKind, now: Instant) -> bool {
        let Some(ws) = self.waiting(id) else { return false };
        let tries = self.tries.entry(ws.clone()).or_insert(0);
        // A busy or offline backend never asked Slack: no try of the list.
        if !matches!(kind, FailKind::Busy | FailKind::Offline) {
            *tries = tries.saturating_add(1);
        }
        let backoff = RETRY_AFTER.saturating_mul(1 << tries.saturating_sub(1).min(16)).min(BACKOFF_MAX);
        let wait = match kind {
            FailKind::Busy | FailKind::Offline => Some(RETRY_SOON),
            FailKind::RateLimited { retry_after } => {
                Some(backoff.max(retry_after.unwrap_or_default().min(BACKOFF_MAX)))
            }
            k if k.retryable() || *k == FailKind::CapReached => Some(backoff),
            _ => None,
        };
        match wait {
            Some(wait) => {
                self.asked.remove(&ws);
                self.wait.insert(ws, now + wait);
            }
            None => {
                self.asked.insert(ws, None);
            }
        }
        true
    }

    /// When the first failed list may be asked again (the loop wakes then, [`Groups::woke`]).
    pub fn retry_at(&self) -> Option<Instant> {
        self.wait.values().min().copied()
    }

    /// The loop woke at `now`: the waits that are over end (the next frame that shows such a
    /// group asks). `true` when one did, so a frame is drawn.
    pub fn woke(&mut self, now: Instant) -> bool {
        let before = self.wait.len();
        self.wait.retain(|_, at| *at > now);
        self.wait.len() != before
    }

    /// Workspace `ws`'s live updates came back after a loss, or it was signed in again: its list
    /// is asked for again when a frame next shows one of its groups (the handles
    /// known meanwhile still drawn). One on its way is waited for.
    pub fn again(&mut self, ws: &WorkspaceId) {
        if self.asked.get(ws).is_some_and(Option::is_none) {
            self.asked.remove(ws);
        }
    }

    /// Forget everything of workspace `ws` (signed in to as someone else).
    pub fn forget(&mut self, ws: &WorkspaceId) {
        self.handles.remove(ws);
        self.asked.remove(ws);
        self.wait.remove(ws);
        self.tries.remove(ws);
    }

    /// The workspace whose list request `id` is.
    fn waiting(&self, id: Generation) -> Option<WorkspaceId> {
        self.asked.iter().find(|(_, asked)| **asked == Some(id)).map(|(ws, _)| ws.clone())
    }
}

#[cfg(test)]
mod tests;
