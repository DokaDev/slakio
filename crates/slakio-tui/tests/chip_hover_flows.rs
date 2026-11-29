//! A reaction chip reads as something to click under the pointer: only its cells change (a wash
//! of the accent), and back as they were once the pointer leaves it. Moving from one chip onto
//! the next draws again, a selected message's chip changes all the same, and a picture's cells in
//! a chip are never restyled.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "the shared harness has more than these tests use")]
mod scripted;

use pictures::{booted, drawn, open, reactions};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::MouseEventKind;
use scripted::Scripted;
use slakio_tui::app::PaneKind;
use slakio_tui::app::pane::{Tip, TipSpot};
use slakio_tui::images::graphics::is_placeholder;

/// The spot of reaction `i`.
fn chip(s: &Scripted, i: usize) -> TipSpot {
    let spots = s.d.pane(PaneKind::Conversation).expect("a pane").tip_spots();
    spots.into_iter().find(|t| t.tip == Tip::Reaction(i)).expect("the chip")
}

fn moved(s: &mut Scripted, x: u16, y: u16) -> bool {
    s.d.mouse(MouseEventKind::Moved, x, y)
}

/// The cells of `after` that differ from `before`.
fn changed(before: &Buffer, after: &Buffer) -> Vec<(u16, u16)> {
    let cells = (0..after.area.height).flat_map(|y| (0..after.area.width).map(move |x| (x, y)));
    cells.filter(|&(x, y)| before[(x, y)] != after[(x, y)]).collect()
}

/// The cells of `spot`.
fn cells_of(spot: &TipSpot) -> Vec<(u16, u16)> {
    (spot.x0..spot.x1).map(|x| (x, spot.y)).collect()
}

/// One message "hello" with reactions `names` (selected or not) at 120×40, pictures `on` (and
/// drawn); the pointer on its text, no chip: the screen then, and the row of the text.
fn on_text(names: &[&str], select: bool, on: bool) -> (Scripted, Buffer, u16) {
    let mut s = booted(120, 40, on);
    open(&mut s, vec![("hello", reactions(names))]);
    if on {
        drawn(&mut s);
    }
    if select {
        s.d.app.select_message(0);
    }
    s.d.screen();
    let spot = chip(&s, 0);
    let rows = s.d.pane(PaneKind::Conversation).expect("a pane").drawn_rows();
    let y = rows.into_iter().map(|(_, y)| y).rfind(|&y| y != spot.y).expect("its text");
    moved(&mut s, spot.x0, y);
    let before = s.d.buffer();
    (s, before, y)
}

/// The pointer onto `spot`: it draws, and exactly its cells change from `before`, their text
/// as it was.
fn onto(s: &mut Scripted, spot: &TipSpot, before: &Buffer) -> Buffer {
    assert!(moved(s, spot.x0 + 1, spot.y), "onto the chip draws");
    let after = s.d.buffer();
    let diff = changed(before, &after);
    assert!(!diff.is_empty(), "the chip changes");
    for &(x, y) in &diff {
        assert!(spot.y == y && (spot.x0..spot.x1).contains(&x), "only the chip's cells change: ({x}, {y})");
        assert_eq!(after[(x, y)].symbol(), before[(x, y)].symbol(), "({x}, {y}) keeps its text");
    }
    after
}

#[test]
fn a_chip_under_the_pointer_changes_and_is_as_it_was_once_left() {
    let (mut s, before, text) = on_text(&["tada", "eyes"], false, false);
    let spot = chip(&s, 0);
    let after = onto(&mut s, &spot, &before);
    // Every cell of the chip that is not a picture's changes: the whole pill reads as one (the
    // cell a wide emoji covers is not drawn on its own).
    let covered = |x: u16, y: u16| x > spot.x0 && slakio_tui::text::width(before[(x - 1, y)].symbol()) == 2;
    for (x, y) in cells_of(&spot).into_iter().filter(|&(x, y)| !covered(x, y)) {
        assert_ne!(after[(x, y)], before[(x, y)], "({x}, {y})");
    }
    assert!(!moved(&mut s, spot.x1 - 1, spot.y), "within the chip: nothing to draw");
    assert!(moved(&mut s, spot.x0, text), "off it draws");
    assert_eq!(changed(&before, &s.d.buffer()), Vec::new(), "as it was");
}

#[test]
fn moving_from_one_chip_onto_the_next_draws_again() {
    let (mut s, before, _) = on_text(&["tada", "eyes"], false, false);
    let (first, second) = (chip(&s, 0), chip(&s, 1));
    assert_eq!(first.y, second.y, "on one row");
    onto(&mut s, &first, &before);
    // Straight from one chip to the next: drawn again, only the second one apart now.
    let after = onto(&mut s, &second, &before);
    for (x, y) in cells_of(&first) {
        assert_eq!(after[(x, y)], before[(x, y)], "({x}, {y}): the first chip is as it was");
    }
    // The gap between them is no chip.
    assert!(moved(&mut s, first.x1, first.y), "into the gap draws");
    assert_eq!(changed(&before, &s.d.buffer()), Vec::new());
}

#[test]
fn the_selected_message_s_chip_changes_under_the_pointer() {
    let (mut s, before, text) = on_text(&["tada", "eyes"], true, false);
    assert_eq!(s.d.pane(PaneKind::Conversation).unwrap().selected(), Some(0));
    let spot = chip(&s, 1);
    onto(&mut s, &spot, &before);
    assert!(moved(&mut s, spot.x0, text), "off it draws");
    assert_eq!(changed(&before, &s.d.buffer()), Vec::new(), "as it was");
}

#[test]
fn a_chip_s_picture_cells_are_never_restyled_under_the_pointer() {
    for select in [false, true] {
        let (mut s, before, _) = on_text(&["party-blob", "tada"], select, true);
        let spot = chip(&s, 0);
        let pictured: Vec<(u16, u16)> =
            cells_of(&spot).into_iter().filter(|&(x, y)| is_placeholder(before[(x, y)].symbol())).collect();
        assert_eq!(pictured.len(), 2, "the chip holds the picture's two cells (selected: {select})");
        let after = onto(&mut s, &spot, &before);
        for &(x, y) in &pictured {
            assert_eq!(after[(x, y)], before[(x, y)], "({x}, {y}) the picture's cell as it was (selected: {select})");
        }
        let rest = cells_of(&spot).into_iter().filter(|c| !pictured.contains(c));
        assert!(rest.into_iter().all(|(x, y)| after[(x, y)] != before[(x, y)]), "the rest of the chip changes");
    }
}
