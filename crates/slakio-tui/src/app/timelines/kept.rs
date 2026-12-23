//! Live reactions kept while a read of the timeline is on its way: its answer replaces the rows it
//! brings, and Slack may have read them before the reaction, so each one that came after the read
//! was asked is applied again over the answer. Which came after is told by request ids (the order
//! the reads were asked in), never by when the answer arrived. A reaction is kept only while a
//! read asked before it is on its way, [`KEPT_MAX`] at most.
//!
//! Applied again by the same rule ([`slakio_core::model::react`]), an answer that already has the
//! reaction is left as it is: the user's own goes by `mine`, someone named by who they are. Only
//! someone the answer does not name, on a reaction whose people it names in part, is counted
//! again (or taken off again); that count stays approximate until the next read.

use super::Timeline;
use crate::app::pane::{Shown, ShownReaction};
use slakio_core::backend::Generation;
use slakio_core::emoji_name::EmojiName;
use slakio_core::model::{Ts, UserId};
use slakio_core::sanitize::Remote;

/// The most live reactions a timeline keeps for the read on its way (the oldest go first).
pub const KEPT_MAX: usize = 64;

/// A reaction that came live while a read was on its way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The newest read on its way when it came: every read up to this id was asked before it.
    after: Generation,
    ts: Ts,
    name: EmojiName,
    user: UserId,
    me: bool,
    added: bool,
}

/// `who` (a person, and whether it is the user) added or removed reaction `name` on a message
/// whose reactions are `list`. `true` when it changed.
pub(super) fn react(list: &mut Vec<ShownReaction>, name: &EmojiName, who: (&UserId, bool), added: bool) -> bool {
    let new = |count, mine, users| ShownReaction { name: Remote::new(name.as_str()).line(), count, mine, users };
    slakio_core::model::react(list, name, who, added, new)
}

impl Timeline {
    /// The reads of this timeline on their way.
    pub(super) fn reads(&self) -> impl Iterator<Item = Generation> {
        self.pending.into_iter().chain(self.catchup)
    }

    /// Keep a reaction that came live, while a read is on its way (none: nothing to keep).
    pub(super) fn keep(&mut self, ts: Ts, name: &EmojiName, (user, me): (&UserId, bool), added: bool) {
        let Some(after) = self.reads().max() else { return };
        if self.kept.len() >= KEPT_MAX {
            self.kept.remove(0);
        }
        self.kept.push(Kept { after, ts, name: name.clone(), user: user.clone(), me, added });
    }

    /// Read `id` is answered with `shown`: the reactions that came after it was asked are applied
    /// to it again, in the order they came.
    pub(super) fn reapply(&self, id: Option<Generation>, shown: &mut [Shown]) {
        let Some(id) = id else { return };
        for k in self.kept.iter().filter(|k| k.after >= id) {
            if let Some(m) = shown.iter_mut().find(|m| m.ts == k.ts) {
                react(&mut m.reactions, &k.name, (&k.user, k.me), k.added);
            }
        }
    }

    /// Forget the reactions, and the changes of messages, no read on its way was asked before.
    pub(super) fn forget_kept(&mut self) {
        let oldest = self.reads().min();
        self.kept.retain(|k| oldest.is_some_and(|o| o <= k.after));
        self.changes.forget(oldest);
    }
}
