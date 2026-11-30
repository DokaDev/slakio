//! The loop wakes when a failed picture (or a workspace's emoji list) may be asked again: a
//! frame then asks for what it shows, with no key pressed and nothing else drawn meanwhile. It
//! also wakes once for a frame that drew emoji as boxes past its share while the share had room
//! for them after all (it grew as other pictures left the screen, or a message only measured gave
//! its part back): the next frame draws them, and the screen does not wait for a key.

use super::{Entry, Images};
use std::cell::Cell;
use std::time::Instant;

/// One more frame for emoji a frame drew past its share while the share had room for them.
#[derive(Debug, Default)]
pub(super) struct ShareWake {
    /// The frame being drawn drew an emoji past its share.
    pub(super) over: Cell<bool>,
    /// When the loop wakes for that one more frame.
    at: Option<Instant>,
    /// The last frame asked for one more already: never twice in a row, so a frame that still
    /// finds room (the same layout again) does not draw over and over.
    asked: bool,
}

impl Images {
    /// The next time a failed picture or emoji list may be asked again, after the last wake.
    pub fn retry_at(&self) -> Option<Instant> {
        let pictures = self.entries.values().filter_map(|e| match e {
            Entry::Failed { again, .. } => *again,
            _ => None,
        });
        let retry = (pictures.chain(self.customs.retry_times())).filter(|at| self.woken.is_none_or(|w| *at > w)).min();
        retry.into_iter().chain(self.share_wake.at).min()
    }

    /// The loop woke at `now`: `true` when a wait is over, so a frame asks again (or draws the
    /// emoji its share now has room for).
    pub fn woke(&mut self, now: Instant) -> bool {
        let again = self.share_wake.at.take_if(|at| *at <= now).is_some();
        let over = self.retry_at().is_some_and(|at| at <= now);
        if over {
            self.woken = Some(now);
        }
        over || again
    }

    /// After a frame, its share for the next one known: a frame that drew emoji past its share
    /// while the share has room for more than it drew wakes the loop once, at `now`.
    pub(super) fn share_late(&mut self, now: Instant) {
        let late = self.share_wake.over.take() && self.emoji_frame.borrow().live.len() < self.emoji_share();
        if late && !self.share_wake.asked {
            self.share_wake.at = Some(now);
        }
        self.share_wake.asked = late;
    }
}

#[cfg(test)]
mod tests;
