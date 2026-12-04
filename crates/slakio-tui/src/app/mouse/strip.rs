//! A click on an item of a message's strip of actions ([`crate::ui::timeline::strip`]): a left
//! release over the item pressed, with no modifier and nothing else in between, runs it on its
//! message (selected by the press, as every press on a message is). A press on an item never
//! starts nor ends a double click. A press or a release within [`STRIP_SETTLE`] of the strip
//! coming onto that message, or a release after it came there since the press, only selects (it
//! came where the user was aiming). A quick reaction follows the chip's guards too ([`super::chips`]): not within
//! [`LINK_SETTLE`] of the strip's items moving, not just after the terminal got the focus back,
//! not the first press after a long idle, not twice within a double click's time, not pressed in
//! pasted input nor let go in it or in the read of the press ([`App::released_apart`]); and one
//! reaction on its way per emoji ([`App::react_to`]). The menu's item opens the menu; nothing
//! here sends anything else. A right-click on the strip is one on its message: the menu.

use super::LINK_SETTLE;
use crate::action::{Action, PaneAction};
use crate::app::pane::Tip;
use crate::app::{App, DOUBLE_CLICK, Focus};
use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEventKind};
use ratatui::layout::Position;
use slakio_core::layout::PaneId;
use slakio_core::model::Ts;
use std::time::{Duration, Instant};

/// How long after the strip came onto a message a release on it only selects.
pub const STRIP_SETTLE: Duration = Duration::from_millis(150);

/// An item of a strip as last drawn: its pane, its message, what it runs, its emoji (a quick
/// reaction's) and where it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct Item {
    pane: PaneId,
    ts: Ts,
    action: Action,
    name: String,
    x0: u16,
}

/// A left press on an item, not let go yet: `armed` when it may run on its release; `burst` the
/// input it was read in.
#[derive(Clone, Debug)]
struct Press {
    item: Item,
    at: Instant,
    armed: bool,
    burst: u64,
}

/// The press on an item, and the last release on the item pressed: when, and which.
#[derive(Clone, Debug, Default)]
pub(in crate::app) struct Presses {
    press: Option<Press>,
    released: Option<(Instant, Item)>,
}

impl Presses {
    /// A key, a paste or the focus going or coming ends the press.
    pub(in crate::app) fn end(&mut self) {
        self.press = None;
    }
}

impl App {
    /// The item of a strip drawn at `at`, in a pane's messages.
    pub(super) fn strip_at(&self, at: Position) -> Option<Item> {
        let layout = *self.frame().pane_at(at)?;
        if !layout.parts.messages.contains(at) {
            return None;
        }
        let pane = self.work.pane(layout.id)?;
        pane.tips.borrow().iter().find_map(|s| match s.tip {
            Tip::Action(action) if s.y == at.y && (s.x0..s.x1).contains(&at.x) => {
                Some(Item { pane: layout.id, ts: s.ts, action, name: s.name.clone(), x0: s.x0 })
            }
            _ => None,
        })
    }

    /// A mouse event over the main screen, `item` the strip's item under it: a left press on it
    /// (no modifier) starts a press there, any other event but a release or a move within it
    /// ends one.
    pub(super) fn strip_follow(&mut self, kind: MouseEventKind, mods: KeyModifiers, item: Option<&Item>, now: Instant) {
        match kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let c = &self.pointer.clicks;
                let hand = !self.pasted_input() && c.fresh(now) && c.focused(now);
                let armed = item.is_some_and(|i| hand && self.strip_settled(i.pane, now));
                let burst = self.burst.id;
                let press = item.filter(|_| mods.is_empty()).map(|i| Press { item: i.clone(), at: now, armed, burst });
                self.pointer.strip.press = press;
            }
            MouseEventKind::Up(MouseButton::Left) => {}
            MouseEventKind::Moved if self.pointer.strip.press.as_ref().is_some_and(|p| Some(&p.item) == item) => {}
            _ => self.pointer.strip.end(),
        }
    }

    /// A left release over `item` (`mods` held): the press on the same item, with nothing in
    /// the way, runs it. `true` when the screen changed.
    pub(super) fn strip_release(&mut self, mods: KeyModifiers, item: Option<&Item>, now: Instant) -> bool {
        let Some(press) = self.pointer.strip.press.take() else { return false };
        if item != Some(&press.item) || !mods.is_empty() {
            return false;
        }
        let Item { pane, ts, action, name, .. } = press.item.clone();
        let Some(p) = self.work.pane(pane) else { return false };
        // The strip came onto the message just before the press, just now, or since the press.
        let came = p.strip_came.get().is_some_and(|t| {
            t >= press.at || press.at.duration_since(t) < STRIP_SETTLE || now.duration_since(t) < STRIP_SETTLE
        });
        if came || p.strip_on.get() != Some(ts) {
            return false;
        }
        let Action::Pane(PaneAction::QuickReact(_)) = action else {
            return self.run_item(pane, ts, action, now);
        };
        let last = self.pointer.strip.released.replace((now, press.item.clone()));
        let repeat = last.is_some_and(|(t, i)| i == press.item && now.duration_since(t) <= DOUBLE_CLICK);
        let moved = p.strip_moved.get().is_some_and(|t| t >= press.at);
        let hand = self.pointer.clicks.focused(now) && self.released_apart(press.burst);
        if !press.armed || repeat || moved || !hand || !self.strip_settled(pane, now) {
            return false;
        }
        self.reactions_allowed() && {
            self.react_named(pane, ts, &name, now);
            true
        }
    }

    /// Run `action` of the strip on the message at `ts` of pane `pane`: it is selected, its
    /// pane gets the keyboard.
    fn run_item(&mut self, pane: PaneId, ts: Ts, action: Action, now: Instant) -> bool {
        if action == crate::app::actions::MENU {
            return self.open_message_menu(pane, ts);
        }
        let Some(at) = self.work.pane(pane).and_then(|p| self.work.timeline(p).position(ts)) else { return false };
        self.set_focus(Focus::on(pane));
        self.work.with_pane(|p, tl| {
            p.select_index(at, tl);
            p.visual = None;
        });
        self.dispatch(action, now);
        true
    }

    /// Pane `pane`'s strip items have stayed where they are for [`LINK_SETTLE`].
    fn strip_settled(&self, pane: PaneId, now: Instant) -> bool {
        let moved = self.work.pane(pane).and_then(|p| p.strip_moved.get());
        moved.is_none_or(|t| now.duration_since(t) >= LINK_SETTLE)
    }
}
