//! Mouse buttons in pasted input, over a scripted backend: a paste without bracketed paste
//! holding clicks (a right-click on a message and a click on its menu's reaction row, or a click
//! on a message) presses nothing, opens no menu, selects nothing and keeps the composer's
//! keyboard, so the bytes after them stay text; and a row of the message menu that writes runs
//! only on a release read apart from its press. A hand's clicks, read as a hand makes them, still
//! do what they do.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "the shared harness has more than these tests use")]
mod scripted;

use pictures::{open, reactions};
use ratatui::crossterm::event::{
    Event as Term, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use scripted::Scripted;
use slakio_core::backend::{Command, Request};
use slakio_tui::app::query::PaneKind;
use std::time::Duration;

/// Booted with reactions and messages on, `deploys` open with "first" and "hello" (reacted
/// `tada` by others), "hello" selected, its composer written in.
fn writing() -> Scripted {
    let mut s = Scripted::connected(true);
    (s.b.caps.reactions, s.b.caps.messages) = (true, true);
    s.d.app.connect(s.b.caps);
    s.pump();
    while !s.b.held.is_empty() {
        s.b.answer(0);
        s.pump();
    }
    open(&mut s, vec![("first", Vec::new()), ("hello", reactions(&["tada"]))]);
    s.d.app.select_message(1);
    s.keys("i");
    assert!(s.d.app.typing_text(), "in the composer");
    s.d.screen();
    s
}

/// Every write the backend got (held or carried out): a reaction (its name, added) or a post.
fn writes(s: &Scripted) -> Vec<String> {
    let of = |r: &Request| match &r.command {
        Command::React { name, add, .. } => Some(format!("{} {add}", name.as_str())),
        Command::Post(_) => Some("a post".to_string()),
        _ => None,
    };
    s.b.log.iter().chain(&s.b.held).filter_map(of).collect()
}

/// `events` read in one burst, run as the binary's loop runs them: taken whole, then an event a
/// turn, the backend's turn and a frame between, all at the time they were read.
fn read_together(s: &mut Scripted, events: Vec<Term>) {
    s.d.app.take_events(events, s.d.now);
    while s.d.app.next_event(s.d.now).is_some() {
        s.pump();
        s.d.screen();
    }
}

/// `text` as keys, as a paste without bracketed paste brings it.
fn keys(text: &str) -> Vec<Term> {
    text.chars().map(|c| Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))).collect()
}

fn button(kind: MouseEventKind, (column, row): (u16, u16)) -> Term {
    Term::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE })
}

/// A press of `b` at `at` and its release there.
fn click(b: MouseButton, at: (u16, u16)) -> Vec<Term> {
    vec![button(MouseEventKind::Down(b), at), button(MouseEventKind::Up(b), at)]
}

/// A hand's click of `b` at `at`: the press, and the release in a later read.
fn by_hand(s: &mut Scripted, b: MouseButton, at: (u16, u16)) {
    read_together(s, vec![button(MouseEventKind::Down(b), at)]);
    s.d.now += Duration::from_millis(80);
    read_together(s, vec![button(MouseEventKind::Up(b), at)]);
}

/// A cell of message `i` of the conversation, as drawn.
fn message_at(s: &Scripted, i: usize) -> (u16, u16) {
    let rows = s.d.pane(PaneKind::Conversation).expect("a pane").drawn_rows();
    (60, rows.into_iter().find(|r| r.0 == i).expect("the message drawn").1)
}

/// A cell of the open menu's row that shows `text`.
fn menu_row(s: &mut Scripted, text: &str) -> (u16, u16) {
    let screen = s.d.screen();
    let (y, line) = screen.lines().enumerate().find(|(_, l)| l.contains(text)).expect("the row");
    (line.chars().take_while(|c| *c != ':').count() as u16, y as u16)
}

fn composer(s: &Scripted) -> String {
    s.d.app.focused_pane().expect("a pane").composer_text().to_string()
}

fn selected(s: &Scripted) -> Option<usize> {
    s.d.pane(PaneKind::Conversation).expect("a pane").selected()
}

#[test]
fn a_paste_holding_a_right_click_and_a_click_on_the_menus_reaction_row_writes_nothing() {
    // Where the menu's eyes row comes, the composer as the paste would leave it: found by hand.
    let mut probe = writing();
    for ev in keys("pasted words") {
        probe.d.app.handle_event(ev, probe.d.now);
    }
    let hello = message_at(&probe, 1);
    by_hand(&mut probe, MouseButton::Right, hello);
    assert!(probe.d.app.message_menu().is_some(), "a right-click by hand opens the menu");
    let eyes = menu_row(&mut probe, ":eyes:");
    // All of it in one paste, as keys.
    let mut s = writing();
    assert_eq!(message_at(&s, 1), hello);
    let mut pasted = keys("pasted words");
    pasted.extend(click(MouseButton::Right, hello));
    pasted.extend(click(MouseButton::Left, eyes));
    read_together(&mut s, pasted);
    assert_eq!(writes(&s), Vec::<String>::new());
    assert!(s.d.app.message_menu().is_none(), "no menu opened");
    assert!(s.d.app.typing_text(), "still in the composer");
    assert_eq!((composer(&s), selected(&s)), ("pasted words".to_string(), Some(1)));
}

#[test]
fn a_click_on_the_menus_reaction_row_read_in_one_piece_writes_nothing_and_by_hand_writes() {
    let mut s = writing();
    let hello = message_at(&s, 1);
    by_hand(&mut s, MouseButton::Right, hello);
    assert!(s.d.app.message_menu().is_some(), "a right-click by hand opens the menu");
    let eyes = menu_row(&mut s, ":eyes:");
    // The press and its release read together, as typed or pasted bytes bring them.
    read_together(&mut s, click(MouseButton::Left, eyes));
    assert_eq!(writes(&s), Vec::<String>::new());
    assert!(s.d.app.message_menu().is_some(), "the menu stays");
    // A hand's click on the row runs it.
    s.d.now += Duration::from_millis(600);
    by_hand(&mut s, MouseButton::Left, eyes);
    assert_eq!(writes(&s), ["eyes true"]);
    assert!(s.d.app.message_menu().is_none());
}

#[test]
fn a_paste_holding_a_click_on_a_message_then_m1_types_m1_in_the_composer() {
    for b in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        let mut s = writing();
        let mut pasted = keys("pasted words");
        pasted.extend(click(b, message_at(&s, 0)));
        pasted.extend(keys("m1"));
        read_together(&mut s, pasted);
        assert_eq!(writes(&s), Vec::<String>::new(), "{b:?}");
        assert!(s.d.app.typing_text() && s.d.app.message_menu().is_none(), "{b:?}: still in the composer");
        assert_eq!((composer(&s), selected(&s)), ("pasted wordsm1".to_string(), Some(1)), "{b:?}");
    }
}

#[test]
fn a_click_on_a_message_still_selects_it_and_leaves_the_composer() {
    // Read in one piece (a busy loop reads a hand's click so; no pasted input).
    let mut s = writing();
    let (first, hello) = (message_at(&s, 0), message_at(&s, 1));
    read_together(&mut s, click(MouseButton::Left, first));
    assert_eq!(selected(&s), Some(0));
    assert!(!s.d.app.typing_text(), "out of the composer");
    // The press, and the release in a later read.
    s.d.now += Duration::from_millis(600);
    by_hand(&mut s, MouseButton::Left, hello);
    assert_eq!(selected(&s), Some(1));
    assert_eq!(writes(&s), Vec::<String>::new());
}
