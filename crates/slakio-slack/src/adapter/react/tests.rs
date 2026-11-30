//! The backend's reaction path, with the capability switched on as no build does yet, against the
//! in-process fake Slack: one request per command, answered as `Reacted`, never `Failed`.

use super::*;
use crate::adapter::{CAPABILITIES, serve, serve_as};
use crate::governor::{FakeClock, Governor, Limits};
use crate::request::Endpoints;
use slakio_core::backend::{BackendHandle, Capabilities, Command, FailKind, Request, SavedChange};
use slakio_core::model::SavedId;
use slakio_core::secret::Credentials;
use slakio_fake::{FakeSlack, Fault};
use slakio_world::World;
use std::time::Duration;

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

/// What no build has yet: a backend that may react.
const REACTING: Capabilities = Capabilities { demo: false, read_only: true, reactions: true };

struct Run {
    fake: FakeSlack,
    handle: BackendHandle,
    clock: FakeClock,
    channel: ConversationId,
    ts: Ts,
    next: u64,
}

impl Run {
    async fn new(caps: Option<Capabilities>) -> Self {
        let world = World::new(7);
        let ws = world.snapshot().workspaces[0].id.clone();
        let (channel, ts) = world
            .snapshot()
            .conversations
            .iter()
            .filter(|c| c.workspace == ws)
            .find_map(|c| {
                let m = (0..world.message_count(&c.id))
                    .filter_map(|i| world.message(&c.id, i))
                    .find(|m| m.reactions.is_empty())?;
                Some((c.id.clone(), m.ts))
            })
            .unwrap();
        let fake = FakeSlack::start(world).await.unwrap();
        let clock = FakeClock::default();
        let limits = Limits { write_spacing: Duration::ZERO, ..Limits::default() };
        let governor = Governor::new(limits, Box::new(clock.clone()), true);
        let client =
            Client::new(Credentials::new("xo-TEST", "cookie-TEST"), Endpoints::local(fake.addr()).unwrap(), governor);
        client.set_team(ws.as_str());
        let handle = match caps {
            Some(caps) => serve_as(client, caps),
            None => serve(client),
        };
        Self { fake, handle, clock, channel, ts, next: 0 }
    }

    fn react(&self, add: bool, name: &str) -> Command {
        Command::React { conversation: self.channel.clone(), ts: self.ts, name: EmojiName::parse(name).unwrap(), add }
    }

    /// Ask `command`: its answer, whether the handle gave it at once or the backend did.
    async fn ask(&mut self, command: Command) -> Envelope {
        self.next += 1;
        let request = Request { id: Generation(self.next), workspace: None, command };
        if let Err(at_once) = self.handle.send(request) {
            return at_once;
        }
        let answer = tokio::time::timeout(Duration::from_secs(10), self.handle.rx.recv()).await;
        answer.expect("an answer").expect("open")
    }

    /// The outcome of reaction `add` `name`; it must be answered as `Reacted`, of this request.
    async fn reacted(&mut self, add: bool, name: &str) -> WriteOutcome {
        let e = self.ask(self.react(add, name)).await;
        match e.event {
            Event::Reacted(r) if r.request == Generation(self.next) && r.add == add => r.outcome,
            other => panic!("not a reaction's answer: {other:?}"),
        }
    }

    fn writes(&self) -> usize {
        self.fake.methods().iter().filter(|m| m.starts_with("reactions.")).count()
    }
}

#[test]
fn already_reacted_and_no_reaction_are_applied() {
    rt().block_on(async {
        let mut r = Run::new(Some(REACTING)).await;
        assert_eq!(r.reacted(true, "rocket").await, WriteOutcome::Applied);
        assert_eq!(r.reacted(true, "rocket").await, WriteOutcome::Applied, "already_reacted: as asked already");
        assert_eq!(r.reacted(false, "rocket").await, WriteOutcome::Applied);
        assert_eq!(r.reacted(false, "rocket").await, WriteOutcome::Applied, "no_reaction: as asked already");
        assert_eq!(r.writes(), 4);
        // Each code converges for its own method only.
        r.fake.fail_next("reactions.add", Fault::Api("no_reaction".into()));
        let api = |code: &str| WriteOutcome::Refused { kind: FailKind::Api { code: code.into() }, detail: code.into() };
        assert_eq!(r.reacted(true, "eyes").await, api("no_reaction"));
        r.fake.fail_next("reactions.remove", Fault::Api("already_reacted".into()));
        assert_eq!(r.reacted(false, "eyes").await, api("already_reacted"));
        // And the client itself never maps them.
        assert_eq!(outcome(true, Sent::Refused(SlackError::Api { code: "no_reaction".into() })), api("no_reaction"));
        assert_eq!(
            outcome(false, Sent::Refused(SlackError::Api { code: "no_reaction".into() })),
            WriteOutcome::Applied
        );
    });
}

#[test]
fn a_write_failure_arrives_as_reacted_never_failed_and_is_sent_once() {
    rt().block_on(async {
        let mut r = Run::new(Some(REACTING)).await;
        let faults = [
            (Fault::Status { status: 503, retry_after: None }, false),
            (Fault::Malformed, false),
            (Fault::Api("is_archived".into()), true),
            (Fault::Status { status: 429, retry_after: Some("2".into()) }, true),
            (Fault::Api("internal_error".into()), false),
        ];
        for (n, (fault, definite)) in faults.into_iter().enumerate() {
            r.fake.fail_next("reactions.add", fault.clone());
            let outcome = r.reacted(true, "rocket").await;
            match (&outcome, definite) {
                (WriteOutcome::Refused { .. }, true) | (WriteOutcome::Unknown { .. }, false) => {}
                _ => panic!("{fault:?}: {outcome:?}"),
            }
            // Past every pause and backoff: the backend never sends it again, and nothing else
            // comes for it.
            r.clock.advance(Duration::from_secs(3600));
            let more = tokio::time::timeout(Duration::from_millis(100), r.handle.rx.recv()).await;
            assert!(more.is_err(), "{fault:?}: one answer only");
            assert_eq!(r.writes(), n + 1, "{fault:?}: one request");
        }
        // Asked again (a new command, as a new gesture would): one more request, no more.
        assert_eq!(r.reacted(true, "rocket").await, WriteOutcome::Applied);
        assert_eq!(r.writes(), 6);
        // Refused before it is sent (here, paused): a `Reacted` too, and nothing sent.
        r.fake.fail_next("reactions.add", Fault::Api("ratelimited".into()));
        r.reacted(true, "eyes").await;
        let paused = r.reacted(false, "rocket").await;
        assert!(matches!(paused, WriteOutcome::Refused { kind: FailKind::RateLimited { .. }, .. }), "{paused:?}");
        assert_eq!(r.writes(), 7);
    });
}

#[test]
fn the_slack_adapter_has_no_save_path() {
    rt().block_on(async {
        // Even told it may change things, the adapter saves nothing: refused before any call.
        let mut r = Run::new(Some(Capabilities { demo: false, read_only: false, reactions: true })).await;
        let save = Command::Save { item: SavedId::new("S1"), change: SavedChange::Complete };
        let e = r.ask(save.clone()).await;
        assert!(matches!(e.event, Event::Failed { kind: FailKind::ReadOnly, .. }), "{e:?}");
        // As it is, the handle refuses it at once.
        let mut r2 = Run::new(None).await;
        let e = r2.ask(save).await;
        assert!(matches!(e.event, Event::Failed { kind: FailKind::ReadOnly, .. }), "{e:?}");
        assert!(r.fake.log().is_empty() && r2.fake.log().is_empty(), "nothing was sent");
    });
}

#[test]
fn the_slack_backend_cannot_react_in_this_build() {
    assert_eq!(CAPABILITIES, Capabilities { demo: false, read_only: true, reactions: false });
    assert!(!CAPABILITIES.allows(&Command::React {
        conversation: ConversationId::new("C1"),
        ts: Ts(1),
        name: EmojiName::parse("eyes").unwrap(),
        add: true,
    }));
    rt().block_on(async {
        let mut r = Run::new(None).await;
        assert!(!r.handle.capabilities.reactions);
        for add in [true, false] {
            let outcome = r.reacted(add, "rocket").await;
            assert!(matches!(outcome, WriteOutcome::Refused { kind: FailKind::ReadOnly, .. }), "{outcome:?}");
        }
        assert!(r.fake.log().is_empty(), "no write was sent");
    });
}
