//! A message's "N replies" link reads as one under the pointer: its words underlined, as the
//! "Show more" row is, whether its message is selected or not. Moving from the message's text
//! onto its link draws the screen again (it is drawn apart), and off it again.

#[path = "support/demo.rs"]
mod demo;

use demo::Demo;
use ratatui::crossterm::event::MouseEventKind;
use ratatui::style::Modifier;
use slakio_tui::app::PaneKind;

/// The demo at 120 × 40 with `long-threads` open at its oldest messages (its threads).
fn open() -> Demo {
    let mut d = Demo::new(120, 40);
    d.open("long-threads");
    d.keys("g g");
    d.screen();
    d
}

/// The first "N replies" link on screen: where its text starts, the column past its end, and
/// the message it is of.
fn link(d: &Demo) -> (u16, u16, u16, usize) {
    let screen = d.screen();
    let (y, line) = screen.lines().enumerate().find(|(_, l)| l.contains(" replies · last ")).expect(&screen);
    let chars: Vec<char> = line.chars().collect();
    let first = chars.iter().position(|&c| c == '⤷').expect("its mark");
    // The link's words end where the blanks to the pane's border start.
    let end = (first..chars.len()).find(|&x| chars[x] == ' ' && chars.get(x + 1) == Some(&' ')).expect("its end");
    let (first, end) = (first as u16, end as u16);
    let y = y as u16;
    let p = d.pane(PaneKind::Conversation).unwrap();
    let (m, _) = p.drawn_rows().into_iter().find(|(_, r)| *r == y).expect("drawn");
    (first, end, y, m)
}

/// A row of message `m` that is not its link at `y`.
fn body(d: &Demo, m: usize, y: u16) -> u16 {
    let rows = d.pane(PaneKind::Conversation).unwrap().drawn_rows();
    rows.into_iter().filter(|&(i, r)| i == m && r != y).map(|(_, r)| r).next().expect("its text")
}

fn underlined(d: &Demo, (a, b, y): (u16, u16, u16)) -> bool {
    let buf = d.buffer();
    (a..b).all(|x| buf[(x, y)].modifier.contains(Modifier::UNDERLINED))
}

#[test]
fn moving_from_the_text_onto_the_reply_link_draws_it_underlined() {
    let mut d = open();
    let (a, b, y, m) = link(&d);
    let text = body(&d, m, y);
    assert!(d.mouse(MouseEventKind::Moved, a + 2, text), "onto the message draws");
    assert!(!underlined(&d, (a, b, y)), "not under the pointer: plain");
    // Within the same message, onto its link: drawn again, the link underlined.
    assert!(d.mouse(MouseEventKind::Moved, a + 2, y), "onto the link draws");
    assert!(underlined(&d, (a, b, y)), "under the pointer");
    let buf = d.buffer();
    assert!(!buf[(a - 1, y)].modifier.contains(Modifier::UNDERLINED), "the blank before it is not");
    assert!(!buf[(b, y)].modifier.contains(Modifier::UNDERLINED), "the blank after it is not");
    assert!(d.mouse(MouseEventKind::Moved, a + 2, text), "off the link draws");
    assert!(!underlined(&d, (a, b, y)), "off it: plain again");
}

#[test]
fn the_reply_link_of_the_selected_message_is_underlined_under_the_pointer() {
    let mut d = open();
    let (_, _, _, m) = link(&d);
    d.app.select_message(m);
    d.screen();
    let (a, b, y, _) = link(&d);
    assert_eq!(d.pane(PaneKind::Conversation).unwrap().selected(), Some(m));
    assert!(!underlined(&d, (a, b, y)), "selected, not hovered: plain");
    assert!(d.mouse(MouseEventKind::Moved, a + 2, y), "onto the link draws");
    assert!(underlined(&d, (a, b, y)), "selected and under the pointer: underlined");
}
