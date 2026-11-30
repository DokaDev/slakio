//! Under `NO_COLOR` slakio draws without colour on its own (the theme's `no-color`), but a
//! picture's placeholder cells keep their foreground: that colour says which picture they show.
//! crossterm leaves every colour out when it reads `NO_COLOR`; entering the terminal turns that
//! off, so what the theme draws is what is written.

use ratatui::backend::{Backend, CrosstermBackend};
use ratatui::buffer::Cell;
use ratatui::crossterm::style::Colored;
use ratatui::style::Style;
use slakio_tui::images::graphics;
use slakio_tui::terminal::TermState;

#[test]
fn a_picture_cell_keeps_the_colour_that_says_which_picture_under_no_color() {
    // What crossterm does when it reads `NO_COLOR` (the environment itself is left alone).
    Colored::set_ansi_color_disabled(true);
    TermState::new().enter(&mut Vec::new(), false).expect("entered");
    let mut cell = Cell::default();
    cell.set_symbol(&graphics::cell(0, 0)).set_style(Style::new().fg(graphics::color(0x0012_3456)));
    let mut out = Vec::new();
    CrosstermBackend::new(&mut out).draw([(0, 0, &cell)].into_iter()).expect("drawn");
    let written = String::from_utf8_lossy(&out);
    assert!(written.contains("38;2;18;52;86"), "the picture's id colour is written: {written:?}");
}
