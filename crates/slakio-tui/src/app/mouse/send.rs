//! A click on a composer's Send button (`↵ Send`, [`crate::screen::send_button`]): a left
//! release over the button pressed, with no modifier and nothing else in between, sends what the
//! composer holds as `Enter` does there ([`App::send_composer`]: every check and every question),
//! its pane getting the keyboard. The press goes into the composer as any press there does, and
//! never starts nor ends a double click.
//!
//! What may not be what was aimed at sends nothing, as on a reaction chip ([`super::chips`]): a
//! release within [`LINK_SETTLE`] of the button coming or moving, or within [`STRIP_SETTLE`] of it
//! coming before the press (or since it); a press or a release just after the terminal got the
//! focus back or while it is away; the first press after a long idle where the terminal says
//! nothing of the focus; and a second release within a double click's time. Nor does what a hand
//! never does: a press in pasted input, or a release read in pasted input or together with its
//! press ([`App::released_apart`]). A key, a paste, the focus going or coming, or a question
//! coming up ends the press: one made before a question never sends after it (a click on an answer
//! of the question is [`super::answer`]'s).

use super::LINK_SETTLE;
use super::strip::STRIP_SETTLE;
use crate::app::{App, DOUBLE_CLICK, Focus};
use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEventKind};
use ratatui::layout::Position;
use slakio_core::layout::PaneId;
use std::time::Instant;

/// A left press on a pane's Send button, not let go yet: `armed` when it may send on its release;
/// `burst` the input it was read in.
#[derive(Clone, Copy, Debug)]
struct Press {
    pane: PaneId,
    at: Instant,
    armed: bool,
    burst: u64,
}

/// The press on a Send button, and the last release on the button pressed: when, and whose.
#[derive(Clone, Debug, Default)]
pub(in crate::app) struct Presses {
    press: Option<Press>,
    released: Option<(Instant, PaneId)>,
}

impl Presses {
    /// A key, a paste, the focus going or coming, or a question ends the press.
    pub(in crate::app) fn end(&mut self) {
        self.press = None;
    }
}

impl App {
    /// The pane whose Send button is at `at`, as laid out now and as drawn last.
    pub(super) fn send_at(&self, at: Position) -> Option<PaneId> {
        let layout = self.frame().pane_at(at).copied()?;
        let drawn = self.work.pane(layout.id)?.send_spot.get();
        layout.parts.send.filter(|b| b.contains(at) && drawn == Some(*b)).map(|_| layout.id)
    }

    /// A mouse event over the main screen, `on` the pane whose Send button is under it: a left
    /// press on it (no modifier) starts a press there, any other event but a release or a move
    /// within it ends one.
    pub(super) fn send_follow(&mut self, kind: MouseEventKind, mods: KeyModifiers, on: Option<PaneId>, now: Instant) {
        match kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let c = &self.pointer.clicks;
                let hand = !self.pasted_input() && c.fresh(now) && c.focused(now);
                let armed = on.is_some_and(|id| hand && self.send_settled(id, now));
                let burst = self.burst.id;
                let press = on.filter(|_| mods.is_empty()).map(|pane| Press { pane, at: now, armed, burst });
                self.pointer.send.press = press;
            }
            MouseEventKind::Up(MouseButton::Left) => {}
            MouseEventKind::Moved if self.pointer.send.press.is_some_and(|p| Some(p.pane) == on) => {}
            _ => self.pointer.send.end(),
        }
    }

    /// A left release over the Send button of pane `on` (`mods` held): the press on the same
    /// button, armed, with the button where it was and nothing in the way, sends the pane's
    /// composer as `Enter` there does. `true` when the screen changed.
    pub(super) fn send_release(&mut self, mods: KeyModifiers, on: Option<PaneId>, now: Instant) -> bool {
        let Some(press) = self.pointer.send.press.take() else { return false };
        if on != Some(press.pane) || !mods.is_empty() {
            return false;
        }
        let last = self.pointer.send.released.replace((now, press.pane));
        let repeat = last.is_some_and(|(t, id)| id == press.pane && now.duration_since(t) <= DOUBLE_CLICK);
        let Some(p) = self.work.pane(press.pane) else { return false };
        // It came just before the press, just now, or since the press.
        let came = p.send_came.get().is_some_and(|t| {
            t >= press.at || press.at.duration_since(t) < STRIP_SETTLE || now.duration_since(t) < STRIP_SETTLE
        });
        let moved = p.send_moved.get().is_some_and(|t| t >= press.at);
        let hand = self.pointer.clicks.focused(now) && self.released_apart(press.burst);
        if !press.armed || repeat || came || moved || !hand || !self.send_settled(press.pane, now) {
            return false;
        }
        self.set_focus(Focus::on(press.pane));
        if !self.mention_stops_click(now) {
            self.send_composer(now);
        }
        true
    }

    /// Pane `pane`'s Send button has stayed where it is (or away) for [`LINK_SETTLE`].
    fn send_settled(&self, pane: PaneId, now: Instant) -> bool {
        let moved = self.work.pane(pane).and_then(|p| p.send_moved.get());
        moved.is_none_or(|t| now.duration_since(t) >= LINK_SETTLE)
    }
}
