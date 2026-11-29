//! What is under the mouse, drawn apart from the selection and quieter than it
//! ([`crate::theme::Theme::paint_hover`]): a message of a pane, a row of the list. The selection
//! keeps its own look; a message selected, or one in a range being made, is not hovered. A long
//! message's "Show more" (or "Show less") row and a thread's "N replies" link under the pointer
//! are underlined, as a link is, selected or not; a reaction chip under it takes a wash of the
//! accent (reversed without colours, [`crate::theme::Theme::paint_chip_hover`]), selected or
//! not, its picture's cells as they are.

use crate::app::App;
use crate::app::pane::{Hit, Tip, TipSpot};
use ratatui::Frame;
use ratatui::layout::Rect;

/// Paint the message under the pointer in a pane's messages `area`: `hits` say which message
/// each row drawn is of, `tips` where its reaction chips are (the spots of tips, [`TipSpot`]),
/// `rows` are the rows a selection paints, with their message. A message `selected` stays as it
/// is (a "Show more" row or a "N replies" link under the pointer is underlined, a chip under it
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
    if hit.more || hit.link {
        underline(f, area, at.y);
    }
    if !selected(i) {
        for (_, row) in rows.iter().filter(|(j, _)| *j == i) {
            app.theme.paint_hover(f.buffer_mut(), *row);
        }
    }
    // Last, over the row's own hover: the chip is apart from it.
    let on = |s: &&TipSpot| matches!(s.tip, Tip::Reaction(_)) && s.y == at.y && (s.x0..s.x1).contains(&at.x);
    if let Some(s) = tips.iter().find(on) {
        app.theme.paint_chip_hover(f.buffer_mut(), s.y, s.x0..s.x1);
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
