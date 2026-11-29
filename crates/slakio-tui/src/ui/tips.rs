//! A tip over what the pointer rests on ([`crate::app::tips`]): a small box of text in the
//! pane's messages, above the thing if it fits there, else below it, moved left to stay inside
//! (never over the composer or its divider; nothing where the pane is too small for it).
//!
//! ```text
//!  ╭─────────────────────────────────╮
//!  │ ee You and 2 others reacted     │   ee = the emoji's glyph (two cells)
//!  │ with :tada:                     │
//!  ╰─────────────────────────────────╯
//!  (ee 3) (ee 1)
//! ```
//!
//! Text only: the box clears every cell it covers and writes its own, and leaves every other
//! cell as it was (a picture's cells outside it keep theirs, none inside it is kept restyled).

use crate::app::App;
use crate::app::pane::{Tip, TipSpot};
use crate::app::tips::words;
use crate::text::{clip, width, wrap};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::symbols::border;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use slakio_core::layout::PaneId;

/// The widest a tip's text is.
const TEXT_MAX: usize = 40;
/// The most lines a tip's text takes (the last one cut with `…`).
const LINES_MAX: usize = 4;
/// The narrowest room a tip is drawn in.
const ROOM_MIN: u16 = 8;

/// Draw the tip the pointer rests on, if one shows.
pub(super) fn draw_hover(f: &mut Frame, app: &App) {
    let Some((id, spot)) = app.tip_shown() else { return };
    let Some(bounds) = app.frame().pane(id).map(|p| p.parts.messages) else { return };
    let Some((head, body)) = message_words(app, id, &spot) else { return };
    draw_box(f, app, bounds, &spot, &head, &body);
}

/// What the tip over `spot` of pane `id` says: its emoji (bold), and the words after it.
fn message_words(app: &App, id: PaneId, spot: &TipSpot) -> Option<(String, String)> {
    let pane = app.work.pane(id)?;
    let m = app.work.timeline(pane).items.iter().find(|m| m.ts == spot.ts)?;
    match &spot.tip {
        Tip::Emoji(name) => Some((format!(":{name}:"), String::new())),
        Tip::Reaction(i) => {
            let r = m.reactions.get(*i)?;
            let name = r.name.as_str();
            let who = words::reactors(&app.model, pane.target.workspace(), r, words::NAMES_MAX);
            let text = words::tip(&app.i18n, &who, &format!(":{name}:"));
            Some((crate::emoji::get(name).unwrap_or_default().to_string(), text))
        }
    }
}

/// A tip of `head` (bold) then `body` over `spot`, inside `bounds`.
fn draw_box(f: &mut Frame, app: &App, bounds: Rect, spot: &TipSpot, head: &str, body: &str) {
    if bounds.width < ROOM_MIN {
        return;
    }
    let text = [head, body].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    let room = TEXT_MAX.min(usize::from(bounds.width) - 4);
    let (mut lines, more) = wrap(&text, room, LINES_MAX);
    if more && let Some(last) = lines.last_mut() {
        let cut = format!("{last}…");
        *last = if width(&cut) <= room { cut } else { clip(&cut, room) };
    }
    let w = lines.iter().map(|l| width(l)).max().unwrap_or(0) as u16 + 4;
    let h = lines.len() as u16 + 2;
    let y = if spot.y >= bounds.y + h {
        spot.y - h
    } else if spot.y + 1 + h <= bounds.bottom() {
        spot.y + 1
    } else {
        return;
    };
    let x = spot.x0.saturating_sub(1).clamp(bounds.x, bounds.right() - w);
    let rect = Rect { x, y, width: w, height: h };
    let t = &app.theme;
    f.render_widget(Clear, rect);
    f.buffer_mut().set_style(rect, t.surface());
    f.render_widget(Block::bordered().border_set(border::ROUNDED).border_style(t.border(false)), rect);
    let rows: Vec<Line> = (lines.into_iter().enumerate())
        .map(|(k, l)| match l.strip_prefix(head).filter(|_| k == 0 && !head.is_empty()) {
            Some(rest) => {
                Line::from(vec![Span::styled(head.to_string(), t.bold()), Span::styled(rest.to_string(), t.text())])
            }
            None => Line::styled(l, t.text()),
        })
        .collect();
    let inner = Rect { x: x + 2, y: y + 1, width: w - 4, height: h - 2 };
    f.render_widget(Paragraph::new(rows), inner);
}
