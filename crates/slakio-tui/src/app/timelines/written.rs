//! The user's own reactions Slack confirmed (written here and applied), kept a short while: a
//! read asked before the answer came may bring the message as it was before, so each one is
//! applied again over the answer of any read asked before it was confirmed. Which read was asked
//! before is told by request ids (the order they were asked in), never by when the answer
//! arrived. One is kept [`WRITTEN_FOR`], or until a read of its message asked after it lands.
//!
//! Applied again by the same rule as live reactions ([`super::kept::react`], the user's own by
//! `mine`), an answer that has it already is left as it is.

use super::{Timeline, kept};
use crate::app::pane::Shown;
use slakio_core::backend::Generation;
use slakio_core::emoji_name::EmojiName;
use slakio_core::model::{Ts, UserId};
use std::time::{Duration, Instant};

/// How long a confirmed reaction of the user's is applied again over reads asked before it.
pub const WRITTEN_FOR: Duration = Duration::from_secs(60);

/// The most confirmed reactions a timeline keeps (the oldest go first).
pub const WRITTEN_MAX: usize = 64;

/// A reaction of the user's that Slack confirmed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// The newest request asked when it was confirmed: every read up to this id was asked before.
    after: Generation,
    /// When it was confirmed.
    at: Instant,
    ts: Ts,
    name: EmojiName,
    me: UserId,
    add: bool,
}

impl Timeline {
    /// The user (`me`) added (`add`) or removed reaction `name` on the message at `ts`, as Slack
    /// confirmed at `at`, when the newest request asked was `after`: applied (when loaded), and
    /// kept to apply again over a read asked before. `true` when the messages changed.
    pub fn wrote(
        &mut self,
        ts: Ts,
        name: &EmojiName,
        me: &UserId,
        add: bool,
        (after, at): (Generation, Instant),
    ) -> bool {
        if self.written.len() >= WRITTEN_MAX {
            self.written.remove(0);
        }
        self.written.push(Written { after, at, ts, name: name.clone(), me: me.clone(), add });
        let Some(i) = self.position(ts) else { return false };
        kept::react(&mut self.items[i].reactions, name, (me, true), add)
    }

    /// Read `id` is answered with `shown` (`None`: the local cache's copy, from before any of
    /// them), its messages older than `cached_before` served from a copy kept from an earlier
    /// read (as if from before them too): the confirmed reactions of the user's that came after
    /// it was asked are applied to it again, in the order they came; those of a message it read
    /// for it and was asked after them are forgotten (it has them).
    pub(super) fn rewrite(&mut self, id: Option<Generation>, cached_before: Option<Ts>, shown: &mut [Shown]) {
        self.written.retain(|w| {
            let kept = cached_before.is_some_and(|c| w.ts < c);
            let before = kept || id.is_none_or(|id| id <= w.after);
            let Some(m) = shown.iter_mut().find(|m| m.ts == w.ts) else { return true };
            if before {
                kept::react(&mut m.reactions, &w.name, (&w.me, true), w.add);
            }
            before
        });
    }

    /// The message at `ts` read again by request `id` has `reactions` now (as read, already
    /// sanitised): put in place of its own (when loaded), with what [`Timeline::rewrite`] says.
    /// `true` when the messages changed.
    pub fn reread(&mut self, id: Generation, ts: Ts, reactions: Vec<crate::app::pane::ShownReaction>) -> bool {
        let Some(i) = self.position(ts) else { return false };
        let mut one = [Shown { reactions, ..self.items[i].clone() }];
        self.rewrite(Some(id), None, &mut one);
        let [m] = one;
        let changed = self.items[i].reactions != m.reactions;
        self.items[i] = m;
        changed
    }

    /// Forget the confirmed reactions kept [`WRITTEN_FOR`] at `now`.
    pub fn forget_written(&mut self, now: Instant) {
        self.written.retain(|w| now.saturating_duration_since(w.at) < WRITTEN_FOR);
    }
}
