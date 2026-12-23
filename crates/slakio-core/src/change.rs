//! What became of a message that was read before: deleted, or changed (a new copy of it). The
//! last word on it stands: a page asked before the change came may bring the message as it was,
//! so the change is applied to that page again ([`Changes`]). Which page was asked before is told
//! by request ids (the order they were asked in), never by when the answer arrived. Every place
//! that keeps messages follows this one rule: the backend's kept threads, the local cache, the
//! screen.
//!
//! A thread's own message that is deleted leaves a placeholder over its replies
//! ([`crate::model::System::Deleted`]), which comes as a new copy of it. It outlasts the word that
//! the message is deleted, whichever of the two came first.

use crate::backend::{Generation, Snapshot};
use crate::model::{ConversationId, Message, System, Ts, WorkspaceId};
use crate::sanitize::Remote;
use std::collections::VecDeque;
use std::fmt;

/// The most changes kept for the pages on their way (of a conversation, or of a timeline), so many
/// that clearing out a hundred messages at once pushes none away; past it the oldest new copy goes first, a deletion only when there is no copy left to drop.
pub const KEPT_MAX: usize = 1024;

/// A message as a place that keeps messages holds it.
pub trait Placed {
    fn ts(&self) -> Ts;

    /// It stands where a deleted message was, over its replies.
    fn placeholder(&self) -> bool;

    /// This new copy takes the place of `old`: what it does not say stays as `old` had it (the
    /// count of replies, the thread a reply is in, the reactions, whose removal comes on its own).
    fn keep_unsaid(&mut self, old: &Self);
}

impl Placed for Message {
    fn ts(&self) -> Ts {
        self.ts
    }

    fn placeholder(&self) -> bool {
        self.system.as_deref() == Some(&System::Deleted)
    }

    fn keep_unsaid(&mut self, old: &Self) {
        self.thread = self.thread.or(old.thread);
        self.parent = self.parent.or(old.parent);
        if self.reactions.is_empty() && !self.placeholder() {
            self.reactions.clone_from(&old.reactions);
        }
    }
}

/// What became of a message.
#[derive(Clone, PartialEq, Eq)]
pub enum Change<M> {
    /// It was deleted.
    Gone(Ts),
    /// It reads so now.
    Copy(Box<M>),
}

/// Never the message's text.
impl<M> fmt::Debug for Change<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Change::Gone(_) => "Gone",
            Change::Copy(_) => "Copy",
        })
    }
}

impl<M: Placed> Change<M> {
    pub fn ts(&self) -> Ts {
        match self {
            Change::Gone(ts) => *ts,
            Change::Copy(m) => m.ts(),
        }
    }

    /// The message was deleted: nothing stands in its place, or a placeholder does.
    pub fn deletes(&self) -> bool {
        match self {
            Change::Gone(_) => true,
            Change::Copy(m) => m.placeholder(),
        }
    }

    /// Whether this word on a message gives way to `newer`, which came after it: all but the
    /// placeholder of a deleted message, which only another placeholder replaces, and a deletion,
    /// which only its placeholder does.
    fn yields_to(&self, newer: &Self) -> bool {
        match self {
            Change::Copy(m) if !m.placeholder() => true,
            _ => matches!(newer, Change::Copy(m) if m.placeholder()),
        }
    }
}

impl<M: Placed + Clone> Change<M> {
    /// Apply it to `items`, in the order of their times: the message goes, or its new copy takes
    /// its place; one not among them is not added. `true` when they changed.
    pub fn apply(&self, items: &mut Vec<M>) -> bool {
        let Ok(i) = items.binary_search_by_key(&self.ts(), M::ts) else { return false };
        if items[i].placeholder() && !matches!(self, Change::Copy(m) if m.placeholder()) {
            return false;
        }
        match self {
            Change::Gone(_) => drop(items.remove(i)),
            Change::Copy(m) => {
                let mut new = (**m).clone();
                new.keep_unsaid(&items[i]);
                items[i] = new;
            }
        }
        true
    }
}

/// The changes that came while a page they may be missing from was on its way, one a message (the
/// last word on it), each with the newest request asked when it came.
#[derive(Clone, Debug)]
pub struct Changes<M> {
    kept: VecDeque<(Generation, Change<M>)>,
}

impl<M> Default for Changes<M> {
    fn default() -> Self {
        Self::NONE
    }
}

impl<M> Changes<M> {
    pub const NONE: Self = Self { kept: VecDeque::new() };

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// Forget the changes no page on its way was asked before (`oldest`: the first asked of those
    /// on their way, if any is).
    pub fn forget(&mut self, oldest: Option<Generation>) {
        self.kept.retain(|(after, _)| oldest.is_some_and(|o| o <= *after));
    }
}

impl<M: Placed> Changes<M> {
    /// Keep `change`, which came when `after` was the newest request asked.
    pub fn keep(&mut self, after: Generation, change: Change<M>) {
        if let Some(i) = self.kept.iter().position(|(_, c)| c.ts() == change.ts()) {
            if !self.kept[i].1.yields_to(&change) {
                self.kept[i].0 = after;
                return;
            }
            self.kept.remove(i);
        } else if self.kept.len() >= KEPT_MAX {
            let copy = self.kept.iter().position(|(_, c)| !c.deletes()).unwrap_or_default();
            self.kept.remove(copy);
        }
        self.kept.push_back((after, change));
    }

    /// The changes the answer to request `asked` may be missing: those that came after it was
    /// asked, and those of a message it serves from a copy kept before (older than
    /// `cached_before`, [`crate::backend::Page::cached_before`]).
    pub fn missed(&self, asked: Generation, cached_before: Option<Ts>) -> impl Iterator<Item = &Change<M>> {
        let old = move |ts: Ts| cached_before.is_some_and(|c| ts < c);
        self.kept.iter().filter(move |(after, c)| *after >= asked || old(c.ts())).map(|(_, c)| c)
    }
}

impl<M: Placed + Clone> Changes<M> {
    /// Apply to `items`, the answer to request `asked`, what it may be missing
    /// ([`Changes::missed`]).
    pub fn apply(&self, asked: Generation, cached_before: Option<Ts>, items: &mut Vec<M>) {
        for c in self.missed(asked, cached_before) {
            c.apply(items);
        }
    }
}

impl Snapshot {
    /// Message `change` of `conversation` in `workspace`: the text its saved items keep goes, or
    /// becomes the new one (the items stay). `true` when one changed.
    pub fn changed(
        &mut self,
        workspace: &WorkspaceId,
        conversation: &ConversationId,
        change: &Change<Message>,
    ) -> bool {
        let text = match change {
            Change::Copy(m) if !change.deletes() => m.text.clone(),
            _ => Remote::new(""),
        };
        let mut changed = false;
        for item in self.saved.iter_mut().flatten() {
            let of = item.workspace == *workspace && item.conversation == *conversation && item.ts == change.ts();
            if of && item.text != text {
                item.text = text.clone();
                changed = true;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests;
