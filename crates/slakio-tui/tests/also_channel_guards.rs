//! What keeps a thread reply's "Also send to #general" from going anywhere the user did not turn
//! it on for, over a scripted backend: a `Ctrl+T` inside pasted text turns nothing on.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{ch, here, key, posts};
use ratatui::crossterm::event::{Event as Term, KeyCode, KeyEvent, KeyModifiers};
use scripted::Scripted;
use slakio_core::model::Target;
use std::time::Duration;

const OFF: &str = "[ ] Also send to #long-threads";
const ON: &str = "[x] Also send to #long-threads";

/// Past the hold of a question whose yes sends, and past the tail of a paste.
const HOLD: Duration = Duration::from_millis(400);

/// The thread of long-threads' first message open beside it, its replies in, its composer
/// written in: that thread.
fn replying(s: &mut Scripted) -> Target {
    s.writing("long-threads");
    s.keys("esc g g enter");
    s.answer_reads();
    s.keys("i");
    let thread = here(s);
    assert!(matches!(thread, Target::Thread { .. }), "{thread:?}");
    thread
}

fn ctrl_t() -> Term {
    Term::Key(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL))
}

/// What the focused pane's composer holds.
fn composer(s: &Scripted) -> String {
    s.d.app.focused_pane().expect("a pane").composer_text().to_string()
}

#[test]
fn a_ctrl_t_inside_pasted_text_turns_nothing_on_and_the_next_enter_replies_to_the_thread_only() {
    let mut s = Scripted::posting();
    let thread = replying(&mut s);
    // Pasted without bracketed paste: its keys, a Ctrl+T byte among them, and its Enter.
    let mut pasted: Vec<Term> = "hello".chars().map(ch).collect();
    pasted.extend([ctrl_t(), key(KeyCode::Enter)]);
    pasted.extend("world".chars().map(ch));
    s.burst(pasted);
    assert_eq!(composer(&s), "hello\nworld", "its Enter is a new line");
    assert!(!s.d.app.also_channel(&thread) && s.d.screen().contains(OFF), "{}", s.d.screen());
    // Typed later: sent to the thread only.
    s.d.now += HOLD;
    s.keys("enter");
    let sent = posts(&s);
    assert_eq!((sent.len(), sent[0].also_channel), (1, false));
    // Pasted with no Enter: nothing either.
    let mut pasted: Vec<Term> = "abcd".chars().map(ch).collect();
    pasted.push(ctrl_t());
    s.burst(pasted);
    assert!(!s.d.app.also_channel(&thread), "{}", s.d.screen());
    // Typed, it still turns it on.
    s.d.now += HOLD;
    s.keys("ctrl+t");
    assert!(s.d.app.also_channel(&thread) && s.d.screen().contains(ON), "{}", s.d.screen());
}
