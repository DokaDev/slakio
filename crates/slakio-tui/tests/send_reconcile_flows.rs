//! What becomes of a message sent whose end is not known (Slack's answer never came whole) or
//! whose place is not (Slack took it without saying where): one read of its conversation (or
//! thread), at least 5 seconds after the send ended, from a minute before the newest message
//! held when it was sent, finds it by its id (or by its text among the user's own messages
//! without one), or covering that time without it says it is not there; a read that does not
//! reach back so far, a failed one, one with nothing to reach back from, or one holding a
//! message of the user's without an id that could be it leaves it not known. Nothing is ever
//! sent again by itself, and nobody else's message settles it.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{
    answer_post, answer_recheck, fail_recheck, here, last_client, me, newest_ts, posts, push_live, rechecks, refused,
    slack_message, someone_else, unknown, wait,
};
use scripted::Scripted;
use slakio_core::backend::{Command, Connection, Envelope, Event, FailKind, Generation, Live, Request, WriteOutcome};
use slakio_core::model::{Target, Ts, UserId};
use slakio_tui::app::sending::echo::{Check, EchoState};
use slakio_world::World;
use std::time::Duration;

/// A minute, in a `Ts`'s microseconds: how far before the newest message held a read back starts.
const MINUTE: u64 = 60_000_000;

/// The state of the message sent last to `target`.
fn state(s: &Scripted, target: &Target) -> EchoState {
    s.d.app.echoes(target).last().expect("an echo").state.clone()
}

/// `text` sent to backend (its newest page in), and Slack's answer `outcome`: the target, and the
/// newest message held when it was sent.
fn sent(s: &mut Scripted, text: &str, outcome: WriteOutcome, ts: Option<Ts>) -> (Target, Ts) {
    s.writing("backend");
    let (target, newest) = (here(s), newest_ts(s));
    s.type_text(text);
    s.keys("enter");
    answer_post(s, outcome, ts);
    (target, newest)
}

#[test]
fn unknown_reads_once_after_5s_and_settles_sent_or_absent_or_stays_unknown_on_a_failed_read() {
    let mut s = Scripted::posting();
    let ended = s.d.now;
    let (target, newest) = sent(&mut s, "maybe", unknown(), None);
    assert!(matches!(state(&s, &target), EchoState::Unknown { .. }));
    // The loop wakes for it, and not before 5 s does it read.
    assert!(s.d.app.deadline().is_some_and(|at| at <= ended + Duration::from_secs(5)), "{:?}", s.d.app.deadline());
    wait(&mut s, Duration::from_millis(4_900));
    assert!(rechecks(&s).is_empty(), "too soon");
    wait(&mut s, Duration::from_millis(100));
    // Once, from a minute before the newest message held when it was sent.
    assert_eq!(rechecks(&s), [(target.clone(), Some(Ts(newest.0 - MINUTE)))]);
    for _ in 0..5 {
        wait(&mut s, Duration::from_secs(10));
    }
    assert_eq!(rechecks(&s).len(), 1, "read once");
    // There, by its id: sent, at its place.
    let at = Ts(newest.0 + 2_000_000);
    let mine = slack_message(at, &me(&s, &target), "maybe", Some(last_client(&s)));
    answer_recheck(&mut s, vec![mine], true);
    assert!(matches!(state(&s, &target), EchoState::Sent { ts, .. } if ts == at), "{:?}", state(&s, &target));
    // Not there, in a read that covers the time it was sent at: not sent, as far as Slack shows.
    let mut s = Scripted::posting();
    let (target, newest) = sent(&mut s, "maybe not", unknown(), None);
    wait(&mut s, Duration::from_secs(5));
    let other = slack_message(Ts(newest.0 + 1), &someone_else(), "hi", None);
    answer_recheck(&mut s, vec![other], true);
    assert_eq!(state(&s, &target), EchoState::Absent);
    // Wide enough for the whole notice beside the hint line's `Enter/Shift+Enter send`.
    s.d.app.resize(140, 40);
    assert!(s.d.status_line().contains("Slack does not show the message: send again or edit"), "{}", s.d.status_line());
    // The read failed: still not known, nothing read again on its own, nothing sent again.
    let mut s = Scripted::posting();
    let (target, _) = sent(&mut s, "who knows", unknown(), None);
    wait(&mut s, Duration::from_secs(5));
    fail_recheck(&mut s, FailKind::Network);
    assert_eq!(state(&s, &target), EchoState::Unknown { check: Check::Idle });
    for _ in 0..10 {
        wait(&mut s, Duration::from_secs(30));
    }
    assert_eq!((rechecks(&s).len(), posts(&s).len()), (1, 1), "nothing more by itself");
    assert!(s.d.app.unsent(), "still counts as not sent: quitting asks");
}

#[test]
fn a_local_clock_ahead_or_a_busy_channel_never_yields_absent_for_a_stored_post() {
    // The machine's clock a day ahead: the read still starts from the newest message held.
    fn tomorrow() -> Ts {
        Ts(1_900_000_000_000_000)
    }
    let mut s = Scripted::posting();
    s.d.app.clock = Some(tomorrow);
    let (target, newest) = sent(&mut s, "busy", unknown(), None);
    wait(&mut s, Duration::from_secs(5));
    assert_eq!(rechecks(&s), [(target.clone(), Some(Ts(newest.0 - MINUTE)))], "anchored to Slack's time");
    // A busy channel: the read did not reach back that far, and the message is not among the
    // newest. Not known still, never "not sent".
    let busy: Vec<_> =
        (1..=100).map(|k| slack_message(Ts(newest.0 + k * 1_000_000), &someone_else(), "chatter", None)).collect();
    answer_recheck(&mut s, busy, false);
    assert_eq!(state(&s, &target), EchoState::Unknown { check: Check::Idle });
    assert!(!s.d.status_line().contains("does not show"), "{}", s.d.status_line());
    assert_eq!(posts(&s).len(), 1);
}

#[test]
fn a_recheck_with_no_anchor_never_says_absent() {
    // Nothing held in the workspace to anchor to: no message read, no newest known of any
    // conversation.
    let mut snapshot = World::demo().snapshot().clone();
    for c in &mut snapshot.conversations {
        c.latest = None;
    }
    let mut s = Scripted::booted(true, Some(snapshot));
    s.b.caps.messages = true;
    s.d.app.backend = Some(s.b.caps);
    s.accept_first_sends();
    s.d.list_cursor_on("backend");
    s.keys("enter");
    // Its page asked, never answered.
    s.keys("i");
    let target = here(&s);
    s.type_text("into the void");
    s.keys("enter");
    answer_post(&mut s, unknown(), None);
    wait(&mut s, Duration::from_secs(5));
    assert_eq!(rechecks(&s), [(target.clone(), None)], "a read of the newest, from no time");
    // Even a read that claims to cover: there is no time it could cover.
    answer_recheck(&mut s, Vec::new(), true);
    assert_eq!(state(&s, &target), EchoState::Unknown { check: Check::Idle });
    assert!(!s.d.status_line().contains("does not show"), "{}", s.d.status_line());
}

#[test]
fn a_recheck_without_the_users_id_never_says_absent() {
    // The workspace does not say who the user is: no message read can be told to be theirs.
    let mut snapshot = World::demo().snapshot().clone();
    for w in &mut snapshot.workspaces {
        w.me = UserId::new("");
    }
    let mut s = Scripted::booted(true, Some(snapshot));
    s.b.caps.messages = true;
    s.d.app.backend = Some(s.b.caps);
    s.accept_first_sends();
    let (target, newest) = sent(&mut s, "whose?", unknown(), None);
    wait(&mut s, Duration::from_secs(5));
    assert_eq!(rechecks(&s), [(target.clone(), Some(Ts(newest.0 - MINUTE)))]);
    // A read that covers the time it was sent at, without it: still not known.
    answer_recheck(&mut s, Vec::new(), true);
    assert_eq!(state(&s, &target), EchoState::Unknown { check: Check::Idle });
    assert!(!s.d.status_line().contains("does not show"), "{}", s.d.status_line());
}

#[test]
fn the_text_fallback_decides_by_the_users_own_messages_without_an_id() {
    // Typed `a < b`: Slack keeps it escaped, as it was sent.
    const TYPED: &str = "a < b";
    const STORED: &str = "a &lt; b";
    let case = |messages: &dyn Fn(&Scripted, &Target, Ts) -> Vec<slakio_core::model::Message>| {
        let mut s = Scripted::posting();
        let (target, newest) = sent(&mut s, TYPED, unknown(), None);
        wait(&mut s, Duration::from_secs(5));
        let messages = messages(&s, &target, newest);
        answer_recheck(&mut s, messages, true);
        state(&s, &target)
    };
    let after = |newest: Ts| Ts(newest.0 + 3_000_000);
    let id = |b: u8| slakio_core::model::ClientMsgId::from_bytes([b; 16]);
    let not_known = EchoState::Unknown { check: Check::Idle };
    // The user's own, the same text, no id: it is that message.
    let own = case(&|s, t, newest| vec![slack_message(after(newest), &me(s, t), STORED, None)]);
    assert!(matches!(own, EchoState::Sent { ts, .. } if ts.0 > 0), "{own:?}");
    // Someone else's message with an id changes nothing: the user's own without one is it.
    let with_id = case(&|s, t, newest| {
        vec![
            slack_message(Ts(newest.0 + 1), &someone_else(), "hello", Some(id(5))),
            slack_message(after(newest), &me(s, t), STORED, None),
        ]
    });
    assert!(matches!(with_id, EchoState::Sent { .. }), "{with_id:?}");
    // Someone else's with the same text: not the user's.
    let theirs = case(&|_, _, newest| vec![slack_message(after(newest), &someone_else(), STORED, None)]);
    assert_eq!(theirs, EchoState::Absent);
    // The user's own sent from elsewhere (an id of its own): another message, no doubt.
    let elsewhere = case(&|s, t, newest| vec![slack_message(after(newest), &me(s, t), "elsewhere", Some(id(7)))]);
    assert_eq!(elsewhere, EchoState::Absent);
    // The user's own without an id and another text (as Slack may change a text, here the
    // typed one): it may be that message, so not known, never not there.
    let typed = case(&|s, t, newest| vec![slack_message(after(newest), &me(s, t), TYPED, None)]);
    assert_eq!(typed, not_known);
    let changed = case(&|s, t, newest| {
        vec![
            slack_message(Ts(newest.0 + 1), &someone_else(), "hello", Some(id(5))),
            slack_message(after(newest), &me(s, t), "a &lt; <https://b>", None),
        ]
    });
    assert_eq!(changed, not_known);
    // The user's own with that text from before the read's start: an older one.
    let older = case(&|s, t, newest| vec![slack_message(Ts(newest.0 - 2 * MINUTE), &me(s, t), STORED, None)]);
    assert_eq!(older, EchoState::Absent);
}

#[test]
fn our_post_kept_under_another_id_with_its_text_is_never_said_not_there() {
    // Typed `a < b`: Slack keeps it escaped, as it was sent.
    let case = |by: &dyn Fn(&Scripted, &Target) -> UserId, text: &str| {
        let mut s = Scripted::posting();
        let (target, newest) = sent(&mut s, "a < b", unknown(), None);
        wait(&mut s, Duration::from_secs(5));
        let other = slakio_core::model::ClientMsgId::from_bytes([9; 16]);
        let kept = slack_message(Ts(newest.0 + 3_000_000), &by(&s, &target), text, Some(other));
        answer_recheck(&mut s, vec![kept], true);
        (s, target)
    };
    // The user's own with the text sent under another id (Slack may keep an id of its own): it may
    // be that message, so not known, never not there, and never offered to send again.
    let (mut s, target) = case(&me, "a &lt; b");
    assert_eq!(state(&s, &target), EchoState::Unknown { check: Check::Idle });
    assert!(!s.d.status_line().contains("does not show"), "{}", s.d.status_line());
    s.keys("esc");
    s.d.now += Duration::from_millis(400);
    s.keys("j j");
    assert_eq!(s.d.app.selected_echo(), Some(last_client(&s)));
    s.keys("m m");
    let menu = s.d.app.menu_rows();
    s.keys("esc");
    assert!(menu.iter().all(|(_, label)| label != "Send again"), "{menu:?}");
    s.keys("m s");
    assert_eq!(posts(&s).len(), 1, "nothing sent again");
    // The user's own under another id with another text: another message, not this one.
    let (s, target) = case(&me, "elsewhere");
    assert_eq!(state(&s, &target), EchoState::Absent);
    // Someone else's with the text sent: never the user's.
    let (s, target) = case(&|_, _| someone_else(), "a &lt; b");
    assert_eq!(state(&s, &target), EchoState::Absent);
}

#[test]
fn sent_unplaced_is_placed_by_a_recheck_and_never_becomes_absent() {
    let mut s = Scripted::posting();
    let (target, newest) = sent(&mut s, "placed later", WriteOutcome::Applied, None);
    assert!(matches!(state(&s, &target), EchoState::SentUnplaced { check: Check::Due(_) }));
    assert!(!s.d.app.unsent(), "Slack took it");
    wait(&mut s, Duration::from_secs(5));
    assert_eq!(rechecks(&s), [(target.clone(), Some(Ts(newest.0 - MINUTE)))]);
    // A covering read without it: Slack said it took it, so it stays sent, its place not known.
    answer_recheck(&mut s, Vec::new(), true);
    assert_eq!(state(&s, &target), EchoState::SentUnplaced { check: Check::Idle });
    assert!(!s.d.status_line().contains("does not show"), "{}", s.d.status_line());
    // A failed read: the same.
    let mut s = Scripted::posting();
    let (target, _) = sent(&mut s, "placed later", WriteOutcome::Applied, None);
    wait(&mut s, Duration::from_secs(5));
    fail_recheck(&mut s, FailKind::Network);
    assert_eq!(state(&s, &target), EchoState::SentUnplaced { check: Check::Idle });
    // Found by its id: placed.
    let mut s = Scripted::posting();
    let (target, newest) = sent(&mut s, "placed", WriteOutcome::Applied, None);
    wait(&mut s, Duration::from_secs(5));
    let at = Ts(newest.0 + 4_000_000);
    let mine = slack_message(at, &me(&s, &target), "placed", Some(last_client(&s)));
    answer_recheck(&mut s, vec![mine], true);
    assert!(matches!(state(&s, &target), EchoState::Sent { ts, .. } if ts == at));
    assert_eq!(posts(&s).len(), 1);
}

#[test]
fn a_message_of_someone_else_with_our_client_msg_id_settles_nothing() {
    // Live, while it is on its way.
    let mut s = Scripted::posting();
    s.writing("backend");
    let target = here(&s);
    let newest = newest_ts(&s);
    s.type_text("mine");
    s.keys("enter");
    let ours = last_client(&s);
    let copied = slack_message(Ts(newest.0 + 1_000_000), &someone_else(), "mine", Some(ours));
    push_live(&mut s, &target, copied.clone());
    assert_eq!(state(&s, &target), EchoState::Sending);
    // On a page read after Slack's answer, and taken: live updates back, the conversation is
    // read again.
    let at = Ts(newest.0 + 2_000_000);
    answer_post(&mut s, WriteOutcome::Applied, Some(at));
    let state_now = Connection::Connected { catch_up: true };
    let live = Live::Connection { workspace: target.workspace().clone(), state: state_now };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
    let again = |r: &&Request| matches!(&r.command, Command::Catchup { target: t, .. } if *t == target);
    let i = s.b.held.iter().position(|r| again(&r)).expect("read again");
    let mut answer = s.b.reply(i);
    let Event::History(page) = &mut answer.event else { panic!("a page") };
    let mut theirs = copied.clone();
    theirs.ts = at;
    page.messages.push(theirs);
    s.b.push(answer);
    s.pump();
    assert!(matches!(state(&s, &target), EchoState::Sent { .. }), "{:?}", state(&s, &target));
    // In a read back after an unknown end, even one that covers: not the user's.
    let mut s = Scripted::posting();
    let (target, newest) = sent(&mut s, "mine", unknown(), None);
    let ours = last_client(&s);
    wait(&mut s, Duration::from_secs(5));
    let copied = slack_message(Ts(newest.0 + 1_000_000), &someone_else(), "mine", Some(ours));
    answer_recheck(&mut s, vec![copied], false);
    assert_eq!(state(&s, &target), EchoState::Unknown { check: Check::Idle });
    // Refused: nothing to read back, ever.
    let mut s = Scripted::posting();
    sent(&mut s, "refused", refused(FailKind::Network), None);
    wait(&mut s, Duration::from_secs(30));
    assert!(rechecks(&s).is_empty());
}
