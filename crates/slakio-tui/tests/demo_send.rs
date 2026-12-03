//! Sending in the demo, driven headless: Enter shows the message at once as on its way; once the
//! demo answered (kept in memory, nothing sent anywhere) its copy comes as Slack's live copy
//! would, so the message stands in place as the user's own, like in a real workspace.

#[path = "support/demo.rs"]
mod demo;

use demo::Demo;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use slakio_core::backend::Backend;
use slakio_tui::app::sending::echo::EchoState;
use slakio_tui::app::{Mode, PaneKind};

const TEXT: &str = "the build is green again";

#[test]
fn sending_in_demo_shows_sending_then_sent_and_sends_nothing() {
    let mut d = Demo::new(120, 40);
    d.open("backend");
    let target = d.pane(PaneKind::Conversation).expect("open").target().clone();
    let before = d.pane(PaneKind::Conversation).unwrap().messages().len();
    d.keys("i");
    d.type_text(TEXT);
    // Enter, before the backend has had its turn: the message is on its way, drawn so.
    d.app.handle_event(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), d.now);
    let echoes = d.app.echoes(&target);
    assert_eq!(echoes.len(), 1, "one message sent");
    assert!(matches!(echoes[0].state, EchoState::Sending), "{:?}", echoes[0].state);
    let s = d.screen();
    assert!(s.contains(TEXT) && s.contains("Sending\u{2026}"), "on its way: {s}");
    // The demo's turn: answered, and its copy came as a live one would. Nothing waits to be
    // settled; the message is in the conversation, the user's own, once.
    d.pump();
    assert!(d.app.echoes(&target).is_empty(), "settled: {:?}", d.app.echoes(&target).len());
    let main = d.pane(PaneKind::Conversation).unwrap();
    assert_eq!(main.messages().len(), before + 1, "one message more");
    let last = main.messages().last().expect("the newest");
    assert!(last.own && last.text.as_str() == TEXT, "the user's own message, as typed: {:?}", last.text.as_str());
    let s = d.screen();
    assert!(s.contains("Me  ") && s.contains(TEXT), "in view, under the user's name: {s}");
    assert!(!s.contains("Sending\u{2026}") && !s.contains("Not sure"), "no row left: {s}");
    assert_eq!(s.matches(TEXT).count(), 1, "shown once: {s}");
    assert_eq!(d.app.mode(), Mode::Insert, "still writing");
    // Everything was answered at once, in memory: nothing is on its way anywhere.
    assert!(d.backend.poll().is_none(), "nothing pending");
}
