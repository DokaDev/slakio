//! Where the list of people is drawn, and what it shows there: a box right above the divider of
//! the composer it is over, inside the pane (over its border and what is beside it, kept on the
//! screen, where the pane is narrow or a row needs more), never over the tab bar. In a channel,
//! whose people slakio does not all know, a line under them says so: who is meant may be someone
//! not listed.

use super::{List, Person};
use crate::app::App;
use crate::app::emoji_pick::Item;
use crate::screen;
use crate::text::width;
use ratatui::layout::{Position, Rect};
use slakio_core::i18n::Label;
use std::time::Instant;

/// The least and the most cells the box is wide.
const WIDTH: (u16, u16) = (30, 56);
/// The most people shown at once.
const ROWS: usize = 8;
/// The blanks between the names of a row and its handle.
pub(crate) const GAP: usize = 2;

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
    /// When the list was drawn first.
    pub since: Instant,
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
        let channel = !list.is_emoji() && !self.model.target(&list.target).is_some_and(|c| c.is_dm());
        let none = list.found.is_empty();
        // With someone listed in a channel the note is never left out; that no one is found says
        // enough by itself.
        let note = (channel || none) && !(none && room < 2);
        let most = room.checked_sub(u16::from(note)).filter(|most| *most > 0)?;
        let rows = list.found.len().clamp(1, ROWS).min(usize::from(most)) as u16;
        // Inside the pane's border, where it is wide enough for the rows.
        let needs = u16::try_from(list.wide + 2).unwrap_or(u16::MAX);
        let width = pane.rect.width.saturating_sub(2).max(needs).clamp(WIDTH.0, WIDTH.1).min(self.size.width);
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

    /// The cells the widest row of `list` takes to say who everyone found is: the initials, the
    /// name, the handle and the marks, between two blanks.
    pub(super) fn mention_rows_width(&self, list: &List) -> usize {
        let chips = if self.settings.avatars { 3 } else { 0 };
        let row = |p: &Person| {
            let (marks, [outsider, _]) = self.mention_marks(p);
            width(&p.name) + GAP + 1 + width(&p.handle) + width(&marks) + width(&outsider) + chips + 2
        };
        // A picture or a glyph and two blanks, `:name:`, the Korean name it was found by.
        let emoji = |i: &Item| 4 + width(&i.name) + 2 + i.korean.map_or(0, |k| 2 + width(k)) + 2;
        let people = list.people();
        let emojis = list.emoji().iter().take(ROWS).map(emoji);
        list.found.iter().filter_map(|(i, _)| people.get(*i)).map(row).chain(emojis).max().unwrap_or(0)
    }

    /// What a row says of `person` after their handle, each word with blanks before it: an app,
    /// of another organisation; and not in the DM written in, whole and in short.
    pub(crate) fn mention_marks(&self, person: &Person) -> (String, [String; 2]) {
        let mark = |on: bool, label: Label| if on { format!("  {}", self.i18n.label(label)) } else { String::new() };
        let marks = mark(person.app, Label::MessageApp) + &mark(person.external, Label::ListExternal);
        let outsider = [Label::MentionOutsider, Label::MentionOutsiderShort].map(|l| mark(person.outsider, l));
        (marks, outsider)
    }

    /// The people the list offers, by the indices of its view.
    pub(crate) fn mention_people(&self) -> &[super::Person] {
        self.mention_shown().map_or(&[], |l| l.people())
    }

    /// The list was drawn at `now` as `view`.
    pub(crate) fn mention_drawn(&self, view: &MentionView, now: Instant) {
        let Some(list) = self.mention_shown() else { return };
        let mut drawn = list.drawn.borrow_mut();
        let was = drawn.take();
        let on_since = was.as_ref().filter(|d| d.on == view.on).map_or(now, |d| d.on_since);
        let same = |d: &&Drawn| (&d.view.shown, d.view.rows) == (&view.shown, view.rows);
        let view_since = was.as_ref().filter(same).map_or(now, |d| d.view_since);
        let since = was.as_ref().map_or(now, |d| d.since);
        *drawn = Some(Drawn { since, on: view.on, on_since, view: view.clone(), view_since });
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
