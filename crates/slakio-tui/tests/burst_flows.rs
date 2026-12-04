//! Terminal input in bursts, over the demo world: every event read together is judged before
//! any of it runs, so an `Enter` sends only where a person typed it, never inside pasted text.
//! A send empties the composer, a new line keeps the text in it. Korean text is written with
//! `\u{…}` escapes (no Hangul in source files).

#[path = "support/demo.rs"]
mod demo;

use demo::Demo;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use slakio_tui::app::{Mode, PaneKind};
use slakio_tui::keymap::{Keymap, parse_keys};
use std::time::Duration;

/// The demo, writing in #backend.
fn writing() -> Demo {
    let mut d = Demo::new(120, 40);
    d.open("backend");
    d.keys("i");
    assert_eq!(d.app.mode(), Mode::Insert);
    d
}

fn composer(d: &Demo) -> String {
    d.pane(PaneKind::Conversation).expect("a conversation is open").composer_text().to_string()
}

/// The last message sent from the conversation's composer, as the conversation shows it (the
/// demo's copy of a message sent comes at once).
fn last_sent(d: &Demo) -> String {
    let pane = d.pane(PaneKind::Conversation).expect("a conversation is open");
    pane.messages().iter().rev().find(|m| m.own).expect("a message sent").text.as_str().to_string()
}

/// Keys in config notation, one event each.
fn keys(notation: &str) -> Vec<Event> {
    parse_keys(notation).unwrap().into_iter().map(|k| Event::Key(k.to_event())).collect()
}

/// Text as key presses, one per character.
fn text(s: &str) -> Vec<Event> {
    s.chars().map(|c| Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))).collect()
}

/// Read `parts` as one burst, then let the backend answer.
fn burst(d: &mut Demo, parts: &[Vec<Event>]) {
    d.app.handle_events(parts.concat(), d.now);
    d.pump();
}

#[test]
fn a_syllable_right_after_the_enter_in_its_burst_is_sent_with_the_text() {
    let mut d = writing();
    d.type_text("ok ");
    // Some terminals deliver an input method's commit after the Enter that made it.
    burst(&mut d, &[keys("enter"), text("\u{D55C}")]);
    assert_eq!(composer(&d), "", "the syllable went with the text, not into a new draft");
    assert_eq!(last_sent(&d), "ok \u{D55C}");
    // A mouse move ends what joins the text: the keys after it run after the Enter.
    d.type_text("a");
    let moved = Event::Mouse(ratatui::crossterm::event::MouseEvent {
        kind: ratatui::crossterm::event::MouseEventKind::Moved,
        column: 1,
        row: 1,
        modifiers: KeyModifiers::NONE,
    });
    burst(&mut d, &[keys("enter"), text("\u{AC00}"), vec![moved], text("\u{B098}")]);
    assert_eq!(composer(&d), "\u{B098}");
    assert_eq!(last_sent(&d), "a\u{AC00}");
}

const PASTED: &str = "Pasted text: press Enter to send";

#[test]
fn an_enter_after_more_than_3_keys_in_one_burst_is_a_newline() {
    let mut d = writing();
    burst(&mut d, &[text("abcd"), keys("enter")]);
    assert_eq!(composer(&d), "abcd\n", "nothing was sent");
    assert!(d.status_line().contains(PASTED), "{}", d.status_line());
    // Three keys and an Enter are an input method's commit and the Enter: they are sent.
    let mut d = writing();
    burst(&mut d, &[text("abc"), keys("enter")]);
    assert_eq!(composer(&d), "");
}

#[test]
fn a_short_one_line_non_bracketed_paste_ending_in_a_newline_never_sends() {
    let mut d = writing();
    burst(&mut d, &[text("482913"), keys("enter")]);
    assert_eq!(composer(&d), "482913\n");
    assert!(d.status_line().contains(PASTED), "{}", d.status_line());
    // Enter pressed on its own afterwards sends it.
    d.now += Duration::from_secs(1);
    d.keys("enter");
    assert_eq!(composer(&d), "");
}

#[test]
fn a_non_bracketed_paste_starting_with_a_short_line_or_a_newline_never_sends() {
    let pastes: [(&[&str], &str); 4] = [
        (&["ok", "enter", "then the rest of it", "enter"], "ok\nthen the rest of it\n"),
        (&["enter", "hello"], "\nhello"),
        (&["enter", "ok", "enter"], "\nok\n"),
        (&["enter", "enter", "ok"], "\n\nok"),
    ];
    for (parts, kept) in pastes {
        let mut d = writing();
        d.type_text("draft ");
        let events: Vec<Vec<Event>> =
            parts.iter().map(|p| if *p == "enter" { keys("enter") } else { text(p) }).collect();
        burst(&mut d, &events);
        assert_eq!(composer(&d), format!("draft {kept}"), "{parts:?}");
        assert!(d.status_line().contains(PASTED), "{}", d.status_line());
    }
}

#[test]
fn a_bracketed_paste_with_newlines_never_sends() {
    let mut d = writing();
    d.type_text("x");
    d.app.handle_event(Event::Paste("one\ntwo\n".into()), d.now);
    d.pump();
    assert_eq!(composer(&d), "xone\ntwo\n");
    // An Enter read together with a paste is part of it.
    burst(&mut d, &[vec![Event::Paste("three".into())], keys("enter")]);
    assert_eq!(composer(&d), "xone\ntwo\nthree\n");
    // Enter pressed on its own afterwards sends it.
    d.now += Duration::from_secs(1);
    d.keys("enter");
    assert_eq!(composer(&d), "");
}

#[test]
fn the_tail_of_a_paste_split_across_reads_never_sends() {
    let mut d = writing();
    burst(&mut d, &[text("hello world"), keys("enter")]);
    d.now += Duration::from_millis(50);
    burst(&mut d, &[text("ok"), keys("enter")]);
    assert_eq!(composer(&d), "hello world\nok\n", "the rest of the paste, read 50 ms later");
    // Read later than that, the same keys are typed: their Enter sends.
    let mut d = writing();
    burst(&mut d, &[text("hello world"), keys("enter")]);
    d.now += Duration::from_millis(250);
    burst(&mut d, &[text("ok"), keys("enter")]);
    assert_eq!(composer(&d), "");
    // A long line read without its line end, then the line end alone.
    let mut d = writing();
    burst(&mut d, &[text("a long line pasted")]);
    d.now += Duration::from_millis(20);
    burst(&mut d, &[keys("enter")]);
    assert_eq!(composer(&d), "a long line pasted\n");
}

#[test]
fn shift_enter_alt_enter_and_ctrl_j_add_a_newline_and_send_nothing() {
    let mut d = writing();
    // The new line key named is one every terminal sends.
    assert!(d.status_line().contains("Ctrl+J newline"), "{}", d.status_line());
    d.type_text("a");
    d.keys("alt+enter");
    d.type_text("b");
    d.keys("ctrl+j");
    assert_eq!(composer(&d), "a\nb\n");
    // With the kitty keyboard protocol Shift+Enter is told from Enter: a new line too.
    d.app.keymap = Keymap::new(true);
    d.keys("shift+enter");
    assert_eq!(composer(&d), "a\nb\n\n");
    assert!(d.status_line().contains("Ctrl+J newline"), "{}", d.status_line());
    // Read together they are new lines, and so is an Enter after them.
    burst(&mut d, &[keys("shift+enter alt+enter ctrl+j enter")]);
    assert_eq!(composer(&d), "a\nb\n\n\n\n\n\n");
}

/// How many messages of the user's own the panes show (the demo's copy of one sent comes at once).
fn own(d: &Demo) -> usize {
    d.app.open_panes().iter().map(|p| p.messages().iter().filter(|m| m.own).count()).sum()
}

#[test]
fn a_paste_with_keys_that_edit_or_move_before_its_enter_never_sends() {
    // Ctrl+U clears the draft, two letters and the Enter: a new line, nothing sent.
    let mut d = writing();
    d.type_text("a long private draft");
    let before = own(&d);
    burst(&mut d, &[keys("ctrl+u"), text("ok"), keys("enter")]);
    assert_eq!((composer(&d), own(&d)), ("ok\n".to_string(), before));
    assert!(d.status_line().contains(PASTED), "{}", d.status_line());
    // Esc, `i` and the Enter: back in the composer, a new line, nothing sent.
    let mut d = writing();
    d.type_text("draft one");
    let before = own(&d);
    burst(&mut d, &[keys("esc"), text("i"), keys("enter")]);
    assert_eq!(d.app.mode(), Mode::Insert);
    assert_eq!((composer(&d), own(&d)), ("draft one\n".to_string(), before));
    // Esc, a move to the pane beside and `i`: that pane's draft is not sent either.
    let mut d = Demo::new(200, 50);
    d.open("general");
    let general = d.app.open_target().unwrap().clone();
    d.keys("i");
    d.type_text("draft two");
    d.keys("esc");
    d.open("backend");
    let backend = d.app.open_target().unwrap().clone();
    d.app.open_beside(general.clone());
    d.pump();
    d.keys("ctrl+h i");
    assert_eq!(d.app.focused_pane().unwrap().target(), &backend);
    let before = own(&d);
    burst(&mut d, &[keys("esc ctrl+l"), text("i"), keys("enter")]);
    let focused = d.app.focused_pane().unwrap();
    assert_eq!(focused.target(), &general, "the keys moved to the pane beside");
    assert_eq!((focused.composer_text(), own(&d)), ("draft two\n", before), "nothing sent");
}

/// An `Enter` with `modifiers`, as crossterm decodes kitty's `ESC [ 13 ; 9 u` (Super) or
/// `ESC [ 13 ; 33 u` (Meta) whatever the keyboard mode: the key map reads it as `Enter`.
fn enter_with(modifiers: KeyModifiers) -> Vec<Event> {
    vec![Event::Key(KeyEvent::new(KeyCode::Enter, modifiers))]
}

#[test]
fn a_paste_ending_in_an_enter_with_super_never_sends() {
    // `Ctrl+U`, two letters and Super+Enter, read together: a new line, nothing sent.
    let mut d = writing();
    d.type_text("a long private draft");
    let before = own(&d);
    burst(&mut d, &[keys("ctrl+u"), text("ok"), enter_with(KeyModifiers::SUPER)]);
    assert_eq!((composer(&d), own(&d)), ("ok\n".to_string(), before));
    assert!(d.status_line().contains(PASTED), "{}", d.status_line());
    // Typed, Super+Enter sends as Enter does.
    let mut d = writing();
    d.type_text("hi");
    burst(&mut d, &[enter_with(KeyModifiers::SUPER)]);
    assert_eq!((composer(&d), last_sent(&d)), (String::new(), "hi".to_string()));
}

#[test]
fn esc_i_and_an_enter_with_meta_read_together_never_send_the_draft() {
    // Esc, `i` and Meta+Enter: back in the composer, a new line, the draft not sent.
    let mut d = writing();
    d.type_text("draft one");
    let before = own(&d);
    burst(&mut d, &[keys("esc"), text("i"), enter_with(KeyModifiers::META)]);
    assert_eq!(d.app.mode(), Mode::Insert);
    assert_eq!((composer(&d), own(&d)), ("draft one\n".to_string(), before));
}
