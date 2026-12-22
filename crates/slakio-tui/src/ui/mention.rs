//! The list of people to mention, over the composer it searches from ([`crate::app::mention`]):
//! a row each, their initials, the name they go by, their real name where it is another, their
//! handle, and marks: an app, someone of another organisation, someone who is not in the DM
//! written in. The one highlighted is on the selection bar. Nothing under it dims, and the
//! cursor stays in the composer. In a channel, or with no one found, a line says that only
//! people slakio has seen are listed.
//!
//! Two people may have one name, one of them not listed: the handle and the marks are never cut
//! (a handle wider than its row alone is), the real name goes first, then the name is cut.
//!
//! ```text
//! ╭ Mention ─────────────────────────────╮
//! │ MK Minsu Kim          @minsu.kim     │
//! │ MJ MJ  Minseo Jang    @minseo  ext   │
//! │ only people slakio has seen          │
//! ╰────── Enter/Tab pick · Esc keep text ╯
//! ```

use super::{avatar_chip, modal, set_line};
use crate::app::App;
use crate::app::mention::{MentionView, Person};
use crate::text::{clip, width};
use crate::theme::Selection;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use slakio_core::i18n::Label;
use std::time::Instant;

/// The blanks between the names and the handle.
const GAP: usize = 2;

pub(super) fn draw(f: &mut Frame, app: &App, now: Instant) {
    let Some(v) = app.mention_view() else { return };
    // A key and a click pick only what has been on screen a moment.
    app.mention_drawn(&v, now);
    let t = &app.theme;
    let keys = match (v.shown.is_empty(), app.mention_highlights()) {
        (true, _) => Label::MentionKeysNone,
        (false, true) => Label::MentionKeys,
        (false, false) => Label::MentionKeysChoose,
    };
    let title = app.i18n.label(Label::MentionTitle);
    modal(f, app, v.rect, &title, &footer(&app.i18n.label(keys), usize::from(v.rect.width)));
    let said = |f: &mut Frame, row: Rect, label: Label| {
        let at = Rect { x: row.x + 1, width: row.width.saturating_sub(1), ..row };
        let words = clip(&app.i18n.label(label), usize::from(at.width));
        f.render_widget(Paragraph::new(words).style(t.muted()), at);
    };
    if v.shown.is_empty() {
        said(f, v.rows, Label::MentionNobody);
    }
    draw_people(f, app, &v);
    if let Some(note) = v.note {
        said(f, note, Label::MentionOnlySeen);
    }
}

/// `keys` where the box `w` cells wide has room for them whole, else the first of them.
fn footer(keys: &str, w: usize) -> String {
    if width(keys) + 6 <= w { keys.to_string() } else { keys.split(" \u{B7} ").next().unwrap_or(keys).to_string() }
}

/// What a row says of a person, laid out in its room: the names (cut to what the rest leaves),
/// the handle and the marks (never cut).
struct Row {
    name: String,
    real: String,
    handle: String,
    marks: String,
}

impl Row {
    fn of(app: &App, p: &Person, room: usize) -> Self {
        let mark = |on: bool, label: Label| if on { format!("  {}", app.i18n.label(label)) } else { String::new() };
        let marks = [
            mark(p.app, Label::MessageApp),
            mark(p.external, Label::ListExternal),
            mark(p.outsider, Label::MentionOutsider),
        ]
        .concat();
        let handle = if p.handle.is_empty() { String::new() } else { format!("@{}", p.handle) };
        let handle = clip(&handle, room.saturating_sub(width(&marks)));
        let left = room.saturating_sub(width(&handle) + width(&marks) + GAP);
        let real = p.real.as_ref().map(|r| format!("  {r}")).unwrap_or_default();
        let real = if width(&p.name) + width(&real) <= left { real } else { String::new() };
        Self { name: clip(&p.name, left), real, handle, marks }
    }

    /// The cells its names take, and those of the rest.
    fn widths(&self) -> (usize, usize) {
        (width(&self.name) + width(&self.real), width(&self.handle) + width(&self.marks))
    }
}

/// The people of `v`, the handles in one column where every name leaves them room there.
fn draw_people(f: &mut Frame, app: &App, v: &MentionView) {
    let t = &app.theme;
    let (people, ws) = (app.mention_people(), app.work.focused().map(|p| p.target.workspace().clone()));
    let Some(ws) = ws else { return };
    let chips = if app.settings.avatars { 3 } else { 0 };
    // A blank before (the bar's mark) and after.
    let room = usize::from(v.rows.width).saturating_sub(2 + chips);
    let rows: Vec<(usize, &Person, Row)> =
        (v.shown.iter()).filter_map(|i| people.get(*i).map(|p| (*i, p, Row::of(app, p, room)))).collect();
    let column = rows.iter().map(|(.., r)| r.widths().0).max().unwrap_or(0) + GAP;
    for (k, (i, p, r)) in rows.into_iter().enumerate() {
        let at = Rect { y: v.rows.y + k as u16, height: 1, ..v.rows };
        let (left, right) = r.widths();
        let start = if column + right <= room { column } else { room.saturating_sub(right) };
        let mut spans = vec![Span::raw(" ")];
        if let Some(chip) = avatar_chip(app, &ws, p.who.id(), &p.name) {
            spans.extend([chip, Span::raw(" ")]);
        }
        spans.extend([
            Span::styled(r.name, t.text()),
            Span::styled(r.real, t.muted()),
            Span::raw(" ".repeat(start.saturating_sub(left))),
            Span::styled(r.handle, t.muted()),
            Span::styled(r.marks, t.faint()),
        ]);
        set_line(f.buffer_mut(), at, &Line::from(spans));
        if v.on == Some(i) {
            t.paint_selection(f.buffer_mut(), at, Selection::Focused);
        }
    }
}
