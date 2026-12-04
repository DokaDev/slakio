//! What keeps a thread reply's "Also send to #general" from going anywhere the user did not turn
//! it on for, over a scripted backend: a `Ctrl+T` inside pasted text turns nothing on, and a
//! press on the row ends with any other press, one a popup takes too.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{ch, here, key, posts};
use ratatui::crossterm::event::{Event as Term, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::layout::Rect;
use scripted::Scripted;
use slakio_core::model::Target;
use std::time::Duration;

const OFF: &str = "[ ] Also send to #long-threads";
const ON: &str = "[x] Also send to #long-threads";

/// Past the hold of a question whose yes sends, and past the tail of a paste.
const HOLD: Duration = Duration::from_millis(400);

const DOWN: MouseEventKind = MouseEventKind::Down(MouseButton::Left);
const UP: MouseEventKind = MouseEventKind::Up(MouseButton::Left);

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

/// The row under the focused pane's composer, while it is drawn.
fn also_row(s: &Scripted) -> Rect {
    s.d.app.also_row(s.d.app.focused_pane().expect("a pane").handle()).expect("the row under the thread's composer")
}

/// A cell of `row`, on its words.
fn on(row: Rect) -> (u16, u16) {
    (row.x + 6, row.y)
}

/// Press the left button at `at` and let it go there.
fn click(s: &mut Scripted, at: (u16, u16)) {
    s.d.mouse(DOWN, at.0, at.1);
    s.d.mouse(UP, at.0, at.1);
    s.pump();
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

#[test]
fn a_press_on_the_row_ends_with_any_other_press_one_a_popup_takes_too() {
    let mut s = Scripted::posting();
    let thread = replying(&mut s);
    let row = also_row(&s);
    // Pressed on the row; the palette comes up while the button is held and takes its release.
    s.d.mouse(DOWN, on(row).0, on(row).1);
    s.keys("ctrl+p");
    assert!(s.d.app.cmdline.is_open(), "{}", s.d.screen());
    s.d.mouse(UP, on(row).0, on(row).1);
    // A press off the palette closes it (the palette's), and its release over the row is the
    // screen's: no press of the row's is left for it.
    s.d.mouse(DOWN, on(row).0, on(row).1);
    assert!(!s.d.app.cmdline.is_open());
    s.d.mouse(UP, on(row).0, on(row).1);
    s.pump();
    assert!(!s.d.app.also_channel(&thread) && s.d.screen().contains(OFF), "{}", s.d.screen());
    // Pressed and let go on it: on.
    click(&mut s, on(row));
    assert!(s.d.app.also_channel(&thread) && s.d.screen().contains(ON), "{}", s.d.screen());
}
