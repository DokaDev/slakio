use super::super::{Capabilities, Command, Envelope, Event, FailKind, Request, refused};
use super::*;
use crate::model::{ClientMsgId, ConversationId, System, UserId, WorkspaceId};
use crate::outgoing::{Broadcast, OutgoingText, Typed};
use crate::sanitize::Remote;

const AT: Ts = Ts(1_700_000_000_000_100);
const ROOT: Ts = Ts(1_600_000_000_000_100);

fn channel() -> Target {
    Target::Conversation { workspace: WorkspaceId::new("T0SECRET"), conversation: ConversationId::new("C0SECRET") }
}

fn thread(thread: Ts) -> Target {
    Target::Thread { workspace: WorkspaceId::new("T0SECRET"), conversation: ConversationId::new("C0SECRET"), thread }
}

fn message(system: Option<System>) -> Message {
    Message {
        ts: AT,
        user: UserId::new("U0SECRET"),
        text: Remote::new("the-words"),
        thread: None,
        reactions: Vec::new(),
        edited: false,
        files: Vec::new(),
        emoji_pictures: Vec::new(),
        system: system.map(Box::new),
        client_msg_id: None,
        parent: None,
    }
}

fn current(own: bool, kind: Kind) -> Current {
    Current { message: message(None), own, kind, basis: Basis::new(7) }
}

fn at(seen: Target) -> MessageAt {
    MessageAt::new(seen, AT, None)
}

fn change() -> MessageChange {
    MessageChange { at: at(channel()), basis: Basis::new(7), what: What::Delete }
}

fn unknown() -> WriteOutcome {
    WriteOutcome::Unknown { kind: FailKind::Network, detail: "cut off".into() }
}

#[test]
fn every_write_is_answered_as_its_own_kind_never_failed() {
    let react = Command::React {
        conversation: ConversationId::new("C1"),
        ts: AT,
        name: crate::emoji_name::EmojiName::parse("eyes").unwrap(),
        add: true,
    };
    let text = OutgoingText::from_typed(&Typed::new("hello"), Broadcast::Plain).unwrap();
    let client = ClientMsgId::from_bytes([1; 16]);
    let post = Command::Post(Box::new(super::super::Post { target: channel(), text, client, also_channel: false }));
    let change = Command::Change(Box::new(change()));
    let outcome_of = |e: &Envelope| match &e.event {
        Event::Reacted(r) => ("react", r.outcome.clone()),
        Event::Posted(p) => ("post", p.outcome.clone()),
        Event::Changed(c) => ("change", c.outcome.clone()),
        other => panic!("not a write's answer: {other:?}"),
    };
    let id = Generation(4);
    for (command, kind) in [(react, "react"), (post, "post"), (change, "change")] {
        assert!(command.is_write() && command.changes(), "{kind}");
        let ended = command.write().unwrap().ended(id, unknown());
        assert_eq!((ended.generation, outcome_of(&ended)), (id, (kind, unknown())));
        let e = refused(&Request { id, workspace: None, command }, FailKind::Busy, "full");
        assert_eq!(outcome_of(&e), (kind, WriteOutcome::Refused { kind: FailKind::Busy, detail: "full".into() }));
    }
    let read = Command::Original(at(channel()));
    assert!(!read.is_write() && !read.changes());
    let e = refused(&Request { id, workspace: None, command: read }, FailKind::Busy, "full");
    assert!(matches!(e.event, Event::Failed { .. }), "a read fails as one");
}

#[test]
fn deleting_needs_the_messages_capability_and_reading_one_message_none() {
    for messages in [false, true] {
        let caps = Capabilities { demo: false, read_only: true, reactions: true, messages };
        assert_eq!(caps.allows(&Command::Change(Box::new(change()))), messages);
        assert!(caps.allows(&Command::Original(at(channel()))));
    }
}

#[test]
fn only_the_users_own_message_as_it_was_may_be_deleted() {
    let (same, other) = (Basis::new(7), Basis::new(8));
    for kind in [Kind::Plain, Kind::Me, Kind::Broadcast] {
        assert_eq!(current(true, kind).allows(What::Delete, same), Ok(()));
        assert_eq!(current(true, kind).allows(What::Delete, other), Err(NotChanged::ChangedMeanwhile));
        assert_eq!(current(false, kind).allows(What::Delete, same), Err(NotChanged::NotYours));
    }
    assert_eq!(current(true, Kind::Other).allows(What::Delete, same), Err(NotChanged::NotThisKind));
    assert_eq!(current(false, Kind::Other).deletable(), Err(NotChanged::NotYours));
}

#[test]
fn a_message_gone_or_its_placeholder_settles_a_delete_and_is_told() {
    let read = |target: Target, is: Is| Original { at: at(target), is };
    let there = read(channel(), Is::Found(Box::new(current(true, Kind::Plain))));
    assert!(!there.deleted() && there.told().is_none());
    let gone = |target: Target| {
        let gone = read(target, Is::Gone);
        assert!(gone.deleted());
        match gone.told() {
            Some(Live::Deleted { thread, ts: AT, .. }) => thread,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!((gone(channel()), gone(thread(ROOT)), gone(thread(AT))), (None, Some(ROOT), None));
    let left = read(channel(), Is::Placeholder(Box::new(message(Some(System::Deleted)))));
    assert!(left.deleted());
    assert!(matches!(left.told(), Some(Live::Message { changed: true, message, .. }) if message.system.is_some()));
}

#[test]
fn nothing_of_the_message_is_printed() {
    let changed =
        Changed { request: Generation(1), at: at(channel()), what: What::Delete, outcome: unknown(), why: None };
    let found = Original { at: at(channel()), is: Is::Found(Box::new(current(true, Kind::Plain))) };
    let left = Original { at: at(thread(ROOT)), is: Is::Placeholder(Box::new(message(None))) };
    let printed = format!(
        "{:?} {changed:?} {found:?} {left:?} {:?} {:?}",
        change(),
        current(true, Kind::Me),
        Command::Change(Box::new(change()))
    );
    for secret in ["SECRET", "the-words", "17000", "16000", "(7)"] {
        assert!(!printed.contains(secret), "{secret} in {printed}");
    }
}

#[test]
fn a_reply_is_looked_for_in_its_thread_wherever_it_is_seen() {
    let of = |seen: Target, parent| MessageAt::new(seen, AT, parent).thread();
    assert_eq!(of(channel(), None), None);
    assert_eq!(of(channel(), Some(ROOT)), Some(ROOT));
    assert_eq!(of(channel(), Some(AT)), None, "a thread's own message names itself");
    assert_eq!((of(thread(ROOT), None), of(thread(ROOT), Some(ROOT))), (Some(ROOT), Some(ROOT)));
    assert_eq!(of(thread(AT), None), Some(AT));
}
