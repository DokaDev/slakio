//! The demo reacts in memory only: a reaction changes its invented world (the user's own, once
//! by `mine`), is answered as applied (a `Reacted`, never `Failed`), and nothing is sent.

use slakio_core::backend::{Backend, Command, Envelope, Event, Generation, Request, WriteOutcome};
use slakio_core::emoji_name::EmojiName;
use slakio_core::model::{ConversationId, Message, Target, Ts, WorkspaceId};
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
