use super::*;
use crate::app::drafts::DraftStore;
use slakio_core::i18n::Label;
use slakio_core::model::ConversationId;
use slakio_core::outgoing::Broadcast;
use slakio_core::sanitize::Remote;
use std::time::Duration;

const TEXT: &str = "pay day RECOGNISABLE <@U1>";

fn ws() -> WorkspaceId {
    WorkspaceId::new("TWORKSPACE")
}

fn conversation(id: &str) -> Target {
    Target::Conversation { workspace: ws(), conversation: ConversationId::new(id) }
}

fn thread(id: &str, root: u64) -> Target {
    Target::Thread { workspace: ws(), conversation: ConversationId::new(id), thread: Ts(root) }
}

fn id(n: u8) -> ClientMsgId {
    ClientMsgId::from_bytes([n; 16])
}

fn echo(client: ClientMsgId, target: Target, state: EchoState) -> Echo {
    let typed = Typed::new(TEXT);
    let text = OutgoingText::from_typed(&typed, Broadcast::Plain).unwrap();
    let at = Instant::now();
    let request = Generation(5);
    let (anchor, ended, also_channel) = (None, None, false);
    Echo { client, target, typed, text, request, state, anchor, at: Ts(0), changed: at, ended, also_channel }
}

fn me() -> UserId {
    UserId::new("UME")
}

fn message(user: &UserId, ts: u64, client: Option<ClientMsgId>) -> Message {
    Message {
        ts: Ts(ts),
        user: user.clone(),
        text: Remote::new(TEXT),
        thread: None,
        reactions: Vec::new(),
        edited: false,
        files: Vec::new(),
        emoji_pictures: Vec::new(),
        system: None,
        client_msg_id: client,
        parent: None,
    }
}

fn failed() -> EchoState {
    EchoState::Failed { why: Msg::Label(Label::SendNotIn) }
}

#[test]
fn echoes_are_found_by_id_and_listed_by_target_in_send_order() {
    let mut e = Echoes::default();
    e.put(echo(id(1), conversation("C1"), EchoState::Sending));
    e.put(echo(id(2), thread("C1", 7), EchoState::Sending));
    e.put(echo(id(3), conversation("C1"), failed()));
    let c1 = conversation("C1");
    assert_eq!(e.of(&c1).map(|e| e.client).collect::<Vec<_>>(), [id(1), id(3)]);
    assert_eq!(e.of(&thread("C1", 7)).count(), 1, "a reply is its thread's, not its conversation's");
    assert!(e.get(id(2)).is_some() && e.get(id(9)).is_none());
    // Sent again: it is the newest now, once.
    e.put(echo(id(1), conversation("C1"), EchoState::Sending));
    assert_eq!(e.of(&c1).map(|e| e.client).collect::<Vec<_>>(), [id(3), id(1)]);
    assert!(e.remove(id(3)).is_some() && e.get(id(3)).is_none());
}

#[test]
fn only_an_id_known_not_to_be_in_slack_may_be_sent_again() {
    let mut e = Echoes::default();
    assert!(e.may_post(id(1)), "a new id");
    let unplaced = EchoState::SentUnplaced { check: Check::Idle };
    let sent = EchoState::Sent { ts: Ts(9), answered: Generation(6) };
    for (n, state, may) in [
        (1, EchoState::Sending, false),
        (2, sent, false),
        (3, unplaced, false),
        (4, EchoState::Unknown { check: Check::Idle }, false),
        (5, EchoState::Absent, true),
        (6, failed(), true),
    ] {
        e.put(echo(id(n), conversation("C1"), state));
        assert_eq!(e.may_post(id(n)), may, "{:?}", e.get(id(n)));
    }
}

#[test]
fn unsent_means_sending_unknown_absent_or_failed_and_due_is_the_first_check() {
    let now = Instant::now();
    let later = now + Duration::from_secs(5);
    let cases = [
        (EchoState::Sending, true),
        (EchoState::Unknown { check: Check::Due(later) }, true),
        (EchoState::Absent, true),
        (failed(), true),
        (EchoState::Sent { ts: Ts(9), answered: Generation(6) }, false),
        (EchoState::SentUnplaced { check: Check::Due(now) }, false),
    ];
    for (state, unsent) in cases {
        let mut e = Echoes::default();
        e.put(echo(id(1), conversation("C1"), state.clone()));
        assert_eq!(e.unsent(), unsent, "{state:?}");
    }
    let mut e = Echoes::default();
    assert_eq!(e.due(), None);
    e.put(echo(id(1), conversation("C1"), EchoState::Unknown { check: Check::Due(later) }));
    e.put(echo(id(2), conversation("C1"), EchoState::Unknown { check: Check::Idle }));
    assert_eq!(e.due(), Some(later));
    e.put(echo(id(3), conversation("C2"), EchoState::SentUnplaced { check: Check::Due(now) }));
    e.put(echo(id(4), conversation("C2"), EchoState::Unknown { check: Check::Asked(Generation(9)) }));
    assert_eq!(e.due(), Some(now));
}

#[test]
fn a_message_settles_only_its_own_echo_by_id_or_ts_from_the_user_in_the_same_place() {
    let mut e = Echoes::default();
    e.put(echo(id(1), conversation("C1"), EchoState::Sending));
    e.put(echo(id(2), conversation("C1"), EchoState::Sent { ts: Ts(40), answered: Generation(6) }));
    let c1 = conversation("C1");
    let someone = UserId::new("UOTHER");
    // Someone else's message carrying the id, the id in another conversation or in a thread,
    // the same text without the id: none settles anything.
    assert!(!e.settle(&me(), &c1, &message(&someone, 30, Some(id(1))), None));
    assert!(!e.settle(&me(), &conversation("C2"), &message(&me(), 30, Some(id(1))), None));
    assert!(!e.settle(&me(), &thread("C1", 7), &message(&me(), 30, Some(id(1))), None));
    assert!(!e.settle(&me(), &c1, &message(&me(), 30, None), None));
    assert_eq!(e.iter().count(), 2);
    // The user's own copy, by its id; the sent one by its ts.
    assert!(e.settle(&me(), &c1, &message(&me(), 30, Some(id(1))), Some(Generation(7))));
    assert!(e.get(id(1)).is_none());
    assert!(e.settle(&me(), &c1, &message(&me(), 40, None), None));
    assert!(e.get(id(2)).is_none());
}

#[test]
fn a_sent_echo_settles_only_from_a_live_frame_or_a_read_asked_after_its_answer_and_a_failed_one_never() {
    let mut e = Echoes::default();
    e.put(echo(id(1), conversation("C1"), EchoState::Sent { ts: Ts(40), answered: Generation(6) }));
    e.put(echo(id(2), conversation("C1"), failed()));
    let c1 = conversation("C1");
    let own = message(&me(), 40, Some(id(1)));
    assert!(!e.settle(&me(), &c1, &own, Some(Generation(5))), "a page asked before the answer");
    assert!(!e.settle(&me(), &c1, &own, Some(Generation(6))), "asked as the answer came");
    assert!(e.settle(&me(), &c1, &own, Some(Generation(7))));
    e.put(echo(id(1), conversation("C1"), EchoState::Sent { ts: Ts(40), answered: Generation(6) }));
    assert!(e.settle(&me(), &c1, &own, None), "a live frame");
    for asked in [None, Some(Generation(99))] {
        assert!(!e.settle(&me(), &c1, &message(&me(), 41, Some(id(2))), asked), "failed: never");
    }
    assert!(e.get(id(2)).is_some());
}

#[test]
fn forgetting_a_workspace_drops_its_echoes_only() {
    let mut e = Echoes::default();
    e.put(echo(id(1), conversation("C1"), EchoState::Sending));
    let other = Target::Conversation { workspace: WorkspaceId::new("TOTHER"), conversation: ConversationId::new("C1") };
    e.put(echo(id(2), other, failed()));
    e.forget_workspace(&ws());
    assert_eq!(e.iter().map(|e| e.client).collect::<Vec<_>>(), [id(2)]);
}

#[test]
fn echo_table_and_draft_debug_print_lengths_only() {
    let mut e = Echoes::default();
    let now = Instant::now() + Duration::from_secs(3);
    let states = [
        EchoState::Sending,
        EchoState::Sent { ts: Ts(1_700_000_000_123_456), answered: Generation(6) },
        EchoState::SentUnplaced { check: Check::Due(now) },
        EchoState::Unknown { check: Check::Asked(Generation(8)) },
        EchoState::Absent,
        EchoState::Failed { why: Msg::SendRefused { code: "CODE-RECOGNISABLE".to_string() } },
    ];
    for (n, state) in states.into_iter().enumerate() {
        let mut one = echo(id(n as u8 + 1), thread("CCHANNEL", 1_700_000_000_000_001), state);
        one.anchor = Some(Ts(1_700_000_000_654_321));
        e.put(one);
    }
    let mut drafts = DraftStore::default();
    drafts.entry(&conversation("CDRAFTCHAN")).insert("draft DRAFT-RECOGNISABLE");
    let printed = format!("{e:?} {:?} {drafts:?} {:#?}", e.get(id(1)), e.get(id(6)));
    for never in
        ["RECOGNISABLE", "<@U1>", "&lt;", "TWORKSPACE", "CCHANNEL", "CDRAFTCHAN", "1700000000", id(1).as_str(), "CODE"]
    {
        assert!(!printed.contains(never), "{never} in {printed}");
    }
    for state in ["Sending", "Sent", "SentUnplaced", "Unknown", "Absent", "Failed", "chars"] {
        assert!(printed.contains(state), "{state} in {printed}");
    }
    assert!(printed.contains("drafts: 1"), "{printed}");
}
