//! Deleting a message of the user's own: `m d`, the message's menu, the palette. It always asks
//! first ([`ask`]), about the message as Slack has it now, and only a yes there sends one
//! [`Command::Change`]. What is known of a message asked to be deleted is drawn on its row
//! ([`Mark`]) until it is settled ([`settle`]):
//!
//! | Mark | Its row | Then |
//! |---|---|---|
//! | [`State::UnderWay`] | muted, `Deleting…` | the answer |
//! | [`State::Unsure`] | muted, `Not sure it was deleted` | one read, 5 s after the answer that could not say; `m l` reads again |
//! | [`State::Still`] | as any message, `Still there when checked` | `m d`, or `m l` |
//!
//! The row itself goes only when the backend tells the message is gone (`Live::Deleted`), as for a
//! deletion made elsewhere, so no copy here is altered on a guess. Nothing is ever sent again by
//! itself. A message is named by its exact time and its own parent ([`MessageAt`]), taken at the
//! key: the question, the deletion and the read after it are about that one, whatever is selected
//! meanwhile.
//!
//! [`Command::Change`]: slakio_core::backend::Command::Change

pub(crate) mod ask;
mod settle;
mod words;

use super::App;
use super::pane::Shown;
use super::sending::echo::Check;
use crate::action::PaneAction;
use ask::Asking;
use slakio_core::backend::{Generation, MessageAt};
use slakio_core::model::{ConversationId, Target, Ts, WorkspaceId};
use std::collections::HashMap;
use std::time::Instant;

/// A message, wherever it is shown.
type Key = (WorkspaceId, ConversationId, Ts);

fn key(at: &MessageAt) -> Key {
    (at.seen().workspace().clone(), at.seen().conversation().clone(), at.ts())
}

/// What is known of a message the user asked to delete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Asked of Slack; no answer yet.
    UnderWay,
    /// Slack may have deleted it, or not: a read tells.
    Unsure(Check),
    /// A read after it found the message.
    Still,
}

impl State {
    /// Not known, or still there, and no read of it on its way or due.
    pub(crate) fn idle(self) -> bool {
        matches!(self, Self::Still | Self::Unsure(Check::Idle))
    }
}

/// A message asked to be deleted and not settled yet.
#[derive(Clone, Debug)]
struct Mark {
    at: MessageAt,
    state: State,
    /// The answer to its deletion was lost: that it is gone is said once it is known.
    lost: bool,
}

/// A deletion sent and not answered yet: its message, and whether it had replies when it was asked
/// about.
#[derive(Clone, Debug)]
struct Sent {
    at: MessageAt,
    replies: bool,
}

/// The messages being deleted, and the one a question asks about.
#[derive(Debug, Default)]
pub(crate) struct Deleting {
    /// What the question asks about, while it is asked.
    pub(super) asking: Option<Asking>,
    marks: HashMap<Key, Mark>,
    /// The deletions on their way, by request.
    sent: HashMap<Generation, Sent>,
    /// The reads that bring the placeholder of a deleted message that has replies, by request.
    after: HashMap<Generation, Sent>,
}

impl App {
    /// What is known of the message at `ts` of `target`, if it was asked to be deleted.
    pub fn deletion(&self, target: &Target, ts: Ts) -> Option<State> {
        let key = (target.workspace().clone(), target.conversation().clone(), ts);
        self.deleting.marks.get(&key).map(|m| m.state)
    }

    /// A deletion was asked of Slack and is not answered yet.
    pub(crate) fn deletes(&self) -> bool {
        self.deleting.marks.values().any(|m| m.state == State::UnderWay)
    }

    /// The selected message of the active pane as `m d` and `m l` name it: where it is seen, its
    /// time, and the thread it says itself it replies in.
    fn selected_at(&self) -> Option<(MessageAt, &Shown)> {
        let p = self.work.pane(self.work.active()?)?;
        let tl = self.work.timeline(p);
        let m = tl.items.get(p.selected_index(tl)?)?;
        Some((MessageAt::new(p.target.clone(), m.ts, m.parent), m))
    }

    /// An action of the row of one sent from here ([`App::echo_action`]); with a message selected
    /// instead, deleting it or reading again whether it was is that message's.
    pub(super) fn row_action(&mut self, a: PaneAction, now: Instant) {
        match a {
            _ if self.echo_action(a, now) => {}
            PaneAction::Delete => self.ask_delete(now),
            PaneAction::CheckAgain => self.check_deletion(now),
            _ => {}
        }
    }

    /// `m l` on a message whose deletion is not known, or that was still there: it is read again.
    pub(super) fn check_deletion(&mut self, now: Instant) {
        let Some((at, _)) = self.selected_at() else { return };
        let Some(m) = self.deleting.marks.get_mut(&key(&at)) else { return };
        if m.state.idle() {
            m.state = State::Unsure(Check::Due(now));
            self.deletions_due(now);
        }
    }

    /// Workspace `ws` is signed in to as someone else: nothing the user before asked for stays.
    pub(super) fn forget_deletions(&mut self, ws: &WorkspaceId, now: Instant) {
        let d = &mut self.deleting;
        d.marks.retain(|(w, ..), _| w != ws);
        d.sent.retain(|_, s| s.at.seen().workspace() != ws);
        d.after.retain(|_, s| s.at.seen().workspace() != ws);
        self.asked_as_another(ws, now);
    }
}

#[cfg(test)]
mod tests;
