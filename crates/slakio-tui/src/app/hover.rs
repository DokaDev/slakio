//! Where the mouse is, and what is under it: the row of the list or the message of a pane drawn
//! apart from the selection ([`crate::theme::Theme::paint_hover`]).
//!
//! Only a motion (a move, a drag) says where the pointer is: a click or the wheel says nothing
//! of it, so a terminal that reports no motion hovers nothing. The thing under the pointer is
//! drawn again only when it changes (a move within one message draws nothing), and nothing is
//! hovered once the terminal loses the focus, while a popup is up (but the answers of a question
//! that sends), or on a screen too small.

use super::App;
use super::model::Row;
use super::pane::Tip;
use crate::screen;
use ratatui::layout::Position;
use slakio_core::layout::PaneId;
use std::cell::Cell;
use std::time::Instant;

/// The pointer: where the last motion left it, and the last click (for a double click).
#[derive(Clone, Debug, Default)]
pub(super) struct Pointer {
    /// Where the last move or drag was; `None` before one, once the focus is lost and after a
    /// resize.
    pub at: Option<Position>,
    /// The last click: when, and where.
    pub last_click: Option<(Instant, Position)>,
    /// Presses on reaction chips, and what may keep one from writing ([`super::mouse::chips`]).
    pub clicks: super::mouse::chips::Clicks,
    /// A press on an item of a strip of actions ([`super::mouse::strip`]).
    pub strip: super::mouse::strip::Presses,
    /// A press on the row under a thread's composer: its pane and the burst of input it was read
    /// in, until the button is let go.
    pub also: Option<(PaneId, u64)>,
    /// A press on a composer's Send button ([`super::mouse::send`]).
    pub send: super::mouse::send::Presses,
    /// Where the answers of a question that sends were drawn last, and a press on one
    /// ([`super::mouse::answer`]).
    pub answers: Cell<Option<super::mouse::answer::Spots>>,
    pub answer: Option<super::mouse::answer::Press>,
    /// The last click that closed what it was on ([`super::mouse::spent`]).
    pub spent: Option<super::mouse::spent::Spent>,
}

/// What is under the pointer: an answer of a question that sends (whether the one that does), a row
/// of the list (the row of an item, for its second line), a pane's close button or its composer's
/// Send button, or a message of a pane (whether on its "Show more" row, on its "N replies" link,
/// and the reaction chip under it, by its number, or the item of its strip of actions, by where it
/// starts: all are drawn apart). A change of it is what draws the screen again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HoverKey {
    Answer(bool),
    List(usize),
    Close(PaneId),
    Send(PaneId),
    Message(PaneId, usize, bool, bool, Option<usize>, Option<u16>),
}

impl App {
    /// Where the pointer hovers: `None` before any motion, after the focus was lost, while a
    /// popup, a picker, the help or the sign-in screen is up, and on a screen too small.
    pub fn hover_at(&self) -> Option<Position> {
        let at = self.pointer.at?;
        (!self.covered()).then_some(at)
    }

    /// A popup, a picker, the help or the sign-in screen is up, or the screen is too small.
    fn covered(&self) -> bool {
        !self.layers(None).is_empty()
            || self.picker.is_some()
            || self.backend.is_none()
            || self.sign_in.state.is_some()
            || screen::too_small(self.size)
    }

    /// The strip of a message's actions may be drawn: nothing is up over the screen
    /// ([`App::hover_at`]'s rule) and the terminal has not gone away.
    pub fn strip_allowed(&self) -> bool {
        !self.covered() && !self.pointer.clicks.away()
    }

    /// The selectable row of the list under the pointer (an item for its second line).
    pub(crate) fn hovered_list_row(&self) -> Option<usize> {
        let at = self.hover_at()?;
        let rows = self.list_parts()?.rows;
        if !rows.contains(at) {
            return None;
        }
        let row_at = usize::from(at.y - rows.y);
        if row_at >= self.list_height() {
            return None;
        }
        let list = self.shell.rows(&self.model);
        let row = self.shell.list_top + row_at;
        let row = match list.get(row) {
            Some(Row::ItemMeta(_) | Row::NoticeMeta(_)) => row.checked_sub(1)?,
            _ => row,
        };
        list.get(row).is_some_and(|r| r.is_selectable()).then_some(row)
    }

    /// The pane whose close button is under the pointer.
    pub(crate) fn hovered_close(&self) -> Option<PaneId> {
        let at = self.hover_at()?;
        self.frame().panes.iter().find(|p| p.close.is_some_and(|c| c.contains(at))).map(|p| p.id)
    }

    /// The pane whose composer's Send button is under the pointer.
    pub(crate) fn hovered_send(&self) -> Option<PaneId> {
        let at = self.hover_at()?;
        self.frame().panes.iter().find(|p| p.parts.send.is_some_and(|b| b.contains(at))).map(|p| p.id)
    }

    /// The message of a pane under the pointer, as last drawn; whether on its "Show more" row,
    /// on its "N replies" link; the reaction chip under it.
    fn hovered_message(&self) -> Option<HoverKey> {
        let at = self.hover_at()?;
        let layout = *self.frame().pane_at(at)?;
        if !layout.parts.messages.contains(at) {
            return None;
        }
        let pane = self.work.pane(layout.id)?;
        let hit = pane.hit(at.y)?;
        let tips = pane.tips.borrow();
        let under = |s: &&super::pane::TipSpot| s.y == at.y && (s.x0..s.x1).contains(&at.x);
        let chip = tips.iter().filter(under).find_map(|s| if let Tip::Reaction(r) = s.tip { Some(r) } else { None });
        let item = tips.iter().filter(under).find(|s| matches!(s.tip, Tip::Action(_))).map(|s| s.x0);
        Some(HoverKey::Message(layout.id, hit.message, hit.more, hit.link, chip, item))
    }

    /// What is under the pointer now.
    pub(super) fn hover_key(&self) -> Option<HoverKey> {
        (self.hovered_answer().map(HoverKey::Answer))
            .or_else(|| self.hovered_list_row().map(HoverKey::List))
            .or_else(|| self.hovered_close().map(HoverKey::Close))
            .or_else(|| self.hovered_send().map(HoverKey::Send))
            .or_else(|| self.hovered_message())
    }

    /// The terminal lost the focus: the pointer is gone with it, and the rest of a tip. `true`
    /// when something was hovered.
    pub(super) fn pointer_gone(&mut self) -> bool {
        let was = self.hover_key().is_some();
        self.pointer.at = None;
        self.tips.hush() || was
    }
}
