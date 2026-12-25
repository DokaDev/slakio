//! A question whose yes sends, however it was opened, is never answered by the key that opened it
//! or one held since: at any delay before the first repeat up to 650 ms, whatever the mouse does
//! meanwhile, nothing is sent, the question stays and so does the text. A fresh `Enter` after a
//! pause answers it.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{answer_post, answer_recheck, key, posts, refused, sent_texts, unknown, wait};
use ratatui::crossterm::event::{
    Event as Term, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use scripted::Scripted;
use slakio_core::backend::FailKind;
use slakio_core::i18n::{I18n, Lang};
use slakio_tui::action::{Action, PaneAction, REGISTRY};
use slakio_tui::app::dialog::Question;
use slakio_tui::app::palette::Item;
use std::time::Duration;

const ENTER: KeyCode = KeyCode::Enter;
const S: KeyCode = KeyCode::Char('s');
/// Longer than any hold.
const LATER: Duration = Duration::from_secs(1);

/// `text` written in backend's composer.
fn written(mut s: Scripted, text: &str) -> Scripted {
    s.writing("backend");
    s.type_text(text);
    s.d.now += LATER;
    s
}

/// A message to everyone, its question answered, refused by Slack, its row selected.
fn refused_row() -> Scripted {
    let mut s = written(Scripted::posting(), "again @here");
    s.keys("enter");
    s.d.now += LATER;
    s.keys("enter");
    answer_post(&mut s, refused(FailKind::Api { code: "not_in_channel".to_string() }), None);
    s.keys("esc G j j");
    assert!(s.d.app.selected_echo().is_some(), "the refused row is selected");
    s.d.now += LATER;
    s
}

fn composer() -> Scripted {
    let mut s = written(Scripted::posting(), "all @channel");
    s.keys("enter");
    s
}

fn first_send() -> Scripted {
    let mut s = written(Scripted::asking(), "first");
    s.keys("enter");
    s
}

fn second_question() -> Scripted {
    let mut s = written(Scripted::asking(), "first @here");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    s.d.now += LATER;
    s.keys("enter");
    s
}

fn thread_reply_to_the_channel_too() -> Scripted {
    let mut s = Scripted::posting();
    s.writing("long-threads");
    s.keys("esc g g enter");
    s.answer_reads();
    s.keys("i");
    s.type_text("reply @here");
    s.d.now += LATER;
    s.keys("ctrl+t");
    s.d.now += LATER;
    s.keys("enter");
    s
}

fn send_again_by_key() -> Scripted {
    let mut s = refused_row();
    s.keys("m s");
    s
}

fn send_again_by_the_menus_key() -> Scripted {
    let mut s = refused_row();
    s.keys("m m s");
    s
}

fn send_again_by_the_menus_enter() -> Scripted {
    let mut s = refused_row();
    // The menu opens on the first row that sends nothing: the one above it sends again.
    s.keys("m m k enter");
    s
}

fn send_again_by_the_palette() -> Scripted {
    let mut s = refused_row();
    s.keys(":");
    s.type_text("again");
    let entry = Action::Pane(PaneAction::SendAgain);
    let at =
        s.d.app
            .palette_items()
            .iter()
            .position(|i| matches!(i, Item::Command(i) | Item::Action(i) if REGISTRY[*i].action == entry));
    for _ in 0..at.expect("the palette lists it") {
        s.keys("tab");
    }
    s.keys("enter");
    s
}

/// The text of a message that Slack does not show, taken back into the composer.
fn taken_back() -> Scripted {
    let mut s = written(Scripted::posting(), "maybe");
    s.keys("enter");
    answer_post(&mut s, unknown(), None);
    wait(&mut s, Duration::from_secs(6));
    answer_recheck(&mut s, Vec::new(), true);
    s.keys("esc G j j");
    s.d.now += LATER;
    s.keys("m i");
    s.d.now += LATER;
    s.keys("enter");
    s
}

/// By a click on the Send button, `Enter` pressed meanwhile.
fn send_button() -> Scripted {
    let mut s = written(Scripted::posting(), "all @channel");
    let screen = s.d.screen();
    let (y, line) = screen.lines().enumerate().filter(|(_, l)| l.contains("\u{21B5} Send")).last().expect("the button");
    let x = slakio_tui::text::width(line.split("\u{21B5} Send").next().unwrap());
    // Past the button's settling, and short of a long idle.
    s.d.now += Duration::from_millis(500);
    for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
        s.d.now += Duration::from_millis(60);
        s.d.mouse(kind, x as u16, y as u16);
    }
    s.pump();
    s
}

type Open = fn() -> Scripted;

/// How a question opens, the key held, and the question.
const OPENED: [(&str, Open, KeyCode, Question); 10] = [
    ("the composer", composer, ENTER, Question::Broadcast),
    ("the first send", first_send, ENTER, Question::FirstSend),
    ("a question after another", second_question, ENTER, Question::Broadcast),
    ("a reply to the channel too", thread_reply_to_the_channel_too, ENTER, Question::Broadcast),
    ("send again by key", send_again_by_key, S, Question::Broadcast),
    ("send again by the menu's key", send_again_by_the_menus_key, S, Question::Broadcast),
    ("send again by the menu's Enter", send_again_by_the_menus_enter, ENTER, Question::Broadcast),
    ("send again by the palette", send_again_by_the_palette, ENTER, Question::Broadcast),
    ("text taken back", taken_back, ENTER, Question::SendAgain),
    ("the Send button", send_button, ENTER, Question::Broadcast),
];

/// What the mouse does while the key is held.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mouse {
    Still,
    /// A press and its release right after the question opened, and again every half second.
    Clicks,
    Moves,
}

fn mouse(kind: MouseEventKind, column: u16) -> Term {
    Term::Mouse(MouseEvent { kind, column, row: 12, modifiers: KeyModifiers::NONE })
}

/// `code` held for 3 s after the question opened: its first repeat `first` ms on, then every
/// 30 ms.
fn hold(s: &mut Scripted, code: KeyCode, first: u64, with: Mouse) {
    let opened = s.d.now;
    let repeats = (0..).map(|n| first + 30 * n).take_while(|ms| *ms <= 3000);
    let mut events: Vec<(u64, Term)> =
        repeats.map(|ms| (ms, Term::Key(KeyEvent::new(code, KeyModifiers::NONE)))).collect();
    match with {
        Mouse::Still => {}
        Mouse::Clicks => {
            for ms in (50..3000).step_by(500) {
                events.push((ms, mouse(MouseEventKind::Down(MouseButton::Left), 60)));
                events.push((ms + 35, mouse(MouseEventKind::Up(MouseButton::Left), 60)));
            }
        }
        Mouse::Moves => {
            events.extend((20..3000).step_by(45).map(|ms| (ms, mouse(MouseEventKind::Moved, 40 + (ms % 30) as u16))));
        }
    }
    events.sort_by_key(|(ms, _)| *ms);
    for (ms, ev) in events {
        s.d.now = opened + Duration::from_millis(ms);
        s.burst(vec![ev]);
    }
}

fn text(s: &Scripted) -> String {
    s.d.app.focused_pane().expect("a pane").composer_text().to_string()
}

#[test]
fn a_key_held_since_a_send_question_opened_never_answers_it() {
    let mut answered = Vec::new();
    for (what, open, code, question) in OPENED {
        for first in [310, 400, 500, 650] {
            for with in [Mouse::Still, Mouse::Clicks, Mouse::Moves] {
                let mut s = open();
                assert_eq!(s.d.app.question(), Some(question), "{what}");
                let (sent, held_text) = (posts(&s).len(), text(&s));
                hold(&mut s, code, first, with);
                if posts(&s).len() != sent || s.d.app.question() != Some(question) || text(&s) != held_text {
                    answered.push(format!("{what}, first repeat {first} ms, mouse {with:?}: {:?}", sent_texts(&s)));
                    continue;
                }
                // Let go, then pressed: it answers.
                s.d.now += LATER;
                s.burst(vec![key(ENTER)]);
                assert_eq!(s.d.app.question(), None, "{what}: a fresh Enter answers");
                assert_eq!(posts(&s).len(), sent + 1, "{what}: and sends");
            }
        }
    }
    assert!(answered.is_empty(), "{} answered by the held key:\n{}", answered.len(), answered.join("\n"));
}

#[test]
fn the_words_to_click_again_go_once_a_message_is_sent() {
    let mut s = written(Scripted::posting(), "hello");
    let screen = s.d.screen();
    let (y, line) = screen.lines().enumerate().filter(|(_, l)| l.contains("\u{21B5} Send")).last().expect("the button");
    let x = slakio_tui::text::width(line.split("\u{21B5} Send").next().unwrap()) as u16;
    let click = |s: &mut Scripted| {
        for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
            s.d.now += Duration::from_millis(60);
            s.d.mouse(kind, x, y as u16);
        }
        s.pump();
    };
    s.burst(vec![Term::Paste("!".into())]);
    s.d.screen();
    click(&mut s);
    assert!(posts(&s).is_empty());
    assert!(s.d.status_line().contains("click again"), "{}", s.d.status_line());
    s.d.now += LATER;
    click(&mut s);
    assert_eq!(sent_texts(&s), ["hello!"]);
    assert!(!s.d.status_line().contains("click again"), "{}", s.d.status_line());
}

#[test]
fn the_question_says_to_let_go_once_an_enter_is_dropped_at_80_columns() {
    for (lang, words) in [(Lang::En, "Let go of Enter, wait a second, then press it again"), (Lang::Ko, "")] {
        for (what, open, code, _) in OPENED {
            let mut s = open();
            s.d.app.i18n = I18n::new(lang);
            s.d.app.resize(80, 24);
            let whole = s.d.app.i18n.label(slakio_core::i18n::Label::DialogSendHeld).to_string();
            assert!(words.is_empty() || whole == words);
            let squeeze = |t: &str| t.split_whitespace().collect::<String>();
            let said = |s: &Scripted| squeeze(&s.d.screen()).contains(&squeeze(&whole));
            assert!(!said(&s), "{what}: nothing dropped yet");
            s.d.now += Duration::from_millis(400);
            s.burst(vec![key(ENTER)]);
            assert!(said(&s), "{lang:?}, {what}, {code:?}:\n{}", s.d.screen());
        }
    }
}

#[test]
fn an_enter_the_terminal_says_was_let_go_answers_after_300_ms() {
    let release = Term::Key(KeyEvent::new_with_kind(ENTER, KeyModifiers::NONE, KeyEventKind::Release));
    for (what, open, code, _) in OPENED.into_iter().filter(|(_, _, code, _)| *code == ENTER) {
        if what == "the Send button" {
            continue;
        }
        let mut s = open();
        let sent = posts(&s).len();
        s.d.now += Duration::from_millis(80);
        s.burst(vec![release.clone()]);
        s.d.now += Duration::from_millis(100);
        s.burst(vec![key(code)]);
        assert_eq!(posts(&s).len(), sent, "{what}: too soon to have been read");
        s.burst(vec![release.clone()]);
        s.d.now += Duration::from_millis(300);
        s.burst(vec![key(code)]);
        assert_eq!(posts(&s).len(), sent + 1, "{what}: a new press");
    }
    // Held through it: the repeats are presses, the release comes last.
    let mut s = composer();
    hold(&mut s, ENTER, 500, Mouse::Still);
    s.burst(vec![release]);
    assert!(posts(&s).is_empty());
}

/// The requests that change something in Slack.
fn writes(s: &Scripted) -> usize {
    use slakio_core::backend::Command;
    let write = |c: &Command| matches!(c, Command::Post(_) | Command::React { .. } | Command::Change(_));
    s.b.log.iter().chain(&s.b.held).filter(|r| write(&r.command)).count()
}

/// Whoever types a word at the question, and `Enter`, sends nothing and runs nothing: the letters
/// show in the composer, and the next `Enter` after a rest is meant.
#[test]
fn a_word_typed_at_a_send_question_and_enter_sends_nothing() {
    let asked: [fn() -> Scripted; 4] = [composer, first_send, second_question, send_again_by_key];
    for (i, asked) in asked.into_iter().enumerate() {
        for word in ["yes", "y", "no"] {
            for gap in [90, 300, 600] {
                let what = format!("way {i}, {word}, {gap} ms");
                let mut s = asked();
                s.d.now += LATER;
                let (before, panes) = (writes(&s), s.d.app.open_panes().len());
                for c in word.chars() {
                    s.d.now += Duration::from_millis(gap);
                    s.burst(vec![key(KeyCode::Char(c))]);
                }
                s.d.now += Duration::from_millis(gap);
                s.burst(vec![key(ENTER)]);
                assert_eq!((writes(&s), s.d.app.open_panes().len()), (before, panes), "{what}");
                let text = s.d.app.focused_pane().unwrap().composer_text().to_string();
                assert!(text.ends_with(word), "{what}: {text}");
                // After a rest it goes, or is asked about, as ever.
                s.d.now += LATER;
                s.keys("enter");
                assert!(writes(&s) == before + 1 || s.d.app.question().is_some(), "{what}");
            }
        }
    }
}

#[test]
fn keys_after_an_answer_on_a_row_run_nothing_until_a_rest() {
    for gap in [90, 300, 600, 750, 1000, 1300] {
        let mut s = send_again_by_key();
        s.d.now += LATER;
        s.keys("enter");
        let (sent, panes) = (writes(&s), s.d.app.open_panes().len());
        for c in [ENTER, KeyCode::Char('e'), ENTER] {
            s.d.now += Duration::from_millis(gap);
            s.burst(vec![key(c)]);
        }
        assert_eq!((writes(&s), s.d.app.open_panes().len()), (sent, panes), "{gap} ms");
        assert!(!s.d.app.typing_text() && s.d.app.overlay().is_none(), "{gap} ms");
        s.d.now += Duration::from_millis(1500);
        s.keys("i");
        assert!(s.d.app.typing_text(), "a key after a rest works");
    }
}

/// The question whether to notify everyone, closed by a letter typed on: the text notifies no one now.
fn typed_on() -> Scripted {
    let mut s = composer();
    s.d.now += LATER;
    s.burst(vec![key(S)]);
    assert_eq!((s.d.app.question(), writes(&s)), (None, 0));
    s
}

const KEPT_WRITING: &str = "You kept writing: nothing was sent";

#[test]
fn that_nothing_was_sent_is_said_no_more_once_the_text_was() {
    let mut s = typed_on();
    s.d.now += Duration::from_millis(100);
    s.burst(vec![key(ENTER)]);
    assert!(writes(&s) == 0 && s.d.status_line().contains(KEPT_WRITING), "{}", s.d.status_line());
    s.d.now += LATER;
    s.burst(vec![key(ENTER)]);
    assert_eq!(sent_texts(&s), ["all @channels"]);
    assert!(!s.d.status_line().contains(KEPT_WRITING), "{}", s.d.status_line());
}

#[test]
fn a_click_on_send_after_a_rest_sends() {
    for (rest, sent) in [(300, 0), (900, 1)] {
        let mut s = typed_on();
        s.d.screen();
        s.d.now += Duration::from_millis(rest);
        s.d.screen();
        let b = s.d.app.send_button(s.d.app.focused_pane().unwrap().handle()).expect("a Send button");
        for kind in
            [MouseEventKind::Moved, MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)]
        {
            let (column, row, modifiers) = (b.x + 1, b.y, KeyModifiers::NONE);
            s.burst(vec![Term::Mouse(MouseEvent { kind, column, row, modifiers })]);
        }
        assert_eq!(writes(&s), sent, "{rest} ms after the letter");
    }
}

#[test]
fn an_enter_held_down_after_typing_on_never_sends() {
    let mut s = typed_on();
    for i in 0..180 {
        s.d.now += Duration::from_millis([100, 500].get(i).copied().unwrap_or(30));
        s.burst(vec![key(ENTER)]);
    }
    assert_eq!(writes(&s), 0, "held for over five seconds");
    s.d.now += LATER;
    s.burst(vec![key(ENTER)]);
    assert_eq!(writes(&s), 1, "pressed again");
}
