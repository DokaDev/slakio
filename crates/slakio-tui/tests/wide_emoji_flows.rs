//! An emoji written as one character and a variation selector (a heart), two cells wide, moves
//! nothing after it on the terminal wherever it is drawn: in messages, the thread pane, reaction
//! chips, the list and people's names, once a popup covered it and after a scroll.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[expect(dead_code, reason = "no request fails here")]
#[path = "support/scripted.rs"]
mod scripted;
#[path = "support/terminal.rs"]
mod terminal;

use pictures::{open, reactions};
use ratatui::buffer::Buffer;
use scripted::Scripted;
use slakio_core::sanitize::Remote;
use slakio_tui::app::PaneKind;
use slakio_world::World;
use terminal::{drawn, terminal_differs};

const HEART: &str = "\u{2764}\u{FE0F}";
/// Three Hangul syllables, the heart, two more: no blank after the emoji.
const TIGHT: &str = "\u{AC00}\u{AC00}\u{AC00}\u{2764}\u{FE0F}\u{B098}\u{B2E4}";

/// `deploys` open with enough messages to scroll, each with the heart in its text, its author's
/// name and a chip; the heart in the names of the list too.
fn ready() -> Scripted {
    let mut snapshot = World::demo().snapshot().clone();
    for u in &mut snapshot.users {
        u.display_name = Remote::new(format!("{HEART}{}", u.display_name.line().as_str()));
    }
    for c in snapshot.conversations.iter_mut().filter(|c| c.name != "deploys") {
        c.name = Remote::new(format!("{HEART}{}", c.name.line().as_str()));
    }
    let mut s = Scripted::booted(true, Some(snapshot));
    s.d.app.resize(100, 30);
    let texts: Vec<String> = (0..24).map(|i| format!("{}{TIGHT} {i}", "x".repeat(i % 5))).collect();
    open(&mut s, texts.iter().map(|t| (t.as_str(), reactions(&["heart", "tada"]))).collect());
    s
}

/// The frames drawn after each of `keys`, each as the terminal shows it the frame meant.
fn each_as_meant(s: &mut Scripted, frames: &mut Vec<Buffer>, keys: &[&str]) {
    for k in keys {
        s.keys(k);
        s.d.now += slakio_tui::app::WHICH_KEY_DELAY;
        frames.push(drawn(s));
        let differs = terminal_differs(frames);
        assert!(differs.is_empty(), "after {k}: {differs:?}\n{}", s.d.screen());
    }
}

#[test]
fn a_wide_emoji_keeps_what_follows_it_once_a_popup_covered_it() {
    let mut s = ready();
    let screen = s.d.screen();
    assert!(screen.contains(TIGHT) && screen.contains(&format!("{HEART} 2")), "{screen}");
    assert!(screen.lines().any(|l| l.split('\u{2502}').nth(1).is_some_and(|list| list.contains(HEART))), "{screen}");
    let mut frames = vec![drawn(&s)];
    each_as_meant(&mut s, &mut frames, &["?", "esc", "m m", "esc", ":", "esc", "e", "esc", "space", "esc"]);
}

#[test]
fn a_wide_emoji_keeps_what_follows_it_when_the_page_scrolls() {
    let mut s = ready();
    let mut frames = vec![drawn(&s)];
    each_as_meant(&mut s, &mut frames, &["g g", "j", "j", "ctrl+d", "ctrl+u", "G", "k", "ctrl+b", "ctrl+f"]);
}

#[test]
fn a_wide_emoji_keeps_what_follows_it_in_the_thread_pane() {
    let mut s = ready();
    let mut frames = vec![drawn(&s)];
    s.keys("k enter");
    while !s.b.held.is_empty() {
        s.b.answer(0);
        s.pump();
    }
    assert!(s.d.pane(PaneKind::Thread).is_some(), "a thread pane");
    each_as_meant(&mut s, &mut frames, &["?", "esc", "k", "j", ":", "esc"]);
}
