//! The emoji picker over the dimmed screen, in the palette's box: the search line (`>` and what
//! is typed, or what to type), a rule, then each section's label (muted) and its emoji side by
//! side, or with words typed the results one to a line (the emoji, `:name:` and the Korean name
//! it was found by). Standard emoji are glyphs; a workspace's own is its picture where pictures
//! are drawn (a box stands in until it is there), else `:name:`. The highlighted emoji is on the
//! selection bar, its name on the bottom border, and the keys on its right say whether `Enter`
//! reacts or takes the user's own reaction back. Remote names are sanitised to one line.
//!
//! ```text
//! ╭ React ─────────────────────────────────────────────────╮
//! │ > tad                                                   │
//! ├─────────────────────────────────────────────────────────┤
//! │ Results                                                 │
//! │ ▒▒  :tada:                                              │
//! ╰ :tada: ─────────────────────── Enter react · Esc close ╯
//! ```

use crate::app::App;
use crate::app::emoji_pick::{Cell, Face, Item, Line, PickView};
use crate::images::{Look, graphics};
use crate::text::{clip, width};
use crate::theme::Selection;
use crate::ui::timeline::custom::STAND_IN;
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line as Text, Span};
use ratatui::widgets::Paragraph;
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::WorkspaceId;
use slakio_core::sanitize::Remote;

pub(super) fn draw(f: &mut Frame, app: &App, now: std::time::Instant) {
    let Some(v) = app.emoji_pick_view() else { return };
    // A click just after the list moved only highlights.
    app.emoji_pick_drawn(&v, now);
    let t = &app.theme;
    let highlighted = v.highlighted().and_then(|i| v.built.items.get(i));
    let keys = if highlighted.is_some_and(|i| i.mine) { Label::EmojiPickKeysRemove } else { Label::EmojiPickKeys };
    let keys = app.i18n.label(keys);
    super::modal(f, app, v.rect, &app.i18n.label(Label::EmojiPickTitle), &keys);
    let w = usize::from(v.rect.width);
    if let Some(item) = highlighted {
        let name = format!(" {} ", clip(&name_of(item), w / 2));
        if width(&name) + width(&keys) + 8 <= w {
            let at = Rect::new(v.rect.x + 2, v.rect.bottom() - 1, width(&name) as u16, 1);
            f.render_widget(Paragraph::new(name).style(t.muted()), at);
        }
    }
    draw_input(f, app, &v);
    let shown = v.built.lines.iter().enumerate().skip(v.top).take(usize::from(v.list.height));
    for (k, (_, line)) in shown.enumerate() {
        let row = Rect { y: v.list.y + k as u16, height: 1, ..v.list };
        match line {
            Line::Head(section) => {
                let label = clip(&app.i18n.label(section.label()), usize::from(row.width));
                f.render_widget(Paragraph::new(label).style(t.muted()), row);
            }
            Line::Note(label) => {
                let said = clip(&app.i18n.label(*label), usize::from(row.width.saturating_sub(2)));
                f.render_widget(Paragraph::new(said).style(t.faint()), Rect { x: row.x + 2, ..row });
            }
            Line::Cells(cells) => cells.iter().for_each(|c| draw_cell(f, app, &v, *c, row.y)),
            Line::Item(i) => {
                if let Some(item) = v.built.items.get(*i) {
                    draw_result(f, app, &v.ws, item, row);
                }
                if v.highlighted() == Some(*i) {
                    t.paint_selection(f.buffer_mut(), row, Selection::Focused);
                }
            }
        }
    }
}

/// `:name:` of `item`, sanitised.
fn name_of(item: &Item) -> String {
    format!(":{}:", Remote::new(&item.name).line().as_str())
}

/// The search line: `>`, then what is typed (its end when it is long) and the cursor, or what
/// to type; and the rule under it.
fn draw_input(f: &mut Frame, app: &App, v: &PickView) {
    let t = &app.theme;
    let input = v.input;
    f.render_widget(Paragraph::new(">").style(t.key()), Rect { x: input.x + 1, width: 1, ..input });
    let area = Rect { x: input.x + 3, width: input.width.saturating_sub(4), ..input };
    let typed = app.emoji_pick_query().unwrap_or_default();
    let room = usize::from(area.width.saturating_sub(1));
    let shown: String = {
        let chars: Vec<char> = typed.chars().collect();
        let mut start = chars.len();
        while start > 0 && width(&chars[start - 1..].iter().collect::<String>()) <= room {
            start -= 1;
        }
        chars[start..].iter().collect()
    };
    if typed.is_empty() {
        let hint = clip(&app.i18n.label(Label::EmojiPickPlaceholder), usize::from(area.width));
        f.render_widget(Paragraph::new(hint).style(t.faint()), area);
    } else {
        f.render_widget(Paragraph::new(shown.clone()).style(t.text()), area);
    }
    if !app.cmdline.is_open() {
        let cx = area.x + width(&shown) as u16;
        f.set_cursor_position(Position { x: cx.min(area.right().saturating_sub(1)), y: input.y });
    }
    let rule = format!("\u{251C}{}\u{2524}", "\u{2500}".repeat(usize::from(input.width)));
    let at = Rect { x: v.rect.x, y: input.y + 1, width: v.rect.width, height: 1 };
    f.render_widget(Paragraph::new(rule).style(t.border(true)), at);
}

/// Draw `face` at `x`, `y`, short of column `right` (in workspace `ws`'s pictures), on the
/// popup's surface.
fn draw_face(f: &mut Frame, app: &App, ws: &WorkspaceId, face: &Face, (x, y, right): (u16, u16, u16)) {
    let t = &app.theme;
    let (text, style) = match face {
        Face::Glyph(g) => ((*g).to_string(), t.text()),
        Face::Picture(address) => match app.images.look_emoji_in_share(ws, address) {
            Some(Look::Ready { id, cols: 2, rows: 1 }) => {
                let mut cells = Style::default().fg(graphics::color(id));
                cells.bg = t.surface().bg;
                (graphics::row(0, 2), cells)
            }
            _ => {
                let mut stand_in = t.emoji_stand_in();
                stand_in.bg = t.surface().bg.or(stand_in.bg);
                (STAND_IN.to_string(), stand_in)
            }
        },
        Face::Text(text) => (text.clone(), t.text()),
    };
    let room = right.saturating_sub(x);
    f.buffer_mut().set_stringn(x, y, &text, usize::from(room), style);
    if let Face::Glyph(g) = face {
        super::wide_tail(f.buffer_mut(), x, y, (width(g) as u16).min(room));
    }
}

/// An emoji of a row: its face, then (on the message) how many reacted, the user's own count in
/// the accent; the highlighted one on the selection bar.
fn draw_cell(f: &mut Frame, app: &App, v: &PickView, c: Cell, y: u16) {
    let t = &app.theme;
    let Some(item) = v.built.items.get(c.item) else { return };
    let x = v.list.x + c.x;
    let face = app.emoji_face(&v.ws, &item.name);
    draw_face(f, app, &v.ws, &face, (x, y, v.list.right()));
    if item.count > 0 {
        let style = if item.mine { t.accent().add_modifier(Modifier::BOLD) } else { t.muted() };
        let room = usize::from(v.list.right().saturating_sub(x + face.width()));
        f.buffer_mut().set_stringn(x + face.width(), y, format!(" {}", item.count), room, style);
    }
    if v.highlighted() == Some(c.item) {
        t.paint_selection(f.buffer_mut(), Rect::new(x, y, c.w, 1), Selection::Focused);
    }
}

/// A result on its line: the emoji, `:name:`, and the Korean name it was found by (muted); a
/// name typed that no list has, as "Use :name:".
pub(super) fn draw_result(f: &mut Frame, app: &App, ws: &WorkspaceId, item: &Item, row: Rect) {
    let t = &app.theme;
    let room = usize::from(row.width);
    if item.typed {
        let name = Remote::new(&item.name).line().as_str().to_string();
        let said = clip(&app.i18n.msg(&Msg::EmojiPickUse { name }), room);
        f.render_widget(Paragraph::new(said).style(t.text()), row);
    } else {
        // A name drawn as text is the name itself, in the column of the names.
        let face = app.emoji_face(ws, &item.name);
        let pad = 4;
        if !matches!(face, Face::Text(_)) {
            draw_face(f, app, ws, &face, (row.x, row.y, row.right()));
        }
        let mut spans = vec![Span::styled(clip(&name_of(item), room.saturating_sub(usize::from(pad))), t.text())];
        if let Some(korean) = item.korean {
            spans.push(Span::styled(format!("  {korean}"), t.muted()));
        }
        let at = Rect { x: row.x + pad, width: row.width.saturating_sub(pad), ..row };
        f.render_widget(Paragraph::new(Text::from(spans)), at);
    }
}
