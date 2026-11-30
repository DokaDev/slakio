//! The demo writes nothing in this build: it says it cannot react, and a reaction asked of it
//! all the same is answered as refused (a `Reacted`, never `Failed`), its world unchanged.

use slakio_core::backend::{Backend, Command, Event, FailKind, Generation, Request, WriteOutcome};
use slakio_core::emoji_name::EmojiName;
use slakio_tui::demo::DemoBackend;
use slakio_world::World;

#[test]
fn the_demo_cannot_react_in_this_build() {
    let world = World::demo();
    let ws = world.snapshot().workspaces[0].id.clone();
    let c = world.snapshot().conversations.iter().find(|c| c.workspace == ws).unwrap().id.clone();
    let ts = world.message(&c, 0).unwrap().ts;
    let mut demo = DemoBackend::new(world);
    assert!(!demo.capabilities().reactions);
    let name = EmojiName::parse("eyes").unwrap();
    let command = Command::React { conversation: c, ts, name, add: true };
    assert!(!demo.capabilities().allows(&command));
    demo.send(Request { id: Generation(1), workspace: Some(ws), command });
    let answer = demo.poll().expect("answered");
    assert_eq!(answer.generation, Generation(1));
    assert!(
        matches!(&answer.event, Event::Reacted(r) if matches!(r.outcome, WriteOutcome::Refused { kind: FailKind::ReadOnly, .. })),
        "{answer:?}"
    );
    assert!(demo.poll().is_none(), "one answer");
}
