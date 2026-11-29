//! Tips: a few words over what the pointer rests on, and the words themselves ([`words`]).
//!
//! A motion onto a reaction chip, a workspace's own emoji drawn as its picture, or the status
//! emoji of a DM row in the list starts a rest:
//! once the pointer stays [`TIP_DELAY`] on it, the loop's one deadline ([`App::deadline`])
//! comes and the tip shows, once. A motion within the same thing changes nothing; once a tip
//! shows nothing is due, so nothing runs until the next event. A tip is drawn only while what
//! the pointer is over in the frame drawn is still what it rested on, so it goes when the
//! pointer leaves, the content moves under it or a popup comes up; a key, a click, the wheel, a
//! resize and the focus lost also end the rest (a tip comes back only after a new motion).

use super::App;
use super::pane::TipSpot;
use slakio_core::layout::PaneId;
use slakio_core::model::{Ts, UserId, WorkspaceId};
use std::cell::RefCell;
use std::time::{Duration, Instant};

pub mod detail;
pub mod words;

/// How long the pointer rests on something before its tip shows (longer than a double click's
/// pause, so a click never flashes one).
pub const TIP_DELAY: Duration = Duration::from_millis(500);

/// What the pointer rests on, where it was drawn (a thing that moves is another thing): a thing
/// of a message, or the status of a person on a DM row of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TipKey {
    Message { pane: PaneId, ts: Ts, y: u16, x0: u16 },
    Status { user: UserId, y: u16, x0: u16 },
}

/// The status emoji of a DM row as last drawn, for the mouse: its row, its cells `[x0, x1)`,
/// and whose status it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusSpot {
    pub y: u16,
    pub x0: u16,
    pub x1: u16,
    pub ws: WorkspaceId,
    pub user: UserId,
}

/// What has a tip under the pointer: a thing of a message of a pane, or a status in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Under {
    Message(PaneId, TipSpot),
    Status(StatusSpot),
}

impl Under {
    fn key(&self) -> TipKey {
        match self {
            Self::Message(pane, s) => TipKey::Message { pane: *pane, ts: s.ts, y: s.y, x0: s.x0 },
            Self::Status(s) => TipKey::Status { user: s.user.clone(), y: s.y, x0: s.x0 },
        }
    }
}

/// The rest: what the pointer rests on and when its tip shows, and whether it does yet; and the
/// statuses of the list as last drawn (by drawing); and the reactions popup ([`detail`]), while
/// it is up.
#[derive(Debug, Default)]
pub(crate) struct Tips {
    rest: Option<(TipKey, Instant)>,
    shown: bool,
    pub(crate) list: RefCell<Vec<StatusSpot>>,
    pub(crate) detail: Option<detail::Detail>,
}

impl Tips {
    /// The pointer moved onto `key` (`None`: onto nothing with a tip) at `now`. `true` when a
    /// tip that showed goes.
    fn moved(&mut self, key: Option<TipKey>, now: Instant) -> bool {
        if self.rest.as_ref().map(|(k, _)| k) == key.as_ref() {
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
        (self.rest, self.shown) = (None, false);
        was
    }
}

impl App {
    /// The thing with a tip under the pointer, as last drawn.
    fn tip_under(&self) -> Option<Under> {
        let at = self.hover_at()?;
        let on = |y: u16, x0: u16, x1: u16| y == at.y && (x0..x1).contains(&at.x);
        if let Some(s) = self.tips.list.borrow().iter().find(|s| on(s.y, s.x0, s.x1)) {
            return Some(Under::Status(s.clone()));
        }
        let layout = *self.frame().pane_at(at)?;
        if !layout.parts.messages.contains(at) {
            return None;
        }
        let pane = self.work.pane(layout.id)?;
        let spot = pane.tips.borrow().iter().find(|t| on(t.y, t.x0, t.x1)).cloned()?;
        Some(Under::Message(layout.id, spot))
    }

    /// The tip to draw: the pointer rested long enough and is still over what it rested on.
    pub(crate) fn tip_shown(&self) -> Option<Under> {
        let (key, _) = self.tips.rest.as_ref().filter(|_| self.tips.shown)?;
        self.tip_under().filter(|u| u.key() == *key)
    }

    /// A motion: the rest starts, goes on or ends. `true` when a tip that showed goes.
    pub(super) fn tip_moved(&mut self, now: Instant) -> bool {
        let key = self.tip_under().map(|u| u.key());
        self.tips.moved(key, now)
    }

    /// When the tip the pointer rests on shows, while it does not yet.
    pub(super) fn tip_deadline(&self) -> Option<Instant> {
        self.pointer.at?;
        self.tips.rest.as_ref().filter(|_| !self.tips.shown).map(|(_, at)| *at)
    }

    /// The statuses of the list as last drawn, top down, each where it is.
    pub fn status_spots(&self) -> Vec<StatusSpot> {
        self.tips.list.borrow().clone()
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
