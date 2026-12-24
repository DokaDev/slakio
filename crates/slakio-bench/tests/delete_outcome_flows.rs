//! How a deletion ends, over the Slack backend and the tests' fake Slack: what its row and the
//! status line say, that nothing is ever asked of Slack twice, and what stays of a thread. Every
//! test counts the requests the fake received.

#[path = "../../slakio-tui/tests/support/demo.rs"]
mod demo;
#[path = "support/slack_app.rs"]
mod slack_app;

use serde_json::json;
use slack_app::{HELD, SlackApp};
use slakio_core::i18n::Lang;
use slakio_core::model::{System, Ts};
use slakio_fake::{Echo, Fault, Placeholder};
use slakio_tui::app::deleting::State;
use slakio_tui::app::dialog::Question;
use slakio_tui::app::sending::echo::Check;
use std::time::Duration;

const TEXT: &str = "The meeting is at three";

fn posted() -> (SlackApp, Ts) {
    let mut s = SlackApp::new();
    let at = s.here();
    let ts = s.post(&at, TEXT);
    (s, ts)
}

fn says(s: &SlackApp, words: &str, what: &str) {
    assert!(s.d.status_line().contains(words), "{what}: no {words:?} in {}", s.d.status_line());
}

/// The reads of one message the fake got.
fn reads(s: &SlackApp) -> usize {
    s.logged("conversations.history").len() + s.logged("conversations.replies").len()
}

/// A write answered with a server's error: Slack may have done it, or not.
fn lost() -> Fault {
    Fault::Status { status: 500, retry_after: None }
}

#[test]
fn each_refusal_says_why_leaves_the_message_and_is_never_sent_again() {
    type Set = fn(&mut SlackApp, Ts);
    let api = |code: &str| Fault::Api(code.to_string());
    let faults = [
        (api("cant_delete_message"), "Slack does not allow deleting it"),
        (api("no_permission"), "Slack does not allow deleting it"),
        (api("channel_not_found"), "Not deleted: you are not a member here"),
        (api("invalid_arguments"), "Slack refused to delete it (invalid_arguments)"),
        (Fault::Status { status: 429, retry_after: Some("12".into()) }, "Not deleted: Slack asks to wait 12s"),
    ];
    for (fault, words) in faults {
        let (mut s, ts) = posted();
        s.fake.fail_next("chat.delete", fault);
        s.delete(ts);
        says(&s, words, words);
        assert_eq!((s.deletions(), s.has(ts), s.d.app.deletion(&s.here(), ts)), (1, true, None), "{words}");
        s.wait(Duration::from_secs(120));
        s.quiet();
        assert_eq!(s.deletions(), 1, "{words}: never again by itself");
    }
    // Refused before anything leaves: by the look at the message, or by the switches and limits.
    let before: [(Set, &str); 4] = [
        (
            |s, ts| s.fake.change_elsewhere(s.here().conversation().as_str(), ts, "at four"),
            "Not deleted: it changed, look again",
        ),
        (|s, _| s.fake.fail_next("conversations.history", Fault::Malformed), "Not deleted: could not check, try again"),
        (|s, _| s.d.app.prefs.writes_env = Some("off".into()), "Not deleted: changes are off this run"),
        (|s, _| s.d.app.prefs.config.messages = "off".into(), "Deleting is off: :set messages=on"),
    ];
    for (set, words) in before {
        let (mut s, ts) = posted();
        s.ask(ts);
        set(&mut s, ts);
        s.d.now += HELD;
        s.press('y');
        s.quiet();
        says(&s, words, words);
        assert_eq!((s.deletions(), s.has(ts), s.d.app.deletion(&s.here(), ts)), (0, true, None), "{words}");
        s.wait(Duration::from_secs(120));
        s.quiet();
        assert_eq!(s.deletions(), 0, "{words}");
    }
}

/// The status line knows the backend's switches and ceilings by their words.
#[test]
fn the_backends_words_for_its_switches_are_the_ones_the_status_line_reads() {
    use slakio_slack::governor::{DELETE_RUN_REACHED, MESSAGES_OFF, WRITE_RUN_REACHED, WRITES_LOCKED};
    let words = [MESSAGES_OFF.detail(), WRITES_LOCKED.detail(), DELETE_RUN_REACHED.into(), WRITE_RUN_REACHED.into()];
    let known = [
        "sending messages is switched off",
        "writes are switched off for this run",
        "the deletion cap of this run is reached",
        "the write cap of this run is reached",
    ];
    assert_eq!(words, known, "app/deleting/words.rs has them too");
}

#[test]
fn a_message_that_got_its_first_reply_while_it_was_asked_about_leaves_its_placeholder() {
    let (mut s, root) = posted();
    s.fake.set_change_echo(Echo::Never);
    s.ask(root);
    let thread = s.thread(root);
    s.post(&thread, "wait, see this");
    s.d.now += HELD;
    s.press('y');
    s.quiet();
    let p = s.d.app.focused_pane().unwrap();
    let m = p.messages().iter().find(|m| m.ts == root).expect("a way to its reply");
    assert_eq!((m.system.as_ref(), s.deletions()), (Some(&System::Deleted), 1));
}

#[test]
fn a_look_too_old_when_its_turn_comes_deletes_nothing_and_says_to_try_again() {
    let (mut s, ts) = posted();
    s.ask(ts);
    s.d.now += HELD;
    s.fake.fail_next("conversations.history", Fault::Late(Duration::from_millis(150)));
    let asked = s.logged("conversations.history").len();
    s.press('y');
    s.until_asked("conversations.history", asked);
    s.clock.advance(Duration::from_secs(6));
    let here = s.here();
    s.until("the answer", |a| a.deletion(&here, ts).is_none());
    says(&s, "Not deleted: could not check, try again", "too old");
    assert_eq!((s.deletions(), s.has(ts)), (0, true));
    s.delete(ts);
    assert_eq!((s.deletions(), s.has(ts)), (1, false), "by hand it goes");
}

#[test]
fn the_sixth_deletion_in_a_minute_says_to_wait() {
    let mut s = SlackApp::new();
    let at = s.here();
    let all: Vec<Ts> = (0..6).map(|i| s.post(&at, &format!("note {i}"))).collect();
    for ts in &all {
        s.delete(*ts);
    }
    says(&s, "Not deleted: too many at once, wait", "the limit");
    assert_eq!((s.deletions(), s.has(all[5])), (5, true));
}

#[test]
fn a_message_slack_does_not_find_is_read_once_and_goes() {
    let (mut s, ts) = posted();
    let channel = s.here().conversation().as_str().to_string();
    s.fake.set_change_echo(Echo::Never);
    s.ask(ts);
    // It goes between the look and the deletion.
    s.fake.fail_next("chat.delete", Fault::Api("message_not_found".into()));
    s.d.now += HELD;
    s.press('y');
    let before = reads(&s);
    s.until_asked("chat.delete", 0);
    assert!(s.fake.delete_elsewhere(&channel, ts));
    s.quiet();
    says(&s, "The message is no longer there", "not found");
    assert!(reads(&s) <= before + 2, "read once more");
    assert_eq!((s.deletions(), s.has(ts), s.d.app.deletion(&s.here(), ts)), (1, false, None));
}

#[test]
fn a_lost_answer_is_settled_by_one_read_after_five_seconds_and_never_sent_again() {
    // Done, though the answer did not say so; and not done.
    for done in [true, false] {
        let (mut s, ts) = posted();
        s.fake.set_change_echo(Echo::Never);
        match done {
            true => s.fake.set_delete_answer(json!({"ok": true})),
            false => s.fake.fail_next("chat.delete", lost()),
        }
        s.delete(ts);
        let here = s.here();
        assert!(matches!(s.d.app.deletion(&here, ts), Some(State::Unsure(Check::Due(_)))));
        assert!(s.d.screen().contains("Not sure it was deleted"), "{}", s.d.screen());
        says(&s, "Not sure it was deleted: checking", "lost");
        let before = reads(&s);
        s.wait(Duration::from_millis(4_900));
        s.quiet();
        assert_eq!(reads(&s), before, "not before five seconds");
        assert_eq!(
            s.d.app.deadline().map(|at| at <= s.d.now + Duration::from_millis(100)),
            Some(true),
            "the loop wakes"
        );
        s.wait(Duration::from_millis(100));
        s.quiet();
        assert_eq!((reads(&s), s.has(ts)), (before + 1, !done), "one read");
        if done {
            says(&s, "Checked: the message was deleted", "settled");
            assert_eq!(s.d.app.deletion(&here, ts), None);
        } else {
            says(&s, "Checked: the message is still there", "settled");
            assert!(s.d.screen().contains("Still there when checked"));
        }
        s.wait(Duration::from_secs(600));
        s.quiet();
        assert_eq!((s.deletions(), reads(&s)), (1, before + 1), "nothing more by itself");
        if done {
            continue;
        }
        // `m l` reads again, once; a deletion told late takes the row; `m d` may ask again.
        s.select(ts);
        s.keys("m l");
        s.quiet();
        assert_eq!((s.deletions(), reads(&s)), (1, before + 2));
        s.delete(ts);
        assert_eq!((s.deletions(), s.has(ts), s.d.app.deletion(&here, ts)), (2, false, None));
    }
}

#[test]
fn a_read_that_fails_leaves_it_unknown_until_m_l_and_a_later_frame_settles_it() {
    let (mut s, ts) = posted();
    let here = s.here();
    s.fake.fail_next("chat.delete", lost());
    s.delete(ts);
    s.fake.fail_next("conversations.history", Fault::Malformed);
    s.wait(Duration::from_secs(5));
    s.quiet();
    assert_eq!(s.d.app.deletion(&here, ts), Some(State::Unsure(Check::Idle)));
    says(&s, "Could not check: m l checks again", "not read");
    let before = reads(&s);
    s.wait(Duration::from_secs(600));
    s.quiet();
    assert_eq!(reads(&s), before, "not by itself");
    s.select(ts);
    s.keys("m l");
    s.quiet();
    assert_eq!((reads(&s), s.d.app.deletion(&here, ts)), (before + 1, Some(State::Still)));
    // The bytes of a lost request may still arrive: Slack's word of it counts.
    s.fake.push(&json!({"type": "message", "subtype": "message_deleted", "hidden": true,
        "channel": here.conversation().as_str(), "ts": "1900000000.000300", "deleted_ts": ts.to_string()}));
    s.quiet();
    assert_eq!((s.has(ts), s.d.app.deletion(&here, ts), s.deletions()), (false, None, 1));
}

#[test]
fn an_unknown_delete_of_a_root_with_replies_is_known_as_done() {
    for hidden in [true, false] {
        for authors in [true, false] {
            for unknown in [true, false] {
                let (mut s, root) = posted();
                let thread = s.thread(root);
                let reply = s.post(&thread, "ok");
                s.fake.set_placeholder(Placeholder { hidden, authors });
                s.fake.set_change_echo(Echo::Never);
                if unknown {
                    s.fake.set_delete_answer(json!({"ok": true}));
                }
                s.ask(root);
                assert!(s.d.screen().contains("Its 1 reply stays."), "{}", s.d.screen());
                s.d.now += HELD;
                s.press('y');
                s.quiet();
                s.wait(Duration::from_secs(5));
                s.quiet();
                let what = format!("hidden {hidden}, the author's {authors}, unknown {unknown}");
                assert_eq!((s.deletions(), s.d.app.deletion(&s.here(), root)), (1, None), "{what}");
                let p = s.d.app.focused_pane().unwrap();
                let m = p.messages().iter().find(|m| m.ts == root).expect("its placeholder");
                assert_eq!(
                    (m.system.as_ref(), m.thread.map(|t| t.replies)),
                    (Some(&System::Deleted), Some(1)),
                    "{what}"
                );
                // The placeholder is not offered; its reply is still in the thread.
                s.select(root);
                s.keys("m d");
                assert_eq!(s.d.app.question(), None, "{what}");
                s.keys("enter");
                s.quiet();
                assert!(s.has(reply), "{what}");
            }
        }
    }
}

#[test]
fn a_reply_goes_from_its_thread_and_its_count_and_from_the_conversation_it_was_also_sent_to() {
    for also in [false, true] {
        for echo in [Echo::Never, Echo::First, Echo::After(Duration::from_millis(30))] {
            let (mut s, root) = posted();
            let thread = s.thread(root);
            s.post(&thread, "one");
            let reply = s.post_as(&thread, "two", also);
            s.fake.set_change_echo(echo);
            let conversation = s.here();
            s.select(root);
            s.keys("enter");
            s.quiet();
            // Asked in the conversation where it shows there, else in its thread.
            if also {
                s.keys("esc esc");
                assert_eq!(s.here(), conversation);
                let before = s.logged("conversations.replies").len();
                s.ask(reply);
                // Looked for in its thread, as it says itself.
                let asked = s.logged("conversations.replies");
                assert_eq!(asked.len(), before + 1);
                assert!(asked[before].fields().contains(&("ts", &*root.to_string())), "{}", asked[before].body);
                assert!(s.d.screen().contains("It goes from its thread and from #general."), "{}", s.d.screen());
            } else {
                assert_eq!(s.here(), thread);
                s.ask(reply);
            }
            s.d.now += HELD;
            s.press('y');
            s.quiet();
            assert_eq!(s.deletions(), 1);
            assert_eq!(s.d.app.open_panes().len(), 2, "no pane closed");
            for p in s.d.app.open_panes() {
                assert!(!p.messages().iter().any(|m| m.ts == reply), "also {also}");
                let m = p.messages().iter().find(|m| m.ts == root).expect("the root");
                assert_eq!(m.thread.map(|t| t.replies), Some(1), "also {also}: counted off once");
            }
        }
    }
}

#[test]
fn no_pane_closes_and_the_thread_of_a_message_gone_says_so() {
    let (mut s, root) = posted();
    s.select(root);
    s.keys("enter");
    s.quiet();
    s.keys("i");
    s.d.type_text("half a reply");
    let thread = s.here();
    s.keys("esc");
    s.delete(root);
    assert_eq!((s.deletions(), s.d.app.open_panes().len()), (1, 2));
    assert_eq!(s.here(), thread, "the keyboard stays");
    assert!(s.d.screen().contains("This message was deleted."), "{}", s.d.screen());
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "half a reply");
}

#[test]
fn drafts_insert_mode_unread_marks_and_the_selection_stay_as_they_were() {
    let mut s = SlackApp::new();
    let at = s.here();
    let first = s.post(&at, "first");
    let ts = s.post(&at, TEXT);
    let last = s.post(&at, "last");
    s.keys("i");
    s.d.type_text("a draft");
    s.keys("esc");
    let unread = |s: &SlackApp| -> Vec<(u32, u32)> {
        s.d.app.model.conversations().iter().map(|c| (c.unread, c.mentions)).collect()
    };
    let before = unread(&s);
    s.fake.fail_next("chat.delete", Fault::Pass);
    s.ask(ts);
    s.d.now += HELD;
    s.press('y');
    // Writing when the answer comes.
    s.d.now += HELD;
    s.keys("i");
    s.d.type_text(" on");
    s.quiet();
    let p = s.d.app.focused_pane().unwrap();
    assert_eq!((p.composer_text(), s.d.app.typing_text()), ("a draft on", true));
    assert_eq!((s.deletions(), s.has(ts), unread(&s)), (1, false, before));
    // Its neighbour is selected, and the newest one's deletion selects the one before.
    s.keys("esc");
    let selected = |s: &SlackApp| {
        s.d.app.focused_pane().unwrap().selected().map(|i| s.d.app.focused_pane().unwrap().messages()[i].ts)
    };
    assert_eq!(selected(&s), Some(last));
    s.delete(last);
    assert_eq!(selected(&s), Some(first));
}

#[test]
fn a_message_in_a_dm_is_deleted_there() {
    let mut s = SlackApp::new();
    let ws = s.ws.clone();
    let dm = s.d.app.model.conversations().iter().find(|c| c.workspace == ws && c.is_dm()).unwrap().name.clone();
    s.open(dm.unsanitized());
    let at = s.here();
    let ts = s.post(&at, TEXT);
    s.ask(ts);
    let who = s.d.app.model.destination(&s.d.app.i18n, &at).named();
    assert!(s.d.screen().contains(&format!("{who} \u{b7} ")) && !s.d.screen().contains(&format!("#{who}")));
    s.d.now += HELD;
    s.press('y');
    s.quiet();
    assert_eq!((s.deletions(), s.has(ts)), (1, false));
}

#[test]
fn quitting_asks_while_a_message_is_being_deleted() {
    let (mut s, ts) = posted();
    s.ask(ts);
    s.fake.fail_next("chat.delete", Fault::Hang);
    s.d.now += HELD;
    s.press('y');
    assert_eq!(s.d.app.deletion(&s.here(), ts), Some(State::UnderWay));
    // It is not asked about again meanwhile.
    s.d.now += HELD;
    s.keys("m d");
    assert_eq!(s.d.app.question(), None);
    s.keys(":");
    s.d.type_text("qa");
    s.keys("enter");
    assert_eq!((s.d.app.quit, s.d.app.question()), (false, Some(Question::Quit)));
    assert!(s.d.screen().contains("A message is still being deleted."), "{}", s.d.screen());
}

#[test]
fn its_row_says_what_is_known_at_every_width_in_both_languages() {
    for (lang, words) in [(Lang::En, "Deleting"), (Lang::Ko, "\u{C0AD}\u{C81C} \u{C911}")] {
        for (w, h) in [(80, 24), (50, 12), (160, 50)] {
            for compact in [false, true] {
                let mut s = SlackApp::with(w, h, lang);
                s.d.app.settings.compact = compact;
                let at = s.here();
                let ts = s.post(&at, "three");
                s.ask(ts);
                s.fake.fail_next("chat.delete", Fault::Hang);
                s.d.now += HELD;
                s.press('y');
                let screen = s.d.screen();
                assert!(screen.contains(words) && screen.contains("three"), "{lang:?} {w}x{h}\n{screen}");
            }
        }
    }
}
