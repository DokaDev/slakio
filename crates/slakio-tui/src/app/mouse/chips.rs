//! A click on a reaction chip adds the user's own reaction on its emoji, or removes it when it is
//! theirs ([`App::toggle_reaction`]). Only a left-button release over the chip pressed, with no
//! modifier and no motion off it in between, does it: a drag, the wheel, another button, a key or
//! a modifier ends the press, and the release then only selects the message (as every press on a
//! message does). A press on a chip never starts a double click, and a second release on the same
//! chip within [`DOUBLE_CLICK`] of the one before sends nothing.
//!
//! A chip is its emoji, not only its place: a release writes only on the emoji pressed, and only
//! when the pane's chips have not changed since the press (an emoji, their order or their number),
//! nor whether the user's own reaction is on the emoji pressed.
//! What may not be what was aimed at only selects too: a release within [`LINK_SETTLE`] of the
//! pane's chips moving (a chip came or went, a count grew wider, the view moved), a press or a
//! release within [`FOCUS_SETTLE`] of the terminal getting the focus back or while it is away
//! (until it says it got it back, or a key or a paste comes: only the window with the focus gets
//! those); and where the terminal never says when it gets or loses the focus, the first press
//! after [`IDLE`] without any input (the click that brought the window forward). So does what a
//! hand never does: a press in pasted input, or a release read in pasted input or together with
//! its press ([`App::released_apart`]).

use super::LINK_SETTLE;
use crate::app::pane::Tip;
use crate::app::{App, DOUBLE_CLICK};
use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEventKind};
use ratatui::layout::Position;
use slakio_core::layout::PaneId;
use slakio_core::model::Ts;
use std::time::{Duration, Instant};

/// How long after the terminal got the focus back a press or a release on a chip only selects.
pub const FOCUS_SETTLE: Duration = Duration::from_millis(150);
/// Where the terminal says nothing of the focus: a press after this long with no input only
/// selects.
pub const IDLE: Duration = Duration::from_secs(2);

/// A reaction chip as last drawn: its pane, its message, its number among the message's
/// reactions and its emoji's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct Chip {
    pub pane: PaneId,
    pub ts: Ts,
    pub index: usize,
    pub name: String,
}

/// A left-button press on a chip at `at`, not let go yet: `armed` when it may write on its
/// release; `mine` whether the user's own reaction was on its emoji then; `burst` the input it
/// was read in.
#[derive(Clone, Debug)]
struct Press {
    chip: Chip,
    at: Instant,
    armed: bool,
    mine: Option<bool>,
    burst: u64,
}

/// The presses on chips, the terminal's focus and when the last input came.
#[derive(Clone, Debug, Default)]
pub(in crate::app) struct Clicks {
    press: Option<Press>,
    /// The last release on the chip pressed: when, and which.
    released: Option<(Instant, Chip)>,
    /// The terminal said it got or lost the focus at least once this run.
    focus_seen: bool,
    /// It said it lost the focus, and has not said it got it back.
    away: bool,
    /// When it last said it got the focus.
    gained: Option<Instant>,
    /// When the last key, paste or mouse event came.
    input: Option<Instant>,
}

impl Clicks {
    /// The terminal said it lost the focus, and has not said it got it back.
    pub(in crate::app) fn away(&self) -> bool {
        self.away
    }

    /// A press now would be the user's: the terminal says when it has the focus, or input came
    /// within [`IDLE`].
    pub(in crate::app) fn fresh(&self, now: Instant) -> bool {
        self.focus_seen || self.input.is_some_and(|t| now.duration_since(t) <= IDLE)
    }

    /// The terminal has had the focus for [`FOCUS_SETTLE`] at `now`.
    pub(in crate::app) fn focused(&self, now: Instant) -> bool {
        !self.away && self.gained.is_none_or(|t| now.duration_since(t) >= FOCUS_SETTLE)
    }
}

impl App {
    /// The reaction chip drawn at `at`, in a pane's messages.
    pub(super) fn chip_at(&self, at: Position) -> Option<Chip> {
        let layout = *self.frame().pane_at(at)?;
        if !layout.parts.messages.contains(at) {
            return None;
        }
        let pane = self.work.pane(layout.id)?;
        pane.tips.borrow().iter().find_map(|s| match s.tip {
            Tip::Reaction(index) if s.y == at.y && (s.x0..s.x1).contains(&at.x) => {
                Some(Chip { pane: layout.id, ts: s.ts, index, name: s.name.clone() })
            }
            _ => None,
        })
    }

    /// A mouse event over the main screen, `chip` the chip under it: a left press on it (no
    /// modifier) starts a press there, any other event but a release or a move within it ends one.
    pub(super) fn chip_follow(&mut self, kind: MouseEventKind, mods: KeyModifiers, chip: Option<Chip>, now: Instant) {
        let settled = chip.as_ref().is_some_and(|c| self.chips_settled(c.pane, now));
        let down = kind == MouseEventKind::Down(MouseButton::Left);
        let mine = chip.as_ref().filter(|_| down).and_then(|c| self.chip_mine(c));
        let (pasted, burst) = (self.pasted_input(), self.burst.id);
        let c = &mut self.pointer.clicks;
        match kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let armed = !pasted && c.fresh(now) && c.focused(now) && settled;
                c.press = chip.filter(|_| mods.is_empty()).map(|chip| Press { chip, at: now, armed, mine, burst });
            }
            MouseEventKind::Up(MouseButton::Left) => {}
            MouseEventKind::Moved if c.press.as_ref().is_some_and(|p| Some(&p.chip) == chip.as_ref()) => {}
            _ => c.press = None,
        }
    }

    /// A left release over `chip` (`mods` held): the press on the same chip (the same emoji),
    /// armed, with the pane's chips unchanged since and nothing in the way, toggles the user's
    /// own reaction on that emoji. `true` when the screen changed.
    pub(super) fn chip_release(&mut self, mods: KeyModifiers, chip: Option<Chip>, now: Instant) -> bool {
        let Some(press) = self.pointer.clicks.press.take() else { return false };
        if chip.as_ref() != Some(&press.chip) {
            return false;
        }
        let last = self.pointer.clicks.released.replace((now, press.chip.clone()));
        let repeat = last.is_some_and(|(t, c)| c == press.chip && now.duration_since(t) <= DOUBLE_CLICK);
        let hand = self.pointer.clicks.focused(now) && self.released_apart(press.burst);
        // The user's own reaction on it came or went since the press (an echo, an answer).
        let flipped = self.chip_mine(&press.chip) != press.mine;
        let Chip { pane, ts, index, name } = press.chip;
        // Drawn at the same moment as the press or later: the press was not armed then, or the
        // chips changed under it.
        let moved = self.work.pane(pane).and_then(|p| p.chips_moved.get()).is_some_and(|t| t >= press.at);
        if !press.armed || repeat || !mods.is_empty() || !hand || moved || flipped || !self.chips_settled(pane, now) {
            return false;
        }
        // With reactions off a click on a chip only selects, as it always did.
        self.reactions_allowed() && self.toggle_reaction(pane, ts, (index, &name), now)
    }

    /// Whether the user's own reaction is on `chip`'s emoji as drawn now (`None`: it is not drawn).
    fn chip_mine(&self, chip: &Chip) -> Option<bool> {
        let p = self.work.pane(chip.pane)?;
        let m = self.work.timeline(p).items.iter().find(|m| m.ts == chip.ts)?;
        let drawn = self.drawn_reactions(&p.target, m);
        drawn.get(chip.index).filter(|r| r.name.as_str() == chip.name).map(|r| r.mine)
    }

    /// Pane `pane`'s chips have stayed where they are for [`LINK_SETTLE`].
    fn chips_settled(&self, pane: PaneId, now: Instant) -> bool {
        let moved = self.work.pane(pane).and_then(|p| p.chips_moved.get());
        moved.is_none_or(|t| now.duration_since(t) >= LINK_SETTLE)
    }

    /// The terminal got (`gained`) or lost the focus at `now`. `true` when the screen changed
    /// (a strip of actions comes back with the focus, and goes with it; the menu of a message's
    /// actions closes when it goes).
    pub(in crate::app) fn focus_changed(&mut self, gained: bool, now: Instant) -> bool {
        let c = &mut self.pointer.clicks;
        let was_away = c.away;
        (c.focus_seen, c.away, c.press) = (true, !gained, None);
        self.pointer.strip.end();
        self.pointer.send.end();
        (self.pointer.also, self.pointer.answer) = (None, None);
        let menu = !gained && self.menu.take().is_some();
        if gained {
            self.pointer.clicks.gained = Some(now);
            return was_away && self.strip_allowed();
        }
        let strip =
            self.work.ids().into_iter().any(|id| self.work.pane(id).is_some_and(|p| p.strip_on.get().is_some()));
        self.pointer_gone() || strip || menu
    }

    /// A key, a paste (`mouse` false) or a mouse event came at `now`, and was handled. Anything
    /// but the mouse ends a press on a chip (an item of a strip, a Send button, an answer, the row
    /// under a thread's composer: what a key changed under it is not what was pressed), and says the
    /// terminal has the focus (one that never says it got it back would else keep chip clicks
    /// from writing for the rest of the run).
    pub(in crate::app) fn input_seen(&mut self, mouse: bool, now: Instant) {
        let c = &mut self.pointer.clicks;
        c.input = Some(now);
        if !mouse {
            (c.press, c.away) = (None, false);
            self.pointer.strip.end();
            self.pointer.send.end();
            (self.pointer.also, self.pointer.answer) = (None, None);
        }
    }
}
