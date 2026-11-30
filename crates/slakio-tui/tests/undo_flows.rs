//! `u` undoes the last reaction applied only in the pane it was made in, and only while that pane
//! still shows the conversation and the message it was on: from another pane, or after the pane
//! moved to another conversation, it sends nothing. The notice offers `u` only where it can.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "the shared harness has more than these tests use")]
mod scripted;

use scripted::Scripted;
use slakio_core::backend::{Command, Request};
use std::time::Duration;

/// Over a backend that may react, `name` open, its newest page in, its newest message selected.
fn opened(name: &str) -> Scripted {
    let mut s = Scripted::booted(true, None);
    s.b.caps.reactions = true;
    s.d.app.backend = Some(s.b.caps);
    s.d.list_cursor_on(name);
    s.keys("enter");
    s.b.answer(0);
    s.pump();
    s.keys("k");
    s
}

/// Run `:text` as typed, the backend the scripted one.
fn command(s: &mut Scripted, text: &str) {
    use ratatui::crossterm::event::{Event as Term, KeyCode, KeyEvent, KeyModifiers};
    s.keys(":");
    for c in text.chars() {
        s.d.app.handle_event(Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), s.d.now);
    }
    s.keys("enter");
}

fn is_write(r: &Request) -> bool {
    matches!(r.command, Command::React { .. })
}

/// Every reaction request the backend got (held or carried out).
fn writes(s: &Scripted) -> usize {
    s.b.held.iter().chain(&s.b.log).filter(|r| is_write(r)).count()
}

/// Every request held now answered, as the demo world does.
fn answer_all(s: &mut Scripted) {
    while !s.b.held.is_empty() {
        s.b.answer(0);
    }
    s.pump();
}

/// `:react rocket` on the newest message of `deploys`, applied: its notice showing.
fn reacted() -> Scripted {
    let mut s = opened("deploys");
    command(&mut s, "react rocket");
    answer_all(&mut s);
    assert!(s.d.status_line().contains("Reacted with :rocket:"), "{}", s.d.status_line());
    assert_eq!(writes(&s), 1);
    s
}

#[test]
fn u_from_another_pane_sends_nothing() {
    let mut s = reacted();
    let first = s.d.app.focused_pane().expect("a pane").handle();
    s.keys("v");
    answer_all(&mut s);
    let second = s.d.app.focused_pane().expect("a pane").handle();
    assert_ne!(first, second, "the new pane has the keyboard");
    assert!(s.d.status_line().contains("Reacted with :rocket:"), "{}", s.d.status_line());
    s.keys("u");
    assert_eq!(writes(&s), 1, "nothing sent from the other pane");
    assert!(s.d.status_line().contains("Nothing to undo here"), "{}", s.d.status_line());
}

#[test]
fn u_after_the_pane_moved_to_another_conversation_sends_nothing() {
    let mut s = reacted();
    let pane = s.d.app.focused_pane().expect("a pane").handle();
    s.keys("h");
    s.d.list_cursor_on("general");
    s.keys("enter");
    answer_all(&mut s);
    let now = s.d.app.focused_pane().expect("a pane");
    assert_eq!(now.handle(), pane, "the same pane, reused");
    assert_eq!(s.d.app.open_panes().len(), 1);
    assert!(s.d.status_line().contains("Reacted with :rocket:"), "{}", s.d.status_line());
    s.keys("u");
    assert_eq!(writes(&s), 1, "nothing sent for a message the pane no longer shows");
    assert!(s.d.status_line().contains("Nothing to undo here"), "{}", s.d.status_line());
    // Within the palette's time its entry still undoes, from anywhere.
    s.d.now += Duration::from_secs(1);
    command(&mut s, "undo");
    assert_eq!(writes(&s), 2, "the palette undoes from anywhere");
}

#[test]
fn the_notice_offers_u_only_while_u_can_undo() {
    // Answered in place: `u` is offered.
    let s = reacted();
    assert!(s.d.status_line().contains("Reacted with :rocket: · u undo"), "{}", s.d.status_line());
    // Reactions switched off before the answer came.
    let mut s = opened("deploys");
    command(&mut s, "react rocket");
    s.d.app.prefs.config.reactions = "off".to_string();
    answer_all(&mut s);
    let line = s.d.status_line();
    assert!(line.contains("Reacted with :rocket:") && !line.contains("u undo"), "{line}");
    // The pane moved to another conversation before the answer came.
    let mut s = opened("deploys");
    command(&mut s, "react rocket");
    s.keys("h");
    s.d.list_cursor_on("general");
    s.keys("enter");
    answer_all(&mut s);
    let line = s.d.status_line();
    assert!(line.contains("Reacted with :rocket:") && !line.contains("u undo"), "{line}");
}

#[test]
fn the_notice_drops_u_once_the_pane_or_its_conversation_changes() {
    // Another pane took the keyboard: the words stay, `u` is no longer offered.
    let mut s = reacted();
    assert!(s.d.status_line().contains("· u undo"), "{}", s.d.status_line());
    s.keys("v");
    answer_all(&mut s);
    let line = s.d.status_line();
    assert!(line.contains("Reacted with :rocket:") && !line.contains("u undo"), "{line}");
    // The pane moved to another conversation.
    let mut s = reacted();
    s.keys("h");
    s.d.list_cursor_on("general");
    s.keys("enter");
    answer_all(&mut s);
    let line = s.d.status_line();
    assert!(line.contains("Reacted with :rocket:") && !line.contains("u undo"), "{line}");
}

/// A reaction applied under one of the workspace's own names is not settled until its message is
/// read again (Slack may keep it under another name), and `u` cannot undo it meanwhile: its
/// notice does not offer `u`.
#[test]
fn the_notice_of_a_workspace_emoji_not_settled_does_not_offer_u() {
    let mut s = opened("deploys");
    let ws = s.d.app.focused_pane().unwrap().target().workspace().clone();
    // The workspace's own list, read as a frame wants it.
    let _ = s.d.app.images.customs.get(&ws, "blob-dance");
    s.d.app.ask_images(s.d.now);
    s.pump();
    let i = s.b.held.iter().position(|r| r.command == Command::Emoji).expect("the list asked for");
    s.b.answer(i);
    s.pump();
    command(&mut s, "react blob-dance");
    let i = s.b.held.iter().position(is_write).expect("sent");
    s.b.answer(i);
    s.pump();
    let line = s.d.status_line();
    assert!(line.contains("Reacted with :blob-dance:") && !line.contains("u undo"), "{line}");
    s.keys("u");
    assert_eq!(writes(&s), 1, "nothing undone while it is not settled");
}
