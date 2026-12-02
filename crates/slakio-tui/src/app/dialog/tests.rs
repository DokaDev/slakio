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
    app.dialog = Some(Dialog::sending(q, app.burst.id + 1, now));
    app
}

#[test]
fn a_send_question_drops_the_keys_that_opened_it_and_holds_sending_ones_for_300ms() {
    let at = Instant::now();
    let ms = |n: u64| at + Duration::from_millis(n);
    let mut app = asking(Question::FirstSend, at);
    assert!(app.dialog.is_some_and(|d| d.yes), "the focus on yes: Enter sends");
    // The rest of the input that opened it: an Enter, a `y`, a Tab, an Esc.
    let opening = vec![key(KeyCode::Enter), ch('y'), key(KeyCode::Tab), key(KeyCode::Esc)];
    app.handle_events(opening, ms(0));
    assert_eq!(app.question(), Some(Question::FirstSend), "the opening input answers nothing");
    assert!(app.dialog.is_some_and(|d| d.yes), "nor moves the focus");
    // A held Enter repeating every 50 ms, `y`, and the jamo on the `y` key: each one dropped,
    // and each one holds on.
    let mut t = 0;
    for _ in 0..8 {
        t += 50;
        app.handle_events(vec![key(KeyCode::Enter)], ms(t));
    }
    t += 50;
    app.handle_events(vec![ch('y')], ms(t));
    t += 250;
    app.handle_events(vec![ch('\u{315B}')], ms(t));
    assert_eq!(app.question(), Some(Question::FirstSend), "nothing sent within 300 ms of the last");
    // 300 ms after the last: Enter answers.
    app.handle_events(vec![key(KeyCode::Enter)], ms(t + 300));
    assert_eq!(app.question(), None);
}

#[test]
fn a_send_question_takes_a_no_at_once_and_a_yes_after_300ms() {
    let at = Instant::now();
    let ms = |n: u64| at + Duration::from_millis(n);
    // Each opened by an Enter; what follows comes in inputs of its own.
    let opened = |q: Question| {
        let mut app = asking(q, at);
        app.handle_events(vec![key(KeyCode::Enter)], at);
        app
    };
    // Esc right after: back to editing at once.
    let mut app = opened(Question::FirstSend);
    app.handle_events(vec![key(KeyCode::Esc)], ms(10));
    assert_eq!(app.question(), None);
    // The focus moved to no: Enter is no, and is taken at once.
    let mut app = opened(Question::Broadcast);
    app.handle_events(vec![key(KeyCode::Tab)], ms(10));
    app.handle_events(vec![key(KeyCode::Enter)], ms(20));
    assert_eq!(app.question(), None);
    // `y` once the hold is over.
    let mut app = opened(Question::SendAgain);
    app.handle_events(vec![ch('y')], ms(300));
    assert_eq!(app.question(), None);
    // Any other question is not held.
    let mut app = App::new(Lang::En, Theme::terminal());
    app.dialog = Some(Dialog::new(Question::Clear));
    app.handle_events(vec![ch('n')], at);
    assert_eq!(app.question(), None);
    assert!(!Question::Clear.sends() && Question::FirstSend.sends());
}
