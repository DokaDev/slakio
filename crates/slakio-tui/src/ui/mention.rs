//! The list of people to mention, over the composer it searches from ([`crate::app::mention`]):
//! a row each, their initials, the name they go by, their real name where it is another, their
//! handle, and marks: an app, someone of another organisation, someone who is not in the DM
//! written in. The one highlighted is on the selection bar. Nothing under it dims, and the
//! cursor stays in the composer. In a channel, or with no one found, a line says that only
//! people slakio has seen are listed.
//!
//! Two people may have one name, one of them not listed: the handle is never cut (one wider than
//! its row alone is). The real name goes first, then the name is cut to [`NAME_LEAST`] cells,
//! then `not in DM` is said in short (never left out: without it the row is of someone in the
//! DM), then the name gives up the rest. The handles stand in one column, or where a row has no
//! room there, all at the right.
//!
//! The emoji that `:` lists are rows of the reaction picker's results.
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
use crate::app::mention::{GAP, MentionView, Person};
use crate::text::{clip, width};
use crate::theme::Selection;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use slakio_core::i18n::Label;
use std::time::Instant;

pub(super) fn draw(f: &mut Frame, app: &App, now: Instant) {
    let Some(v) = app.mention_view() else { return };
    // A key and a click pick only what has been on screen a moment.
    app.mention_drawn(&v, now);
    let t = &app.theme;
    let keys: &[Label] = match (v.shown.is_empty(), app.mention_highlights()) {
        (true, _) => &[Label::MentionKeysNone],
        (false, true) => &[Label::MentionKeysTab, Label::MentionKeysTabShort, Label::MentionKeys],
        (false, false) => &[Label::MentionKeysChoose],
    };
    let emoji = app.emoji_offered();
    let keys = if emoji.is_some() && app.mention_highlights() { &[Label::MentionKeys] } else { keys };
    let title = app.i18n.label(if emoji.is_some() { Label::MentionTitleEmoji } else { Label::MentionTitle });
    modal(f, app, v.rect, &title, &footer(app, keys, usize::from(v.rect.width)));
    if let Some((ws, items)) = emoji {
        for (k, i) in v.shown.iter().enumerate() {
            let row = Rect { y: v.rows.y + k as u16, height: 1, ..v.rows };
            let inside = Rect { x: row.x + 1, width: row.width.saturating_sub(2), ..row };
            if let Some(item) = items.get(*i) {
                super::emoji_pick::draw_result(f, app, ws, item, inside);
            }
            if v.on == Some(*i) {
                t.paint_selection(f.buffer_mut(), row, Selection::Focused);
            }
        }
        return;
    }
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

/// The first of `keys` a box `w` cells wide has room for whole, else the first key of the last.
fn footer(app: &App, keys: &[Label], w: usize) -> String {
    let words: Vec<String> = keys.iter().map(|l| app.i18n.label(*l).to_string()).collect();
    let fits = words.iter().find(|k| width(k) + 6 <= w);
    let least = || words.last().and_then(|k| k.split(" \u{B7} ").next());
    fits.map(String::as_str).or_else(least).unwrap_or_default().to_string()
}

/// The cells a name keeps before `not in DM` is said in short.
const NAME_LEAST: usize = 8;

/// What a row says of a person, laid out in its room.
struct Row {
    name: String,
    real: String,
    handle: String,
    marks: String,
}

impl Row {
    fn of(app: &App, p: &Person, room: usize) -> Self {
        let (mut marks, [outsider, short]) = app.mention_marks(p);
        let handle = if p.handle.is_empty() { String::new() } else { format!("@{}", p.handle) };
        let name = GAP + width(&p.name).min(NAME_LEAST);
        let fits = name + width(&handle) + width(&marks) + width(&outsider) <= room;
        marks += if fits { &outsider } else { &short };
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

/// The people of `v`, the handles in one column, else all at the right.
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
    let fits = rows.iter().all(|(.., r)| column + r.widths().1 <= room);
    for (k, (i, p, r)) in rows.into_iter().enumerate() {
        let at = Rect { y: v.rows.y + k as u16, height: 1, ..v.rows };
        let (left, right) = r.widths();
        let start = if fits { column } else { room.saturating_sub(right) };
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
