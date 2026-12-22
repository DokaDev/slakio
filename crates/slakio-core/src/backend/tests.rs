use super::*;
use crate::model::{ConversationId, SavedId, Target, WorkspaceId};

fn request(command: Command) -> Request {
    Request { id: Generation(3), workspace: None, command }
}

fn every_command() -> Vec<Command> {
    let ws = WorkspaceId::new("T1");
    let target = Target::Conversation { workspace: ws, conversation: ConversationId::new("C1") };
    vec![
        Command::Boot,
        Command::History { target: target.clone(), before: None, limit: 28 },
        Command::Catchup { target: target.clone(), limit: 28 },
        Command::Around { target: target.clone(), at: crate::model::Ts(1), limit: 28 },
        Command::Dated { target, at: crate::model::Ts(1), limit: 28 },
        Command::Search { query: "in:#general deploy".into(), page: 1 },
        Command::Activity { cursor: None },
        Command::Activity { cursor: Some("bmV4dA==".into()) },
        Command::Save { item: SavedId::new("S1"), change: SavedChange::Complete },
        Command::Cancel { request: Generation(2) },
    ]
}

#[test]
fn only_a_change_is_refused_and_every_command_is_classified() {
    for command in every_command() {
        let refused = refuse_change(&request(command.clone()));
        assert_eq!(refused.is_some(), command.changes(), "{command:?}");
        if let Some(e) = refused {
            assert_eq!(e.generation, Generation(3));
            assert!(matches!(e.event, Event::Failed { request: Generation(3), kind: FailKind::ReadOnly, .. }));
        }
    }
    assert!(Command::Save { item: SavedId::new("S1"), change: SavedChange::Clear }.changes());
    assert!(!Command::Boot.changes());
}

#[test]
fn a_full_queue_is_busy_and_a_gone_backend_offline() {
    let caps = Capabilities { demo: false, read_only: false, reactions: false, messages: false };
    let (handle, end) = BackendHandle::pair(caps, 1);
    assert!(handle.send(request(Command::Boot)).is_ok());
    let full = handle.send(request(Command::Boot)).expect_err("no room");
    assert!(matches!(full.event, Event::Failed { kind: FailKind::Busy, .. }), "{full:?}");
    drop(end);
    let gone = handle.send(request(Command::Boot)).expect_err("gone");
    assert!(matches!(gone.event, Event::Failed { kind: FailKind::Offline, .. }), "{gone:?}");
}

#[test]
fn a_snapshot_cut_to_one_workspace_keeps_its_part_only() {
    use crate::model::{Org, Presence, User, UserId, Workspace, WorkspaceColor};
    use crate::sanitize::Remote;
    let user = |ws: &str, id: &str| User {
        id: UserId::new(id),
        workspace: WorkspaceId::new(ws),
        name: Remote::new(id),
        display_name: Remote::new(id),
        org: Org::Own,
        bot: false,
        presence: Presence::Unknown,
        avatar: None,
        no_photo: false,
        avatar_guessed: false,
        status: None,
        no_status: false,
        real_name: None,
        deactivated: None,
    };
    let ws = |id: &str| Workspace {
        id: WorkspaceId::new(id),
        name: Remote::new(id),
        color: WorkspaceColor(0),
        me: UserId::new("U1"),
    };
    // The same person listed by both workspaces (a Slack Connect peer).
    let s = Snapshot {
        workspaces: vec![ws("T1"), ws("T2")],
        users: vec![user("T1", "U1"), user("T2", "U1"), user("T2", "U2")],
        saved: None,
        taken: crate::model::Ts(7),
        ..Snapshot::default()
    };
    let only = s.only(&WorkspaceId::new("T2"));
    assert_eq!(only.workspaces, vec![ws("T2")]);
    assert_eq!(only.users, vec![user("T2", "U1"), user("T2", "U2")]);
    assert_eq!((only.saved, only.taken), (None, crate::model::Ts(7)), "unknown stays unknown");
    assert_eq!(s.only(&WorkspaceId::new("T9")).workspaces, vec![]);
}

#[test]
fn a_workspace_s_new_sections_take_the_place_of_its_own_among_the_others() {
    use crate::model::{Section, SectionId, SectionKind};
    let section = |ws: &str, id: &str| Section {
        id: SectionId::new(format!("{ws}:{id}")),
        workspace: WorkspaceId::new(ws),
        name: crate::sanitize::Remote::new(""),
        kind: SectionKind::Channels,
        sort: None,
    };
    let mut s = Snapshot {
        sections: vec![section("T1", "a"), section("T2", "b"), section("T2", "c"), section("T3", "d")],
        ..Snapshot::default()
    };
    let t2 = WorkspaceId::new("T2");
    // A section of another workspace among the new ones is not taken.
    s.resection(&t2, vec![section("T2", "x"), section("T9", "y")], &[]);
    let ids: Vec<&str> = s.sections.iter().map(|x| x.id.as_str()).collect();
    assert_eq!(ids, ["T1:a", "T2:x", "T3:d"]);
    // Kept from a snapshot without the workspace's sections: nothing changes.
    s.keep_sections(&t2, &Snapshot::default());
    assert_eq!(s.sections.len(), 3);
}

fn react(add: bool) -> Command {
    Command::React {
        conversation: ConversationId::new("C1"),
        ts: crate::model::Ts(1),
        name: crate::emoji_name::EmojiName::parse("eyes").unwrap(),
        add,
    }
}

#[test]
fn allows_is_exhaustive_and_denies_save_and_react_without_the_capability() {
    let mut commands = every_command();
    let target = Target::Conversation { workspace: WorkspaceId::new("T1"), conversation: ConversationId::new("C1") };
    commands.extend([react(true), react(false), Command::Emoji, Command::Reread { target, at: crate::model::Ts(1) }]);
    for (read_only, reactions) in [(true, false), (true, true), (false, false), (false, true)] {
        let caps = Capabilities { demo: false, read_only, reactions, messages: false };
        for command in &commands {
            let allowed = match command {
                Command::Save { .. } => !read_only,
                Command::React { .. } => reactions,
                _ => true,
            };
            assert_eq!(caps.allows(command), allowed, "{caps:?} {command:?}");
        }
    }
    // Refused at the handle: a reaction's answer is `Reacted`, never `Failed`.
    let caps = Capabilities { demo: false, read_only: true, reactions: false, messages: false };
    let (handle, _end) = BackendHandle::pair(caps, 4);
    let refused = handle.send(request(react(true))).expect_err("no reactions");
    match refused.event {
        Event::Reacted(r) => {
            assert!(r.add && matches!(r.outcome, WriteOutcome::Refused { kind: FailKind::ReadOnly, .. }), "{r:?}");
            assert_eq!(r.request, Generation(3));
        }
        other => panic!("{other:?}"),
    }
    let save = Command::Save { item: SavedId::new("S1"), change: SavedChange::Clear };
    let refused = handle.send(request(save)).expect_err("read only");
    assert!(matches!(refused.event, Event::Failed { kind: FailKind::ReadOnly, .. }));
    assert!(handle.send(request(Command::Boot)).is_ok());
    // With the capability it goes; a full queue or a gone backend answers a reaction as `Reacted`.
    let caps = Capabilities { demo: false, read_only: true, reactions: true, messages: false };
    let (handle, end) = BackendHandle::pair(caps, 1);
    assert!(handle.send(request(react(true))).is_ok());
    let full = handle.send(request(react(false))).expect_err("no room");
    let refused_for = |e: &Envelope, kind: FailKind| matches!(&e.event, Event::Reacted(r) if matches!(&r.outcome, WriteOutcome::Refused { kind: k, .. } if *k == kind));
    assert!(refused_for(&full, FailKind::Busy), "{full:?}");
    drop(end);
    let gone = handle.send(request(react(false))).expect_err("gone");
    assert!(refused_for(&gone, FailKind::Offline), "{gone:?}");
    // A read-only backend's refusal of a change is a `Reacted` for a reaction too.
    let refused = refuse_change(&request(react(true))).expect("a change");
    assert!(matches!(refused.event, Event::Reacted(_)), "{refused:?}");
}

const RECOGNISABLE: &str = "POSTED-TEXT-RECOGNISABLE";
const CLIENT: &str = "0f8e2c1a-5b3d-4e6f-9a7b-1c2d3e4f5a6b";

fn thread_target() -> Target {
    Target::Thread {
        workspace: WorkspaceId::new("T0WORKSPACE"),
        conversation: ConversationId::new("C0CONVERSATION"),
        thread: crate::model::Ts(1_700_000_000_123_456),
    }
}

fn post(target: Target) -> Command {
    let text = crate::outgoing::OutgoingText::from_typed(
        &crate::outgoing::Typed::new(RECOGNISABLE),
        crate::outgoing::Broadcast::Plain,
    )
    .unwrap();
    let client = crate::model::ClientMsgId::parse(CLIENT).unwrap();
    Command::Post(Box::new(Post { target, text, client, also_channel: false }))
}

fn recheck() -> Command {
    Command::Recheck { target: thread_target(), oldest: Some(crate::model::Ts(1_700_000_000_000_000)) }
}

/// Whether `e` answers `request` 3 as a post refused for `kind`, placed nowhere.
fn post_refused(e: &Envelope, kind: &FailKind) -> bool {
    e.generation == Generation(3)
        && matches!(&e.event, Event::Posted(p) if p.request == Generation(3) && p.ts.is_none()
            && p.target == thread_target()
            && p.client == crate::model::ClientMsgId::parse(CLIENT).unwrap()
            && matches!(&p.outcome, WriteOutcome::Refused { kind: k, .. } if k == kind))
}

#[test]
fn allows_post_only_with_the_messages_capability_and_never_a_save_when_read_only() {
    let mut commands = every_command();
    commands.extend([react(true), post(thread_target()), recheck()]);
    for (read_only, reactions, messages) in
        [(true, false, false), (true, false, true), (false, true, false), (false, false, true), (true, true, true)]
    {
        let caps = Capabilities { demo: false, read_only, reactions, messages };
        for command in &commands {
            let allowed = match command {
                Command::Save { .. } => !read_only,
                Command::React { .. } => reactions,
                Command::Post(_) => messages,
                _ => true,
            };
            assert_eq!(caps.allows(command), allowed, "{caps:?} {command:?}");
        }
    }
    // A post changes something; a recheck is a read.
    assert!(post(thread_target()).changes());
    assert!(!recheck().changes());
}

#[test]
fn refused_answers_a_post_as_posted_never_failed() {
    let asked = request(post(thread_target()));
    let e = refused(&asked, FailKind::Auth, "no workspace signed in");
    assert!(post_refused(&e, &FailKind::Auth), "{e:?}");
    // A read-only backend's refusal of a change.
    let e = refuse_change(&asked).expect("a post is a change");
    assert!(post_refused(&e, &FailKind::ReadOnly), "{e:?}");
    // The handle: not allowed, no room, gone.
    let caps = Capabilities { demo: false, read_only: false, reactions: true, messages: false };
    let (handle, _end) = BackendHandle::pair(caps, 4);
    let e = handle.send(asked.clone()).expect_err("no messages");
    assert!(post_refused(&e, &FailKind::ReadOnly), "{e:?}");
    let caps = Capabilities { messages: true, ..caps };
    let (handle, end) = BackendHandle::pair(caps, 1);
    assert!(handle.send(asked.clone()).is_ok());
    let e = handle.send(asked.clone()).expect_err("no room");
    assert!(post_refused(&e, &FailKind::Busy), "{e:?}");
    drop(end);
    let e = handle.send(asked.clone()).expect_err("gone");
    assert!(post_refused(&e, &FailKind::Offline), "{e:?}");
    // A recheck refused is a read's refusal: `Failed`.
    let e = refused(&request(recheck()), FailKind::Offline, "");
    assert!(matches!(e.event, Event::Failed { request: Generation(3), kind: FailKind::Offline, .. }), "{e:?}");
}

/// The ids, times and text of a post as `Debug` could print them.
fn secrets() -> [String; 6] {
    let t = thread_target();
    [
        RECOGNISABLE.to_string(),
        CLIENT.to_string(),
        t.workspace().as_str().to_string(),
        t.conversation().as_str().to_string(),
        "1700000000.123456".to_string(),
        "1700000000123456".to_string(),
    ]
}

fn prints_none(printed: &str) {
    for s in secrets() {
        assert!(!printed.contains(&s), "{s} in {printed}");
    }
}

#[test]
fn a_post_commands_debug_prints_no_text() {
    let command = post(thread_target());
    let printed = format!("{command:?} {:?} {command:#?}", request(command.clone()));
    prints_none(&printed);
    assert!(
        printed.contains("reply: true") && printed.contains(&format!("chars: {}", RECOGNISABLE.len())),
        "{printed}"
    );
}

#[test]
fn posted_and_rechecked_debug_print_no_text_ids_or_ts() {
    use crate::model::{ClientMsgId, Message, Ts, UserId};
    let client = ClientMsgId::parse(CLIENT).unwrap();
    let detail = format!("{RECOGNISABLE} {CLIENT}");
    let outcomes = [
        (WriteOutcome::Applied, Some(Ts(1_700_000_000_123_456)), "applied"),
        (
            WriteOutcome::Refused { kind: FailKind::Api { code: "is_archived".into() }, detail: detail.clone() },
            None,
            "refused",
        ),
        (WriteOutcome::Unknown { kind: FailKind::Network, detail }, None, "unknown"),
    ];
    for (outcome, ts, word) in outcomes {
        let posted = Posted { request: Generation(3), target: thread_target(), client, outcome, ts };
        let event = Event::Posted(Box::new(posted.clone()));
        let printed = format!("{posted:?} {event:?} {posted:#?}");
        prints_none(&printed);
        assert!(printed.contains(word) && printed.contains(&format!("placed: {}", ts.is_some())), "{printed}");
    }
    let message = Message {
        ts: Ts(1_700_000_000_123_456),
        user: UserId::new("U0RECOGNISABLE"),
        text: crate::sanitize::Remote::new(RECOGNISABLE),
        thread: None,
        reactions: Vec::new(),
        edited: false,
        files: Vec::new(),
        emoji_pictures: Vec::new(),
        system: None,
        client_msg_id: Some(client),
        parent: None,
    };
    let rechecked = Rechecked { target: thread_target(), messages: vec![message; 2], covers: true };
    let printed = format!("{rechecked:?} {:?}", Event::Rechecked(Box::new(rechecked.clone())));
    prints_none(&printed);
    assert!(!printed.contains("U0RECOGNISABLE"), "{printed}");
    assert!(printed.contains("messages: 2") && printed.contains("covers: true"), "{printed}");
}
