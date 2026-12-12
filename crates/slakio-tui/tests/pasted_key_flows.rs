//! Keys that write, in pasted input, over a scripted backend: a short paste without bracketed
//! paste that leaves the composer or opens a popup never reacts, undoes, picks an emoji or sends
//! a message again with the keys after it. The same keys typed do, two of them read together, a
//! key held and a Korean input source included.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use pictures::{open, reactions};
use posting::{answer_post, refused};
use ratatui::crossterm::event::{
    Event as Term, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use scripted::Scripted;
use slakio_core::backend::{Command, FailKind, Request};
use slakio_tui::app::query::PaneKind;
use slakio_tui::keymap::{Ctx, parse_keys};
use std::time::Duration;

/// Longer than pasted input lasts, and than a row just changed or a question holds its keys.
const LATER: Duration = Duration::from_millis(600);

/// Booted with reactions and messages on, `deploys` open with "first" and "hello" (reacted
/// `tada` by others), "hello" selected, in Normal mode.
fn reading() -> Scripted {
    let mut s = Scripted::connected(true);
    (s.b.caps.reactions, s.b.caps.messages) = (true, true);
    s.d.app.connect(s.b.caps);
    s.pump();
    answer_all(&mut s);
    open(&mut s, vec![("first", Vec::new()), ("hello", reactions(&["tada"]))]);
    s.d.app.select_message(1);
    s.d.screen();
    s
}

/// [`reading`], the composer written in.
fn writing() -> Scripted {
    let mut s = reading();
    s.keys("i");
    assert!(s.d.app.typing_text(), "in the composer");
    s.d.screen();
    s
}

/// [`reading`], a message sent and refused, its row selected.
fn refused_row() -> Scripted {
    let mut s = reading();
    s.accept_first_sends();
    s.keys("i");
    s.type_text("again");
    s.keys("enter");
    answer_post(&mut s, refused(FailKind::Api { code: "not_in_channel".to_string() }), None);
    s.keys("esc");
    s.d.now += LATER;
    s.keys("G j j");
    assert!(s.d.app.selected_echo().is_some(), "the refused row is selected");
    s.d.now += LATER;
    s
}

/// [`reading`], a reaction just applied, the words that `u` undoes it showing.
fn reacted() -> Scripted {
    let mut s = reading();
    s.keys("m 1");
    answer_all(&mut s);
    assert_eq!(writes(&s), 1);
    assert!(s.d.status_line().contains("u undo"), "{}", s.d.status_line());
    s
}

fn answer_all(s: &mut Scripted) {
    while !s.b.held.is_empty() {
        s.b.answer(0);
        s.pump();
    }
}

/// How many writes the backend got (held or carried out).
fn writes(s: &Scripted) -> usize {
    let write = |r: &&Request| matches!(r.command, Command::React { .. } | Command::Post(_));
    s.b.log.iter().chain(&s.b.held).filter(write).count()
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

/// Keys in config notation, one event each.
fn keys(notation: &str) -> Vec<Term> {
    parse_keys(notation).expect("keys").into_iter().map(|k| Term::Key(k.to_event())).collect()
}

/// `text` as keys, one a character.
fn text(text: &str) -> Vec<Term> {
    text.chars().map(|c| Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))).collect()
}

/// A press of `b` at `(column, row)` and its release there.
fn click(b: MouseButton, (column, row): (u16, u16)) -> Vec<Term> {
    let at = |kind| Term::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
    vec![at(MouseEventKind::Down(b)), at(MouseEventKind::Up(b))]
}

/// A cell of message `i` of the conversation, as drawn.
fn message_at(s: &Scripted, i: usize) -> (u16, u16) {
    let rows = s.d.pane(PaneKind::Conversation).expect("a pane").drawn_rows();
    (60, rows.into_iter().find(|r| r.0 == i).expect("the message drawn").1)
}

#[test]
fn a_click_on_a_message_then_m1_read_together_writes_nothing() {
    let mut s = writing();
    let at = message_at(&s, 0);
    read_together(&mut s, [click(MouseButton::Left, at), keys("m 1")].concat());
    assert_eq!(writes(&s), 0);
    // The same keys typed after it do.
    s.d.now += LATER;
    s.keys("m 1");
    assert_eq!(writes(&s), 1);
}

#[test]
fn a_right_click_then_a_menu_key_read_together_writes_nothing_and_the_menu_stays() {
    let mut s = writing();
    let at = message_at(&s, 1);
    read_together(&mut s, [click(MouseButton::Right, at), keys("1")].concat());
    assert_eq!(writes(&s), 0);
    assert!(s.d.app.message_menu().is_some(), "the menu takes the next key");
    s.d.now += LATER;
    s.keys("1");
    assert_eq!(writes(&s), 1);
}

#[test]
fn ctrl_c_or_esc_then_m1_read_together_in_the_composer_writes_nothing() {
    for leave in ["ctrl+c", "esc"] {
        let mut s = writing();
        read_together(&mut s, keys(&format!("{leave} m 1")));
        assert!(!s.d.app.typing_text(), "{leave}: out of the composer");
        assert_eq!(writes(&s), 0, "{leave}");
        s.d.now += LATER;
        s.keys("m 1");
        assert_eq!(writes(&s), 1, "{leave}: typed, it reacts");
    }
}

#[test]
fn no_key_that_writes_does_in_pasted_input() {
    type Start = fn() -> Scripted;
    // What was open before, the keys, and what brings them in as no person's.
    let cases: &[(&str, Start, &str)] = &[
        ("a quick reaction", reading, "m 1"),
        ("the undo", reacted, "u"),
        ("the undo under m", reacted, "m u"),
        ("a row sent again", refused_row, "m s"),
    ];
    for (what, start, typed) in cases {
        for before in ["f9", "tab shift+tab", "j j j j", "k k k k j"] {
            let mut s = start();
            let sent = writes(&s);
            read_together(&mut s, keys(&format!("{before} {typed}")));
            assert_eq!(writes(&s), sent, "{what} after {before}");
        }
        let mut s = start();
        let sent = writes(&s);
        read_together(&mut s, vec![Term::Paste("x".to_string())]);
        s.keys(typed);
        assert_eq!(writes(&s), sent, "{what} right after a bracketed paste");
        // Control: typed, it writes.
        let mut s = start();
        let sent = writes(&s);
        s.keys(typed);
        assert_eq!(writes(&s), sent + 1, "{what} typed");
    }
}

#[test]
fn a_popup_takes_no_key_that_writes_from_the_read_that_opened_it_and_stays_open() {
    type Start = fn() -> Scripted;
    let cases: &[(&str, Start, &str, &str, Ctx)] = &[
        ("the menu", reading, "m m", "1", Ctx::PaneNormal),
        ("the menu of a row not sent", refused_row, "m m", "s", Ctx::PaneNormal),
        ("the emoji picker", reading, "e", "enter", Ctx::EmojiPick),
        ("the palette's undo", reacted, ": u n", "enter", Ctx::CommandLine),
    ];
    for (what, start, opens, writing, ctx) in cases {
        let mut s = start();
        let sent = writes(&s);
        read_together(&mut s, [keys(opens), keys(writing)].concat());
        assert_eq!(writes(&s), sent, "{what}: read together");
        assert_eq!(s.d.app.key_context(), *ctx, "{what}: stays");
        assert_eq!(s.d.app.message_menu().is_some(), *ctx == Ctx::PaneNormal, "{what}: stays");
        s.d.now += LATER;
        s.keys(writing);
        assert_eq!(writes(&s), sent + 1, "{what}: typed then, it writes");
    }
}

#[test]
fn react_and_unreact_typed_whole_in_one_read_write_nothing_and_typed_do() {
    let mut s = reading();
    for (line, sent) in [(":react rocket", 1), (":unreact rocket", 2)] {
        read_together(&mut s, [text(line), keys("enter")].concat());
        assert_eq!(writes(&s), sent - 1, "{line} pasted");
        assert_eq!(s.d.app.key_context(), Ctx::CommandLine, "{line}: the palette stays");
        s.d.now += LATER;
        s.keys("enter");
        answer_all(&mut s);
        assert_eq!(writes(&s), sent, "{line}: an Enter typed then runs it");
        s.d.now += LATER;
    }
}

#[test]
fn a_read_packed_with_chords_keeps_the_keys_read_right_after_it_from_writing() {
    let mut s = writing();
    read_together(&mut s, vec![keys("ctrl+c").remove(0); 30]);
    s.d.now += Duration::from_millis(5);
    read_together(&mut s, keys("m 1"));
    assert_eq!(writes(&s), 0, "a paste read in two pieces");
    s.d.now += LATER;
    read_together(&mut s, keys("m 1"));
    assert_eq!(writes(&s), 1, "typed later");
}

#[test]
fn an_emoji_clicked_in_one_piece_is_not_picked_and_by_hand_is() {
    let mut s = reading();
    s.keys("e");
    s.d.screen();
    s.d.now += LATER;
    let screen = s.d.screen();
    let (y, line) = screen.lines().enumerate().find(|(_, l)| l.contains("\u{1F389}")).expect("tada listed");
    let before = line.split("\u{1F389}").next().expect("a part");
    let at = (slakio_tui::text::width(before) as u16, y as u16);
    read_together(&mut s, click(MouseButton::Left, at));
    assert_eq!(writes(&s), 0, "read in one piece");
    assert_eq!(s.d.app.key_context(), Ctx::EmojiPick, "the picker stays");
    for ev in click(MouseButton::Left, at) {
        s.d.now += Duration::from_millis(80);
        read_together(&mut s, vec![ev]);
    }
    assert_eq!(writes(&s), 1, "by hand");
}

#[test]
fn keys_typed_fast_held_or_with_a_korean_input_source_still_write() {
    // `m1` read together, and with the pointer moving meanwhile.
    let mut s = reading();
    read_together(&mut s, keys("m 1"));
    assert_eq!(writes(&s), 1, "m1 read together");
    let mut s = reading();
    let moved = MouseEvent { kind: MouseEventKind::Moved, column: 60, row: 8, modifiers: KeyModifiers::NONE };
    read_together(&mut s, [vec![Term::Mouse(moved); 3], keys("m 1")].concat());
    assert_eq!(writes(&s), 1, "the pointer moving");
    // Moving to a message, then reacting.
    let mut s = reading();
    read_together(&mut s, keys("k m 1"));
    assert_eq!(writes(&s), 1, "k m1 read together");
    // `m` as its jamo (U+3161), read with the digit or before it.
    for apart in [false, true] {
        let mut s = reading();
        if apart {
            s.type_text("\u{3161}1");
        } else {
            read_together(&mut s, text("\u{3161}1"));
        }
        assert_eq!(writes(&s), 1, "the jamo, apart: {apart}");
    }
    // `u` right after a reaction, as a key and as its jamo (U+3155), and held.
    for u in ["u", "\u{3155}"] {
        let mut s = reacted();
        s.type_text(u);
        assert_eq!(writes(&s), 2, "{u} undoes");
        for _ in 0..20 {
            s.d.now += Duration::from_millis(30);
            s.type_text(u);
        }
        assert_eq!(writes(&s), 2, "{u} held undoes once");
    }
    // `m s` as its jamo (U+3161, U+3134).
    let mut s = refused_row();
    read_together(&mut s, text("\u{3161}\u{3134}"));
    assert_eq!(writes(&s), 2, "sent again");
    // A key held, then let go: what is typed next writes.
    let mut s = reading();
    for _ in 0..30 {
        s.keys("k");
        s.d.now += Duration::from_millis(30);
    }
    s.keys("m 1");
    assert_eq!(writes(&s), 1, "after a held key");
}
