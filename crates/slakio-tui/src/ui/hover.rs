//! What is under the mouse, drawn apart from the selection and quieter than it
//! ([`crate::theme::Theme::paint_hover`]): a message of a pane, a row of the list. The selection
//! keeps its own look; a message selected, or one in a range being made, is not hovered. A long
//! message's "Show more" (or "Show less") row under the pointer is underlined, as a link is, and
//! a thread's "N replies" row is a pill in the reaction chip's hover colour hugging its words, a
//! faint "View thread ›" right after them where it fits, selected or not; a reaction chip under
//! it takes a wash of the accent (reversed without colours,
//! [`crate::theme::Theme::paint_chip_hover`]), selected or not, its picture's cells as they are.

use super::timeline::chips::{CAP_LEFT, CAP_RIGHT};
use crate::app::App;
use crate::app::pane::{Hit, Tip, TipSpot};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

/// Paint the message under the pointer in a pane's messages `area`: `hits` say which message
/// each row drawn is of, `tips` where its reaction chips are (the spots of tips, [`TipSpot`]),
/// `rows` are the rows a selection paints, with their message. A message `selected` stays as it
/// is (a "Show more" row under the pointer is underlined, a "N replies" row and a chip under it
/// painted, all the same).
pub(super) fn message(
    f: &mut Frame,
    app: &App,
    area: Rect,
    (hits, tips): (&[Hit], &[TipSpot]),
    rows: &[(usize, Rect)],
    selected: impl Fn(usize) -> bool,
) {
    let Some(at) = app.hover_at().filter(|a| area.contains(*a)) else { return };
    let Some(hit) = hits.iter().find(|h| h.y == at.y) else { return };
    let i = hit.message;
    if hit.more {
        underline(f, area, at.y);
    }
    if !selected(i) {
        for (_, row) in rows.iter().filter(|(j, _)| *j == i) {
            app.theme.paint_hover(f.buffer_mut(), *row);
        }
    }
    // Over the row's own hover or selection: the row opens the thread.
    if hit.link {
        replies(f, app, area, at.y);
    }
    // Last, over the row's own hover: the chip (or the strip's item) is apart from it.
    let on = |s: &&TipSpot| {
        matches!(s.tip, Tip::Reaction(_) | Tip::Action(_)) && s.y == at.y && (s.x0..s.x1).contains(&at.x)
    };
    if let Some(s) = tips.iter().find(on) {
        app.theme.paint_chip_hover(f.buffer_mut(), s.y, s.x0..s.x1);
    }
}

/// Paint a row of the list under the pointer.
pub(super) fn row(f: &mut Frame, app: &App, row: Rect) {
    app.theme.paint_hover(f.buffer_mut(), row);
}

/// Paint the "N replies" row `y` of `area` as a pill hugging its words, as a reaction chip under
/// the pointer is ([`crate::theme::Theme::paint_replies_hover`]): a faint "View thread ›" right
/// after them, a faint " · " between, where it fits with the pill's end before the row's last
/// cell (and over no picture); on a narrow row the words alone. With colour each end of the
/// pill is a rounded cap in its colour (icons on) or a blank cell of it, on a blank cell next
/// to it that is neither the gutter nor the row's last; without colour the pill's text alone is
/// reversed. The rest of the row stays as it is.
fn replies(f: &mut Frame, app: &App, area: Rect, y: u16) {
    let buf = f.buffer_mut();
    let shown = |buf: &Buffer, x: u16| {
        let s = buf[(x, y)].symbol();
        !s.trim().is_empty() && !crate::images::graphics::is_placeholder(s)
    };
    let drawn: Vec<u16> = (area.left() + 1..area.right()).filter(|&x| shown(buf, x)).collect();
    let (Some(&a), Some(&b)) = (drawn.first(), drawn.last()) else { return };
    let blank = |buf: &Buffer, x: u16| buf[(x, y)].symbol() == " ";
    let last = area.right().saturating_sub(1);
    let label = format!(" · {}", app.i18n.label(slakio_core::i18n::Label::MessageViewThread));
    let w = u16::try_from(crate::text::width(&label)).unwrap_or(u16::MAX);
    // The hint, then the pill's end, on blank cells before the row's last.
    let hint = (b + 1).checked_add(w).is_some_and(|e| e < last && (b + 1..=e).all(|x| blank(buf, x)));
    let end = if hint { b + 1 + w } else { b + 1 };
    let tint = app.theme.replies_tint(buf[(a, y)].bg);
    app.theme.paint_replies_hover(buf, Rect::new(a, y, end - a, 1));
    if hint {
        let on = buf[(b + 1, y)].bg;
        buf.set_string(b + 1, y, label, app.theme.replies_hint(on));
    }
    let Some(tint) = tint else { return };
    let ends = [a.checked_sub(1).filter(|x| *x > area.left()), Some(end).filter(|x| *x < last)];
    for (x, cap) in ends.into_iter().zip([CAP_LEFT, CAP_RIGHT]) {
        match x.filter(|x| blank(buf, *x)) {
            Some(x) if app.settings.icons => buf.set_string(x, y, cap, Style::new().fg(tint)),
            Some(x) => buf[(x, y)].bg = tint,
            None => {}
        }
    }
}

/// Underline the words of row `y` of `area`: from its first cell drawn to its last, not the
/// blanks around them nor the selection's gutter (the left cell).
fn underline(f: &mut Frame, area: Rect, y: u16) {
    let buf = f.buffer_mut();
    let drawn: Vec<u16> = (area.left() + 1..area.right()).filter(|&x| buf[(x, y)].symbol().trim() != "").collect();
    let (Some(&a), Some(&b)) = (drawn.first(), drawn.last()) else { return };
    for x in a..=b {
        let c = &mut buf[(x, y)];
        c.modifier.insert(ratatui::style::Modifier::UNDERLINED);
    }
}
