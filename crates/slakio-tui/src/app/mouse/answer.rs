//! A click on an answer of a question ([`super::super::dialog`]), whichever has the focus: a left
//! press and its release on the same answer, with no modifier and
//! nothing else in between, gives that answer. Beside the answers the mouse does nothing.
//!
//! Its yes can post or delete a message, quit or open a link, so it keeps the rules of a composer's Send button ([`super::send`]):
//! nothing comes of a press or a release in input that is or may be pasted ([`App::posts_at`],
//! which the status line says) or read together, just after the terminal got the focus back or
//! while it is away, of the first press after a long idle where the terminal says nothing of the
//! focus, nor within [`LINK_SETTLE`] of the answers coming or moving. And the hold that keeps a
//! held `Enter` from answering keeps a click from it too: the press and the release both come after
//! it ended, and one pressed sooner is told so in the status line. A click never shortens that hold nor
//! starts it again. A question that holds no key ([`crate::app::dialog::Dialog::guard`]) holds a click on its yes as long,
//! from when its answers were drawn. A key, a paste, the focus going
//! or coming, or the next question ends the press.

use super::LINK_SETTLE;
use crate::app::App;
use crate::app::burst::HELD_KEY;
use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use slakio_core::i18n::{Label, Msg};
use std::time::Instant;

/// Where the answers of the question asked were drawn last, since when, and the input that opened it if
/// it is held (which tells one from the next; [`App::ask`] forgets those of one before any other).
#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct Spots {
    no: Rect,
    yes: Rect,
    since: Instant,
    burst: Option<u64>,
}

/// A left press on an answer, not let go yet: `armed` when its release may give the answer; `burst`
/// the input it was read in, `spot` where the answer was.
#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct Press {
    yes: bool,
    spot: Rect,
    armed: bool,
    burst: u64,
}

impl App {
    /// The answers of the question asked are drawn at `no` and `yes`.
    pub(crate) fn note_answers(&self, no: Rect, yes: Rect, now: Instant) {
        let burst = self.dialog.and_then(|d| d.guard).map(|g| g.burst);
        let was = self.pointer.answers.get().filter(|s| (s.no, s.yes, s.burst) == (no, yes, burst));
        self.pointer.answers.set(Some(was.unwrap_or(Spots { no, yes, since: now, burst })));
    }

    /// The answers of the question asked, as drawn last; none while the screen is too small
    /// for the question.
    fn answers(&self) -> Option<Spots> {
        let burst = self.dialog?.guard.map(|g| g.burst);
        self.pointer.answers.get().filter(|s| s.burst == burst && !self.question_unseen())
    }

    /// The answer at `at` (`true`: the yes), and where it is.
    fn answer_at(&self, at: Position) -> Option<(bool, Rect)> {
        let s = self.answers()?;
        [(false, s.no), (true, s.yes)].into_iter().find(|(_, spot)| spot.contains(at))
    }

    /// A click at `at` answers the question asked with yes.
    pub(super) fn answer_posts_at(&self, at: Position) -> bool {
        self.answer_at(at).is_some_and(|(yes, _)| yes)
    }

    /// The answer of the question asked under the pointer (`true`: the yes).
    pub(crate) fn hovered_answer(&self) -> Option<bool> {
        self.answer_at(self.pointer.at?).map(|(yes, _)| yes)
    }

    /// The mouse while a question is up. `true` when it was answered.
    pub(super) fn answer_mouse(&mut self, m: MouseEvent, now: Instant) -> bool {
        let on = self.answer_at(Position { x: m.column, y: m.row });
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let armed = on.is_some_and(|(yes, _)| self.may_answer(yes, now)) && self.pointer.clicks.fresh(now);
                if on.is_some_and(|(yes, _)| (yes && self.question_held(now)) || !self.answers_settled(now)) {
                    self.info(Msg::Label(Label::SendTooSoon), now);
                }
                let burst = self.burst.id;
                self.pointer.answer =
                    on.filter(|_| m.modifiers.is_empty()).map(|(yes, spot)| Press { yes, spot, armed, burst });
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let Some(press) = self.pointer.answer.take() else { return false };
                let same = on == Some((press.yes, press.spot)) && m.modifiers.is_empty();
                if !same || !press.armed || !self.released_apart(press.burst) || !self.may_answer(press.yes, now) {
                    return false;
                }
                self.click_spent(press.spot, now);
                self.status.forget(now, |m| *m == Msg::Label(Label::SendTooSoon));
                self.answer_clicked(press.yes, now);
                return true;
            }
            MouseEventKind::Moved if self.pointer.answer.is_some_and(|p| on == Some((p.yes, p.spot))) => {}
            _ => self.pointer.answer = None,
        }
        false
    }

    /// A button pressed or let go at `now` on an answer (`yes`: that one) may be a hand's
    /// that means it: the answers stayed where they are for [`LINK_SETTLE`], the terminal has the
    /// focus, and for a yes the question is held no more. One that a paste may have brought never gets
    /// here ([`App::drops_button`]).
    fn may_answer(&self, yes: bool, now: Instant) -> bool {
        self.answers_settled(now) && self.pointer.clicks.focused(now) && !(yes && self.question_held(now))
    }

    /// The answers stayed where they are for [`LINK_SETTLE`].
    fn answers_settled(&self, now: Instant) -> bool {
        self.answers().is_some_and(|s| now.duration_since(s.since) >= LINK_SETTLE)
    }

    /// The question is held at `now`: nothing answers it with yes yet.
    fn question_held(&self, now: Instant) -> bool {
        match self.dialog.and_then(|d| d.guard) {
            Some(g) => now < g.until,
            None => self.answers().is_none_or(|s| now.duration_since(s.since) < HELD_KEY),
        }
    }
}
