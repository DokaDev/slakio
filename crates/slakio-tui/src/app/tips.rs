//! Tips: a few words over what the pointer rests on, and the words themselves ([`words`]).
//!
//! A motion onto a reaction chip or a workspace's own emoji drawn as its picture starts a rest:
//! once the pointer stays [`TIP_DELAY`] on it, the loop's one deadline ([`App::deadline`])
//! comes and the tip shows, once. A motion within the same thing changes nothing; once a tip
//! shows nothing is due, so nothing runs until the next event. A tip is drawn only while what
//! the pointer is over in the frame drawn is still what it rested on, so it goes when the
//! pointer leaves, the content moves under it or a popup comes up; a key, a click, the wheel, a
//! resize and the focus lost also end the rest (a tip comes back only after a new motion).

use super::App;
use super::pane::TipSpot;
use slakio_core::layout::PaneId;
use slakio_core::model::Ts;
use std::time::{Duration, Instant};

pub mod words;

/// How long the pointer rests on something before its tip shows (longer than a double click's
/// pause, so a click never flashes one).
pub const TIP_DELAY: Duration = Duration::from_millis(500);

/// What the pointer rests on: a thing of a message where it was drawn (a thing that moves is
/// another thing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipKey {
    Message { pane: PaneId, ts: Ts, y: u16, x0: u16 },
}

/// The rest: what the pointer rests on and when its tip shows, and whether it does yet.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tips {
    rest: Option<(TipKey, Instant)>,
    shown: bool,
}

impl Tips {
    /// The pointer moved onto `key` (`None`: onto nothing with a tip) at `now`. `true` when a
    /// tip that showed goes.
    fn moved(&mut self, key: Option<TipKey>, now: Instant) -> bool {
        if self.rest.map(|(k, _)| k) == key {
            return false;
        }
        let was = self.shown;
        (self.rest, self.shown) = (key.map(|k| (k, now + TIP_DELAY)), false);
        was
    }

    /// The rest ends (a key, a click, the wheel, a resize, the focus lost). `true` when a tip
    /// that showed goes.
    pub(crate) fn hush(&mut self) -> bool {
        let was = self.shown;
        *self = Self::default();
        was
    }
}

/// The key of `spot` of pane `pane`.
fn key_of(pane: PaneId, spot: &TipSpot) -> TipKey {
    TipKey::Message { pane, ts: spot.ts, y: spot.y, x0: spot.x0 }
}

impl App {
    /// The thing with a tip under the pointer, as last drawn, and its pane.
    fn tip_under(&self) -> Option<(PaneId, TipSpot)> {
        let at = self.hover_at()?;
        let layout = *self.frame().pane_at(at)?;
        if !layout.parts.messages.contains(at) {
            return None;
        }
        let pane = self.work.pane(layout.id)?;
        let spot = pane.tips.borrow().iter().find(|t| t.y == at.y && (t.x0..t.x1).contains(&at.x)).cloned()?;
        Some((layout.id, spot))
    }

    /// The tip to draw: the pointer rested long enough and is still over what it rested on.
    pub(crate) fn tip_shown(&self) -> Option<(PaneId, TipSpot)> {
        let (key, _) = self.tips.rest.filter(|_| self.tips.shown)?;
        self.tip_under().filter(|(pane, spot)| key_of(*pane, spot) == key)
    }

    /// A motion: the rest starts, goes on or ends. `true` when a tip that showed goes.
    pub(super) fn tip_moved(&mut self, now: Instant) -> bool {
        let key = self.tip_under().map(|(pane, spot)| key_of(pane, &spot));
        self.tips.moved(key, now)
    }

    /// When the tip the pointer rests on shows, while it does not yet.
    pub(super) fn tip_deadline(&self) -> Option<Instant> {
        self.pointer.at?;
        self.tips.rest.filter(|_| !self.tips.shown).map(|(_, at)| at)
    }

    /// The deadline passed at `now`: the tip shows. `true` when it is drawn.
    pub(super) fn tip_tick(&mut self, now: Instant) -> bool {
        match self.tip_deadline() {
            Some(at) if now >= at => {
                self.tips.shown = true;
                self.tip_shown().is_some()
            }
            _ => false,
        }
    }
}
