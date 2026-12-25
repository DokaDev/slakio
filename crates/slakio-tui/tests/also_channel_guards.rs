//! What keeps a thread reply's "Also send to #general" from going anywhere the user did not turn
//! it on for, over a scripted backend: it goes with a sign-in as someone else, and with a thread
//! pane closed while its reply is empty (a reply with text is kept whole, where it goes too); a
//! `Ctrl+T` inside pasted text or read with other keys turns nothing on; only a plain click by hand on the row turns it
//! on or off (none with a modifier, from the click that brings the window back, read with pasted
//! text or with its release); a press on the row ends with any other press, one a popup takes
//! too, and with a key, a paste or the focus changing (so a release never turns on a thread the
//! pane shows only since the press); and while a send question is up, neither `Ctrl+T` nor the
//! row changes what it sends. While no reply may be sent there (messages off, writes off for the
//! run, the network off), there is no row, no hint for it and `Ctrl+T` does nothing; the choice
//! is kept, and shows again once a reply may be sent.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{ch, here, key, posts};
use ratatui::crossterm::event::{
    Event as Term, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use scripted::Scripted;
use slakio_core::i18n::Lang;
use slakio_core::model::Target;
use slakio_tui::app::dialog::Question;
use slakio_tui::app::model::SignedIn;
use slakio_tui::app::{App, WHICH_KEY_DELAY};
use slakio_tui::theme::Theme;
use slakio_world::World;
use std::time::Duration;

const OFF: &str = "[ ] Also send to #long-threads";
const ON: &str = "[x] Also send to #long-threads";

/// Past the hold of a question whose yes sends, and past the tail of a paste.
const HOLD: Duration = Duration::from_millis(750);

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

/// The row under the focused pane's composer, if it is drawn.
fn row_shown(s: &Scripted) -> Option<Rect> {
    s.d.app.also_row(s.d.app.focused_pane().expect("a pane").handle())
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

/// Over a backend that posts, signed in to each workspace as the binary does (so one can be
/// signed in to again), booted, the first send in every workspace accepted.
fn signed_in() -> Scripted {
    let mut s = Scripted::connected(true);
    (s.b.caps.messages, s.b.caps.reactions) = (true, true);
    let signed: Vec<SignedIn> = World::demo()
        .snapshot()
        .workspaces
        .iter()
        .map(|w| SignedIn {
            id: w.id.clone(),
            name: "A".into(),
            read_only: false,
            host: String::new(),
            user: w.me.as_str().into(),
        })
        .collect();
    let mut app = App::new(Lang::En, Theme::terminal());
    app.resize(120, 40);
    app.connect_workspaces(s.b.caps, &signed);
    s.d.app = app;
    s.pump();
    s.answer_reads();
    s.accept_first_sends();
    s
}

#[test]
fn a_sign_in_as_someone_else_drops_a_threads_also_send_set_by_the_user_before() {
    let mut s = signed_in();
    let thread = replying(&mut s);
    s.keys("ctrl+t");
    assert!(s.d.app.also_channel(&thread) && s.d.screen().contains(ON), "{}", s.d.screen());
    let other = SignedIn {
        id: thread.workspace().clone(),
        name: "A".into(),
        read_only: false,
        host: String::new(),
        user: "UOTHER".into(),
    };
    s.d.app.signed_in_again(&[other], &["A".to_string()], s.d.now);
    s.pump();
    s.answer_reads();
    // The same thread, the same target: its reply goes to the thread only.
    assert_eq!(replying(&mut s), thread);
    assert!(!s.d.app.also_channel(&thread), "the user before's choice is not theirs");
    assert!(s.d.screen().contains(OFF), "{}", s.d.screen());
}

#[test]
fn closing_a_thread_pane_drops_the_also_send_of_an_empty_reply_and_keeps_one_with_its_text() {
    let mut s = Scripted::posting();
    let thread = replying(&mut s);
    s.keys("ctrl+t");
    assert!(s.d.app.also_channel(&thread));
    // Closed with nothing written: the draft goes, and its choice with it.
    s.keys("esc ctrl+w");
    assert_ne!(here(&s), thread, "closed");
    s.keys("g g enter");
    s.answer_reads();
    s.keys("i");
    assert_eq!(here(&s), thread);
    assert!(!s.d.app.also_channel(&thread) && s.d.screen().contains(OFF), "{}", s.d.screen());
    // A reply with text is kept when its pane closes (never dropped), and where it goes with it:
    // the row says so again when it opens, and that is where it goes.
    s.keys("ctrl+t");
    s.type_text("kept");
    s.keys("esc ctrl+w g g enter");
    s.answer_reads();
    s.keys("i");
    assert_eq!((here(&s), composer(&s)), (thread.clone(), "kept".to_string()));
    assert!(s.d.app.also_channel(&thread) && s.d.screen().contains(ON), "{}", s.d.screen());
    s.keys("enter");
    let sent = posts(&s);
    assert_eq!((sent.len(), &sent[0].target, sent[0].also_channel), (1, &thread, true));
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

/// What keeps a reply from being sent: its name, and how it is set (`true`) or undone.
type Off = (&'static str, fn(&mut App, bool));

#[test]
fn while_no_reply_may_be_sent_there_is_no_row_and_ctrl_t_does_nothing_and_the_choice_is_kept() {
    let mut s = Scripted::posting();
    // Wide enough for the Ctrl+T hint.
    s.d.app.resize(200, 40);
    let thread = replying(&mut s);
    // Shown and offered with an empty composer (a blank draft keeps nothing from it).
    assert!(row_shown(&s).is_some() && s.d.status_line().contains("Ctrl+T also send"), "{}", s.d.status_line());
    s.keys("ctrl+t");
    s.type_text("kept");
    assert!(s.d.app.also_channel(&thread) && s.d.screen().contains(ON), "{}", s.d.screen());
    let offs: [Off; 3] = [
        ("messages off", |app, off| app.prefs.config.messages = if off { "off" } else { "on" }.to_string()),
        ("writes off for the run", |app, off| app.prefs.writes_env = off.then(|| "off".to_string())),
        ("the network off", |app, off| app.model.net.off = off),
    ];
    for (case, set) in offs {
        set(&mut s.d.app, true);
        let screen = s.d.screen();
        assert!(row_shown(&s).is_none() && !screen.contains("Also send to"), "{case}: no row\n{screen}");
        assert!(!s.d.status_line().contains("Ctrl+T"), "{case}: no hint: {}", s.d.status_line());
        // Ctrl+T: nothing changes, and nothing is said.
        s.d.now += HOLD;
        let said = s.d.status_line();
        s.keys("ctrl+t");
        assert!(s.d.app.also_channel(&thread), "{case}: the choice kept");
        assert_eq!(s.d.status_line(), said, "{case}: nothing said");
        // Back: the row says what was chosen, before any send.
        set(&mut s.d.app, false);
        assert!(row_shown(&s).is_some() && s.d.screen().contains(ON), "{case}: shown again\n{}", s.d.screen());
    }
    assert!(posts(&s).is_empty());
    s.keys("enter");
    let sent = posts(&s);
    assert_eq!((sent.len(), sent[0].also_channel), (1, true), "sent where the row said");
}

#[test]
fn a_ctrl_t_read_with_other_keys_turns_nothing_on_and_alone_it_does() {
    let mut s = Scripted::posting();
    let thread = replying(&mut s);
    // `ok` and a Ctrl+T byte in one read (three characters or fewer do not read as pasted).
    s.burst(vec![ch('o'), ch('k'), ctrl_t()]);
    assert_eq!(composer(&s), "ok");
    assert!(!s.d.app.also_channel(&thread) && s.d.screen().contains(OFF), "{}", s.d.screen());
    // A Ctrl+T byte first, then a key; one read with a bracketed paste.
    s.d.now += HOLD;
    s.burst(vec![ctrl_t(), ch('!')]);
    s.d.now += HOLD;
    s.burst(vec![Term::Paste(" pasted".into()), ctrl_t()]);
    assert_eq!(composer(&s), "ok! pasted");
    assert!(!s.d.app.also_channel(&thread), "{}", s.d.screen());
    // Alone in its read, as a person presses it: on, and off again.
    s.d.now += HOLD;
    s.burst(vec![ctrl_t()]);
    assert!(s.d.app.also_channel(&thread) && s.d.screen().contains(ON), "{}", s.d.screen());
    s.d.now += HOLD;
    s.burst(vec![ctrl_t()]);
    assert!(!s.d.app.also_channel(&thread) && s.d.screen().contains(OFF), "{}", s.d.screen());
}

#[test]
fn only_a_plain_click_by_hand_turns_the_row_on() {
    let mut s = Scripted::posting();
    let thread = replying(&mut s);
    let (x, y) = on(also_row(&s));
    let left = |kind, modifiers| Term::Mouse(MouseEvent { kind, column: x, row: y, modifiers });
    let none = KeyModifiers::NONE;
    // Pasted text and a click on the row read together (more than three characters: pasted).
    let mut pasted: Vec<Term> = "abcdef".chars().map(ch).collect();
    pasted.extend([left(DOWN, none), left(UP, none)]);
    s.burst(pasted);
    assert!(!s.d.app.also_channel(&thread), "pasted text and a click: {}", s.d.screen());
    // A press and its release read together, as typed bytes come.
    s.d.now += HOLD;
    s.burst(vec![left(DOWN, none), left(UP, none)]);
    assert!(!s.d.app.also_channel(&thread), "a press and its release read together");
    // A press read with pasted text, its release in a read of its own past the paste's tail.
    s.d.now += HOLD;
    let mut pasted: Vec<Term> = "ghijkl".chars().map(ch).collect();
    pasted.push(left(DOWN, none));
    s.burst(pasted);
    s.d.now += HOLD;
    s.burst(vec![left(UP, none)]);
    assert!(!s.d.app.also_channel(&thread), "a press read with pasted text");
    // A modifier held on the press, or on the release.
    for m in [KeyModifiers::CONTROL, KeyModifiers::ALT, KeyModifiers::SHIFT] {
        for (down, up) in [(m, none), (none, m)] {
            s.d.now += HOLD;
            s.d.app.handle_event(left(DOWN, down), s.d.now);
            s.d.app.handle_event(left(UP, up), s.d.now);
            s.pump();
            assert!(!s.d.app.also_channel(&thread), "{down:?} on the press, {up:?} on the release");
        }
    }
    // The click that brings the window back: pressed 10 ms after the focus came back.
    s.d.now += HOLD;
    s.d.app.handle_event(Term::FocusGained, s.d.now);
    s.d.now += Duration::from_millis(10);
    s.d.app.handle_event(left(DOWN, none), s.d.now);
    s.d.now += Duration::from_millis(200);
    s.d.app.handle_event(left(UP, none), s.d.now);
    s.pump();
    assert!(!s.d.app.also_channel(&thread), "the click that brought the window back");
    // A plain click by hand: on.
    s.d.now += HOLD;
    click(&mut s, (x, y));
    assert!(s.d.app.also_channel(&thread) && s.d.screen().contains(ON), "{}", s.d.screen());
}

#[test]
fn a_paste_split_across_reads_around_a_click_on_the_row_turns_nothing_on() {
    let mut s = Scripted::posting();
    let thread = replying(&mut s);
    let (x, y) = on(also_row(&s));
    let at = |kind| Term::Mouse(MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE });
    let pad = |last: Option<Term>| {
        let mut read = vec![at(MouseEventKind::Moved); 20];
        read.extend(last);
        read
    };
    // A paste larger than the terminal's buffer, read in pieces, 20 pointer moves over the row in
    // each: text in a bracketed paste the clipboard's own end mark cut short, or pointer bytes
    // only; then the press on the row; then its release.
    for first in [Some(Term::Paste(" pasted".into())), None] {
        s.d.now += HOLD;
        for read in [pad(first.clone()), pad(Some(at(DOWN))), pad(Some(at(UP)))] {
            s.burst(read);
        }
        assert!(!s.d.app.also_channel(&thread), "{first:?}: {}", s.d.screen());
    }
    // A plain click by hand: on.
    s.d.now += HOLD;
    click(&mut s, (x, y));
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
    // Pressed and let go on it, later than a double click's second: on.
    s.d.now += Duration::from_secs(1);
    click(&mut s, on(row));
    assert!(s.d.app.also_channel(&thread) && s.d.screen().contains(ON), "{}", s.d.screen());
}

#[test]
fn a_key_a_paste_or_the_focus_changing_ends_a_press_on_the_row() {
    let mut s = Scripted::posting();
    let thread = replying(&mut s);
    let (x, y) = on(also_row(&s));
    // Pressed on the row; while the button is held, keys open the next message's thread in the
    // panel; let go over its row: neither thread goes to the conversation too.
    s.d.mouse(DOWN, x, y);
    s.keys("esc ctrl+h j enter");
    s.answer_reads();
    let other = here(&s);
    assert!(matches!(other, Target::Thread { .. }) && other != thread, "another thread: {other:?}");
    assert_eq!(on(also_row(&s)), (x, y), "its row where the press was");
    s.d.mouse(UP, x, y);
    s.pump();
    assert!(!s.d.app.also_channel(&thread) && !s.d.app.also_channel(&other), "{}", s.d.screen());
    // A key typed, a paste, the focus coming back or going while it is held: nothing either.
    s.keys("i");
    let ends: [Term; 4] = [ch('x'), Term::Paste("y".into()), Term::FocusGained, Term::FocusLost];
    for end in ends {
        s.d.now += HOLD;
        s.d.mouse(DOWN, x, y);
        s.d.app.handle_event(end.clone(), s.d.now);
        s.d.now += HOLD;
        s.d.mouse(UP, x, y);
        s.pump();
        assert!(!s.d.app.also_channel(&other), "{end:?} while it was held: {}", s.d.screen());
    }
    // Back, then a click turns it on.
    s.d.app.handle_event(Term::FocusGained, s.d.now);
    s.d.now += HOLD;
    click(&mut s, (x, y));
    assert!(s.d.app.also_channel(&other) && s.d.screen().contains(ON), "{}", s.d.screen());
}

#[test]
fn a_click_on_a_popup_over_the_row_turns_nothing_on() {
    let mut s = Scripted::posting();
    let thread = replying(&mut s);
    let row = also_row(&s);
    // `Space` held past the which-key popup's wait: the popup is up, over the row.
    s.keys("esc space");
    s.d.now += WHICH_KEY_DELAY;
    let screen = s.d.screen();
    assert!(s.d.app.which_key_visible(s.d.now));
    assert!(!screen.contains(OFF), "the popup over the row\n{screen}");
    click(&mut s, on(row));
    assert!(!s.d.app.which_key_visible(s.d.now), "the popup gone");
    assert!(!s.d.app.also_channel(&thread) && s.d.screen().contains(OFF), "{}", s.d.screen());
    click(&mut s, on(row));
    assert!(s.d.app.also_channel(&thread), "then a click on the row turns it on");
}

#[test]
fn ctrl_t_or_a_click_on_the_row_while_a_send_question_is_up_changes_nothing_it_sends() {
    for also in [false, true] {
        let mut s = Scripted::asking();
        let thread = replying(&mut s);
        let row = also_row(&s);
        if also {
            s.keys("ctrl+t");
        }
        s.type_text("a reply");
        s.keys("enter");
        assert_eq!(s.d.app.question(), Some(Question::FirstSend));
        s.keys("ctrl+t");
        click(&mut s, on(row));
        assert_eq!(s.d.app.question(), Some(Question::FirstSend), "{also}: still asked");
        assert_eq!(s.d.app.also_channel(&thread), also, "{also}: the composer's as it was");
        assert!(posts(&s).is_empty());
        s.d.now += HOLD;
        s.keys("enter");
        let sent = posts(&s);
        assert_eq!((sent.len(), sent[0].also_channel), (1, also), "{also}: what the Enter asked about");
    }
}

#[test]
fn a_click_on_the_row_waits_for_the_pointer_to_rest_after_a_paste_and_says_so() {
    let mut s = Scripted::posting();
    let thread = replying(&mut s);
    let (x, y) = on(also_row(&s));
    let moved =
        Term::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: x, row: y, modifiers: KeyModifiers::NONE });
    s.d.now += HOLD;
    s.burst(vec![Term::Paste(" pasted".into())]);
    // The hand moving on from the paste to the row, for a second.
    for _ in 0..10 {
        s.d.now += Duration::from_millis(100);
        s.burst(vec![moved.clone()]);
    }
    click(&mut s, (x, y));
    assert!(!s.d.app.also_channel(&thread), "{}", s.d.screen());
    assert!(s.d.status_line().contains("Looked like a paste: click again"), "{}", s.d.status_line());
    s.d.now += HOLD;
    click(&mut s, (x, y));
    assert!(s.d.app.also_channel(&thread), "rested: {}", s.d.screen());
}

#[test]
fn ctrl_t_waits_for_the_pointer_to_rest_after_a_paste() {
    // Moves a read, and ms between reads, for a second after the paste.
    for (pad, gap) in [(1, 20), (1, 100), (1, 150), (3, 50), (5, 80), (10, 130), (16, 170)] {
        let mut s = Scripted::posting();
        let thread = replying(&mut s);
        let (x, y) = on(also_row(&s));
        let moved =
            Term::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: x, row: y, modifiers: KeyModifiers::NONE });
        s.d.now += HOLD;
        s.burst(vec![Term::Paste(" pasted".into())]);
        for _ in 0..1000 / gap {
            s.d.now += Duration::from_millis(gap);
            s.burst(vec![moved.clone(); pad]);
        }
        s.d.now += Duration::from_millis(gap);
        s.burst(vec![ctrl_t()]);
        assert!(!s.d.app.also_channel(&thread), "{pad} moves every {gap} ms: {}", s.d.screen());
        s.d.now += HOLD;
        s.burst(vec![ctrl_t()]);
        assert!(s.d.app.also_channel(&thread), "rested");
    }
}
