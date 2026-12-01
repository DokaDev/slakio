//! Reacting from the timeline over a scripted backend that may react (as Slack's): `:react` and
//! `:unreact` on the selected message draw at once and are sent once; Slack's answer settles them
//! (applied, refused: rolled back in the same frame, unknown: kept as asked and the message read
//! again once); reads asked before an answer never undo it; a second gesture on a reaction on its
//! way sends nothing; nothing is ever sent again without a gesture; `u` undoes the last one while
//! its notice shows in its pane.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/scripted.rs"]
mod scripted;

use scripted::Scripted;
use slakio_core::backend::{Command, Envelope, Event, FailKind, Generation, Live, Reacted, Request, WriteOutcome};
use slakio_core::emoji_name::EmojiName;
use slakio_core::i18n::Lang;
use slakio_core::model::{ConversationId, Target, Ts, UserId, WorkspaceId};
use std::time::Duration;

/// The open conversation's workspace, the selected message, and the user.
struct At {
    ws: WorkspaceId,
    conversation: ConversationId,
    ts: Ts,
    me: UserId,
}

/// Over a backend that may react, `name` open, its newest page in, its newest message selected.
fn opened(name: &str) -> (Scripted, At) {
    let mut s = reacting();
    s.d.list_cursor_on(name);
    s.keys("enter");
    s.b.answer(0);
    s.pump();
    s.keys("k");
    let p = s.d.app.focused_pane().expect("a pane");
    let target = p.target().clone();
    let ts = p.messages()[p.selected().expect("a message selected")].ts;
    let me = s.d.app.model.me(target.workspace()).unwrap().clone();
    let at = At { ws: target.workspace().clone(), conversation: target.conversation().clone(), ts, me };
    (s, at)
}

/// Booted over a scripted backend that may react (as Slack's: read-only but for reactions).
fn reacting() -> Scripted {
    let mut s = Scripted::booted(true, None);
    s.b.caps.reactions = true;
    s.d.app.backend = Some(s.b.caps);
    s
}

/// Run `:text` as typed, the backend the scripted one.
fn command(s: &mut Scripted, text: &str) {
    use ratatui::crossterm::event::{Event as Term, KeyCode, KeyEvent, KeyModifiers};
    s.keys(":");
    for c in text.chars() {
        s.d.app.handle_event(Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), s.d.now);
    }
    s.keys("enter");
}

/// The reactions of the selected message of the focused pane as drawn: (name, count, mine).
fn drawn(s: &Scripted) -> Vec<(String, u32, bool)> {
    let p = s.d.app.focused_pane().unwrap();
    let m = &p.messages()[p.selected().unwrap()];
    s.d.app.drawn_reactions(p.target(), m).iter().map(|r| (r.name.as_str().to_string(), r.count, r.mine)).collect()
}

/// The same message's reactions as confirmed (the timeline's own).
fn confirmed(s: &Scripted) -> Vec<(String, u32, bool)> {
    let p = s.d.app.focused_pane().unwrap();
    let m = &p.messages()[p.selected().unwrap()];
    m.reactions.iter().map(|r| (r.name.as_str().to_string(), r.count, r.mine)).collect()
}

/// The user's own reaction `name` in `list`: its count, when it is theirs.
fn mine(list: &[(String, u32, bool)], name: &str) -> Option<u32> {
    list.iter().find(|(n, _, m)| n == name && *m).map(|(_, c, _)| *c)
}

/// The count of reaction `name` in `list` (0 when it is not there).
fn count(list: &[(String, u32, bool)], name: &str) -> u32 {
    list.iter().find(|(n, ..)| n == name).map_or(0, |(_, c, _)| *c)
}

fn is_write(r: &Request) -> bool {
    matches!(r.command, Command::React { .. })
}

fn is_reread(r: &Request) -> bool {
    matches!(r.command, Command::Reread { .. })
}

/// Every reaction request the backend got (held or carried out).
fn writes(s: &Scripted) -> usize {
    s.b.held.iter().chain(&s.b.log).filter(|r| is_write(r)).count()
}

/// Every read of a message again the backend got (held or carried out).
fn rereads(s: &Scripted) -> Vec<Request> {
    s.b.held.iter().chain(&s.b.log).filter(|r| is_reread(r)).cloned().collect()
}

/// The index in `held` of the first request `which` says.
fn held(s: &Scripted, which: fn(&Request) -> bool) -> usize {
    s.b.held.iter().position(which).expect("such a request held")
}

/// Answer the first reaction held with `outcome` (applied ones as the demo world does).
fn answer_write(s: &mut Scripted, outcome: WriteOutcome) {
    let i = held(s, is_write);
    if outcome == WriteOutcome::Applied {
        s.b.answer(i);
    } else {
        let r = s.b.held.remove(i);
        s.b.log.push(r.clone());
        let Command::React { conversation, ts, name, add } = r.command else { unreachable!() };
        let event = Event::Reacted(Box::new(Reacted { request: r.id, conversation, ts, name, add, outcome }));
        s.b.push(Envelope { generation: r.id, event });
    }
    s.pump();
}

fn unknown() -> WriteOutcome {
    WriteOutcome::Unknown { kind: FailKind::Network, detail: "timed out".to_string() }
}

fn refused(code: &str) -> WriteOutcome {
    WriteOutcome::Refused { kind: FailKind::Api { code: code.to_string() }, detail: String::new() }
}

/// Fail the first read of a message again held, as carried out.
fn fail_reread(s: &mut Scripted) {
    let i = held(s, is_reread);
    s.b.log.push(s.b.held[i].clone());
    s.b.fail(i, FailKind::Network);
    s.pump();
}

/// Let the notice showing go.
fn later(s: &mut Scripted, by: Duration) {
    s.d.now += by;
    s.d.app.on_tick(s.d.now);
}

/// Slack's live word that the user added (`added`) or removed `name` on the message.
fn echo(s: &mut Scripted, at: &At, name: &str, added: bool) {
    let live = Live::Reaction {
        workspace: at.ws.clone(),
        conversation: at.conversation.clone(),
        ts: at.ts,
        name: EmojiName::parse(name).unwrap(),
        user: at.me.clone(),
        added,
    };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
}

#[test]
fn react_shows_at_once_and_stays_after_applied() {
    let (mut s, _) = opened("deploys");
    let before = count(&drawn(&s), "rocket");
    command(&mut s, "react rocket");
    assert_eq!(s.b.held.iter().filter(|r| is_write(r)).count(), 1, "sent once: {}", s.d.status_line());
    let r = s.b.held.iter().find(|r| is_write(r)).unwrap();
    assert!(r.workspace.is_some(), "a reaction names its workspace");
    assert_eq!(mine(&drawn(&s), "rocket"), Some(before + 1), "drawn at once");
    assert_eq!(count(&confirmed(&s), "rocket"), before, "not confirmed yet");
    answer_write(&mut s, WriteOutcome::Applied);
    assert_eq!(mine(&drawn(&s), "rocket"), Some(before + 1), "stays");
    assert_eq!(mine(&confirmed(&s), "rocket"), Some(before + 1), "confirmed");
    assert!(s.d.status_line().contains("Reacted with :rocket:"), "{}", s.d.status_line());
    assert!(s.d.screen().contains("\u{1F680}"), "the chip is drawn");
    assert_eq!(writes(&s), 1);
}

#[test]
fn refused_rolls_back_in_the_same_frame_with_the_toast_in_en_and_ko() {
    let cases = [
        ("too_many_reactions", "cannot take more reactions", "\u{B354} \u{B2EC} \u{C218} \u{C5C6}"),
        ("invalid_name", "Slack has no emoji :rocket:", "Slack\u{C5D0} :rocket:"),
        ("is_archived", "Reactions are not allowed here", "\u{C5EC}\u{AE30}\u{C5D0}\u{B294}"),
        ("message_not_found", "The message is gone", "\u{C5C6}\u{C5B4}\u{C84C}"),
        ("fatal_error", "Slack refused the reaction (fatal_error)", "(fatal_error)"),
    ];
    for (code, en, ko) in cases {
        for (lang, words) in [(Lang::En, en), (Lang::Ko, ko)] {
            let (mut s, _) = opened("deploys");
            s.d.app.i18n = slakio_core::i18n::I18n::new(lang);
            let before = drawn(&s);
            command(&mut s, "react rocket");
            assert_ne!(drawn(&s), before);
            answer_write(&mut s, refused(code));
            assert_eq!(drawn(&s), before, "{code}: rolled back");
            assert!(s.d.status_line().contains(words), "{code} {lang:?}: {}", s.d.status_line());
        }
    }
    // Slack asked to slow down: when to try again is said.
    let (mut s, _) = opened("deploys");
    command(&mut s, "react rocket");
    let slow = FailKind::RateLimited { retry_after: Some(Duration::from_secs(12)) };
    answer_write(&mut s, WriteOutcome::Refused { kind: slow, detail: String::new() });
    assert!(s.d.status_line().contains("try again in 12s"), "{}", s.d.status_line());
}

#[test]
fn unknown_keeps_the_intent_blocks_gestures_and_reads_the_message_once() {
    let (mut s, at) = opened("deploys");
    let before = count(&drawn(&s), "rocket");
    command(&mut s, "react rocket");
    answer_write(&mut s, unknown());
    assert_eq!(mine(&drawn(&s), "rocket"), Some(before + 1), "the user's last word stays drawn");
    assert!(s.d.status_line().contains("Not sure the reaction was sent"), "{}", s.d.status_line());
    let asked = rereads(&s);
    assert_eq!(asked.len(), 1, "read once");
    let target = Target::Conversation { workspace: at.ws.clone(), conversation: at.conversation.clone() };
    assert_eq!(asked[0].command, Command::Reread { target, at: at.ts });
    // A gesture on it sends nothing while it is not settled.
    later(&mut s, Duration::from_secs(7));
    command(&mut s, "unreact rocket");
    command(&mut s, "react rocket");
    assert_eq!(writes(&s), 1);
    assert!(s.d.status_line().contains("Still checking the last reaction"), "{}", s.d.status_line());
    // The read says Slack has it not: settled so.
    let i = held(&s, is_reread);
    s.b.answer(i);
    s.pump();
    assert_eq!(count(&drawn(&s), "rocket"), before, "as Slack has it");
    assert_eq!(rereads(&s).len(), 1, "nothing read again");
    command(&mut s, "react rocket");
    assert_eq!(writes(&s), 2, "a gesture sends again once settled");
}

#[test]
fn unknown_on_a_reply_reconciles_through_conversations_replies() {
    let mut s = reacting();
    s.d.list_cursor_on("deploys");
    s.keys("enter");
    s.b.answer(0);
    s.pump();
    // The first message with replies: its thread opened, its newest reply selected.
    let p = s.d.app.focused_pane().unwrap();
    let parent = p.messages().iter().rposition(|m| m.thread.is_some()).expect("a thread");
    let k = p.messages().len() - parent;
    s.keys(&vec!["k"; k].join(" "));
    s.keys("enter");
    let i = held(&s, |r| matches!(&r.command, Command::History { target: Target::Thread { .. }, .. }));
    s.b.answer(i);
    s.pump();
    s.keys("G k");
    let p = s.d.app.focused_pane().unwrap();
    let thread = p.target().clone();
    let reply = p.messages()[p.selected().unwrap()].ts;
    assert!(matches!(thread, Target::Thread { thread, .. } if thread != reply), "a reply selected");
    command(&mut s, "react rocket");
    answer_write(&mut s, unknown());
    let asked = rereads(&s);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].command, Command::Reread { target: thread, at: reply }, "with its thread");
    let i = held(&s, is_reread);
    s.b.answer(i);
    s.pump();
    assert_eq!(mine(&drawn(&s), "rocket"), None, "settled as the thread read says");
}

#[test]
fn unknown_clears_only_on_a_read_issued_after_or_an_echo() {
    let (mut s, at) = opened("deploys");
    let before = count(&drawn(&s), "rocket");
    // A catch-up of the conversation asked before the outcome: its answer settles nothing.
    command(&mut s, "react rocket");
    s.b.push(Envelope {
        generation: Generation::PUSHED,
        event: Event::Live(Box::new(Live::Connection {
            workspace: at.ws.clone(),
            state: slakio_core::backend::Connection::Connected { catch_up: true },
        })),
    });
    s.pump();
    let catchup = held(&s, |r| matches!(r.command, Command::Catchup { .. }));
    answer_write(&mut s, unknown());
    let catchup = s.b.held.iter().position(|r| matches!(r.command, Command::Catchup { .. })).unwrap_or(catchup);
    s.b.answer(catchup);
    s.pump();
    assert_eq!(mine(&drawn(&s), "rocket"), Some(before + 1), "a read asked before settles nothing");
    // The reconcile read failed: it stays.
    fail_reread(&mut s);
    assert_eq!(mine(&drawn(&s), "rocket"), Some(before + 1), "still unknown");
    // Slack's live word of the user's own: settled the way it says.
    echo(&mut s, &at, "rocket", true);
    assert_eq!(mine(&confirmed(&s), "rocket"), Some(before + 1));
    command(&mut s, "unreact rocket");
    assert_eq!(writes(&s), 2, "settled: a gesture sends");
    // Unknown again; a catch-up asked after it settles it as Slack has it.
    answer_write(&mut s, unknown());
    fail_reread(&mut s);
    assert_eq!(mine(&drawn(&s), "rocket"), None, "drawn as asked (removed)");
    later(&mut s, Duration::from_secs(7));
    command(&mut s, "react rocket");
    assert_eq!(writes(&s), 2, "not settled yet");
    connected_again(&mut s, &at);
    let i = held(&s, |r| matches!(r.command, Command::Catchup { .. }));
    s.b.answer(i);
    s.pump();
    assert_eq!(mine(&drawn(&s), "rocket"), None, "as the read says");
    command(&mut s, "react rocket");
    assert_eq!(writes(&s), 3, "settled by a read asked after");
}

/// The live updates of `at`'s workspace came back: its open conversations are read again.
fn connected_again(s: &mut Scripted, at: &At) {
    let state = slakio_core::backend::Connection::Connected { catch_up: true };
    let live = Live::Connection { workspace: at.ws.clone(), state };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
}

#[test]
fn a_failed_reconcile_read_keeps_unknown_and_reads_nothing_more() {
    let (mut s, _) = opened("deploys");
    let before = count(&drawn(&s), "rocket");
    command(&mut s, "react rocket");
    answer_write(&mut s, unknown());
    fail_reread(&mut s);
    assert_eq!(mine(&drawn(&s), "rocket"), Some(before + 1), "stays as asked");
    s.keys("r");
    for _ in 0..5 {
        s.d.now += Duration::from_secs(20 * 60);
        s.d.app.on_tick(s.d.now);
        s.pump();
    }
    assert_eq!(rereads(&s).len(), 1, "never read again by itself");
    assert_eq!(writes(&s), 1, "never sent again");
    command(&mut s, "react rocket");
    assert_eq!(writes(&s), 1, "a gesture on it still sends nothing");
}

#[test]
fn a_read_issued_before_an_applied_write_does_not_undo_it() {
    let (mut s, at) = opened("deploys");
    let before = count(&drawn(&s), "rocket");
    // A catch-up is asked (live updates came back), then the reaction; Slack read the page first.
    s.b.push(Envelope {
        generation: Generation::PUSHED,
        event: Event::Live(Box::new(Live::Connection {
            workspace: at.ws.clone(),
            state: slakio_core::backend::Connection::Connected { catch_up: true },
        })),
    });
    s.pump();
    let i = held(&s, |r| matches!(r.command, Command::Catchup { .. }));
    let stale = s.b.reply(i);
    command(&mut s, "react rocket");
    answer_write(&mut s, WriteOutcome::Applied);
    assert_eq!(mine(&confirmed(&s), "rocket"), Some(before + 1));
    // The page read before the write lands after its answer: the write stays.
    s.b.push(stale);
    s.pump();
    assert_eq!(mine(&confirmed(&s), "rocket"), Some(before + 1), "a stale read does not undo it");
    assert_eq!(mine(&drawn(&s), "rocket"), Some(before + 1));
}

#[test]
fn picking_thumbsup_when_plus1_is_mine_removes_plus1_and_never_adds_a_chip() {
    let (mut s, _) = opened("deploys");
    command(&mut s, "react +1");
    answer_write(&mut s, WriteOutcome::Applied);
    let with = drawn(&s);
    let plus = mine(&with, "+1").expect("+1 is mine");
    command(&mut s, "react thumbsup");
    assert_eq!(writes(&s), 1, "already mine: nothing sent");
    assert!(s.d.status_line().contains("You reacted with :+1: already"), "{}", s.d.status_line());
    command(&mut s, "unreact thumbsup");
    let r = s.b.held.iter().find(|r| is_write(r)).expect("sent");
    assert!(matches!(&r.command, Command::React { name, add: false, .. } if name.as_str() == "+1"), "{r:?}");
    answer_write(&mut s, WriteOutcome::Applied);
    let after = drawn(&s);
    assert_eq!(count(&after, "+1"), plus - 1);
    assert!(!after.iter().any(|(n, ..)| n == "thumbsup"), "no chip of another name: {after:?}");
    assert_eq!(after.len() + usize::from(plus == 1), with.len());
}

#[test]
fn an_applied_custom_alias_goes_unknown_and_reconciles() {
    let (mut s, at) = opened("deploys");
    // The workspace's own list, read as a frame wants it.
    let _ = s.d.app.images.customs.get(&at.ws, "blob-dance");
    s.d.app.ask_images(s.d.now);
    s.pump();
    let i = held(&s, |r| r.command == Command::Emoji);
    s.b.answer(i);
    s.pump();
    let before = drawn(&s);
    command(&mut s, "react blob-dance");
    assert_eq!(writes(&s), 1);
    answer_write(&mut s, WriteOutcome::Applied);
    assert!(s.d.status_line().contains("Reacted with :blob-dance:"), "{}", s.d.status_line());
    assert_eq!(mine(&drawn(&s), "blob-dance"), Some(1), "drawn as asked");
    assert_eq!(confirmed(&s), before, "not confirmed: Slack may keep it under another name");
    assert_eq!(rereads(&s).len(), 1, "read again once");
    command(&mut s, "unreact blob-dance");
    assert_eq!(writes(&s), 1, "not settled: nothing sent");
    let i = held(&s, is_reread);
    s.b.answer(i);
    s.pump();
    assert_eq!(mine(&confirmed(&s), "blob-dance"), Some(1), "as Slack keeps it");
    assert_eq!(mine(&drawn(&s), "blob-dance"), Some(1));
}

#[test]
fn echo_before_answer_and_answer_before_echo_count_once() {
    for echo_first in [true, false] {
        let (mut s, at) = opened("deploys");
        let before = count(&drawn(&s), "rocket");
        command(&mut s, "react rocket");
        if echo_first {
            echo(&mut s, &at, "rocket", true);
            answer_write(&mut s, WriteOutcome::Applied);
        } else {
            answer_write(&mut s, WriteOutcome::Applied);
            echo(&mut s, &at, "rocket", true);
        }
        assert_eq!(mine(&drawn(&s), "rocket"), Some(before + 1), "echo first: {echo_first}");
        assert_eq!(mine(&confirmed(&s), "rocket"), Some(before + 1), "echo first: {echo_first}");
    }
}

#[test]
fn a_second_gesture_on_a_pending_or_unknown_key_sends_nothing() {
    let (mut s, _) = opened("deploys");
    command(&mut s, "react rocket");
    command(&mut s, "unreact rocket");
    command(&mut s, "react rocket");
    assert_eq!(writes(&s), 1);
    assert!(s.d.status_line().contains("Still sending the last reaction"), "{}", s.d.status_line());
    // Another emoji of the same message may be on its way at once.
    command(&mut s, "react eyes");
    assert_eq!(writes(&s), 2);
    answer_write(&mut s, unknown());
    later(&mut s, Duration::from_secs(7));
    command(&mut s, "unreact rocket");
    assert_eq!(writes(&s), 2);
    assert!(s.d.status_line().contains("Still checking the last reaction"), "{}", s.d.status_line());
}

#[test]
fn after_every_write_failure_r_and_any_backoff_send_nothing_more() {
    let outcomes = [
        WriteOutcome::Refused {
            kind: FailKind::RateLimited { retry_after: Some(Duration::from_secs(5)) },
            detail: String::new(),
        },
        WriteOutcome::Refused { kind: FailKind::Network, detail: String::new() },
        WriteOutcome::Refused { kind: FailKind::Offline, detail: "the network is switched off".to_string() },
        WriteOutcome::Refused { kind: FailKind::Busy, detail: String::new() },
        refused("internal_error"),
        unknown(),
    ];
    for outcome in outcomes {
        let (mut s, _) = opened("deploys");
        command(&mut s, "react rocket");
        answer_write(&mut s, outcome.clone());
        if s.b.held.iter().any(is_reread) {
            fail_reread(&mut s);
        }
        s.keys("r");
        for _ in 0..8 {
            s.d.now += Duration::from_secs(16 * 60);
            s.d.app.on_tick(s.d.now);
            s.pump();
            s.keys("r");
        }
        assert_eq!(writes(&s), 1, "{outcome:?}: one request for one gesture");
    }
}

#[test]
fn reactions_off_refuses_new_and_queued_writes_and_lets_one_in_flight_finish() {
    let (mut s, _) = opened("deploys");
    let before = drawn(&s);
    command(&mut s, "react rocket");
    command(&mut s, "react eyes");
    assert_eq!(writes(&s), 2);
    command(&mut s, "set reactions=off");
    // The one on the wire finishes; the one waiting its turn is refused by the switch.
    answer_write(&mut s, WriteOutcome::Applied);
    let off = WriteOutcome::Refused { kind: FailKind::Offline, detail: "reactions are switched off".to_string() };
    answer_write(&mut s, off);
    assert!(s.d.status_line().contains("Reactions are off: :set reactions=on"), "{}", s.d.status_line());
    let after = drawn(&s);
    assert!(mine(&after, "rocket").is_some(), "the one in flight finished");
    assert_eq!(count(&after, "eyes"), count(&before, "eyes"), "the queued one rolled back");
    command(&mut s, "react tada");
    assert_eq!(writes(&s), 2, "a new one is not sent");
    assert!(s.d.status_line().contains("Reactions are off"), "{}", s.d.status_line());
}

#[test]
fn setting_off_sends_nothing() {
    let (mut s, _) = opened("deploys");
    command(&mut s, "set reactions=off");
    let before = drawn(&s);
    command(&mut s, "react rocket");
    s.keys("u");
    assert_eq!(writes(&s), 0);
    assert_eq!(drawn(&s), before);
    assert!(s.d.status_line().contains("Reactions are off: :set reactions=on"), "{}", s.d.status_line());
    // `SLAKIO_WRITES=off` with the setting on: nothing either.
    let (mut s, _) = opened("deploys");
    s.d.app.prefs.writes_env = Some("off".to_string());
    command(&mut s, "react rocket");
    assert_eq!(writes(&s), 0);
    assert!(s.d.status_line().contains("Reactions are switched off for this run"), "{}", s.d.status_line());
    // The network off: nothing either.
    let (mut s, _) = opened("deploys");
    command(&mut s, "net off");
    command(&mut s, "react rocket");
    assert_eq!(writes(&s), 0);
    assert!(s.d.status_line().contains("Network is off: nothing was sent"), "{}", s.d.status_line());
}

#[test]
fn colon_react_already_mine_sends_nothing() {
    let (mut s, _) = opened("deploys");
    command(&mut s, "react :rocket:");
    answer_write(&mut s, WriteOutcome::Applied);
    command(&mut s, "react rocket");
    assert_eq!(writes(&s), 1);
    assert!(s.d.status_line().contains("You reacted with :rocket: already"), "{}", s.d.status_line());
    command(&mut s, "unreact eyes");
    assert_eq!(writes(&s), 1);
    assert!(s.d.status_line().contains("You have not reacted with :eyes:"), "{}", s.d.status_line());
    command(&mut s, "unreact");
    assert_eq!(writes(&s), 1);
    assert!(s.d.status_line().contains("Name an emoji"), "{}", s.d.status_line());
    // `:react` alone opens the emoji picker instead.
    command(&mut s, "react");
    assert_eq!(writes(&s), 1);
    assert!(s.d.screen().contains("Frequently used"), "{}", s.d.screen());
}

#[test]
fn mixed_script_names_are_never_sent() {
    let (mut s, _) = opened("deploys");
    for name in ["t\u{0430}da", "\u{03B5}yes", "rocket\u{0456}"] {
        command(&mut s, &format!("react {name}"));
        assert!(s.d.status_line().contains("Not sent"), "{name}: {}", s.d.status_line());
    }
    // A name the workspace's list does not hold (not read yet) is not sent either.
    command(&mut s, "react party-blob");
    assert_eq!(writes(&s), 0);
}

#[test]
fn u_works_only_while_the_toast_shows_in_its_pane_and_uses_the_stored_ids() {
    let (mut s, at) = opened("deploys");
    command(&mut s, "react rocket");
    answer_write(&mut s, WriteOutcome::Applied);
    // Another message selected: undo is of the stored one all the same.
    s.keys("k");
    s.keys("u");
    assert_eq!(writes(&s), 2);
    let r = s.b.held.iter().find(|r| is_write(r)).unwrap();
    let name = EmojiName::parse("rocket").unwrap();
    let want = Command::React { conversation: at.conversation.clone(), ts: at.ts, name, add: false };
    assert_eq!(r.command, want);
    assert_eq!(r.workspace.as_ref(), Some(&at.ws));
    answer_write(&mut s, WriteOutcome::Applied);
    // Its notice gone: `u` says there is nothing to undo, and sends nothing.
    s.d.now += Duration::from_secs(6);
    s.d.app.on_tick(s.d.now);
    s.keys("u");
    assert_eq!(writes(&s), 2);
    assert!(s.d.status_line().contains("Nothing to undo here"), "{}", s.d.status_line());
    // While it shows, but from another pane: nothing either; the palette's entry still undoes.
    s.keys("j");
    command(&mut s, "react eyes");
    answer_write(&mut s, WriteOutcome::Applied);
    s.keys("h");
    s.keys("u");
    assert_eq!(writes(&s), 3, "not from the list");
    command(&mut s, "undo");
    assert_eq!(writes(&s), 4, "the palette undoes from anywhere");
}

#[test]
fn at_80_columns_a_long_emoji_name_is_cut_before_the_ko_undo_key() {
    let (mut s, _) = opened("deploys");
    let ko = slakio_core::i18n::I18n::new(Lang::Ko);
    s.d.app.i18n = slakio_core::i18n::I18n::new(Lang::Ko);
    s.d.app.resize(80, 40);
    command(&mut s, "react south_georgia_south_sandwich_islands");
    answer_write(&mut s, WriteOutcome::Applied);
    assert_eq!(writes(&s), 1);
    // The words after the emoji, `u` and all, stay whole; the name loses its end.
    let whole = ko.msg(&slakio_core::i18n::Msg::ReactSent { emoji: "\u{1}".to_string() }).to_string();
    let after = whole.split_once('\u{1}').expect("where the emoji goes").1.to_string();
    let line = s.d.status_line();
    assert!(line.contains(":south_") && line.contains(&format!("\u{2026}{after}")), "{line}");
}

/// The "Frequently used" score of `name` in workspace `ws` now (0 when it has none).
fn used(s: &Scripted, ws: &WorkspaceId, name: &str) -> f32 {
    let now = s.d.app.now_ts().secs();
    s.d.app.emoji_use.list(ws).and_then(|l| l.get(name)).map_or(0.0, |e| e.decayed(now))
}

#[test]
fn a_reaction_added_counts_once_for_frequently_used_and_one_removed_lowers_nothing() {
    use slakio_tui::emoji_use::{SEEN, SENT};
    let (mut s, at) = opened("deploys");
    // The user's own reactions on the messages read count a little, once each.
    let p = s.d.app.focused_pane().unwrap();
    let own: Vec<(Ts, String)> = (p.messages().iter())
        .flat_map(|m| m.reactions.iter().filter(|r| r.mine).map(move |r| (m.ts, r.name.as_str().to_string())))
        .collect();
    assert!(!own.is_empty(), "the world has reactions of the user's own");
    let (_, first) = &own[0];
    let times = own.iter().filter(|(_, n)| n == first).count() as f32;
    assert!((used(&s, &at.ws, first) - times * SEEN).abs() < 1e-3, "{first}: {}", used(&s, &at.ws, first));
    // A reaction sent: one more, under Slack's name, once Slack applied it.
    let before = used(&s, &at.ws, "rocket");
    command(&mut s, "react rocket");
    assert_eq!(writes(&s), 1);
    assert!((used(&s, &at.ws, "rocket") - before).abs() < 1e-3, "not while it is on its way");
    answer_write(&mut s, WriteOutcome::Applied);
    assert!((used(&s, &at.ws, "rocket") - before - SENT).abs() < 1e-3);
    command(&mut s, "react rocket");
    assert_eq!(writes(&s), 1, "already there: nothing sent");
    assert!((used(&s, &at.ws, "rocket") - before - SENT).abs() < 1e-3, "and nothing counted");
    // Removed: sent, and the score stays.
    command(&mut s, "unreact rocket");
    assert_eq!(writes(&s), 2);
    assert!((used(&s, &at.ws, "rocket") - before - SENT).abs() < 1e-3);
    let top = s.d.app.emoji_use.top(&at.ws, 8, s.d.app.now_ts().secs(), |_| true);
    assert!(top.iter().any(|n| n == "rocket") && top.iter().any(|n| n == first), "{top:?}");
}

#[test]
fn a_reaction_slack_refused_is_not_learnt_as_frequently_used() {
    let (mut s, at) = opened("deploys");
    command(&mut s, "react rocket");
    assert_eq!(writes(&s), 1);
    answer_write(&mut s, refused("invalid_name"));
    assert_eq!(used(&s, &at.ws, "rocket"), 0.0, "refused: not counted");
    let top = s.d.app.emoji_use.top(&at.ws, 8, s.d.app.now_ts().secs(), |_| true);
    assert!(!top.iter().any(|n| n == "rocket"), "{top:?}");
}
