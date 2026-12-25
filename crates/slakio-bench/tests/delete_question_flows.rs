//! The question before a message is deleted, over the Slack backend and the tests' fake Slack: only
//! a yes meant for it deletes, once, and the message it showed. Every test counts the deletions the
//! fake was asked for.

#[path = "../../slakio-tui/tests/support/demo.rs"]
mod demo;
#[path = "support/slack_app.rs"]
mod slack_app;

use ratatui::crossterm::event::{Event as Term, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
use serde_json::json;
use slack_app::{HELD, RESTED, SlackApp};
use slakio_core::i18n::{I18n, Label, Lang};
use slakio_core::model::Ts;
use slakio_tui::action::{Action, PaneAction};
use slakio_tui::app::Effect;
use slakio_tui::app::dialog::Question;
use slakio_tui::theme::{BUILTINS, Theme};
use std::time::Duration;

const TEXT: &str = "The meeting is at three";

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn key(code: KeyCode) -> Term {
    Term::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

/// The user's own message in #general, and the question about it.
fn asked() -> (SlackApp, Ts) {
    asked_in(SlackApp::new())
}

fn asked_in(mut s: SlackApp) -> (SlackApp, Ts) {
    let at = s.here();
    let ts = s.post(&at, TEXT);
    s.ask(ts);
    assert!(s.d.app.question() == Some(Question::Delete) && s.d.screen().contains(TEXT), "{}", s.d.screen());
    (s, ts)
}

/// Nothing was deleted, and the question is still asked.
fn untouched(s: &mut SlackApp, what: &str) {
    s.quiet();
    assert_eq!((s.deletions(), s.d.app.question()), (0, Some(Question::Delete)), "{what}");
}

fn copied(s: &mut SlackApp) -> bool {
    s.d.app.take_effects().iter().any(|e| matches!(e, Effect::Copy(_)))
}

#[test]
fn every_yes_deletes_once_and_every_no_deletes_nothing() {
    // A yes: its key, that key as a jamo, `Enter` once the focus moved, a click whichever has it.
    let yes: [fn(&mut SlackApp); 5] = [
        |s| s.press('y'),
        |s| s.press('\u{315B}'),
        |s| s.keys("tab enter"),
        |s| s.click("[ Delete ]"),
        |s| s.keys("right left right enter"),
    ];
    for (i, yes) in yes.into_iter().enumerate() {
        let (mut s, ts) = asked();
        s.d.now += HELD;
        yes(&mut s);
        s.quiet();
        assert_eq!((s.deletions(), s.d.app.question(), s.has(ts)), (1, None, false), "yes {i}");
    }
    let no: [fn(&mut SlackApp); 7] = [
        |s| s.press('n'),
        |s| s.press('\u{315C}'),
        |s| s.keys("esc"),
        |s| s.keys("ctrl+c"),
        |s| s.keys("enter"),
        |s| s.click("[ Keep it ]"),
        // A click on "Keep it" keeps, though the focus is on the other.
        |s| {
            s.keys("tab");
            s.click("[ Keep it ]");
        },
    ];
    for (i, no) in no.into_iter().enumerate() {
        let (mut s, ts) = asked();
        s.d.now += HELD;
        no(&mut s);
        s.quiet();
        assert_eq!((s.deletions(), s.d.app.question(), s.has(ts)), (0, None, true), "no {i}");
        assert_eq!(s.d.app.deletion(&s.here(), ts), None, "no {i}");
    }
}

#[test]
fn a_yes_is_held_from_when_the_message_shows_and_after_any_other_key() {
    for early in [0, 300, 640] {
        let (mut s, _) = asked();
        s.d.now += ms(early);
        s.press('y');
        untouched(&mut s, "too early");
        assert!(s.d.screen().contains("Too soon: wait a second, then press again"), "{}", s.d.screen());
        // The key dropped started the pause again.
        s.d.now += ms(600);
        s.press('y');
        untouched(&mut s, "the pause starts again");
        // Any other key does too, and is typed nowhere.
        s.d.now += HELD;
        s.press('q');
        s.press('y');
        untouched(&mut s, "after a stray key");
        s.d.now += HELD;
        s.press('y');
        s.quiet();
        assert_eq!(s.deletions(), 1);
        assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "");
    }
}

#[test]
fn a_key_held_down_answers_nothing_and_does_nothing_behind_the_question() {
    // Held since before the question: never an answer.
    for held in [KeyCode::Char('y'), KeyCode::Enter, KeyCode::Char('d')] {
        let (mut s, _) = asked();
        for i in 0..90 {
            s.d.now += if i == 0 { ms(500) } else { ms(30) };
            s.burst(vec![key(held)]);
        }
        untouched(&mut s, "held");
    }
    // The key that answered, held on: no copy, no thread, no second deletion.
    let answers: [(&str, KeyCode, usize); 4] =
        [("", KeyCode::Char('y'), 1), ("tab", KeyCode::Enter, 1), ("", KeyCode::Enter, 0), ("", KeyCode::Char('n'), 0)];
    for (first, held, deleted) in answers {
        let (mut s, _) = asked();
        s.d.now += HELD;
        if !first.is_empty() {
            s.keys(first);
        }
        copied(&mut s);
        let panes = s.d.app.open_panes().len();
        for i in 0..60 {
            s.d.now += [ms(100), ms(500)].get(i).copied().unwrap_or(ms(30));
            s.burst(vec![key(held)]);
        }
        s.quiet();
        assert_eq!((s.deletions(), s.d.app.question()), (deleted, None), "{first} {held:?}");
        assert!(!copied(&mut s), "{held:?} copied the neighbour");
        assert_eq!(s.d.app.open_panes().len(), panes, "{held:?} opened a thread");
    }
}

/// What is typed on after the answer (a whole word, an `Enter` out of habit) runs nothing behind.
#[test]
fn keys_typed_on_after_an_answer_do_nothing_until_a_rest() {
    let typed: [(&[char], usize); 5] = [
        (&['y', 'e', 's', '\r'], 1),
        (&['y', '\r'], 1),
        (&['n', 'o', '\r'], 0),
        (&['\r'; 4], 0),
        (&['y', 'u', 'm', '1'], 1),
    ];
    for (keys, deleted) in typed {
        for gap in [90, 300, 600] {
            let (mut s, _) = asked();
            s.d.now += HELD;
            let panes = s.d.app.open_panes().len();
            copied(&mut s);
            for c in keys {
                s.d.now += ms(gap);
                s.burst(vec![key(if *c == '\r' { KeyCode::Enter } else { KeyCode::Char(*c) })]);
            }
            s.quiet();
            let what = format!("{keys:?} at {gap} ms");
            assert_eq!((s.deletions(), s.d.app.question(), s.d.app.overlay()), (deleted, None, None), "{what}");
            let others = s.logged("reactions.add").len() + s.logged("chat.postMessage").len();
            assert_eq!((others, s.d.app.open_panes().len(), copied(&mut s)), (1, panes, false), "{what}");
            // A key after a rest is meant.
            s.d.now += RESTED;
            s.keys("enter");
            assert!(s.d.app.open_panes().len() == panes + 1 || s.d.app.typing_text(), "{what}: nothing is stuck");
        }
    }
    // The same where the question could only be closed; `Ctrl+C` is taken all the while, and a click
    // by hand ends the rest.
    let (mut s, ts) = asked();
    let channel = s.here().conversation().as_str().to_string();
    s.fake.push(&json!({"type": "message", "subtype": "message_deleted", "hidden": true, "channel": channel,
        "ts": "1900000000.000300", "deleted_ts": ts.to_string()}));
    s.until_shows("The message is no longer there");
    s.d.now += HELD;
    let panes = s.d.app.open_panes().len();
    s.keys("enter enter e s enter");
    assert_eq!((s.d.app.question(), s.d.app.overlay(), s.d.app.open_panes().len()), (None, None, panes));
    s.keys("ctrl+c");
    assert!(s.d.status_line().contains("quit"), "{}", s.d.status_line());
    s.d.now += ms(100);
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), 60, 20);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), 60, 20);
    s.keys("m m");
    assert!(s.d.app.message_menu().is_some(), "after a click by hand");
}

/// The selected message of the focused pane.
fn selected(s: &SlackApp) -> Option<Ts> {
    let p = s.d.app.focused_pane()?;
    p.selected().map(|i| p.messages()[i].ts)
}

/// Whoever reads on after an answer moves at once, however fast; nothing is dead after a rest;
/// quitting works all the while.
#[test]
fn keys_that_move_or_quit_work_right_after_an_answer() {
    let (enter, up) = (key(KeyCode::Enter), key(KeyCode::Up));
    for answer in [key(KeyCode::Char('y')), key(KeyCode::Char('n')), enter.clone(), key(KeyCode::Esc)] {
        for moves in [key(KeyCode::Char('k')), up.clone(), key(KeyCode::Char('\u{314F}'))] {
            let (mut s, _) = asked();
            s.d.now += HELD;
            s.burst(vec![answer.clone()]);
            s.settle();
            for i in 0..10 {
                let before = selected(&s);
                s.d.now += ms(300);
                s.burst(vec![moves.clone()]);
                assert!(selected(&s) < before, "{answer:?}, {moves:?} number {i}");
            }
        }
        // Moving in between makes the rest no longer: 1.5 s after the answer an `Enter` is meant.
        let (mut s, _) = asked();
        s.d.now += HELD;
        s.burst(vec![answer.clone()]);
        s.settle();
        s.d.now += ms(400);
        s.keys("k");
        let panes = s.d.app.open_panes().len();
        s.d.now += ms(1100);
        s.burst(vec![enter.clone()]);
        assert_eq!(s.d.app.open_panes().len(), panes + 1, "{answer:?}");
    }
    for answer in ['y', 'n'] {
        let (mut s, _) = asked();
        s.d.now += HELD;
        s.press(answer);
        s.settle();
        // Keys that would do something are held back as long as they come, and work after a rest.
        for i in 0..12 {
            s.d.now += ms(300);
            s.burst(vec![key(KeyCode::Char('e'))]);
            assert_eq!(s.d.app.overlay(), None, "{answer} number {i}");
        }
        assert!(s.d.status_line().contains("Key ignored"), "{answer}: {}", s.d.status_line());
        s.d.now += RESTED;
        s.burst(vec![key(KeyCode::Char('e'))]);
        assert!(s.d.app.overlay().is_some(), "{answer}: not dead after a rest");
        assert!(!s.d.status_line().contains("Key ignored"), "{answer}: {}", s.d.status_line());

        let (mut s, _) = asked();
        s.d.now += HELD;
        s.press(answer);
        s.settle();
        s.keys("ctrl+c");
        assert!(s.d.status_line().contains("quit"), "{}", s.d.status_line());
        s.keys("ctrl+q");
        assert!(s.d.app.quit, "{answer}: Ctrl+Q");
    }
}

/// A sentence typed at the question, some of its letters keys that move: whatever its speed, nothing
/// of it runs.
#[test]
fn a_sentence_typed_at_the_question_only_answers_it() {
    let typed = [("yes", 1), ("no", 0), ("yes please", 1), ("yes delete it", 1), ("no thanks", 0)];
    for (words, deleted) in typed {
        for gap in [120, 200, 300, 450, 650, 750, 900, 1000, 1150, 1300] {
            let (mut s, _) = asked();
            s.d.now += HELD;
            let panes = s.d.app.open_panes().len();
            copied(&mut s);
            for c in words.chars().map(KeyCode::Char).chain([KeyCode::Enter]) {
                s.d.now += ms(gap);
                s.burst(vec![key(c)]);
                let what = format!("{words:?} at {gap} ms, {c:?}");
                assert!(!s.d.app.typing_text() && s.d.app.overlay().is_none(), "{what}: {:?}", s.d.app.overlay());
                assert!(s.d.app.message_menu().is_none() && !copied(&mut s), "{what}");
            }
            s.quiet();
            let others = s.logged("reactions.add").len() + s.logged("chat.postMessage").len();
            let what = format!("{words:?} at {gap} ms");
            assert_eq!((s.deletions(), others, s.d.app.open_panes().len()), (deleted, 1, panes), "{what}");
        }
    }
}

/// One longer pause inside what is typed ends nothing either.
#[test]
fn a_pause_inside_the_words_typed_runs_none_of_them() {
    for (words, deleted) in [("yes| please", 1), ("yes|", 1), ("no| thanks", 0), ("no|", 0)] {
        for pause in [800, 900, 1300] {
            let (mut s, _) = asked();
            s.d.now += HELD;
            let panes = s.d.app.open_panes().len();
            for c in words.chars().map(KeyCode::Char).chain([KeyCode::Enter]) {
                if c == KeyCode::Char('|') {
                    s.d.now += ms(pause);
                    continue;
                }
                s.d.now += ms(150);
                s.burst(vec![key(c)]);
                let what = format!("{words:?}, {pause} ms, {c:?}");
                assert!(!s.d.app.typing_text() && s.d.app.overlay().is_none(), "{what}");
            }
            s.quiet();
            let others = s.logged("reactions.add").len() + s.logged("chat.postMessage").len();
            assert_eq!(
                (s.deletions(), others, s.d.app.open_panes().len()),
                (deleted, 1, panes),
                "{words:?}, {pause} ms"
            );
        }
    }
}

#[test]
fn a_key_dropped_is_said_whole_from_60_columns_on() {
    for lang in [Lang::En, Lang::Ko] {
        for (w, h) in [(120, 40), (80, 24), (60, 20)] {
            let (mut s, _) = asked();
            s.d.app.i18n = I18n::new(lang);
            s.d.app.resize(w, h);
            s.d.now += HELD;
            s.press('n');
            let words = s.d.app.i18n.label(Label::KeysRest).to_string();
            let squeeze = |t: String| t.split_whitespace().collect::<String>();
            let words = squeeze(words);
            assert!(!squeeze(s.d.screen()).contains(&words), "{lang:?} at {w}x{h}: nothing dropped yet");
            s.d.now += ms(800);
            let drawn = s.d.app.handle_event(key(KeyCode::Char('e')), s.d.now);
            assert!(drawn, "{lang:?} at {w}x{h}: a frame is asked for");
            assert!(squeeze(s.d.screen()).contains(&words), "{lang:?} at {w}x{h}:\n{}", s.d.screen());
        }
    }
}

#[test]
fn the_key_that_answered_held_on_and_on_does_nothing_behind_it() {
    for (first, held) in [("", KeyCode::Char('y')), ("tab", KeyCode::Enter), ("", KeyCode::Enter), ("", KeyCode::Esc)] {
        let (mut s, _) = asked();
        s.d.now += HELD;
        if !first.is_empty() {
            s.keys(first);
        }
        let (panes, before) = (s.d.app.open_panes().len(), selected(&s));
        copied(&mut s);
        for i in 0..180 {
            s.d.now += [ms(100), ms(500)].get(i).copied().unwrap_or(ms(30));
            s.burst(vec![key(held)]);
        }
        s.quiet();
        assert!(!copied(&mut s) && s.d.app.question().is_none(), "{held:?}");
        assert_eq!(s.d.app.open_panes().len(), panes, "{held:?} for over five seconds");
        assert!(held != KeyCode::Esc || selected(&s) == before, "Esc closed the question only");
    }
}

/// YO, YONG, UM and NUN hold the key of an answer: no syllable gives one here.
#[test]
fn a_syllable_never_answers_the_delete_question() {
    for c in ['\u{C694}', '\u{C6A9}', '\u{C6C0}', '\u{B208}'] {
        let (mut s, _) = asked();
        s.d.now += HELD;
        s.burst(vec![key(KeyCode::Char(c))]);
        untouched(&mut s, &format!("U+{:X}", c as u32));
        assert!(!s.d.app.typing_text() && s.d.app.focused_pane().unwrap().composer_text().is_empty());
    }
}

#[test]
fn a_paste_never_answers_the_delete_question() {
    let chars = |t: &str| t.chars().map(|c| key(if c == '\r' { KeyCode::Enter } else { KeyCode::Char(c) })).collect();
    let pastes: Vec<Vec<Vec<Term>>> = vec![
        vec![vec![Term::Paste("y".into())]],
        vec![vec![Term::Paste("y\r".into())], vec![key(KeyCode::Char('y'))]],
        vec![chars("yes")],
        vec![chars("yy")],
        vec![chars("\ty")],
        vec![chars("some words"), chars("y"), vec![key(KeyCode::Enter)]],
        vec![vec![key(KeyCode::Tab), key(KeyCode::Enter)]],
    ];
    for (i, reads) in pastes.into_iter().enumerate() {
        let (mut s, _) = asked();
        s.d.now += HELD;
        for read in reads {
            s.d.now += ms(20);
            s.burst(read);
        }
        untouched(&mut s, &format!("paste {i}"));
        assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "", "paste {i}");
    }
    // The whole way in one read: the question opens, and takes nothing of it.
    let mut s = SlackApp::new();
    let at = s.here();
    let ts = s.post(&at, TEXT);
    s.select(ts);
    s.d.now += ms(300);
    s.burst(chars("mdy"));
    untouched(&mut s, "m d y in one read");
}

#[test]
fn a_click_too_soon_beside_or_doubled_deletes_nothing() {
    let (mut s, _) = asked();
    s.d.now += ms(300);
    s.click("[ Delete ]");
    untouched(&mut s, "too soon");
    s.d.now += HELD;
    let (x, y) = s.find("[ Delete ]");
    for (x, y) in [(x - 3, y), (x + 11, y), (x, y - 1), (x, y + 1), (2, 2)] {
        s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        s.d.now += ms(80);
        s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
        untouched(&mut s, "beside");
    }
    // A press and its release in one read are no hand's.
    let at = |kind| {
        let (column, row, modifiers) = (x, y, KeyModifiers::NONE);
        Term::Mouse(ratatui::crossterm::event::MouseEvent { kind, column, row, modifiers })
    };
    s.d.now += HELD;
    s.burst(vec![at(MouseEventKind::Down(MouseButton::Left)), at(MouseEventKind::Up(MouseButton::Left))]);
    untouched(&mut s, "in one read");
    // Many clicks on the menu's row open the question and reach no answer.
    let mut s = SlackApp::new();
    let here = s.here();
    let ts = s.post(&here, TEXT);
    s.select(ts);
    s.keys("m m");
    let (x, y) = s.find("Delete message");
    for _ in 0..6 {
        s.d.now += ms(120);
        s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        s.d.now += ms(40);
        s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
        s.quiet();
    }
    untouched(&mut s, "the menu's row clicked on and on");
    // A double click on the yes is one deletion, and selects nothing behind it.
    s.d.now += Duration::from_secs(1);
    let (x, y) = s.find("[ Delete ]");
    s.click("[ Delete ]");
    let selected = s.d.app.focused_pane().unwrap().selected();
    s.d.now += ms(90);
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    s.quiet();
    assert_eq!(s.deletions(), 1);
    assert!(s.d.app.focused_pane().unwrap().selected() <= selected);
}

#[test]
fn it_is_offered_on_the_users_own_messages_only_and_never_on_the_strip() {
    let delete = Action::Pane(PaneAction::Delete);
    let mut s = SlackApp::new();
    let at = s.here();
    let ts = s.post(&at, TEXT);
    let offered = |s: &mut SlackApp| {
        s.keys("m m");
        let menu = s.d.app.menu_rows().iter().any(|(k, l)| (k.as_str(), l.as_str()) == ("d", "Delete message"));
        s.keys("esc");
        s.d.now += Duration::from_secs(1);
        s.keys(":");
        s.d.type_text("delete");
        let palette = s.d.app.palette_rows().iter().any(|r| r.label == "Delete message");
        s.keys("esc");
        assert_eq!(menu, palette, "the menu and the palette");
        menu
    };
    s.select(ts);
    assert!(offered(&mut s));
    s.d.screen();
    let strip = s.d.app.focused_pane().unwrap().strip_spots();
    assert!(!strip.is_empty() && !strip.iter().any(|t| t.tip == slakio_tui::app::pane::Tip::Action(delete)));
    // No key of its own: `Delete`, `x`, `d` alone ask nothing.
    for alone in ["delete", "x", "d", "backspace"] {
        s.keys(alone);
        assert_eq!(s.d.app.question(), None, "{alone}");
    }
    // Someone else's, and with sending off: not offered, and the keys say why.
    s.d.app.prefs.writes_env = Some("off".to_string());
    assert!(!offered(&mut s));
    s.keys("m d");
    assert!(s.d.status_line().contains("Not deleted: changes are off this run"), "{}", s.d.status_line());
    s.d.app.prefs.writes_env = None;
    s.keys("k");
    assert!(!s.d.app.focused_pane().unwrap().messages().iter().rev().nth(1).unwrap().own);
    assert!(!offered(&mut s));
    s.quiet();
    let before = s.requests();
    s.keys("m d");
    assert_eq!(s.d.app.question(), None);
    assert!(s.d.status_line().contains("This is not your message"), "{}", s.d.status_line());
    s.quiet();
    assert_eq!(s.requests(), before, "nothing was even read");
}

#[test]
fn the_message_asked_about_is_the_one_deleted_whatever_happens_meanwhile() {
    let mut s = SlackApp::new();
    let at = s.here();
    let before = s.post(&at, "one before");
    let ts = s.post(&at, TEXT);
    let after = s.post(&at, "one after");
    s.ask(ts);
    let more = s.post(&at, "one more");
    let channel = at.conversation().as_str().to_string();
    assert!(s.fake.delete_elsewhere(&channel, before));
    s.quiet();
    s.d.mouse(MouseEventKind::ScrollUp, 60, 10);
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), 60, 5);
    s.d.now += HELD;
    s.press('y');
    s.quiet();
    let sent = s.logged("chat.delete");
    assert_eq!(sent.len(), 1);
    assert!(sent[0].fields().contains(&("ts", &*ts.to_string())), "{}", sent[0].body);
    assert_eq!([ts, after, more].map(|ts| s.has(ts)), [false, true, true]);
}

#[test]
fn a_message_changed_or_gone_while_it_is_asked_about_is_not_deleted_and_that_is_said() {
    let changed = |s: &SlackApp, ts: Ts, text: &str, more: serde_json::Value| {
        let me = s.d.app.model.me(&s.ws).unwrap().as_str();
        let mut m = json!({"type": "message", "user": me, "text": text, "ts": ts.to_string()});
        m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        s.fake.push(&json!({"type": "message", "subtype": "message_changed", "hidden": true,
            "channel": s.here().conversation().as_str(), "ts": "1900000000.000200", "message": m}));
    };
    // Changed by another client: told live, or not at all until the yes.
    for live in [true, false] {
        let (mut s, ts) = asked();
        let channel = s.here().conversation().as_str().to_string();
        s.fake.change_elsewhere(&channel, ts, "at four");
        if live {
            changed(&s, ts, "at four", json!({"edited": {"user": "U1", "ts": "1900000000.000000"}}));
            s.until_shows("Not deleted: it changed, look again");
            assert!(!s.d.screen().contains("[ Delete ]"));
        }
        s.d.now += HELD;
        s.press('y');
        s.quiet();
        assert_eq!((s.deletions(), s.has(ts)), (0, true), "live {live}");
        if live {
            // The key answers nothing any more; closing does.
            assert_eq!(s.d.app.question(), Some(Question::Delete));
            s.d.now += HELD;
            s.keys("enter");
            assert_eq!(s.d.app.question(), None);
        } else {
            assert!(s.d.status_line().contains("Not deleted: it changed, look again"), "{}", s.d.status_line());
        }
    }
    // A link's preview is no change of the message: asked on, the pause anew.
    let (mut s, ts) = asked();
    s.d.now += HELD;
    s.keys("tab");
    let read = s.logged("conversations.history").len();
    changed(
        &s,
        ts,
        TEXT,
        json!({"attachments": [{"title": "A page", "text": "about it", "from_url": "https://x.example"}]}),
    );
    s.until_asked("conversations.history", read);
    s.quiet();
    assert!(s.d.screen().contains("[ Delete ]"), "{}", s.d.screen());
    s.press('y');
    untouched(&mut s, "held again");
    // The focus is on "Keep it" again, wherever it was.
    s.d.now += HELD;
    s.keys("enter");
    s.quiet();
    assert_eq!((s.deletions(), s.d.app.question()), (0, None));
    s.ask(ts);
    // Deleted by another client: said, and a `y` typed at that moment copies nothing.
    let channel = s.here().conversation().as_str().to_string();
    assert!(s.fake.delete_elsewhere(&channel, ts));
    s.fake.push(&json!({"type": "message", "subtype": "message_deleted", "hidden": true, "channel": channel,
        "ts": "1900000000.000300", "deleted_ts": ts.to_string()}));
    s.until_shows("The message is no longer there");
    assert!(s.d.screen().contains("The message is no longer there"), "{}", s.d.screen());
    copied(&mut s);
    s.d.now += HELD;
    s.press('y');
    assert!(!copied(&mut s));
    assert_eq!((s.deletions(), s.d.app.question()), (0, Some(Question::Delete)));
    s.keys("esc");
    assert_eq!(s.d.app.question(), None);
}

#[test]
fn until_the_message_is_read_and_when_it_cannot_be_only_the_safe_answer_is_there() {
    use slakio_fake::Fault;
    let mut s = SlackApp::new();
    let at = s.here();
    let ts = s.post(&at, TEXT);
    s.select(ts);
    s.fake.fail_next("conversations.history", Fault::Late(ms(400)));
    s.keys("m d");
    assert!(s.d.screen().contains("Reading the message"), "{}", s.d.screen());
    s.d.now += HELD;
    s.press('y');
    s.keys("tab enter");
    assert_eq!(s.d.app.question(), Some(Question::Delete), "nothing is answered with yes");
    assert!(!s.d.screen().contains("[ Delete ]"));
    s.read();
    untouched(&mut s, "keys from before it showed");
    s.keys("esc");
    s.d.now += HELD;
    // Read slowly, no key pressed: the pause is from when the message shows, not from the question.
    s.fake.fail_next("conversations.history", Fault::Late(ms(100)));
    s.keys("m d");
    s.d.now += Duration::from_secs(5);
    s.read();
    assert!(s.d.screen().contains("[ Delete ]"), "{}", s.d.screen());
    s.press('y');
    untouched(&mut s, "right as it showed");
    s.keys("esc");
    s.d.now += HELD;
    s.fake.fail_next("conversations.history", Fault::Malformed);
    s.keys("m d");
    s.quiet();
    assert!(s.d.screen().contains("Could not read the message: nothing was deleted"), "{}", s.d.screen());
    s.d.now += HELD;
    s.press('y');
    untouched(&mut s, "not read");
    s.d.now += HELD;
    s.keys("enter");
    assert_eq!((s.deletions(), s.d.app.question(), s.has(ts)), (0, None, true));
}

#[test]
fn an_admins_session_is_never_asked_to_delete_someone_elses_message() {
    let mut s = SlackApp::new();
    s.fake.set_admin(true);
    let theirs = s.d.app.focused_pane().unwrap().messages().iter().rev().find(|m| !m.own).unwrap().ts;
    s.select(theirs);
    s.keys("m d");
    s.quiet();
    s.d.now += HELD;
    s.press('y');
    s.quiet();
    assert_eq!((s.deletions(), s.d.app.question()), (0, None));
}

#[test]
fn it_reads_whole_at_every_size_in_both_languages() {
    for lang in [Lang::En, Lang::Ko] {
        let i18n = I18n::new(lang);
        let label = |l: Label| i18n.label(l).to_string();
        for (w, h) in [(80, 24), (50, 12), (50, 10), (160, 50)] {
            let mut s = SlackApp::with(w, h, lang);
            let at = s.here();
            let ts = s.post(&at, &"a long message that goes on ".repeat(12));
            let thread = s.thread(ts);
            s.post(&thread, "ok");
            s.ask(ts);
            // An early yes adds its line; everything still shows.
            s.press('y');
            let screen = s.d.screen();
            let flat = screen.split_whitespace().collect::<String>();
            let time = slakio_tui::time::hm(ts, &s.d.app.zone);
            let whole = [
                label(Label::DialogDeleteTitle),
                "#general".to_string(),
                time,
                "a long message".to_string(),
                "\u{2026}".to_string(),
                label(Label::DialogDeleteHeld),
                format!("[ {} ]", label(Label::DialogDeleteNo)),
                format!("[ {} ]", label(Label::DialogDeleteYes)),
            ];
            for words in whole {
                let words = words.split_whitespace().collect::<String>();
                assert!(flat.contains(&words), "{lang:?} {w}x{h}: no {words:?}\n{screen}");
            }
            // What it says of the end may wrap; its last word is there.
            let always = label(Label::DialogDeleteAlways);
            assert!(screen.contains(always.split_whitespace().last().unwrap()), "{lang:?} {w}x{h}\n{screen}");
            s.d.now += HELD;
            s.click(&format!("[ {} ]", label(Label::DialogDeleteYes)));
            s.quiet();
            assert_eq!(s.deletions(), 1, "{lang:?} {w}x{h}");
        }
    }
    // Too small to be drawn: no yes, by key or click, and held anew once it is drawn.
    let (mut s, _) = asked();
    s.d.now += HELD;
    s.d.app.handle_event(Term::Resize(40, 8), s.d.now);
    s.press('y');
    s.keys("tab enter");
    s.d.app.handle_event(Term::Resize(120, 40), s.d.now);
    s.press('y');
    untouched(&mut s, "unseen");
}

#[test]
fn which_answer_has_the_focus_shows_in_every_theme() {
    let (mut s, _) = asked();
    for theme in BUILTINS.iter().map(|t| (*t).clone()).chain([Theme::no_color()]) {
        s.d.app.theme = theme;
        let look = |s: &SlackApp, words: &str| {
            let (x, y) = s.find(words);
            s.d.buffer()[(x, y)].style()
        };
        let (no, yes) = (look(&s, "[ Keep it ]"), look(&s, "[ Delete ]"));
        assert_ne!(no, yes, "{}", s.d.app.theme.name);
        s.keys("tab");
        assert_eq!((look(&s, "[ Keep it ]"), look(&s, "[ Delete ]")), (yes, no), "{}", s.d.app.theme.name);
        s.keys("tab");
    }
}
