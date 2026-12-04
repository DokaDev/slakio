// Korean text is written with `\u{…}` escapes (no Hangul in source files).

use super::*;
use crate::app::model::Row;
use crate::app::shell::View;
use crate::demo::DemoBackend;
use crate::keymap::parse_keys;
use ratatui::crossterm::event::{MouseEvent, MouseEventKind};
use slakio_core::backend::Backend;
use slakio_core::i18n::Lang;

/// Keys in config notation (`enter`, `shift+enter`, `ctrl+j`), one event each.
fn keys(notation: &str) -> Vec<Event> {
    parse_keys(notation).unwrap().into_iter().map(|k| Event::Key(k.to_event())).collect()
}

/// Text as key presses, one per character (what a paste without brackets and an input method's
/// commit arrive as).
fn text(s: &str) -> Vec<Event> {
    s.chars().map(|c| Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))).collect()
}

fn mouse_move() -> Event {
    Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: 3, row: 4, modifiers: KeyModifiers::NONE })
}

fn burst(parts: &[Vec<Event>]) -> Vec<Event> {
    parts.concat()
}

/// The demo, writing in #backend; the time it is.
fn writing() -> (App, DemoBackend, Instant) {
    let now = Instant::now();
    let mut app = App::new(Lang::En, crate::theme::Theme::terminal());
    app.resize(120, 40);
    let mut backend = DemoBackend::new(slakio_world::World::demo());
    app.connect(backend.capabilities());
    crate::exchange::exchange(&mut app, &mut backend, now);
    app.show_unfolded(View::Home);
    let rows = app.list_rows();
    let at =
        rows.iter().position(|r| matches!(r, Row::Conversation(i) if app.model.conversation(*i).name == "backend"));
    app.focus_list_row(at.expect("the demo has #backend"));
    for k in ["enter", "i"] {
        app.handle_events(keys(k), now);
        crate::exchange::exchange(&mut app, &mut backend, now);
    }
    assert_eq!(app.key_context(), Ctx::ComposerInsert);
    (app, backend, now)
}

fn composer(app: &App) -> String {
    app.focused_pane().expect("a pane has the focus").composer_text().to_string()
}

#[test]
fn the_burst_rule_counts_three_printable_keys_on_each_side_of_enter() {
    let enter = || keys("enter");
    let cases: Vec<(&str, Vec<Event>, Read)> = vec![
        ("nothing", vec![], Read::NoEnter),
        ("three keys", text("abc"), Read::NoEnter),
        ("a key typed alone", text("a"), Read::NoEnter),
        ("an Enter alone", enter(), Read::SendAt(0)),
        ("three before", burst(&[text("abc"), enter()]), Read::SendAt(3)),
        ("four before", burst(&[text("abcd"), enter()]), Read::Paste),
        ("three after", burst(&[enter(), text("abc")]), Read::SendAt(0)),
        ("four after", burst(&[enter(), text("abcd")]), Read::Paste),
        ("three on each side", burst(&[text("abc"), enter(), text("def")]), Read::SendAt(3)),
        ("shifted keys are printable", burst(&[keys("A B C D"), enter()]), Read::Paste),
        ("syllables", burst(&[text("\u{D55C}\u{AE00}"), enter()]), Read::SendAt(2)),
        ("a mouse move after", burst(&[enter(), vec![mouse_move()], text("ab")]), Read::SendAt(0)),
        ("mouse moves before", burst(&[text("ab"), vec![mouse_move(); 5], enter()]), Read::SendAt(7)),
        ("a resize before", burst(&[vec![Event::Resize(80, 24)], enter()]), Read::SendAt(1)),
        ("the focus after", burst(&[enter(), vec![Event::FocusLost]]), Read::SendAt(0)),
        ("Tab after", burst(&[enter(), keys("tab")]), Read::Paste),
        ("a second Enter", burst(&[enter(), enter()]), Read::Paste),
        ("Backspace after", burst(&[enter(), keys("backspace")]), Read::Paste),
        ("Esc after", burst(&[enter(), keys("esc")]), Read::Paste),
        ("a chord after", burst(&[enter(), keys("ctrl+c")]), Read::Paste),
        ("Alt and a letter after", burst(&[enter(), keys("alt+x")]), Read::Paste),
        ("Shift+Enter before", burst(&[keys("shift+enter"), enter()]), Read::Paste),
        ("Ctrl+J before", burst(&[keys("ctrl+j"), enter()]), Read::Paste),
        ("Shift+Enter alone", keys("shift+enter"), Read::NoEnter),
        ("a paste before", burst(&[vec![Event::Paste("x".into())], enter()]), Read::Paste),
        ("a paste after", burst(&[enter(), vec![Event::Paste("x".into())]]), Read::Paste),
        ("a paste alone", vec![Event::Paste("one\ntwo\n".into())], Read::NoEnter),
        ("many keys without an Enter", text("hunter2"), Read::Paste),
    ];
    for (what, events, want) in cases {
        assert_eq!(read(&events), want, "{what}");
    }
}

#[test]
fn every_burst_is_numbered_and_a_pasted_one_is_remembered() {
    let (mut app, _backend, now) = writing();
    let first = app.burst.id;
    app.handle_events(text("ab"), now);
    assert_eq!(composer(&app), "ab");
    app.handle_event(Event::FocusGained, now);
    assert_eq!(app.burst.id, first + 2, "one number a burst");
    assert_eq!(app.burst.paste_at, None, "nothing pasted yet");
    let later = now + Duration::from_secs(1);
    app.handle_events(burst(&[text("abcd"), keys("enter")]), later);
    assert_eq!(app.burst.paste_at, Some(later));
    assert!(!app.burst.paste, "only while the burst is handled");
}

#[test]
fn a_burst_fed_as_one_batch_is_read_before_any_of_it_runs() {
    let events = burst(&[text("abcd"), keys("enter")]);
    assert_eq!(read(&events), Read::Paste, "judged on the whole burst");
    // One at a time, each reads as typed, and the Enter alone sends.
    assert!(events.iter().all(|ev| read(std::slice::from_ref(ev)) != Read::Paste));
    let (mut app, _backend, now) = writing();
    for ev in events.clone() {
        app.handle_event(ev, now);
    }
    assert_eq!(composer(&app), "", "sent");
    // Read together, the Enter is a new line.
    let (mut app, _backend, now) = writing();
    assert!(app.handle_events(events, now));
    assert_eq!(composer(&app), "abcd\n", "nothing sent");
}

#[test]
fn a_burst_runs_one_event_a_step_and_reads_as_one_until_its_last() {
    let (mut app, _backend, now) = writing();
    app.handle_events(keys("esc"), now);
    // `:qa` and its Enter read together: a step a key, the command run by its Enter.
    app.take_events(burst(&[text(":qa"), keys("enter")]), now);
    let id = app.burst.id;
    assert_eq!(app.next_event(now), Some(true));
    assert_eq!(app.key_context(), Ctx::CommandLine, "the first step ran the first key alone");
    assert_eq!((app.next_event(now), app.next_event(now)), (Some(true), Some(true)));
    assert!(!app.quit, "nothing quits before the Enter");
    assert_eq!(app.next_event(now), Some(true));
    assert!(app.quit, "the Enter ran the command typed before it in its burst");
    assert_eq!(app.next_event(now), None, "the burst is over");
    assert_eq!(app.burst.id, id, "one number for the whole burst");
    // Pasted text in the composer: pasted until its last event ran, its Enter a new line.
    let (mut app, _backend, now) = writing();
    app.take_events(burst(&[text("abcd"), keys("enter"), text("e")]), now);
    for step in 0..5 {
        assert_eq!(app.next_event(now), Some(true));
        assert!(app.burst.paste, "step {step}: still pasted text");
    }
    assert_eq!(app.next_event(now), Some(true));
    assert!(!app.burst.paste, "only while the burst runs");
    assert_eq!(app.next_event(now), None);
    assert_eq!(composer(&app), "abcd\ne", "nothing sent");
}

fn click() -> Event {
    let kind = MouseEventKind::Down(ratatui::crossterm::event::MouseButton::Left);
    Event::Mouse(MouseEvent { kind, column: 3, row: 4, modifiers: KeyModifiers::NONE })
}

#[test]
fn a_key_that_types_no_character_or_a_click_before_enter_makes_the_burst_a_paste() {
    let enter = || keys("enter");
    let cases: Vec<(&str, Vec<Event>, Read)> = vec![
        ("Ctrl+U and two keys", burst(&[keys("ctrl+u"), text("ok"), enter()]), Read::Paste),
        ("Esc, then a key", burst(&[keys("esc"), text("i"), enter()]), Read::Paste),
        ("Esc, Right, a key", burst(&[keys("esc right"), text("i"), enter()]), Read::Paste),
        ("an arrow", burst(&[keys("left"), enter()]), Read::Paste),
        ("Tab", burst(&[keys("tab"), enter()]), Read::Paste),
        ("Backspace", burst(&[text("a"), keys("backspace"), enter()]), Read::Paste),
        ("Ctrl+W", burst(&[keys("ctrl+w"), enter()]), Read::Paste),
        ("Ctrl+K", burst(&[keys("ctrl+k"), enter()]), Read::Paste),
        ("Home", burst(&[keys("home"), enter()]), Read::Paste),
        ("a function key", burst(&[keys("f6"), enter()]), Read::Paste),
        ("Alt and a letter", burst(&[keys("alt+x"), enter()]), Read::Paste),
        ("a click", burst(&[vec![click()], enter()]), Read::Paste),
        // Still typed: text only, and what changes nothing where the keys go.
        ("two keys", burst(&[text("ok"), enter()]), Read::SendAt(2)),
        ("a pointer move", burst(&[vec![mouse_move()], text("a"), enter()]), Read::SendAt(2)),
        ("the focus", burst(&[vec![Event::FocusGained], enter()]), Read::SendAt(1)),
    ];
    for (what, events, want) in cases {
        assert_eq!(read(&events), want, "{what}");
    }
}

/// The requests to post a message the app asked for since the last look.
fn posts(app: &mut App, now: Instant) -> usize {
    let asked = app.take_commands(now);
    asked.iter().filter(|r| matches!(r.command, slakio_core::backend::Command::Post(_))).count()
}

#[test]
fn a_sending_enter_sends_nothing_once_the_focus_moved_since_its_burst_was_read() {
    let (mut app, mut backend, now) = writing();
    let first = app.work.active().expect("a pane");
    app.handle_events(text("b"), now);
    // #general beside it, written in.
    let c = app.model.conversations().iter().find(|c| c.name == "general").expect("the demo has #general");
    let general =
        slakio_core::model::Target::Conversation { workspace: c.workspace.clone(), conversation: c.id.clone() };
    app.open_beside(general);
    crate::exchange::exchange(&mut app, &mut backend, now);
    app.work.set_insert(true);
    app.take_commands(now);
    // A key and Enter read together in #general; between them something moves the keyboard to
    // the first pane, still written in.
    app.take_events(burst(&[text("g"), keys("enter")]), now);
    assert_eq!(app.next_event(now), Some(true));
    app.set_focus(crate::app::Focus::on(first));
    app.work.set_insert(true);
    assert_eq!(app.key_context(), Ctx::ComposerInsert);
    while app.next_event(now).is_some() {}
    assert_eq!(posts(&mut app, now), 0, "nothing sent from a composer the burst was not typed in");
    assert_eq!(composer(&app), "b\n", "a new line where the keyboard is now");
}

#[test]
fn the_paste_tail_counts_from_when_the_pasted_burst_ran_out() {
    let (mut app, _backend, read_at) = writing();
    app.take_commands(read_at);
    // A long line pasted without brackets: its keys run a loop turn each, a frame between them,
    // the last one 300 ms after it was read.
    app.take_events(burst(&[text("a long pasted line"), keys("enter")]), read_at);
    let ran_out = read_at + Duration::from_millis(300);
    while app.next_event(ran_out).is_some() {}
    // Its tail, read 100 ms after it ran out (400 ms after it was read): pasted text too.
    let tail = read_at + Duration::from_millis(400);
    app.handle_events(burst(&[text("ok"), keys("enter")]), tail);
    assert_eq!(composer(&app), "a long pasted line\nok\n");
    assert_eq!(posts(&mut app, tail), 0, "nothing sent");
}

/// An `Enter` as crossterm decodes kitty's `ESC [ 13 ; <1 + bits> u` (whatever the keyboard
/// mode): Shift 1, Alt 2, Ctrl 4, Super 8, Hyper 16, Meta 32.
fn csi_enter(bits: u8) -> Event {
    let flags = [
        KeyModifiers::SHIFT,
        KeyModifiers::ALT,
        KeyModifiers::CONTROL,
        KeyModifiers::SUPER,
        KeyModifiers::HYPER,
        KeyModifiers::META,
    ];
    let mods =
        flags.iter().enumerate().filter(|(i, _)| bits & (1 << i) != 0).fold(KeyModifiers::NONE, |m, (_, f)| m | *f);
    Event::Key(KeyEvent::new(KeyCode::Enter, mods))
}

#[test]
fn every_enter_the_key_map_sends_with_is_an_enter_to_the_burst_rule() {
    use crate::action::{Action, ComposerAction};
    use crate::keymap::{KeyChord, KeyState, Keymap, Resolved};
    let send = Resolved::Action(Action::Composer(ComposerAction::Send));
    for kitty in [false, true] {
        let km = Keymap::new(kitty);
        for bits in 0..64 {
            let ev = csi_enter(bits);
            let Event::Key(k) = &ev else { unreachable!("a key") };
            let resolved = km.feed(&mut KeyState::default(), Ctx::ComposerInsert, KeyChord::from_event(k));
            assert_eq!(enter(&ev), resolved == send, "kitty {kitty}, {:?}", k.modifiers);
        }
    }
    // Super, Hyper and Meta are no part of a key chord: such an Enter sends, and is judged so.
    for (what, bits) in [("Super", 8), ("Hyper", 16), ("Meta", 32)] {
        assert!(enter(&csi_enter(bits)), "{what}");
    }
    // The keys of a new line stay new lines.
    for k in ["alt+enter", "ctrl+j", "shift+enter"] {
        assert!(!enter(&keys(k)[0]), "{k}");
    }
    let cases: Vec<(&str, Vec<Event>, Read)> = vec![
        ("Ctrl+U, two keys, Super+Enter", burst(&[keys("ctrl+u"), text("ok"), vec![csi_enter(8)]]), Read::Paste),
        ("Esc, a key, Meta+Enter", burst(&[keys("esc"), text("i"), vec![csi_enter(32)]]), Read::Paste),
        ("two keys, Hyper+Enter", burst(&[text("ok"), vec![csi_enter(16)]]), Read::SendAt(2)),
    ];
    for (what, events, want) in cases {
        assert_eq!(read(&events), want, "{what}");
    }
}
