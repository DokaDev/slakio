//! Where the list of people is drawn, and what it shows there: a box right above the divider of
//! the composer it is over, inside the pane (over its border and what is beside it, kept on the
//! screen, where the pane is narrow), never over the tab bar. In a channel, whose people slakio does not all know, a
//! line under them says so: who is meant may be someone not listed.

use super::List;
use crate::app::App;
use crate::screen;
use ratatui::layout::{Position, Rect};
use std::time::Instant;

/// The least and the most cells the box is wide.
const WIDTH: (u16, u16) = (30, 56);
/// The most people shown at once.
const ROWS: usize = 8;

/// The list as laid out now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MentionView {
    pub rect: Rect,
    /// Where the people are, a row each (one row, that no one is found, with none).
    pub rows: Rect,
    /// The people on those rows (indices into the list's).
    pub shown: Vec<usize>,
    /// The one highlighted, when on one of those rows.
    pub on: Option<usize>,
    /// Where it says that only people slakio has seen are listed, when it does.
    pub note: Option<Rect>,
}

impl MentionView {
    /// The person at `at`.
    pub fn person_at(&self, at: Position) -> Option<usize> {
        let row = usize::from(at.y.checked_sub(self.rows.y)?);
        self.shown.get(row).copied().filter(|_| self.rows.contains(at))
    }
}

/// What was drawn last: whom it highlighted and since when, and which people where, since when.
#[derive(Clone, Debug)]
pub(crate) struct Drawn {
    pub on: Option<usize>,
    pub on_since: Instant,
    pub view: MentionView,
    pub view_since: Instant,
}

impl App {
    /// The list as it is drawn now, while it shows and there is room for it.
    pub(crate) fn mention_view(&self) -> Option<MentionView> {
        let list = self.mention_shown().filter(|_| !screen::too_small(self.size))?;
        let frame = self.frame();
        let pane = frame.pane(self.work.active()?)?;
        let divider = pane.parts.divider?;
        let top = frame.areas.work.y;
        let room = divider.saturating_sub(top + 2);
        let channel = !self.model.target(&list.target).is_some_and(|c| c.is_dm());
        let none = list.found.is_empty();
        // With someone listed in a channel the note is never left out; that no one is found says
        // enough by itself.
        let note = (channel || none) && !(none && room < 2);
        let most = room.checked_sub(u16::from(note)).filter(|most| *most > 0)?;
        let rows = list.found.len().clamp(1, ROWS).min(usize::from(most)) as u16;
        // Inside the pane's border, where it is wide enough.
        let width = pane.rect.width.saturating_sub(2).clamp(WIDTH.0, WIDTH.1).min(self.size.width);
        let height = rows + u16::from(note) + 2;
        let x = (pane.rect.x + 1).min(self.size.right().saturating_sub(width));
        let rect = Rect::new(x, divider - height, width, height);
        let inner = screen::inner(rect);
        let first = list.top.min(list.found.len().saturating_sub(usize::from(rows)));
        let shown: Vec<usize> = list.found.iter().skip(first).take(usize::from(rows)).map(|(i, _)| *i).collect();
        Some(MentionView {
            rect,
            rows: Rect { height: rows, ..inner },
            on: list.on.filter(|on| shown.contains(on)),
            shown,
            note: note.then(|| Rect { y: inner.y + rows, height: 1, ..inner }),
        })
    }

    /// The people the list offers, by the indices of its view.
    pub(crate) fn mention_people(&self) -> &[super::Person] {
        self.mention_shown().map_or(&[], |l| &l.people)
    }

    /// The list was drawn at `now` as `view`.
    pub(crate) fn mention_drawn(&self, view: &MentionView, now: Instant) {
        let Some(list) = self.mention_shown() else { return };
        let mut drawn = list.drawn.borrow_mut();
        let was = drawn.take();
        let on_since = was.as_ref().filter(|d| d.on == view.on).map_or(now, |d| d.on_since);
        let same = |d: &&Drawn| (&d.view.shown, d.view.rows) == (&view.shown, view.rows);
        let view_since = was.as_ref().filter(same).map_or(now, |d| d.view_since);
        *drawn = Some(Drawn { on: view.on, on_since, view: view.clone(), view_since });
    }

    /// Scroll the list so that the one highlighted is on it.
    pub(super) fn mention_scroll_to_highlight(&mut self) {
        let Some(rows) = self.mention_view().map(|v| usize::from(v.rows.height)) else { return };
        let Some(list) = self.mentions.list.as_mut() else { return };
        let Some(at) = list.on.and_then(|on| list.position(on)) else { return };
        list.top = list.top.clamp((at + 1).saturating_sub(rows), at);
    }

    /// Scroll the list a row down or up; who is highlighted stays.
    pub(super) fn mention_wheel(&mut self, down: bool) {
        let Some(rows) = self.mention_view().map(|v| usize::from(v.rows.height)) else { return };
        let Some(list) = self.mentions.list.as_mut() else { return };
        let last = list.found.len().saturating_sub(rows);
        list.top = if down { (list.top + 1).min(last) } else { list.top.min(last).saturating_sub(1) };
    }
}

impl List {
    /// Where person `person` is among those found.
    pub(super) fn position(&self, person: usize) -> Option<usize> {
        self.found.iter().position(|(i, _)| *i == person)
    }
}
