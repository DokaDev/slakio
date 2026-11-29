//! What is under the mouse, drawn apart from the selection and quieter than it
//! ([`crate::theme::Theme::paint_hover`]): a message of a pane, a row of the list. The selection
//! keeps its own look; a message selected, or one in a range being made, is not hovered. A long
//! message's "Show more" (or "Show less") row and a thread's "N replies" link under the pointer
//! are underlined, as a link is, selected or not.

use crate::app::App;
use crate::app::pane::Hit;
use ratatui::Frame;
use ratatui::layout::Rect;

/// Paint the message under the pointer in a pane's messages `area`: `hits` say which message
/// each row drawn is of, `rows` are the rows a selection paints, with their message. A message
/// `selected` stays as it is (a "Show more" row or a "N replies" link under the pointer is
/// underlined all the same).
pub(super) fn message(
    f: &mut Frame,
    app: &App,
    area: Rect,
    hits: &[Hit],
    rows: &[(usize, Rect)],
    selected: impl Fn(usize) -> bool,
) {
    let Some(at) = app.hover_at().filter(|a| area.contains(*a)) else { return };
    let Some(hit) = hits.iter().find(|h| h.y == at.y) else { return };
    let i = hit.message;
    if hit.more || hit.link {
        underline(f, area, at.y);
    }
    if selected(i) {
        return;
    }
    for (_, row) in rows.iter().filter(|(j, _)| *j == i) {
        app.theme.paint_hover(f.buffer_mut(), *row);
    }
}

/// Paint a row of the list under the pointer.
pub(super) fn row(f: &mut Frame, app: &App, row: Rect) {
    app.theme.paint_hover(f.buffer_mut(), row);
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
