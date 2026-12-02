//! Terminal input in bursts, over the demo world: every event read together is judged before
//! any of it runs, so an `Enter` sends only where a person typed it, never inside pasted text.
//! A send empties the composer, a new line keeps the text in it. Korean text is written with
//! `\u{…}` escapes (no Hangul in source files).

#[path = "support/demo.rs"]
mod demo;

use demo::Demo;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use slakio_tui::app::{Mode, PaneKind};
use slakio_tui::keymap::parse_keys;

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
    let last = d.pane(PaneKind::Conversation).unwrap().messages().last().unwrap().text.clone();
    assert_eq!(last.as_str(), "ok \u{D55C}");
    // A mouse move ends what joins the text: the keys after it run after the Enter.
    d.type_text("a");
    let moved = Event::Mouse(ratatui::crossterm::event::MouseEvent {
        kind: ratatui::crossterm::event::MouseEventKind::Moved,
        column: 1,
        row: 1,
        modifiers: KeyModifiers::NONE,
    });
    burst(&mut d, &[keys("enter"), text("b"), vec![moved], text("c")]);
    assert_eq!(composer(&d), "c");
    let last = d.pane(PaneKind::Conversation).unwrap().messages().last().unwrap().text.clone();
    assert_eq!(last.as_str(), "ab");
}
