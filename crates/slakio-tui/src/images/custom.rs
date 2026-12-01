//! A workspace's own emoji, as the backend read them (`emoji.list`, [`Command::Emoji`]): what
//! each name draws, kept in memory for the run. A workspace's list is asked for once, after the
//! first frame that shows a shortcode the standard emoji do not know (a workspace whose messages
//! use none asks for nothing) once that workspace has booted ([`Customs::booted_only`]), and
//! again once it is signed in again ([`Customs::forget`]). One that failed for the network, the
//! request budget or one of Slack's passing errors ([`PASSING`]) is asked again, when such a
//! shortcode shows again, after [`super::RETRY_AFTER`] ([`super::RETRY_SOON`] for a busy or
//! offline backend, the pause Slack asked for when longer), each failure in a row twice as long,
//! at most [`BACKOFF_MAX`]; a passing error at most [`PASSING_TRIES`] times in a row (a busy or
//! offline backend asked nothing of Slack, so it counts toward neither). Any other
//! failure (a refused sign-in, a missing scope) leaves the shortcodes as text for the run.
//! Nothing of it is ever said in the status line: until a list comes, `:name:` stays text.
//! Once it came, what Slack's live updates say changed ([`Customs::changed`]) patches it in
//! place, asking nothing (one that comes while the list is on its way is kept and patched over
//! its answer too; one that could not be read marks the list stale, read again only as the
//! budget below allows, never sooner); and a frame that shows a name it lacks (one added while Slack's live
//! updates were away) reads it again, in the same background request, at most once every
//! [`REREAD_AFTER`] since it was last asked for (never for a list cut at its cap, which lacks
//! names by design, unless it is stale). Live updates never cancel a read, nor reset the budget
//! or a failed list's wait: only a new sign-in does ([`Customs::forget`]).

use crate::app::requests::Requests;
use slakio_core::backend::{Command, FailKind, Generation};
use slakio_core::diag::{Diag, Kind, Stage};
use slakio_core::images::emoji::{Change, Custom, apply};
use slakio_core::model::WorkspaceId;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Slack's error codes that pass (its own trouble, an answer that was not its JSON): asked again.
pub const PASSING: &[&str] =
    &["internal_error", "fatal_error", "request_timeout", "service_unavailable", "not_slack_json"];

/// How many passing errors in a row a workspace's list is asked again after.
pub const PASSING_TRIES: u32 = 3;

/// The longest wait before a failed list is asked again.
pub const BACKOFF_MAX: Duration = Duration::from_secs(15 * 60);

/// The least time between two reads of a workspace's list for a name it lacks.
pub const REREAD_AFTER: Duration = Duration::from_secs(15 * 60);

/// The most live changes kept for a list on its way: past it, the list is stale.
pub const PENDING_MAX: usize = 64;

/// The workspaces' own emoji.
#[derive(Debug, Default)]
pub struct Customs {
    /// What each name draws, by workspace (the list came).
    sets: HashMap<WorkspaceId, HashMap<String, Custom>>,
    /// The workspaces whose list came cut at its cap: a name it lacks may still be theirs.
    truncated: HashSet<WorkspaceId>,
    asked: HashMap<Generation, WorkspaceId>,
    /// The workspaces whose list failed, and when it may be asked for again (never: `None`).
    failed: HashMap<WorkspaceId, Option<Instant>>,
    /// How many times in a row each workspace's list failed (busy or offline not counted).
    tries: HashMap<WorkspaceId, u32>,
    /// When each workspace's list was last asked for ([`REREAD_AFTER`]).
    read_at: HashMap<WorkspaceId, Instant>,
    /// The live changes that came while each workspace's list was on its way, patched over its
    /// answer (at most [`PENDING_MAX`], the last [`Change::Unread`] once more came).
    pending: HashMap<WorkspaceId, Vec<Change>>,
    /// The workspaces whose list a change that could not be read made stale: read again once
    /// [`REREAD_AFTER`] allows, when a frame next shows any of its shortcodes.
    stale: HashSet<WorkspaceId>,
    /// The workspaces a frame showed a shortcode of that no list says yet, or that the list
    /// lacks (`false`: only laid out, not shown).
    seen: RefCell<Vec<(WorkspaceId, bool)>>,
    /// The picture diagnostics (off unless asked for).
    pub diag: Diag,
    /// One more each time a list, or whether one is on its way or failed, may have changed.
    rev: u64,
}

impl Customs {
    /// What `name` (a shortcode the standard emoji do not know) draws in workspace `ws`. While
    /// the workspace's list has not come, nothing; the frame notes that one is wanted (a name of
    /// digits only, as `10:30:` reads, is no emoji's; a letter of any script counts, Hangul too).
    pub fn get(&self, ws: &WorkspaceId, name: &str) -> Option<&Custom> {
        match self.sets.get(ws) {
            Some(set) => {
                let got = set.get(name);
                let stale = self.stale.contains(ws);
                let lettered = || name.chars().any(char::is_alphabetic);
                if (got.is_none() || stale) && lettered() {
                    if stale || !self.truncated.contains(ws) {
                        self.seen.borrow_mut().push((ws.clone(), true));
                    }
                    if got.is_none() && self.diag.first(Kind::EmojiList, Stage::Missing, ws.as_str()) {
                        self.note(ws, Stage::Missing, "ui", &[]);
                    }
                }
                got
            }
            None => {
                if name.chars().any(char::is_alphabetic) {
                    self.seen.borrow_mut().push((ws.clone(), true));
                    if self.diag.first(Kind::EmojiList, Stage::Wanted, ws.as_str()) {
                        self.note(ws, Stage::Wanted, "ui", &[]);
                    }
                }
                None
            }
        }
    }

    /// How far the lists have changed: a new number whenever a list, or whether one is on its
    /// way or failed, may have changed (what was read from them before may be out of date).
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Workspace `ws`'s list has come (whole or cut at its cap).
    pub fn came(&self, ws: &WorkspaceId) -> bool {
        self.sets.contains_key(ws)
    }

    /// Workspace `ws`'s list has come and names `name` (one of its own). Unlike
    /// [`Customs::get`], asking notes nothing: no frame wants the list for it.
    pub fn has(&self, ws: &WorkspaceId, name: &str) -> bool {
        self.sets.get(ws).is_some_and(|set| set.contains_key(name))
    }

    /// Workspace `ws`'s whole list has come: a name it lacks is not one of its own (never so
    /// for a list cut at its cap).
    pub fn listed(&self, ws: &WorkspaceId) -> bool {
        self.sets.contains_key(ws) && !self.truncated.contains(ws)
    }

    /// What `name` draws in workspace `ws`, once its list came; unlike [`Customs::get`], asking
    /// notes nothing.
    pub fn lookup(&self, ws: &WorkspaceId, name: &str) -> Option<&Custom> {
        self.sets.get(ws)?.get(name)
    }

    /// Workspace `ws`'s own emoji names, sorted, once its list came.
    pub fn names(&self, ws: &WorkspaceId) -> Option<Vec<&str>> {
        let mut names: Vec<&str> = self.sets.get(ws)?.keys().map(String::as_str).collect();
        names.sort_unstable();
        Some(names)
    }

    /// Workspace `ws`'s list came cut at its cap: a name it lacks may still be one of its own.
    pub fn truncated(&self, ws: &WorkspaceId) -> bool {
        self.truncated.contains(ws)
    }

    /// A popup wants workspace `ws`'s list, as a frame showing one of its shortcodes does: asked
    /// for after the frame ([`Customs::ask`]), once.
    pub fn want(&self, ws: &WorkspaceId) {
        self.seen.borrow_mut().push((ws.clone(), true));
    }

    /// Workspace `ws`'s list failed and is not on its way again.
    pub fn unavailable(&self, ws: &WorkspaceId) -> bool {
        self.failed.contains_key(ws) && !self.asked.values().any(|w| w == ws)
    }

    /// Where what frames note stands now ([`super::Images::mark`]).
    pub fn mark(&self) -> usize {
        self.seen.borrow().len()
    }

    /// What was noted between `from` and `to` was only laid out ([`super::Images::not_shown`]).
    pub fn not_shown(&self, from: usize, to: usize) {
        for s in self.seen.borrow_mut().get_mut(from..to).into_iter().flatten() {
            s.1 = false;
        }
    }

    /// Before [`Customs::ask`]: what a frame wanted of a workspace that has not booted yet (shown
    /// from the local cache) is let go, so its list is asked only with the request the booted
    /// workspace sends (the next frame after the boot wants it again).
    pub fn booted_only(&mut self, booted: impl Fn(&WorkspaceId) -> bool) {
        let seen = self.seen.get_mut();
        let before = seen.len();
        let mut waiting = Vec::new();
        seen.retain(|(ws, shown)| {
            let up = booted(ws);
            if !up && *shown && !waiting.contains(ws) {
                waiting.push(ws.clone());
            }
            up
        });
        if seen.len() == before {
            return;
        }
        for ws in waiting {
            if self.diag.first(Kind::EmojiList, Stage::Skipped, &format!("boot{}", ws.as_str())) {
                self.note(&ws, Stage::Skipped, "not-booted", &[]);
            }
        }
    }

    /// After a frame: the lists it wanted are asked for, each workspace's once (a failed one once
    /// its wait is over), and one it showed a name of that the list lacks again once
    /// [`REREAD_AFTER`] passed since it was last asked for. `true` when something was asked.
    pub fn ask(&mut self, requests: &mut Requests, now: Instant) -> bool {
        let mut asked = false;
        for (ws, _) in self.seen.take().into_iter().filter(|s| s.1) {
            let waiting = self.asked.values().any(|w| *w == ws);
            let barred = self.failed.get(&ws).is_some_and(|again| again.is_none_or(|at| at > now));
            let fresh = self.read_at.get(&ws).is_some_and(|at| now < *at + REREAD_AFTER);
            let listed = self.sets.contains_key(&ws);
            if (listed && fresh) || waiting || barred {
                if barred && self.diag.first(Kind::EmojiList, Stage::Skipped, ws.as_str()) {
                    let again = self.failed.get(&ws).copied().flatten();
                    self.note(&ws, Stage::Skipped, "barred", &[("retry", &super::note::retry(again, now))]);
                }
                continue;
            }
            self.failed.remove(&ws);
            self.note(&ws, Stage::Asked, if listed { "missing" } else { "ui" }, &[]);
            self.read_at.insert(ws.clone(), now);
            let id = requests.ask(Some(ws.clone()), Command::Emoji);
            self.asked.insert(id, ws);
            self.rev += 1;
            asked = true;
        }
        asked
    }

    /// List request `id` came with `emoji` (`truncated`: cut at its cap): `true` when it was one
    /// of these.
    pub fn answered(&mut self, id: Generation, emoji: Vec<(String, Custom)>, truncated: bool) -> bool {
        let Some(ws) = self.asked.remove(&id) else { return false };
        self.rev += 1;
        if self.diag.on() {
            let pictures = emoji.iter().filter(|(_, c)| matches!(c, Custom::Picture(_))).count().to_string();
            self.note(&ws, Stage::Applied, "ok", &[("names", &emoji.len().to_string()), ("pictures", &pictures)]);
        }
        self.tries.remove(&ws);
        self.stale.remove(&ws);
        let mut emoji: HashMap<String, Custom> = emoji.into_iter().collect();
        for change in self.pending.remove(&ws).unwrap_or_default() {
            if !apply(&mut emoji, &change) {
                self.stale.insert(ws.clone());
            }
        }
        if truncated {
            self.truncated.insert(ws.clone());
        } else {
            self.truncated.remove(&ws);
        }
        self.sets.insert(ws, emoji);
        true
    }

    /// List request `id` failed (`kind`) at `now`: `true` when it was one of these.
    pub fn failed(&mut self, id: Generation, kind: &FailKind, now: Instant) -> bool {
        let Some(ws) = self.asked.remove(&id) else { return false };
        self.rev += 1;
        // What came meanwhile is patched into the list kept (if any) already; an unread one
        // marked it stale.
        self.pending.remove(&ws);
        let tries = self.tries.entry(ws.clone()).or_insert(0);
        // A busy or offline backend never asked Slack: no try of the list.
        if !matches!(kind, FailKind::Busy | FailKind::Offline) {
            *tries = tries.saturating_add(1);
        }
        let backoff = |base: Duration| base.saturating_mul(1 << tries.saturating_sub(1).min(16)).min(BACKOFF_MAX);
        let wait = match kind {
            FailKind::Busy | FailKind::Offline => Some(super::RETRY_SOON),
            FailKind::RateLimited { retry_after } => {
                Some(backoff(super::RETRY_AFTER).max(retry_after.unwrap_or_default().min(BACKOFF_MAX)))
            }
            FailKind::Api { code } if PASSING.contains(&code.as_str()) && *tries < PASSING_TRIES => {
                Some(backoff(super::RETRY_AFTER))
            }
            k if k.retryable() || *k == FailKind::CapReached => Some(backoff(super::RETRY_AFTER)),
            _ => None,
        };
        let again = wait.map(|w| now + w);
        self.note(&ws, Stage::Failed, &super::note::fail_word(kind), &[("retry", &super::note::retry(again, now))]);
        self.failed.insert(ws, again);
        true
    }

    /// When each failed list may be asked again.
    pub(super) fn retry_times(&self) -> impl Iterator<Item = Instant> + '_ {
        self.failed.values().filter_map(|again| *again)
    }

    /// One diagnostics line about workspace `ws`'s list.
    fn note(&self, ws: &WorkspaceId, stage: Stage, result: &str, pairs: &[(&str, &str)]) {
        if !self.diag.on() {
            return;
        }
        let id = self.diag.id(ws.as_str());
        let mut all = vec![("ws", id.as_str())];
        all.extend_from_slice(pairs);
        self.diag.line(Kind::EmojiList, stage, result, &all);
    }

    /// Slack said workspace `ws`'s own emoji changed: its list, when it came, is patched in
    /// place through the same checks as a list's ([`apply`]), nothing asked. One that comes while
    /// the list is on its way (its answer may be older than the change) is kept too and patched
    /// over that answer (a change applies the same twice); past [`PENDING_MAX`] of them the
    /// answer is stale. A change that could not be read marks the list stale: kept and drawn,
    /// and read again once [`REREAD_AFTER`] since it was last asked for allows (at once when
    /// that passed). Neither cancels a read, nor lifts a failed list's wait, nor asks sooner.
    /// `true` when what is drawn may have changed.
    pub fn changed(&mut self, ws: &WorkspaceId, change: &Change) -> bool {
        self.rev += 1;
        if self.asked.values().any(|w| w == ws) {
            let kept = self.pending.entry(ws.clone()).or_default();
            if kept.len() < PENDING_MAX {
                kept.push(change.clone());
            } else if let Some(last) = kept.last_mut() {
                *last = Change::Unread;
            }
            self.note(ws, Stage::Applied, "live-pending", &[]);
        }
        let Some(set) = self.sets.get_mut(ws) else { return false };
        if !apply(set, change) {
            self.stale.insert(ws.clone());
            self.note(ws, Stage::Applied, "live-stale", &[]);
            return false;
        }
        let names = set.len().to_string();
        self.note(ws, Stage::Applied, "live", &[("names", &names)]);
        true
    }

    /// Workspace `ws` was signed in again: its list is read again when next wanted (one asked
    /// for before is not waited for: its answer is the old sign-in's).
    pub fn forget(&mut self, ws: &WorkspaceId) {
        self.rev += 1;
        self.sets.remove(ws);
        self.truncated.remove(ws);
        self.failed.remove(ws);
        self.tries.remove(ws);
        self.read_at.remove(ws);
        self.pending.remove(ws);
        self.stale.remove(ws);
        self.asked.retain(|_, w| w != ws);
    }

    /// The picture addresses workspace `ws`'s list names.
    pub fn pictures(&self, ws: &WorkspaceId) -> Vec<String> {
        (self.sets.get(ws).into_iter().flat_map(HashMap::values))
            .filter_map(|c| match c {
                Custom::Picture(address) => Some(address.clone()),
                Custom::Standard(_) => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
