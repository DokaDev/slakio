//! The demo writes in memory only: a reaction changes its invented world (the user's own, once
//! by `mine`), is answered as applied (a `Reacted`, never `Failed`); a message posted is kept and
//! answered as applied with its place (a `Posted`), then comes as Slack's live copy of it would,
//! and every read after holds it (a reply sent to its conversation too, there as well); nothing
//! is sent.

use slakio_core::backend::{
    Backend, Changed, Command, Envelope, Event, FailKind, Generation, Is, Live, MessageAt, MessageChange, NotChanged,
    Original, Page, Post, Posted, Request, What, WriteOutcome,
};
use slakio_core::emoji_name::EmojiName;
use slakio_core::model::{ClientMsgId, ConversationId, Message, Target, Ts, WorkspaceId};
use slakio_core::outgoing::{Broadcast, OutgoingText, Typed};
use slakio_tui::demo::DemoBackend;
use slakio_world::World;

/// The answer to the one request just sent.
fn answer(demo: &mut DemoBackend, id: u64) -> Envelope {
    let answer = demo.poll().expect("answered");
    assert_eq!(answer.generation, Generation(id));
    assert!(demo.poll().is_none(), "one answer");
    answer
}

/// Message `ts` of `c` as the demo's newest page has it.
fn read(demo: &mut DemoBackend, id: u64, (ws, c): (&WorkspaceId, &ConversationId), ts: Ts) -> Message {
    let target = Target::Conversation { workspace: ws.clone(), conversation: c.clone() };
    demo.send(Request {
        id: Generation(id),
        workspace: Some(ws.clone()),
        command: Command::Catchup { target, limit: 200 },
    });
    match answer(demo, id).event {
        Event::History(page) => page.messages.into_iter().find(|m| m.ts == ts).expect("on the page"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn reacting_in_demo_changes_the_world_and_sends_nothing() {
    // No runtime runs here and the demo is handed no client: every answer is ready the moment
    // it is asked for, so nothing can have gone over a network.
    let world = World::demo();
    let ws = world.snapshot().workspaces[0].id.clone();
    let me = world.me(&ws).unwrap().clone();
    let c = world.snapshot().conversations.iter().find(|c| c.workspace == ws).unwrap().id.clone();
    let ts = world.history(&c, None, 1).0[0].ts;
    let mut demo = DemoBackend::new(world);
    assert!(demo.capabilities().reactions && demo.capabilities().demo);
    let before = read(&mut demo, 1, (&ws, &c), ts).reactions;
    let name = EmojiName::parse("rocket").unwrap();
    let react = |add| Command::React { conversation: c.clone(), ts, name: name.clone(), add };
    assert!(demo.capabilities().allows(&react(true)));
    let mut id = 1;
    let mut ask = |demo: &mut DemoBackend, add: bool| {
        id += 1;
        demo.send(Request { id: Generation(id), workspace: Some(ws.clone()), command: react(add) });
        match answer(demo, id).event {
            Event::Reacted(r) => {
                assert_eq!((r.request, r.add, &r.name, r.ts), (Generation(id), add, &name, ts));
                assert_eq!(r.outcome, WriteOutcome::Applied);
            }
            other => panic!("not a reaction's answer: {other:?}"),
        }
        id += 1;
        read(demo, id, (&ws, &c), ts).reactions
    };
    let rocket = |list: &[slakio_core::model::Reaction]| {
        list.iter().find(|r| r.name.unsanitized() == "rocket").map(|r| (r.count, r.mine, r.users.contains(&me)))
    };
    assert_eq!(rocket(&before), None, "no rocket yet");
    // Added: the user's own, once however often asked.
    for _ in 0..2 {
        let after = ask(&mut demo, true);
        assert_eq!(rocket(&after), Some((1, true, true)));
        assert_eq!(after.len(), before.len() + 1, "the others as they were");
    }
    // Removed: gone again, once however often asked.
    for _ in 0..2 {
        assert_eq!(ask(&mut demo, false), before);
    }
    assert!(demo.poll().is_none(), "nothing pending: nothing on its way anywhere");
}

/// Ask `command` of the demo as request `id` for `ws`: its one answer.
fn ask(demo: &mut DemoBackend, id: u64, ws: &WorkspaceId, command: Command) -> Event {
    demo.send(Request { id: Generation(id), workspace: Some(ws.clone()), command });
    answer(demo, id).event
}

/// A post of `text` to `target`, sent as the id of `n`.
fn post(target: Target, text: &str, n: u8) -> Command {
    post_also(target, text, n, false)
}

/// [`post`], to its conversation too when `also_channel`.
fn post_also(target: Target, text: &str, n: u8, also_channel: bool) -> Command {
    let text = OutgoingText::from_typed(&Typed::new(text), Broadcast::Plain).unwrap();
    Command::Post(Box::new(Post { target, text, client: ClientMsgId::from_bytes([n; 16]), also_channel }))
}

/// How post `command` ended: it must be answered as `Posted`, of request `id`; one applied is
/// followed by its live copy (no request's), as Slack pushes a message posted, once (a reply sent
/// to its conversation too says so).
fn posted(demo: &mut DemoBackend, id: u64, ws: &WorkspaceId, command: Command) -> Posted {
    let also = matches!(&command, Command::Post(p) if p.also_channel);
    demo.send(Request { id: Generation(id), workspace: Some(ws.clone()), command });
    let answer = demo.poll().expect("answered");
    let p = match answer.event {
        Event::Posted(p) if answer.generation == Generation(id) && p.request == Generation(id) => *p,
        other => panic!("not a post's answer: {other:?}"),
    };
    let copy = demo.poll();
    assert!(demo.poll().is_none(), "the answer and at most its copy");
    let Some(ts) = p.ts.filter(|_| p.outcome == WriteOutcome::Applied) else {
        assert!(copy.is_none(), "nothing kept, no copy: {copy:?}");
        return p;
    };
    let copy = copy.expect("its live copy");
    assert_eq!(copy.generation, Generation::PUSHED);
    let Event::Live(live) = copy.event else { panic!("not a live copy: {:?}", copy.event) };
    let Live::Message { workspace, conversation, thread, broadcast, changed, mention, message, .. } = *live else {
        panic!("not a message")
    };
    let at = match &p.target {
        slakio_core::model::Target::Thread { thread, .. } => Some(*thread),
        slakio_core::model::Target::Conversation { .. } => None,
    };
    assert_eq!((&workspace, &conversation, thread), (p.target.workspace(), p.target.conversation(), at));
    assert!(broadcast == also && !changed && !mention);
    assert_eq!((message.ts, message.client_msg_id), (ts, Some(p.client)), "the message kept");
    assert_eq!(message.parent, at, "a reply names its thread");
    p
}

/// The page `command` reads.
fn page(demo: &mut DemoBackend, id: u64, ws: &WorkspaceId, command: Command) -> Page {
    match ask(demo, id, ws, command) {
        Event::History(page) => *page,
        other => panic!("{other:?}"),
    }
}

#[test]
fn posting_in_demo_answers_applied_with_a_ts_and_the_next_read_holds_it() {
    // No runtime and no client: every answer is ready the moment it is asked for.
    let world = World::demo();
    let ws = world.snapshot().workspaces[0].id.clone();
    let me = world.me(&ws).unwrap().clone();
    let conversations = world.snapshot().conversations.iter().filter(|c| c.workspace == ws);
    let (c, root) = conversations
        .filter_map(|c| {
            let m =
                (0..world.message_count(&c.id)).filter_map(|i| world.message(&c.id, i)).find(|m| m.thread.is_some())?;
            Some((c.id.clone(), m))
        })
        .next()
        .unwrap();
    let newest = world.history(&c, None, 1).0[0].ts;
    let mut demo = DemoBackend::new(world);
    let caps = demo.capabilities();
    assert!(caps.demo && caps.messages && caps.reactions && !caps.read_only, "{caps:?}");
    let here = Target::Conversation { workspace: ws.clone(), conversation: c.clone() };
    assert!(caps.allows(&post(here.clone(), "x", 0)));
    // Applied at once, placed after the newest message, written by the user, kept as sent.
    let p = posted(&mut demo, 1, &ws, post(here.clone(), "a < b & c", 1));
    assert_eq!(
        (p.outcome.clone(), &p.target, p.client),
        (WriteOutcome::Applied, &here, ClientMsgId::from_bytes([1; 16]))
    );
    let ts = p.ts.expect("placed");
    assert!(ts > newest, "after the newest");
    for read in [
        Command::Catchup { target: here.clone(), limit: 28 },
        Command::History { target: here.clone(), before: None, limit: 28 },
    ] {
        let got = page(&mut demo, 2, &ws, read);
        let mine = got.messages.iter().find(|m| m.ts == ts).expect("the next read holds it");
        assert_eq!(
            (&mine.user, mine.text.unsanitized(), mine.client_msg_id),
            (&me, "a &lt; b &amp; c", Some(p.client))
        );
        assert_eq!(got.messages.last().map(|m| m.ts), Some(ts), "the newest");
    }
    // A reply: under its thread, read with it, counted on the thread's own message.
    let thread = Target::Thread { workspace: ws.clone(), conversation: c.clone(), thread: root.ts };
    let reply = posted(&mut demo, 3, &ws, post(thread.clone(), "a reply", 2));
    let reply_ts = reply.ts.expect("placed");
    let replies = page(&mut demo, 4, &ws, Command::History { target: thread.clone(), before: None, limit: 50 });
    assert_eq!(replies.messages.last().map(|m| (m.ts, m.client_msg_id)), Some((reply_ts, Some(reply.client))));
    let main = page(&mut demo, 5, &ws, Command::Around { target: here.clone(), at: root.ts, limit: 28 });
    let counted = main.messages.iter().find(|m| m.ts == root.ts).and_then(|m| m.thread).expect("the root");
    let before = root.thread.unwrap();
    assert_eq!((counted.replies, counted.last_reply), (before.replies + 1, reply_ts));
    // Read back from a minute before: there, by its id.
    let oldest = Some(Ts(ts.0 - 60_000_000));
    match ask(&mut demo, 6, &ws, Command::Recheck { target: here.clone(), oldest }) {
        Event::Rechecked(r) => {
            assert!(r.covers && r.messages.iter().any(|m| m.ts == ts && m.client_msg_id == Some(p.client)), "{r:?}");
        }
        other => panic!("{other:?}"),
    }
    // Nowhere the world knows: refused, nothing kept.
    let nowhere = Target::Conversation { workspace: ws.clone(), conversation: ConversationId::new("C0NOWHERE") };
    let no_root = Target::Thread { workspace: ws.clone(), conversation: c.clone(), thread: Ts(1) };
    for (id, target) in [(7, nowhere), (8, no_root)] {
        let p = posted(&mut demo, id, &ws, post(target, "lost", 3));
        assert!(
            matches!(&p.outcome, WriteOutcome::Refused { kind: FailKind::Api { code }, .. } if code == "channel_not_found"),
            "{p:?}"
        );
        assert_eq!(p.ts, None);
    }
    assert!(demo.poll().is_none(), "nothing pending: nothing on its way anywhere");
}

#[test]
fn a_reply_sent_to_its_conversation_too_in_demo_is_read_there_and_in_its_thread_never_as_a_root() {
    let world = World::demo();
    let ws = world.snapshot().workspaces[0].id.clone();
    let (c, root) = (world.snapshot().conversations.iter().filter(|c| c.workspace == ws))
        .find_map(|c| {
            let m =
                (0..world.message_count(&c.id)).filter_map(|i| world.message(&c.id, i)).find(|m| m.thread.is_some())?;
            Some((c.id.clone(), m))
        })
        .unwrap();
    let mut demo = DemoBackend::new(world);
    let here = Target::Conversation { workspace: ws.clone(), conversation: c.clone() };
    let thread = Target::Thread { workspace: ws.clone(), conversation: c.clone(), thread: root.ts };
    // Its live copy says it goes to the conversation too (checked by `posted`).
    let p = posted(&mut demo, 1, &ws, post_also(thread.clone(), "to both", 1, true));
    let ts = p.ts.expect("placed");
    // In its thread, and in the conversation's pages as a message of its own (no thread of its
    // own), once each; the thread's own message counts it once.
    let replies = page(&mut demo, 2, &ws, Command::History { target: thread.clone(), before: None, limit: 50 });
    assert_eq!(replies.messages.iter().filter(|m| m.ts == ts).count(), 1);
    for (id, read) in [
        (3, Command::Catchup { target: here.clone(), limit: 28 }),
        (4, Command::History { target: here.clone(), before: None, limit: 28 }),
    ] {
        let got = page(&mut demo, id, &ws, read);
        let copies: Vec<_> = got.messages.iter().filter(|m| m.ts == ts).collect();
        assert_eq!(copies.len(), 1, "once in the conversation");
        let copy = (copies[0].thread, copies[0].client_msg_id, copies[0].parent);
        assert_eq!(copy, (None, Some(p.client), Some(root.ts)), "not a thread's own message, it names its thread");
    }
    let main = page(&mut demo, 5, &ws, Command::Around { target: here.clone(), at: root.ts, limit: 28 });
    let counted = main.messages.iter().find(|m| m.ts == root.ts).and_then(|m| m.thread).expect("the root");
    assert_eq!(counted.replies, root.thread.unwrap().replies + 1, "counted once");
    // A reply under it is refused: it is no thread's own message.
    let under = Target::Thread { workspace: ws.clone(), conversation: c.clone(), thread: ts };
    let refused = posted(&mut demo, 6, &ws, post(under, "under it", 2));
    assert!(matches!(refused.outcome, WriteOutcome::Refused { .. }), "{refused:?}");
    // A conversation's message asked to go to the conversation too: refused, nothing kept.
    let odd = posted(&mut demo, 7, &ws, post_also(here.clone(), "odd", 3, true));
    assert!(matches!(odd.outcome, WriteOutcome::Refused { .. }) && odd.ts.is_none(), "{odd:?}");
    let got = page(&mut demo, 8, &ws, Command::Catchup { target: here, limit: 28 });
    assert!(got.messages.iter().all(|m| m.client_msg_id != Some(odd.client)));
}

/// What the demo tells unasked before it answers `command`, and that answer.
fn told(demo: &mut DemoBackend, ws: &WorkspaceId, command: Command) -> (Vec<Live>, Event) {
    demo.send(Request { id: Generation(1), workspace: Some(ws.clone()), command });
    let mut live = Vec::new();
    loop {
        match demo.poll().expect("answered").event {
            Event::Live(l) => live.push(*l),
            answer => return (live, answer),
        }
    }
}

fn original(demo: &mut DemoBackend, target: &Target, ts: Ts) -> (Vec<Live>, Original) {
    match told(demo, target.workspace(), Command::Original(MessageAt::new(target.clone(), ts, None))) {
        (live, Event::Original(o)) => (live, *o),
        other => panic!("{other:?}"),
    }
}

/// Read the message at `ts` of `target`, then delete it.
fn delete(demo: &mut DemoBackend, target: &Target, ts: Ts) -> (Vec<Live>, Changed) {
    let Is::Found(current) = original(demo, target, ts).1.is else { panic!("not there") };
    let change =
        MessageChange { at: MessageAt::new(target.clone(), ts, None), basis: current.basis, what: What::Delete };
    match told(demo, target.workspace(), Command::Change(Box::new(change))) {
        (live, Event::Changed(c)) => (live, *c),
        other => panic!("{other:?}"),
    }
}

#[test]
fn deleting_in_demo_takes_the_users_own_messages_only_and_every_read_after_shows_it() {
    let world = World::demo();
    let ws = world.snapshot().workspaces[0].id.clone();
    let me = world.me(&ws).unwrap().clone();
    let c = world.find(ws.as_str(), "general").unwrap().id.clone();
    let all = world.history(&c, None, world.message_count(&c)).0;
    let theirs = all.iter().rev().find(|m| m.user != me && m.system.is_none()).unwrap().ts;
    let channel = Target::Conversation { workspace: ws.clone(), conversation: c.clone() };
    let mut demo = DemoBackend::new(world);
    let own = |demo: &mut DemoBackend, target: &Target, n: u8| {
        let text = OutgoingText::from_typed(&Typed::new("mine"), Broadcast::Plain).unwrap();
        let client = ClientMsgId::from_bytes([n; 16]);
        let post = Command::Post(Box::new(Post { target: target.clone(), text, client, also_channel: false }));
        let (_, Event::Posted(posted)) = told(demo, &ws, post) else { panic!("posted") };
        while demo.poll().is_some() {}
        posted.ts.unwrap()
    };
    let (live, ended) = delete(&mut demo, &channel, theirs);
    assert!(matches!(ended.outcome, WriteOutcome::Refused { .. }) && live.is_empty(), "{ended:?}");
    assert_eq!(ended.why, Some(NotChanged::NotYours));

    let root = own(&mut demo, &channel, 1);
    let thread = Target::Thread { workspace: ws.clone(), conversation: c, thread: root };
    let (one, two) = (own(&mut demo, &thread, 2), own(&mut demo, &thread, 3));
    // A thread's own message is there in its thread as in its conversation.
    let (live, read) = original(&mut demo, &thread, root);
    assert!(matches!(read.is, Is::Found(_)) && live.is_empty(), "{live:?}");
    let (live, ended) = delete(&mut demo, &thread, one);
    assert_eq!((ended.outcome, ended.why), (WriteOutcome::Applied, None));
    assert!(matches!(live[..], [Live::Deleted { thread: Some(t), ts, .. }] if (t, ts) == (root, one)));
    // Its thread's own message: a placeholder while a reply is left, then nothing.
    assert_eq!(delete(&mut demo, &channel, root).1.outcome, WriteOutcome::Applied);
    let (live, left) = original(&mut demo, &channel, root);
    assert!(left.deleted() && matches!(&left.is, Is::Placeholder(m) if m.thread.unwrap().replies == 1));
    assert!(matches!(live[..], [Live::Message { changed: true, .. }]));
    for (target, listed) in [(&channel, (root, true)), (&thread, (two, false))] {
        let command = Command::History { target: target.clone(), before: None, limit: 28 };
        let (_, Event::History(page)) = told(&mut demo, &ws, command) else { panic!("a page") };
        assert_eq!(page.messages.last().map(|m| (m.ts, m.system.is_some())), Some(listed));
        assert!(page.messages.iter().all(|m| m.ts != one));
    }
    assert_eq!(delete(&mut demo, &thread, two).1.outcome, WriteOutcome::Applied);
    assert!(original(&mut demo, &channel, root).1.is == Is::Gone);
}
