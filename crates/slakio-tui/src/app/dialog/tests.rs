use super::*;
use crate::theme::Theme;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use slakio_core::i18n::Lang;

fn key(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn ch(c: char) -> Event {
    key(KeyCode::Char(c))
}

/// An app asking `q`, whose yes sends, as the input it handles next opened it at `now`.
fn asking(q: Question, now: Instant) -> App {
    let mut app = App::new(Lang::En, Theme::terminal());
    app.resize(80, 24);
    app.dialog = Some(Dialog::sending(q, app.burst.id + 1, now));
    app
}

#[test]
fn a_send_question_drops_the_keys_that_opened_it_and_holds_sending_ones_for_700ms() {
    let at = Instant::now();
    let ms = |n: u64| at + Duration::from_millis(n);
    let mut app = asking(Question::FirstSend, at);
    assert!(app.dialog.is_some_and(|d| d.yes), "the focus on yes: Enter sends");
    // The rest of the input that opened it: an Enter, a Tab, a Left, an Esc (a key that types
    // a character closes it: below).
    let opening = vec![key(KeyCode::Enter), key(KeyCode::Tab), key(KeyCode::Left), key(KeyCode::Esc)];
    app.handle_events(opening, ms(0));
    assert_eq!(app.question(), Some(Question::FirstSend), "the opening input answers nothing");
    assert!(app.dialog.is_some_and(|d| d.yes), "nor moves the focus");
    // A held Enter repeating every 50 ms, a Tab and a Left: each one dropped, and each one holds
    // on.
    let mut t = 0;
    for _ in 0..8 {
        t += 50;
        app.handle_events(vec![key(KeyCode::Enter)], ms(t));
    }
    t += 50;
    app.handle_events(vec![key(KeyCode::Tab)], ms(t));
    t += 250;
    app.handle_events(vec![key(KeyCode::Left)], ms(t));
    assert_eq!(app.question(), Some(Question::FirstSend), "nothing sent within 700 ms of the last");
    // 700 ms after the last: Enter answers.
    app.handle_events(vec![key(KeyCode::Enter)], ms(t + 700));
    assert_eq!(app.question(), None);
}

#[test]
fn a_key_that_types_a_character_or_a_paste_closes_a_send_question_and_answers_nothing() {
    let at = Instant::now();
    let later = at + Duration::from_millis(400);
    let typed = [ch('y'), ch('n'), ch(' '), ch('\u{D655}'), ch('\u{314E}'), Event::Paste("ok".to_string())];
    for q in [Question::FirstSend, Question::Broadcast, Question::SendAgain] {
        for input in &typed {
            // In the input that opened it, after its Enter.
            let mut app = asking(q, at);
            app.handle_events(vec![key(KeyCode::Enter), input.clone()], at);
            assert_eq!(app.question(), None, "{q:?} {input:?}: in the opening input");
            // In an input of its own, within the hold or after it.
            for when in [at, later] {
                let mut app = asking(q, at);
                app.handle_events(vec![key(KeyCode::Enter)], at);
                app.handle_events(vec![input.clone()], when);
                assert_eq!(app.question(), None, "{q:?} {input:?}");
            }
        }
    }
}

#[test]
fn a_send_question_takes_a_no_at_once_and_only_enter_as_its_yes_after_700ms() {
    let at = Instant::now();
    let ms = |n: u64| at + Duration::from_millis(n);
    // Each opened by an Enter; what follows comes in inputs of its own.
    let opened = |q: Question| {
        let mut app = asking(q, at);
        app.handle_events(vec![key(KeyCode::Enter)], at);
        app
    };
    // Esc, or Ctrl+C, right after: back to editing at once.
    let mut app = opened(Question::FirstSend);
    app.handle_events(vec![key(KeyCode::Esc)], ms(10));
    assert_eq!(app.question(), None);
    let mut app = opened(Question::FirstSend);
    app.handle_events(vec![Event::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL))], ms(10));
    assert_eq!(app.question(), None);
    for q in [Question::FirstSend, Question::Broadcast, Question::SendAgain] {
        // The focus keys never move it off yes, other keys that type no character answer
        // nothing, and each holds on.
        let mut app = opened(q);
        let mut t = 0;
        let keys = [KeyCode::Tab, KeyCode::Left, KeyCode::Right, KeyCode::Up, KeyCode::Backspace, KeyCode::Home];
        for k in keys.map(key) {
            t += 400;
            app.handle_events(vec![k], ms(t));
            assert_eq!(app.question(), Some(q));
            assert!(app.dialog.is_some_and(|d| d.yes), "{q:?}: the focus stays on yes");
        }
        app.handle_events(vec![key(KeyCode::Enter)], ms(t + 699));
        assert_eq!(app.question(), Some(q), "{q:?}: held from the last key");
        // Enter once the hold is over: yes.
        app.handle_events(vec![key(KeyCode::Enter)], ms(t + 699 + 700));
        assert_eq!(app.question(), None, "{q:?}");
    }
    // Any other question is not held, and its keys are the key map's.
    let mut app = App::new(Lang::En, Theme::terminal());
    app.dialog = Some(Dialog::new(Question::Clear));
    app.handle_events(vec![ch('n')], at);
    assert_eq!(app.question(), None);
    assert!(!Question::Clear.sends() && Question::FirstSend.sends());
}
