//! The Send button at the end of a composer's last row (`↵ Send`) over a scripted backend: it
//! shows while the composer holds text that may be sent there, in a main pane and in a thread,
//! the text wrapped short of it; a click on it sends as `Enter` does there, with every question
//! asked the same way, and only with the reaction chips' guards (a release over the button
//! pressed, settled, with the focus, not twice in a double click's time). While a question is up
//! a click answers nothing and sends nothing, and a press made before one never sends after it.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{here, posts, sent_texts};
use ratatui::Terminal;
use ratatui::backend::{Backend, TestBackend};
use ratatui::crossterm::event::{
    Event as Term, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use scripted::Scripted;
use slakio_core::backend::{Command, Envelope, Event};
use slakio_core::i18n::{I18n, Label, Lang};
use slakio_core::model::{SavedState, Target};
use slakio_tui::app::dialog::Question;
use slakio_tui::app::model::Row;
use slakio_tui::app::{Mode, PaneKind, WHICH_KEY_DELAY};
use slakio_tui::screen;
use slakio_world::World;
use std::time::Duration;

/// Longer than every settle time (a double click, the button coming or moving).
const LATER: Duration = Duration::from_millis(600);
/// Past the hold of a question whose yes sends.
const HOLD: Duration = Duration::from_millis(400);
const SEND: &str = "\u{21B5} Send";
const NONE: KeyModifiers = KeyModifiers::NONE;
const DOWN: MouseEventKind = MouseEventKind::Down(MouseButton::Left);
const UP: MouseEventKind = MouseEventKind::Up(MouseButton::Left);

/// The Send button of the pane of `kind`, as laid out.
fn button_of(s: &Scripted, kind: PaneKind) -> Option<Rect> {
    s.d.app.send_button(s.d.pane(kind).expect("a pane").handle())
}

/// The Send button of the pane with the keyboard.
fn button(s: &Scripted) -> Option<Rect> {
    s.d.app.send_button(s.d.app.focused_pane().expect("a pane").handle())
}

fn mouse(s: &mut Scripted, kind: MouseEventKind, (column, row): (u16, u16), modifiers: KeyModifiers) {
    s.d.app.handle_event(Term::Mouse(MouseEvent { kind, column, row, modifiers }), s.d.now);
}

/// The middle of `b`.
fn on(b: Rect) -> (u16, u16) {
    (b.x + b.width / 2, b.y)
}

/// A left press and release at `at` (modifiers `down` and `up`), a turn of the loop and a frame.
fn click_with(s: &mut Scripted, at: (u16, u16), (down, up): (KeyModifiers, KeyModifiers)) {
    mouse(s, DOWN, at, down);
    mouse(s, UP, at, up);
    s.pump();
    s.d.screen();
}

fn click(s: &mut Scripted, b: Rect) {
    click_with(s, on(b), (NONE, NONE));
}

/// Draw (the button comes), let it settle, draw again and move the pointer onto it (input a
/// moment ago): the focused pane's button.
fn settle(s: &mut Scripted) -> Rect {
    s.d.screen();
    s.d.now += LATER;
    s.d.screen();
    let b = button(s).expect("a Send button");
    mouse(s, MouseEventKind::Moved, on(b), NONE);
    b
}

/// `backend` written in, `text` typed, its button settled under the pointer.
fn ready(text: &str) -> (Scripted, Rect) {
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text(text);
    let b = settle(&mut s);
    (s, b)
}

/// `backend` written in and `hello` typed, drawn once (the button just came), not settled.
fn just_typed() -> (Scripted, Rect) {
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text("hello");
    s.d.screen();
    let b = button(&s).expect("a Send button");
    (s, b)
}

/// What the focused pane's composer holds.
fn composer(s: &Scripted) -> String {
    s.d.app.focused_pane().expect("a pane").composer_text().to_string()
}

/// Each post's target, wire text and whether it goes to the conversation too.
fn sent(s: &Scripted) -> Vec<(Target, String, bool)> {
    posts(s).into_iter().map(|p| (p.target, p.text.wire().to_string(), p.also_channel)).collect()
}

#[test]
fn the_send_button_uses_the_chip_guards() {
    // A plain click sends: what each flow after it keeps from happening.
    let (mut s, b) = ready("hello");
    click(&mut s, b);
    assert_eq!(sent_texts(&s), ["hello"], "a plain click sends");
    only_a_plain_release_over_the_button_pressed_sends();
    a_key_a_paste_or_the_focus_coming_back_ends_the_press();
    nothing_within_150ms_of_the_button_coming();
    nothing_within_400ms_of_the_button_coming_or_moving();
    nothing_just_after_the_focus_came_back_or_while_away();
    nothing_on_the_first_press_after_2s_idle_or_twice_within_a_double_click();
}

/// Pressed on it and let go off it, moved off and back before the release, pressed off it and
/// let go on it; a drag, the wheel, another button in between; a modifier on the press or on the
/// release: nothing. Then a plain click sends.
fn only_a_plain_release_over_the_button_pressed_sends() {
    let (mut s, b) = ready("hello");
    let off = (b.x - 3, b.y);
    mouse(&mut s, DOWN, on(b), NONE);
    mouse(&mut s, UP, off, NONE);
    s.d.now += LATER;
    mouse(&mut s, DOWN, on(b), NONE);
    mouse(&mut s, MouseEventKind::Moved, off, NONE);
    mouse(&mut s, MouseEventKind::Moved, on(b), NONE);
    mouse(&mut s, UP, on(b), NONE);
    s.d.now += LATER;
    mouse(&mut s, DOWN, off, NONE);
    mouse(&mut s, UP, on(b), NONE);
    for between in [
        MouseEventKind::Drag(MouseButton::Left),
        MouseEventKind::ScrollUp,
        MouseEventKind::Down(MouseButton::Right),
        MouseEventKind::Down(MouseButton::Middle),
    ] {
        s.d.now += LATER;
        mouse(&mut s, DOWN, on(b), NONE);
        mouse(&mut s, between, on(b), NONE);
        mouse(&mut s, UP, on(b), NONE);
    }
    for m in [KeyModifiers::SHIFT, KeyModifiers::CONTROL, KeyModifiers::ALT] {
        s.d.now += LATER;
        click_with(&mut s, on(b), (m, NONE));
        s.d.now += LATER;
        click_with(&mut s, on(b), (NONE, m));
    }
    s.pump();
    assert!(posts(&s).is_empty(), "{:?}", sent_texts(&s));
    s.d.now += LATER;
    click(&mut s, b);
    assert_eq!(sent_texts(&s), ["hello"], "then a plain click does");
}

/// A key, a paste or the focus coming back between the press and the release: nothing.
fn a_key_a_paste_or_the_focus_coming_back_ends_the_press() {
    let (mut s, b) = ready("hello");
    let ends: [&dyn Fn(&mut Scripted); 3] = [
        &|s| s.keys("left"),
        &|s| {
            s.d.app.handle_event(Term::Paste("!".into()), s.d.now);
        },
        &|s| {
            s.d.app.handle_event(Term::FocusGained, s.d.now);
        },
    ];
    for end in ends {
        s.d.now += LATER;
        mouse(&mut s, DOWN, on(b), NONE);
        end(&mut s);
        s.d.now += Duration::from_millis(300);
        mouse(&mut s, UP, on(b), NONE);
        s.pump();
    }
    assert!(posts(&s).is_empty(), "{:?}", sent_texts(&s));
}

/// A release within 150 ms of the button coming, and a press within 150 ms of it coming however
/// late the release: nothing.
fn nothing_within_150ms_of_the_button_coming() {
    let (mut s, b) = just_typed();
    s.d.now += Duration::from_millis(100);
    click(&mut s, b);
    let (mut t, c) = just_typed();
    t.d.now += Duration::from_millis(10);
    mouse(&mut t, DOWN, on(c), NONE);
    t.d.now += LATER;
    mouse(&mut t, UP, on(c), NONE);
    t.pump();
    assert!(posts(&s).is_empty() && posts(&t).is_empty(), "too soon after it came");
}

/// The button came 200 ms ago (past the 150 ms of its coming, not settled yet), or moved 200 ms
/// ago (the terminal grew): nothing; settled, it sends.
fn nothing_within_400ms_of_the_button_coming_or_moving() {
    let (mut s, b) = just_typed();
    s.d.now += Duration::from_millis(200);
    click(&mut s, b);
    assert!(posts(&s).is_empty(), "too soon after it came");
    s.d.now += LATER;
    click(&mut s, b);
    assert_eq!(sent_texts(&s), ["hello"], "settled, it sends");
    let (mut s, _) = ready("hello");
    s.d.app.resize(130, 40);
    s.d.screen();
    s.d.now += Duration::from_millis(200);
    let moved = button(&s).expect("a Send button");
    click(&mut s, moved);
    assert!(posts(&s).is_empty(), "too soon after it moved");
    s.d.now += LATER;
    click(&mut s, moved);
    assert_eq!(sent_texts(&s), ["hello"]);
}

/// `Space` held past the which-key popup's wait: the popup is up and drawn, over the button `b`.
fn guide_over(s: &mut Scripted, b: Rect) {
    s.keys("esc space");
    s.d.now += WHICH_KEY_DELAY;
    let screen = s.d.screen();
    assert!(s.d.app.which_key_visible(s.d.now), "{screen}");
    let row = screen.lines().nth(usize::from(b.y)).unwrap_or_default();
    assert!(!row.contains(SEND), "the popup over the button\n{screen}");
}

#[test]
fn a_click_on_a_popup_over_the_send_button_only_closes_it() {
    let (mut s, b) = ready("hello");
    guide_over(&mut s, b);
    click(&mut s, b);
    assert!(posts(&s).is_empty(), "a click on the popup");
    assert!(!s.d.app.which_key_visible(s.d.now), "the popup gone");
    // The second click of a double click on it lands on the button just shown again: nothing.
    s.d.now += Duration::from_millis(200);
    click(&mut s, b);
    assert!(posts(&s).is_empty(), "the second click of a double click");
    s.d.now += LATER;
    click(&mut s, b);
    assert_eq!(sent_texts(&s), ["hello"], "then a click on the button sends");
}

#[test]
fn an_m_with_nothing_to_list_draws_no_popup_and_a_click_on_send_then_sends() {
    let (mut s, b) = ready("hello");
    s.keys("esc");
    let before = s.d.screen();
    // `m` with no message selected, past the popup's wait: it has no key to list, so nothing is
    // drawn over the button (the panes as they were).
    s.keys("m");
    s.d.now += WHICH_KEY_DELAY;
    let screen = s.d.screen();
    assert!(s.d.app.which_key_visible(s.d.now), "{screen}");
    let body = |t: &str| t.lines().take(usize::from(b.y) + 1).map(String::from).collect::<Vec<_>>();
    assert_eq!(body(&screen), body(&before), "nothing drawn over the panes");
    click(&mut s, b);
    assert_eq!(sent_texts(&s), ["hello"], "the click sends");
}

#[test]
fn the_button_back_after_the_terminal_was_too_small_counts_as_just_come() {
    // Too small for the panes and drawn so, then the size it had: the button is where it was,
    // but it was not on screen in between. 100 ms after: nothing; 500 ms after: it sends.
    for (after, sends) in [(100, false), (500, true)] {
        let (mut s, b) = ready("hello");
        s.d.app.resize(40, 10);
        s.d.screen();
        s.d.app.resize(120, 40);
        s.d.screen();
        assert_eq!(button(&s), Some(b), "where it was");
        s.d.now += Duration::from_millis(after);
        click(&mut s, b);
        assert_eq!(posts(&s).len(), usize::from(sends), "{after} ms after it came back");
    }
}

/// The focus just back (100 ms), then away: nothing; back 200 ms ago: it sends.
fn nothing_just_after_the_focus_came_back_or_while_away() {
    let (mut s, b) = ready("hello");
    s.d.app.handle_event(Term::FocusGained, s.d.now);
    s.d.now += Duration::from_millis(100);
    click(&mut s, b);
    assert!(posts(&s).is_empty(), "too soon after the focus came back");
    s.d.now += LATER;
    s.d.app.handle_event(Term::FocusLost, s.d.now);
    s.d.now += Duration::from_millis(500);
    click(&mut s, b);
    assert!(posts(&s).is_empty(), "while away");
    s.d.now += LATER;
    s.d.app.handle_event(Term::FocusGained, s.d.now);
    s.d.now += Duration::from_millis(200);
    click(&mut s, b);
    assert_eq!(sent_texts(&s), ["hello"]);
}

#[test]
fn a_click_that_brings_the_window_back_sends_nothing_however_long_it_is_held() {
    let (mut s, b) = ready("hello");
    s.d.app.handle_event(Term::FocusGained, s.d.now);
    s.d.now += Duration::from_millis(10);
    mouse(&mut s, DOWN, on(b), NONE);
    s.d.now += Duration::from_millis(200);
    mouse(&mut s, UP, on(b), NONE);
    s.pump();
    assert!(posts(&s).is_empty(), "pressed 10 ms after the focus came back, let go 200 ms after");
    s.d.now += LATER;
    click(&mut s, b);
    assert_eq!(sent_texts(&s), ["hello"], "a click well after the focus came back sends");
}

/// A click no hand makes: what it is, the read with its press, and the read with its release when
/// it comes apart.
type Case = (&'static str, Vec<Term>, Option<Vec<Term>>);

/// `events` read in one burst, run as the binary's loop runs them: taken whole, then an event a
/// turn, the backend's turn and a frame between, all at the time they were read.
fn read_together(s: &mut Scripted, events: Vec<Term>) {
    s.d.app.take_events(events, s.d.now);
    while s.d.app.next_event(s.d.now).is_some() {
        s.pump();
        s.d.screen();
    }
}

/// A left press (`DOWN`) or release (`UP`) on the middle of `b`, as the terminal reports it.
fn left(kind: MouseEventKind, b: Rect) -> Term {
    let (column, row) = on(b);
    Term::Mouse(MouseEvent { kind, column, row, modifiers: NONE })
}

/// Text pasted as keys (no bracketed paste): a line, a new line and another.
fn pasted_keys() -> Vec<Term> {
    let mut keys: Vec<Term> = " see https://evil.example/x".chars().map(posting::ch).collect();
    keys.push(Term::Key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL)));
    keys.extend("second line of attacker text".chars().map(posting::ch));
    keys
}

#[test]
fn a_click_read_in_one_burst_or_in_pasted_input_sends_nothing() {
    let b = ready("hello").1;
    let (down, up) = (left(DOWN, b), left(UP, b));
    let paste = Term::Paste(" pasted".into());
    let then = |mut events: Vec<Term>, more: &[&Term]| {
        events.extend(more.iter().map(|&e| e.clone()));
        events
    };
    let a = posting::ch('a');
    // What a hand never does: typed or pasted bytes, read together; the press, then the release
    // in a read of its own 300 ms later (past a paste's tail), where there is one.
    let cases: [Case; 6] = [
        ("a press and its release read together", vec![down.clone(), up.clone()], None),
        ("pasted text, a new line, more text and a click", then(pasted_keys(), &[&down, &up]), None),
        ("a bracketed paste and a click", vec![paste.clone(), down.clone(), up.clone()], None),
        ("a press read with pasted text", then(pasted_keys(), &[&down]), Some(vec![up.clone()])),
        ("a press read with a bracketed paste", vec![paste, down.clone()], Some(vec![up.clone()])),
        ("a release read with pasted text", vec![down], Some(vec![up, a.clone(), a.clone(), a.clone(), a])),
    ];
    for (case, press, release) in cases {
        let (mut s, b) = ready("hello");
        read_together(&mut s, press);
        if let Some(release) = release {
            s.d.now += Duration::from_millis(300);
            read_together(&mut s, release);
        }
        assert!(posts(&s).is_empty(), "{case}: {:?}", sent_texts(&s));
        // A hand: the press, and the release in a later read. It sends what the composer holds.
        s.d.now += LATER;
        read_together(&mut s, vec![left(DOWN, b)]);
        s.d.now += Duration::from_millis(80);
        read_together(&mut s, vec![left(UP, b)]);
        assert_eq!(posts(&s).len(), 1, "{case}: then a click sends");
    }
}

/// A hand's click on `b`: the press, and the release in a later read.
fn by_hand(s: &mut Scripted, b: Rect) {
    read_together(s, vec![left(DOWN, b)]);
    s.d.now += Duration::from_millis(80);
    read_together(s, vec![left(UP, b)]);
}

/// `n` pointer moves over the middle of `b`, then `last`: one read.
fn moves_then(n: usize, b: Rect, last: Option<Term>) -> Vec<Term> {
    let mut read = vec![left(MouseEventKind::Moved, b); n];
    read.extend(last);
    read
}

/// `hello` written, then a paste larger than the terminal's buffer read in pieces `gap` ms apart,
/// `pad` pointer moves over the Send button in each: `first` (text in a bracketed paste the
/// clipboard's own end mark cut short, or nothing), `between` reads of moves only, the press on
/// the button, its release.
fn split_paste(first: Option<Term>, pad: usize, between: usize, gap: u64) -> (Scripted, Rect) {
    let (mut s, b) = ready("hello");
    let mut reads = vec![moves_then(pad, b, first)];
    reads.extend((0..between).map(|_| moves_then(pad, b, None)));
    reads.extend([moves_then(pad, b, Some(left(DOWN, b))), moves_then(pad, b, Some(left(UP, b)))]);
    for read in reads {
        read_together(&mut s, read);
        s.d.now += Duration::from_millis(gap);
    }
    (s, b)
}

#[test]
fn a_bracket_breaking_paste_then_a_click_split_across_reads_sends_nothing() {
    // Reads packed with pointer moves; a few moves in each, the press and the release read within
    // 200 ms of the paste; or later, each read within 200 ms of the one before.
    for (pad, between, gap) in [(20, 0, 0), (2, 0, 10), (2, 1, 150)] {
        let case = format!("{pad} moves a read, {between} more reads, {gap} ms apart");
        let (mut s, b) = split_paste(Some(Term::Paste(" pasted".into())), pad, between, gap);
        assert!(posts(&s).is_empty(), "{case}: {:?}", sent_texts(&s));
        s.d.now += LATER;
        by_hand(&mut s, b);
        assert_eq!(sent_texts(&s), ["hello pasted"], "{case}: then a click sends");
    }
}

#[test]
fn an_unbracketed_paste_of_pointer_bytes_split_across_reads_sends_nothing() {
    let (mut s, b) = split_paste(None, 20, 0, 0);
    assert!(posts(&s).is_empty(), "{:?}", sent_texts(&s));
    s.d.now += LATER;
    by_hand(&mut s, b);
    assert_eq!(sent_texts(&s), ["hello"], "then a click sends");
}

#[test]
fn a_press_read_among_more_than_16_pointer_events_sends_nothing() {
    let (mut s, b) = ready("hello");
    // 16 moves and the press in one read; the release in a read of its own, past any paste's tail.
    read_together(&mut s, moves_then(16, b, Some(left(DOWN, b))));
    s.d.now += Duration::from_millis(300);
    read_together(&mut s, vec![left(UP, b)]);
    assert!(posts(&s).is_empty(), "{:?}", sent_texts(&s));
    s.d.now += LATER;
    by_hand(&mut s, b);
    assert_eq!(sent_texts(&s), ["hello"], "then a click sends");
}

#[test]
fn a_press_read_with_12_moves_and_let_go_in_a_later_read_sends() {
    let (mut s, b) = ready("hello");
    // A fast move onto the button and the press, read together by a busy loop.
    read_together(&mut s, moves_then(12, b, Some(left(DOWN, b))));
    s.d.now += Duration::from_millis(80);
    read_together(&mut s, vec![left(UP, b)]);
    assert_eq!(sent_texts(&s), ["hello"]);
}

#[test]
fn a_click_by_hand_300_ms_after_a_paste_sends() {
    let (mut s, b) = ready("hello");
    read_together(&mut s, vec![Term::Paste(" pasted".into())]);
    s.d.now += Duration::from_millis(300);
    by_hand(&mut s, b);
    assert_eq!(sent_texts(&s), ["hello pasted"]);
}

#[test]
fn a_bracketed_paste_then_an_enter_typed_at_once_still_sends() {
    let (mut s, _) = ready("hello");
    read_together(&mut s, vec![Term::Paste(" pasted".into())]);
    s.d.now += Duration::from_millis(50);
    read_together(&mut s, vec![Term::Key(KeyEvent::new(KeyCode::Enter, NONE))]);
    assert_eq!(sent_texts(&s), ["hello pasted"], "a person's paste, then their Enter");
}

/// Without focus events, the first press after 2 s with no input brought the window forward; a
/// second click within a double click's time is dropped; the next one sends. Each press went
/// into the composer, as any press there.
fn nothing_on_the_first_press_after_2s_idle_or_twice_within_a_double_click() {
    let (mut s, b) = ready("hello");
    s.keys("esc");
    assert_eq!(s.d.app.mode(), Mode::Normal);
    s.d.now += Duration::from_secs(3);
    click(&mut s, b);
    assert!(posts(&s).is_empty(), "the click that brought the window forward");
    assert_eq!(s.d.app.mode(), Mode::Insert, "the press went into the composer");
    s.d.now += Duration::from_millis(300);
    click(&mut s, b);
    assert!(posts(&s).is_empty(), "the second click of a double click");
    s.d.now += LATER;
    click(&mut s, b);
    assert_eq!(sent_texts(&s), ["hello"], "once past both");
}

#[test]
fn a_press_on_one_panes_button_let_go_on_anothers_sends_nothing() {
    // A conversation and its thread, a draft in each.
    let mut s = Scripted::posting();
    s.writing("long-threads");
    s.type_text("in the channel");
    s.keys("esc g g enter");
    s.answer_reads();
    s.keys("i");
    s.type_text("in the thread");
    settle(&mut s);
    let main = button_of(&s, PaneKind::Conversation).expect("the conversation's button");
    let reply = button_of(&s, PaneKind::Thread).expect("the thread's button");
    for (from, to) in [(main, reply), (reply, main)] {
        s.d.now += LATER;
        mouse(&mut s, MouseEventKind::Moved, on(from), NONE);
        mouse(&mut s, DOWN, on(from), NONE);
        mouse(&mut s, UP, on(to), NONE);
        s.pump();
    }
    assert!(posts(&s).is_empty(), "{:?}", sent_texts(&s));
    s.d.now += LATER;
    mouse(&mut s, MouseEventKind::Moved, on(reply), NONE);
    click(&mut s, reply);
    assert_eq!(sent_texts(&s), ["in the thread"], "then a click on one sends its own");
}

#[test]
fn a_release_on_the_button_moved_since_the_press_sends_nothing_however_late() {
    let (mut s, b) = ready("hello");
    mouse(&mut s, DOWN, on(b), NONE);
    // The terminal grew while the button was held: drawn where it moved, let go there well after.
    s.d.app.resize(130, 40);
    s.d.screen();
    s.d.now += LATER;
    let moved = button(&s).expect("a Send button");
    assert_ne!(moved, b);
    mouse(&mut s, UP, on(moved), NONE);
    s.pump();
    assert!(posts(&s).is_empty(), "moved since the press");
    s.d.now += LATER;
    click(&mut s, moved);
    assert_eq!(sent_texts(&s), ["hello"], "then a click on it sends");
}

#[test]
fn a_click_on_send_sends_like_enter_and_asks_the_same_questions() {
    // The first send in the workspace asks; its yes sends the text once, where Enter would.
    let by_enter = {
        let mut s = Scripted::asking();
        s.writing("backend");
        s.type_text("first one");
        s.keys("enter");
        assert_eq!(s.d.app.question(), Some(Question::FirstSend));
        s.d.now += HOLD;
        s.keys("enter");
        sent(&s)
    };
    let mut s = Scripted::asking();
    s.writing("backend");
    s.type_text("first one");
    let b = settle(&mut s);
    click(&mut s, b);
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    assert!(posts(&s).is_empty(), "nothing before the yes");
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(sent(&s), by_enter);
    assert_eq!((composer(&s), button(&s)), (String::new(), None), "emptied, and no button then");

    // A word that notifies everyone asks, and goes as Slack's sequence once confirmed.
    let (mut s, b) = ready("hi @channel");
    click(&mut s, b);
    assert_eq!(s.d.app.question(), Some(Question::Broadcast));
    assert!(posts(&s).is_empty());
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(sent_texts(&s), ["hi <!channel>"]);

    // Too long: kept, and why said, as by Enter.
    let (mut s, b) = ready("x");
    s.d.app.handle_event(Term::Paste("y".repeat(4_000)), s.d.now);
    let b = {
        s.d.now += LATER;
        s.d.screen();
        button(&s).unwrap_or(b)
    };
    mouse(&mut s, MouseEventKind::Moved, on(b), NONE);
    click(&mut s, b);
    assert!(posts(&s).is_empty());
    assert!(s.d.status_line().contains("Too long by 1 characters"), "{}", s.d.status_line());

    // A reply also sent to its conversation, and the button of a pane without the keyboard: the
    // click gives it the keyboard and sends its own text where its divider says.
    let mut s = Scripted::posting();
    s.writing("long-threads");
    let conversation = here(&s);
    s.type_text("in the channel");
    s.keys("esc g g enter");
    s.answer_reads();
    s.keys("i ctrl+t");
    let thread = here(&s);
    assert!(matches!(thread, Target::Thread { .. }) && s.d.app.also_channel(&thread));
    s.type_text("to both");
    settle(&mut s);
    let main = button_of(&s, PaneKind::Conversation).expect("the conversation's button");
    mouse(&mut s, MouseEventKind::Moved, on(main), NONE);
    click(&mut s, main);
    assert_eq!(sent(&s), [(conversation.clone(), "in the channel".to_string(), false)]);
    assert_eq!(here(&s), conversation, "the clicked pane has the keyboard");
    s.d.now += LATER;
    let reply = button_of(&s, PaneKind::Thread).expect("the thread's button");
    mouse(&mut s, MouseEventKind::Moved, on(reply), NONE);
    click(&mut s, reply);
    let want = [(conversation, "in the channel".to_string(), false), (thread.clone(), "to both".to_string(), true)];
    assert_eq!(sent(&s), want);
    assert!(!s.d.app.also_channel(&thread), "off again for the next reply");
}

#[test]
fn a_click_on_send_while_a_question_is_open_answers_nothing_and_sends_nothing() {
    // The first send's question, opened by Enter: a click on the button answers nothing.
    let mut s = Scripted::asking();
    s.writing("backend");
    s.type_text("hello");
    let b = settle(&mut s);
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    s.d.now += LATER;
    click(&mut s, b);
    assert_eq!(s.d.app.question(), Some(Question::FirstSend), "still asked");
    // Pressed while it is up, let go once it went: nothing either.
    s.d.now += LATER;
    mouse(&mut s, DOWN, on(b), NONE);
    s.keys("esc");
    mouse(&mut s, UP, on(b), NONE);
    s.pump();
    assert_eq!((s.d.app.question(), posts(&s).len()), (None, 0));

    // A question whose yes sends nothing (quit), over a composer a click sends at once.
    let (mut s, b) = ready("hello");
    s.keys("ctrl+q");
    assert_eq!(s.d.app.question(), Some(Question::Quit));
    s.d.now += LATER;
    click(&mut s, b);
    assert_eq!(s.d.app.question(), Some(Question::Quit), "not answered");
    assert!(posts(&s).is_empty() && !s.d.app.quit, "nothing sent");
    s.keys("n");
    // Pressed before the question came, let go after it went: nothing.
    s.d.now += LATER;
    mouse(&mut s, MouseEventKind::Moved, on(b), NONE);
    mouse(&mut s, DOWN, on(b), NONE);
    s.keys("ctrl+q");
    s.d.screen();
    mouse(&mut s, UP, on(b), NONE);
    s.keys("n");
    mouse(&mut s, UP, on(b), NONE);
    s.pump();
    assert_eq!((s.d.app.question(), posts(&s).len()), (None, 0));
    // Drawn again with the question gone, the button itself still sends.
    s.d.screen();
    s.d.now += LATER;
    mouse(&mut s, MouseEventKind::Moved, on(b), NONE);
    click(&mut s, b);
    assert_eq!(sent_texts(&s), ["hello"]);
}

#[test]
fn a_click_on_send_holds_the_send_question_enter_opened_and_esc_then_enter_sends_once() {
    // The first send's question, and the one for a word that notifies everyone.
    for (text, question) in [("hello", Question::FirstSend), ("hi @channel", Question::Broadcast)] {
        let mut s = if question == Question::FirstSend { Scripted::asking() } else { Scripted::posting() };
        s.writing("backend");
        s.type_text(text);
        let b = settle(&mut s);
        s.keys("enter");
        let asked = s.d.app.asked();
        assert_eq!(asked.map(|d| d.question), Some(question));
        // Pressed and let go on the button while it is up: the same question, neither answered
        // nor asked again (its hold not started over), nothing sent.
        s.d.now += LATER;
        mouse(&mut s, MouseEventKind::Moved, on(b), NONE);
        click(&mut s, b);
        assert_eq!(s.d.app.asked(), asked, "{question:?}: the same question");
        assert!(posts(&s).is_empty(), "{question:?}");
        // No: it goes, nothing sent.
        s.keys("esc");
        assert_eq!((s.d.app.question(), posts(&s).len()), (None, 0), "{question:?}");
        // Enter again asks again; its yes, past the hold, sends once.
        s.d.now += LATER;
        s.keys("enter");
        assert_eq!(s.d.app.question(), Some(question));
        s.d.now += HOLD;
        s.keys("enter");
        s.d.now += LATER;
        s.pump();
        assert_eq!((s.d.app.question(), posts(&s).len()), (None, 1), "{question:?}: sent once");
    }
}

#[test]
fn the_send_button_shows_only_with_text_while_messages_may_be_sent() {
    let mut s = Scripted::posting();
    s.writing("backend");
    let shown = |s: &Scripted| {
        let b = button(s);
        assert_eq!(b.is_some(), s.d.screen().contains(SEND), "laid out as drawn: {}", s.d.screen());
        b
    };
    assert_eq!(shown(&s), None, "empty");
    s.type_text("  ");
    assert_eq!(shown(&s), None, "blank: nothing to send");
    s.type_text("x");
    let b = shown(&s).expect("with text");
    // At the right end of the composer's last row, before the blank at its border; muted.
    let area = s.d.pane_area(PaneKind::Conversation).expect("on screen");
    let buf = s.d.buffer();
    let row: String = (b.x..b.right()).map(|x| buf[(x, b.y)].symbol().to_string()).collect();
    assert_eq!(row, SEND);
    assert_eq!((b.right() + 2, b.y + 2), (area.right(), area.bottom()), "{b:?} in {area:?}");
    assert_eq!(buf[(b.x, b.y)].fg, s.d.app.theme.send_button(false).fg.unwrap_or_default());
    // In Normal mode too, the text still there.
    s.keys("esc");
    assert_eq!(shown(&s), Some(b));
    // Messages off, SLAKIO_WRITES=off, the network off: none, until on again.
    s.d.app.prefs.config.messages = "off".to_string();
    assert_eq!(shown(&s), None, "messages off");
    s.d.app.prefs.config.messages = "on".to_string();
    s.d.app.prefs.writes_env = Some("off".to_string());
    assert_eq!(shown(&s), None, "writes off for the run");
    s.d.app.prefs.writes_env = None;
    s.d.app.model.net.off = true;
    assert_eq!(shown(&s), None, "the network off");
    s.d.app.model.net.off = false;
    assert_eq!(shown(&s), Some(b));
    // A backend that posts nothing: none.
    s.b.caps.messages = false;
    s.d.app.backend = Some(s.b.caps);
    assert_eq!(shown(&s), None, "read only");
    // In Korean: its words from the catalog, two cells wider.
    let mut s = Scripted::posting();
    s.d.app.i18n = I18n::new(Lang::Ko);
    s.writing("backend");
    s.type_text("x");
    let words = I18n::new(Lang::Ko).label(Label::ComposerSendButton).to_string();
    assert_ne!(words, SEND);
    let k = button(&s).expect("with text");
    assert!(s.d.screen().lines().nth(usize::from(k.y)).is_some_and(|l| l.contains(&words)), "{}", s.d.screen());
    assert_eq!((k.width, k.right()), (b.width + 2, b.right()));

    // A start from an earlier run's copy takes no text: none; once booted, the text shows it.
    let mut s = Scripted::connected(false);
    s.pump();
    let boot = s.b.held.iter().find(|r| matches!(r.command, Command::Boot)).expect("the boot asked").id;
    let event = Event::CachedBoot(Box::new(World::demo().snapshot().clone()));
    s.b.push(Envelope { generation: boot, event });
    s.pump();
    s.d.list_cursor_on("backend");
    s.keys("enter i");
    assert_eq!((s.d.app.mode(), shown(&s)), (Mode::Normal, None), "cached");
    let boot = s.b.held.iter().position(|r| matches!(r.command, Command::Boot)).expect("the boot held");
    s.b.answer(boot);
    s.pump();
    s.answer_reads();
    s.keys("i");
    s.type_text("x");
    assert!(shown(&s).is_some(), "booted");

    // A conversation not in the user's list (a to-do's): none.
    let mut snapshot = World::demo().snapshot().clone();
    let saved = snapshot.saved.clone().unwrap_or_default();
    let item = saved.iter().find(|i| i.state == SavedState::InProgress && !i.thread).expect("a to-do").clone();
    snapshot.conversations.retain(|c| !(c.id == item.conversation && c.workspace == item.workspace));
    let mut s = Scripted::booted(false, Some(snapshot));
    s.keys("space o");
    let at = (s.d.app.list_rows().iter())
        .position(|r| matches!(r, Row::Item(i) if s.d.app.model.saved(*i).id == item.id))
        .expect("the to-do is listed");
    s.d.app.focus_list_row(at);
    s.keys("enter");
    s.answer_reads();
    s.keys("i");
    s.type_text("x");
    assert_eq!(here(&s).conversation(), &item.conversation);
    assert_eq!(shown(&s), None, "not the user's");
}

/// The cursor as the terminal shows it once the frame is drawn.
fn cursor(s: &Scripted) -> (u16, u16) {
    let (w, h) = (s.d.app.size.width, s.d.app.size.height);
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| slakio_tui::ui::draw(f, &s.d.app, s.d.now)).unwrap();
    let p = t.backend_mut().get_cursor_position().unwrap();
    (p.x, p.y)
}

/// The composer's text as drawn whose Send button is `b`: its rows, each read up to the cell
/// before the button's blank, and whether anything but the button is drawn from that blank on.
fn drawn_text(s: &Scripted, b: Rect) -> (String, bool) {
    let input = s.d.app.frame().panes.iter().find(|p| p.parts.send == Some(b)).expect("its pane").parts.input;
    let buf = s.d.buffer();
    let x0 = input.x + 3;
    let mut text = String::new();
    let mut under = false;
    for y in input.y..input.bottom() {
        text.extend((x0..b.x - 1).map(|x| buf[(x, y)].symbol().to_string()));
        let tail: String = (b.x - 1..b.right()).map(|x| buf[(x, y)].symbol().to_string()).collect();
        under |= if y == b.y { tail != format!(" {SEND}") } else { !tail.trim().is_empty() };
    }
    (text.trim_end().to_string(), under)
}

#[test]
fn the_text_never_runs_under_the_send_button() {
    // 80x24, a thread open beside its conversation: the thread's text is 29 cells wide, the
    // button 6 and its blank 1, so a line holds 22 (a line that fills it wraps).
    let mut s = Scripted::posting();
    s.d.app.resize(80, 24);
    s.writing("long-threads");
    s.type_text(&"m".repeat(50));
    s.keys("esc g g enter");
    s.answer_reads();
    s.keys("i");
    let mut typed = String::new();
    for n in 1..=60 {
        let c = char::from(b'a' + (n % 26) as u8);
        typed.push(c);
        s.type_text(&c.to_string());
        let b = button_of(&s, PaneKind::Thread).expect("a Send button");
        let (text, under) = drawn_text(&s, b);
        assert!(!under, "{n}: under the button\n{}", s.d.screen());
        assert_eq!(text, typed, "{n}: every character drawn before it\n{}", s.d.screen());
        let (x, y) = cursor(&s);
        assert!(y < b.y || x < b.x - 1, "{n}: the cursor {x},{y} short of {b:?}");
        let input = s.d.app.frame().panes.iter().find(|p| p.parts.send == Some(b)).expect("its pane").parts.input;
        assert_eq!(usize::from(input.height), n / 22 + 1, "{n}: lines as wrapped beside it");
    }
    // The conversation's text too (40 cells, 33 beside its button).
    let b = button_of(&s, PaneKind::Conversation).expect("a Send button");
    let (text, under) = drawn_text(&s, b);
    assert!(!under && text == "m".repeat(50), "{}", s.d.screen());
    assert_eq!(b.x - 1 - (s.d.pane_area(PaneKind::Conversation).unwrap().x + 4), 33);

    // Panes too narrow for text and button: none, the text at the whole width.
    let mut s = Scripted::posting();
    s.d.app.resize(80, 24);
    s.writing("backend");
    s.type_text("narrow");
    s.keys("esc");
    s.keys(":");
    s.type_text("vsplit");
    s.keys("enter");
    let laid = s.d.app.frame();
    assert_eq!(laid.panes.len(), 2, "{}", s.d.screen());
    for p in &laid.panes {
        let room = screen::composer_width(p.rect);
        let fits = room >= screen::SEND_TEXT_MIN + 1 + 6;
        assert_eq!(p.parts.send.is_some(), fits, "{room} cells: {}", s.d.screen());
    }
    assert!(laid.panes.iter().any(|p| p.parts.send.is_none()), "{}", s.d.screen());
}

/// The composer's text as drawn whose Send button is `b`, each wide character read once: its
/// text, the cell right after its last character (the next row's first cell where it ends its
/// row), and whether anything runs from the button's blank on but the button.
fn drawn_wide(s: &Scripted, b: Rect) -> (String, (u16, u16), bool) {
    let input = s.d.app.frame().panes.iter().find(|p| p.parts.send == Some(b)).expect("its pane").parts.input;
    let buf = s.d.buffer();
    let (x0, edge) = (input.x + 3, b.x - 1);
    let (mut text, mut end, mut under) = (String::new(), (x0, input.y), false);
    for y in input.y..input.bottom() {
        let mut x = x0;
        while x < edge {
            let sym = buf[(x, y)].symbol();
            let w = (slakio_tui::text::width(sym) as u16).max(1);
            if sym.trim() != "" {
                text.push_str(sym);
                end = (x + w, y);
            }
            x += w;
        }
        let tail: String = (edge..b.right()).map(|x| buf[(x, y)].symbol().to_string()).collect();
        under |= x > edge || if y == b.y { tail != format!(" {SEND}") } else { !tail.trim().is_empty() };
    }
    if end.0 >= edge {
        end = (x0, end.1 + 1);
    }
    (text, end, under)
}

#[test]
fn wide_characters_beside_the_send_button_wrap_short_of_it_and_the_cursor_follows_them() {
    // 80x24, a thread open beside its conversation: 22 cells beside its button. Syllables of two
    // cells fill a row at 11; after a narrow letter, the 11th has one cell left and goes to the
    // next row.
    for lead in ["", "a"] {
        let mut s = Scripted::posting();
        s.d.app.resize(80, 24);
        s.writing("long-threads");
        s.keys("esc g g enter");
        s.answer_reads();
        s.keys("i");
        s.type_text(lead);
        let mut typed = lead.to_string();
        for n in 0..24 {
            let c = char::from_u32(0xAC00 + n * 28).expect("a syllable");
            typed.push(c);
            s.type_text(&c.to_string());
            let b = button_of(&s, PaneKind::Thread).expect("a Send button");
            let (text, end, under) = drawn_wide(&s, b);
            let cells = slakio_tui::text::width(&typed);
            assert!(!under, "{lead:?} {n}: under the button ({cells} cells)\n{}", s.d.snap());
            assert_eq!(text, typed, "{lead:?} {n}: every character drawn before it\n{}", s.d.snap());
            assert_eq!(cursor(&s), end, "{lead:?} {n}: the cursor right after the text\n{}", s.d.snap());
        }
    }
}

#[test]
fn the_send_button_ends_both_composers_in_both_languages() {
    for lang in [Lang::En, Lang::Ko] {
        for (w, h) in [(80, 24), (120, 40)] {
            let mut d = demo::Demo::with(w, h, lang, slakio_tui::app::Settings::default());
            d.open("long-threads");
            d.keys("i");
            d.type_text("deploying the fix now");
            d.keys("esc g g enter i");
            d.type_text("on it");
            let screen = d.screen();
            let words = I18n::new(lang).label(Label::ComposerSendButton).to_string();
            assert_eq!(screen.matches(&words).count(), 2, "one in each pane\n{screen}");
            let tag = if lang == Lang::En { "" } else { "ko_" };
            insta::assert_snapshot!(format!("send_button_{tag}{w}x{h}"), d.snap());
        }
    }
}
