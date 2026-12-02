//! The questions a message sent from the composer may call for: the first send in a workspace
//! asks once ("Enter now sends to Slack as you"), `Esc` sends nothing and asks again next time;
//! no answer that sends is taken from the keys that opened the question, nor within 300 ms of it
//! (a held `Enter`, `y`, the jamo on the `y` key).

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "no read is failed here")]
mod scripted;

use posting::{ch, here, key, posts, sent_texts};
use ratatui::crossterm::event::KeyCode;
use scripted::Scripted;
use slakio_tui::app::Mode;
use slakio_tui::app::dialog::Question;
use slakio_tui::app::sending::echo::EchoState;
use std::time::Duration;

/// Past the hold of a question whose yes sends.
const HOLD: Duration = Duration::from_millis(400);

#[test]
fn the_first_send_in_a_workspace_asks_once_and_esc_sends_nothing_and_asks_again() {
    let mut s = Scripted::asking();
    s.writing("backend");
    let ws = here(&s).workspace().clone();
    s.type_text("first");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    let screen = s.d.screen();
    assert!(screen.contains("Enter now sends to Slack as you"), "{screen}");
    assert!(screen.contains("Send this message to #backend?"), "{screen}");
    assert!(screen.contains("[ Back to editing ]") && screen.contains("[ Send ]"), "{screen}");
    assert!(posts(&s).is_empty(), "nothing sent while it asks");
    // Esc: back to editing; nothing sent, the text kept, not remembered.
    s.d.now += HOLD;
    s.keys("esc");
    assert_eq!(s.d.app.question(), None);
    assert_eq!(s.d.app.mode(), Mode::Insert);
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "first");
    assert!(posts(&s).is_empty() && !s.d.app.first_send.accepted(&ws));
    // The next Enter asks again; Enter on its yes sends.
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(s.d.app.question(), None);
    assert_eq!(sent_texts(&s), ["first"]);
    assert!(s.d.app.first_send.accepted(&ws), "kept for the workspace");
    assert_eq!(s.d.app.first_send.take_accepted(), std::slice::from_ref(&ws), "for the binary to write");
    // Asked once: the next one goes.
    s.type_text("second");
    s.keys("enter");
    assert_eq!(s.d.app.question(), None);
    assert_eq!(sent_texts(&s), ["first", "second"]);
    // Another workspace asks of its own.
    let other = s.d.app.model.workspaces().iter().map(|w| w.id.clone()).find(|w| *w != ws).expect("two workspaces");
    assert!(!s.d.app.first_send.accepted(&other));
    // The demo sends nothing to Slack: it never asks.
    let mut d = demo::Demo::new(120, 40);
    d.open("backend");
    d.keys("i");
    d.type_text("demo");
    d.keys("enter");
    assert_eq!(d.app.question(), None);
    let target = d.app.focused_pane().unwrap().target().clone();
    assert_eq!(d.app.echoes(&target).len(), 1, "sent");
}

#[test]
fn a_dialog_ignores_sending_keys_for_300ms_and_keys_of_the_opening_burst() {
    let mut s = Scripted::asking();
    s.writing("backend");
    s.type_text("hold");
    // The burst that opens it: the Enter, and the jamo on the `y` key just after it (an input
    // method's commit, which joins the text).
    s.burst(vec![key(KeyCode::Enter), ch('\u{315B}')]);
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    // A held Enter every 50 ms, then `y`, then the jamo again: each held, each holding on.
    for _ in 0..10 {
        s.d.now += Duration::from_millis(50);
        s.burst(vec![key(KeyCode::Enter)]);
    }
    s.d.now += Duration::from_millis(50);
    s.burst(vec![ch('y')]);
    s.d.now += Duration::from_millis(250);
    s.burst(vec![ch('\u{315B}')]);
    assert_eq!(s.d.app.question(), Some(Question::FirstSend), "nothing answered");
    assert!(posts(&s).is_empty());
    // 300 ms after the last: `y` sends what the question asked about.
    s.d.now += Duration::from_millis(300);
    s.burst(vec![ch('y')]);
    assert_eq!(s.d.app.question(), None);
    assert_eq!(sent_texts(&s), ["hold\u{315B}"]);
    let target = here(&s);
    assert!(matches!(s.d.app.echoes(&target)[0].state, EchoState::Sending));
}
