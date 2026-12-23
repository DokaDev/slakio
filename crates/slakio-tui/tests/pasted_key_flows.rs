//! Keys that write, in pasted input, over a scripted backend: a paste without bracketed paste
//! never reacts, undoes, picks an emoji or sends a message again, read in one piece or in
//! several, and the status line says so. The same keys typed by hand do: fast, held, after a lag,
//! and with a Korean input source.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "support/posting.rs"]
mod posting;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[path = "support/scripted.rs"]
mod scripted;

use pictures::{open, reactions};
use posting::{answer_post, refused};
use ratatui::crossterm::event::{
    Event as Term, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use scripted::Scripted;
use slakio_core::backend::{Command, FailKind, Request};
use slakio_core::i18n::{I18n, Label, Lang};
use slakio_tui::app::query::PaneKind;
use slakio_tui::keymap::{Ctx, parse_keys};
use std::time::Duration;

/// What the status line says of a write dropped.
const DROPPED: &str = "Looked like a paste: not sent";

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
    s.d.now += LATER;
    s
}

/// [`reading`], the composer written in.
fn writing() -> Scripted {
    let mut s = reading();
    s.keys("i");
    assert!(s.d.app.typing_text(), "in the composer");
    s.d.screen();
    s.d.now += LATER;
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
    // The warning that it was refused gone: it outweighs a notice.
    s.d.now += Duration::from_secs(10);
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

/// Each of `reads` read on its own, `gap` ms apart.
fn read_apart(s: &mut Scripted, reads: Vec<Vec<Term>>, gap: u64) {
    for read in reads {
        s.d.now += Duration::from_millis(gap);
        read_together(s, read);
    }
}

/// One event a read.
fn one_by_one(events: Vec<Term>) -> Vec<Vec<Term>> {
    events.into_iter().map(|ev| vec![ev]).collect()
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

/// The pointer moving over the messages.
fn moved() -> MouseEvent {
    MouseEvent { kind: MouseEventKind::Moved, column: 60, row: 8, modifiers: KeyModifiers::NONE }
}

/// A cell of message `i` of the conversation, as drawn.
fn message_at(s: &Scripted, i: usize) -> (u16, u16) {
    let rows = s.d.pane(PaneKind::Conversation).expect("a pane").drawn_rows();
    (60, rows.into_iter().find(|r| r.0 == i).expect("the message drawn").1)
}

type Start = fn() -> Scripted;

/// What a short paste brings: what it does first, then the keys that would write.
fn short_pastes() -> Vec<(&'static str, Start, Vec<Term>, &'static str)> {
    let s = writing();
    let (first, hello) = (message_at(&s, 0), message_at(&s, 1));
    vec![
        ("out of the composer by a click", writing as Start, click(MouseButton::Left, first), "m 1"),
        ("the menu by a click", writing, click(MouseButton::Right, hello), "1"),
        ("out of the composer by a chord", writing, keys("ctrl+c"), "m 1"),
        ("out of the composer by Esc", writing, keys("esc"), "m 1"),
        ("the menu", reading, keys("m m"), "1"),
        ("the menu of a row not sent", refused_row, keys("m m"), "s"),
        ("the emoji picker", reading, keys("e"), "enter"),
        ("the palette's undo", reacted, keys(": u n"), "enter"),
    ]
}

#[test]
fn a_short_paste_writes_nothing_in_one_read_and_the_same_key_typed_later_does() {
    for (what, start, first, then) in short_pastes() {
        let mut s = start();
        let sent = writes(&s);
        read_together(&mut s, [first, keys(then)].concat());
        assert_eq!(writes(&s), sent, "{what}");
        assert!(s.d.status_line().contains(DROPPED), "{what}: {}", s.d.status_line());
        // Whatever it opened is still there for the key.
        s.d.now += LATER;
        s.keys(then);
        assert_eq!(writes(&s), sent + 1, "{what}: typed later");
    }
}

#[test]
fn a_short_paste_split_over_reads_writes_nothing() {
    for gap in [2, 10] {
        for (what, start, first, then) in short_pastes() {
            let mut s = start();
            let sent = writes(&s);
            read_apart(&mut s, vec![first.clone(), keys(then)], gap);
            assert_eq!(writes(&s), sent, "{what}: two reads, {gap} ms apart");
            let mut s = start();
            read_apart(&mut s, one_by_one([first, keys(then)].concat()), gap);
            assert_eq!(writes(&s), sent, "{what}: a read for each, {gap} ms apart");
        }
        // Longer than the hold after a popup opens, each key right after the one before.
        let mut s = reading();
        read_apart(&mut s, one_by_one([text(":react rocket"), keys("enter")].concat()), gap);
        assert_eq!(writes(&s), 0, "a line, {gap} ms a key");
    }
}

#[test]
fn the_same_keys_typed_fast_by_hand_write() {
    // [`demo::KEY`] apart: 50 ms.
    for (what, start, first, then) in short_pastes() {
        let mut s = start();
        let sent = writes(&s);
        read_apart(&mut s, one_by_one(first), 50);
        s.keys(then);
        assert_eq!(writes(&s), sent + 1, "{what}");
    }
}

#[test]
fn no_key_that_writes_does_in_pasted_input() {
    let cases: &[(&str, Start, &str, &[&str])] = &[
        ("a quick reaction", reading, "m 1", &["f9", "tab shift+tab", "k j k j", "k k k k j"]),
        ("the undo", reacted, "u", &["f9", "tab shift+tab", "k j k j"]),
        ("the undo under m", reacted, "m u", &["f9", "tab shift+tab", "k j k j"]),
        ("a row sent again", refused_row, "m s", &["f9", "tab shift+tab"]),
    ];
    for (what, start, typed, pasted) in cases {
        for before in *pasted {
            let mut s = start();
            let sent = writes(&s);
            read_together(&mut s, keys(&format!("{before} {typed}")));
            assert_eq!(writes(&s), sent, "{what} after {before}");
            // Control: what comes before it leaves the key what to write to.
            let mut s = start();
            s.keys(before);
            s.keys(typed);
            assert_eq!(writes(&s), sent + 1, "{what} after {before}, typed");
        }
        let mut s = start();
        let sent = writes(&s);
        read_together(&mut s, vec![Term::Paste("x".to_string())]);
        s.keys(typed);
        assert_eq!(writes(&s), sent, "{what} right after a bracketed paste");
    }
}

#[test]
fn a_whole_command_pasted_writes_nothing_and_an_enter_typed_then_runs_it() {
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
fn a_long_paste_read_in_pieces_writes_nothing_to_its_end() {
    // A first read that shows it is a paste, then small ones that do not, for 600 ms.
    for gap in [2, 10] {
        let mut s = reading();
        read_together(&mut s, text("kkkk"));
        read_apart(&mut s, vec![keys("m 1 k"); 600 / gap as usize], gap);
        assert_eq!(writes(&s), 0, "{gap} ms apart");
        s.d.now += LATER;
        s.keys("m 1");
        assert_eq!(writes(&s), 1, "typed later");
    }
}

#[test]
fn a_read_packed_with_events_of_any_kind_is_pasted_input() {
    let resize = Term::Resize(120, 40);
    for filler in [keys("ctrl+c").remove(0), Term::FocusGained, resize] {
        let mut s = writing();
        read_together(&mut s, [keys("ctrl+c"), vec![filler.clone(); 30]].concat());
        // Past the hold of a key that left the composer: the read itself shows the paste.
        s.d.now += Duration::from_millis(100);
        read_together(&mut s, keys("m 1"));
        assert_eq!(writes(&s), 0, "{filler:?}");
        s.d.now += LATER;
        read_together(&mut s, keys("m 1"));
        assert_eq!(writes(&s), 1, "{filler:?}: typed later");
    }
}

#[test]
fn typing_on_after_a_lag_writes() {
    // The first letters of a command read together after a lag, the rest typed on.
    for gap in [30, 80, 120, 180] {
        let mut s = reading();
        s.keys(":");
        s.d.now += LATER;
        read_together(&mut s, text("reac"));
        read_apart(&mut s, one_by_one([text("t rocket"), keys("enter")].concat()), gap);
        assert_eq!(writes(&s), 1, "{gap} ms a key");
    }
    // A key held through a lag, at two repeat rates, then a reaction.
    for gap in [15, 30] {
        let mut s = reading();
        read_together(&mut s, keys("k k k k k k"));
        read_apart(&mut s, vec![keys("k"); 40], gap);
        read_apart(&mut s, one_by_one(keys("m 1")), 30);
        assert_eq!(writes(&s), 1, "held, {gap} ms a key");
    }
    // A paste, then the pointer moving on.
    let mut s = reading();
    read_together(&mut s, vec![Term::Paste("x".to_string())]);
    read_apart(&mut s, vec![vec![Term::Mouse(moved())]; 50], 100);
    read_apart(&mut s, one_by_one(keys("m 1")), 50);
    assert_eq!(writes(&s), 1, "after the pointer moved for 5 s");
}

#[test]
fn a_write_dropped_is_said_once_and_the_undo_still_works() {
    // Pasted keys that write nothing say nothing: the words of the last reaction stay.
    let mut s = reacted();
    read_together(&mut s, keys("k k k k"));
    assert!(s.d.status_line().contains("u undo"), "{}", s.d.status_line());
    // A reaction dropped replaces them.
    s.d.now += LATER;
    read_together(&mut s, keys("k k k k m 2"));
    assert_eq!(writes(&s), 1);
    let line = s.d.status_line();
    assert!(line.contains(DROPPED) && !line.contains("u undo"), "{line}");
    // The undo of the reaction before it is still there for `u`.
    s.d.now += LATER;
    s.keys("u");
    assert_eq!(writes(&s), 2, "u after another key was dropped");
    // An undo dropped: pressed again, it undoes, once.
    let mut s = reacted();
    read_together(&mut s, keys("f9 u"));
    assert_eq!(writes(&s), 1);
    assert!(s.d.status_line().contains(DROPPED), "{}", s.d.status_line());
    s.d.now += LATER;
    s.keys("u");
    assert_eq!(writes(&s), 2, "pressed again");
    answer_all(&mut s);
    // Long after the reaction it does not, whatever was dropped meanwhile.
    let mut s = reacted();
    read_together(&mut s, keys("f9 u"));
    s.d.now += Duration::from_secs(12);
    read_together(&mut s, keys("f9 m 2"));
    s.d.now += LATER;
    s.keys("u");
    assert_eq!(writes(&s), 1, "too late");
}

#[test]
fn the_menus_emoji_picker_opens_from_keys_read_together_and_picks_nothing_then() {
    let mut s = reading();
    read_together(&mut s, keys("m m e enter"));
    assert_eq!(s.d.app.key_context(), Ctx::EmojiPick, "it only opens");
    assert_eq!(writes(&s), 0);
    s.d.now += LATER;
    s.keys("enter");
    assert_eq!(writes(&s), 1);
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
    read_together(&mut s, [vec![Term::Mouse(moved()); 3], keys("m 1")].concat());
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

/// `key` held: its first press, then repeats every 30 ms from 500 ms on, for 0.6 s, the backend
/// answering at once.
fn hold(s: &mut Scripted, key: &str) {
    for k in 0..20 {
        s.d.now += Duration::from_millis(if k == 1 { 500 } else { 30 });
        read_together(s, keys(key));
        answer_all(s);
    }
}

#[test]
fn a_key_that_writes_held_down_writes_once() {
    // What is open before, the keys before the one held, and that one.
    let cases: &[(&str, Start, &str, &str)] = &[
        ("the undo", reacted, "", "u"),
        ("the undo under m", reacted, "m", "u"),
        ("the undo as a jamo", reacted, "", "\u{3155}"),
        ("a quick reaction", reading, "m", "1"),
        ("the menu's quick reaction", reading, "m m", "1"),
        ("a row sent again", refused_row, "m", "s"),
        ("the menu's send again", refused_row, "m m", "s"),
        ("the picker", reading, "e", "enter"),
        ("a command", reading, ": r e a c t space r o c k e t", "enter"),
        ("the undo command", reacted, ": u n d o", "enter"),
    ];
    for (what, start, before, held) in cases {
        let mut s = start();
        let sent = writes(&s);
        if !before.is_empty() {
            s.keys(before);
        }
        hold(&mut s, held);
        assert_eq!(writes(&s), sent + 1, "{what}");
        assert_eq!(s.d.app.open_panes().len(), 1, "{what}: nor does it do anything else");
    }
    // Held from before the reaction is answered: one undo.
    let mut s = reading();
    s.keys("m 1");
    s.keys("u");
    hold(&mut s, "u");
    assert_eq!(writes(&s), 2, "the reaction and its undo");
    // Let go and pressed again later, it is a press of its own.
    s.d.now += Duration::from_secs(1);
    s.keys("u");
    assert_eq!(writes(&s), 3, "pressed again");
}

#[test]
fn the_same_key_after_another_is_a_press_of_its_own() {
    // One message after another, typed fast: the same reaction on each.
    let mut s = reading();
    s.keys("m 1 k m 1");
    assert_eq!(writes(&s), 2, "m1 on two messages");
    let mut s = reading();
    s.keys("m 1");
    answer_all(&mut s);
    s.keys("k m 1 j");
    assert_eq!(writes(&s), 2, "answered meanwhile");
    // `u`, another key, `u`: each undoes the last one.
    let mut s = reacted();
    s.keys("u");
    answer_all(&mut s);
    s.keys("f9 u");
    assert_eq!(writes(&s), 3, "u, another key, u");
    // The menu and the picker, one message after another.
    let mut s = reading();
    s.keys("m m 1 k m m 1");
    assert_eq!(writes(&s), 2, "the menu's key on two messages");
    let mut s = reading();
    s.keys("e enter k e enter");
    assert_eq!(writes(&s), 2, "the picker on two messages");
}

#[test]
fn a_click_by_hand_lets_the_key_that_wrote_write_again_and_a_pasted_one_does_not() {
    // `u`, a click on a message, `u`, all well within the time a key counts as held.
    let mut s = reacted();
    s.keys("u");
    answer_all(&mut s);
    let at = message_at(&s, 1);
    read_apart(&mut s, one_by_one(click(MouseButton::Left, at)), 80);
    s.keys("u");
    assert_eq!(writes(&s), 3, "by hand");
    // A paste, the pointer moving on past its 200 ms, then the buttons alone: a hand's or not,
    // the key is still held.
    let mut s = reacted();
    s.keys("u");
    answer_all(&mut s);
    let at = message_at(&s, 1);
    read_apart(&mut s, vec![vec![Term::Paste("x".to_string())]], 10);
    read_apart(&mut s, vec![vec![Term::Mouse(moved())]; 6], 50);
    read_apart(&mut s, one_by_one(click(MouseButton::Left, at)), 50);
    s.keys("u");
    assert_eq!(writes(&s), 2, "after a paste");
    // Nor does a click read in one piece with pasted input.
    let mut s = reacted();
    s.keys("u");
    answer_all(&mut s);
    let at = message_at(&s, 1);
    read_apart(&mut s, vec![[vec![Term::Mouse(moved()); 20], click(MouseButton::Left, at)].concat()], 10);
    s.d.now += Duration::from_millis(300);
    s.keys("u");
    assert_eq!(writes(&s), 2, "in a packed read");
}

#[test]
fn the_words_of_a_dropped_write_fit_at_80_columns() {
    for lang in [Lang::En, Lang::Ko] {
        // Those of a click are no longer.
        let i18n = I18n::new(lang);
        let cells = |l| slakio_tui::text::width(&i18n.label(l).to_string());
        assert!(cells(Label::WritePastedClick) <= cells(Label::WritePasted), "{lang:?}");
        // The keyboard in the messages, in VISUAL, with a popup open and with the palette open.
        for (place, opens) in [("messages", ""), ("visual", "V"), ("picker", "e"), ("menu", "m m"), ("palette", ":")] {
            let mut s = reading();
            s.d.app.i18n = I18n::new(lang);
            s.d.app.resize(80, 24);
            let whole = s.d.app.i18n.label(Label::WritePasted).to_string();
            read_together(&mut s, keys("f9 m 1"));
            if !opens.is_empty() {
                s.keys(opens);
            }
            // As drawn: a wide character's second cell is blank.
            let line: String = s.d.status_line().split_whitespace().collect();
            let want: String = whole.split_whitespace().collect();
            assert!(line.contains(&want), "{lang:?}, {place}: {}", s.d.status_line());
        }
        let mut s = writing();
        s.d.app.i18n = I18n::new(lang);
        s.d.app.resize(80, 24);
        let whole = s.d.app.i18n.label(Label::WritePasted).to_string();
        read_together(&mut s, keys("esc m 1"));
        s.keys("i");
        let line: String = s.d.status_line().split_whitespace().collect();
        assert!(line.contains(&whole.split_whitespace().collect::<String>()), "{lang:?}, composer: {line}");
    }
}
