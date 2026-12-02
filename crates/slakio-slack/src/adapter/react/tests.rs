//! The backend's reaction path against the in-process fake Slack: one request per command,
//! answered as `Reacted`, never `Failed`; nothing sent while reactions are switched off.

use super::*;
use crate::adapter::{CAPABILITIES, serve, serve_as};
use crate::governor::{FakeClock, Governor, Limits};
use crate::request::Endpoints;
use slakio_core::backend::{BackendHandle, Capabilities, Command, FailKind, Request, SavedChange};
use slakio_core::model::{SavedId, Target, WorkspaceId};
use slakio_core::secret::Credentials;
use slakio_fake::{FakeSlack, Fault};
use slakio_world::World;
use std::time::Duration;

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

/// A backend that may react (as the Slack backend's own [`CAPABILITIES`]).
const REACTING: Capabilities = Capabilities { demo: false, read_only: true, reactions: true, messages: false };

struct Run {
    fake: FakeSlack,
    handle: BackendHandle,
    governor: Arc<Governor>,
    clock: FakeClock,
    /// The fake's workspace, the client's.
    ws: WorkspaceId,
    channel: ConversationId,
    ts: Ts,
    /// Another conversation of the workspace and the start of a thread in it.
    other: (ConversationId, Ts),
    next: u64,
}

impl Run {
    async fn new(caps: Option<Capabilities>) -> Self {
        Self::signed_in(caps, true).await
    }

    /// [`Run::new`], the client signed in to its team when `team`.
    async fn signed_in(caps: Option<Capabilities>, team: bool) -> Self {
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
        let other = world
            .snapshot()
            .conversations
            .iter()
            .filter(|c| c.workspace == ws && c.id != channel)
            .find_map(|c| {
                let m = (0..world.message_count(&c.id))
                    .filter_map(|i| world.message(&c.id, i))
                    .find(|m| m.thread.is_some())?;
                Some((c.id.clone(), m.ts))
            })
            .unwrap();
        let fake = FakeSlack::start(world).await.unwrap();
        let clock = FakeClock::default();
        let limits = Limits { write_spacing: Duration::ZERO, ..Limits::default() };
        let governor = Governor::new(limits, Box::new(clock.clone()), true);
        let client = Client::new(
            Credentials::new("xo-TEST", "cookie-TEST"),
            Endpoints::local(fake.addr()).unwrap(),
            governor.clone(),
        );
        if team {
            client.set_team(ws.as_str());
        }
        let handle = match caps {
            Some(caps) => serve_as(client, caps),
            None => serve(client),
        };
        Self { fake, handle, governor, clock, ws, channel, ts, other, next: 0 }
    }

    /// Read the newest messages of `target` (a catch-up), as a pane does before it shows them.
    async fn read(&mut self, target: Target) {
        let e = self.ask(Command::Catchup { target, limit: 5 }).await;
        assert!(matches!(e.event, Event::History(_)), "{e:?}");
    }

    /// Read the conversation of the message reacted to.
    async fn read_channel(&mut self) {
        let target = Target::Conversation { workspace: self.ws.clone(), conversation: self.channel.clone() };
        self.read(target).await;
    }

    fn react(&self, add: bool, name: &str) -> Command {
        Command::React { conversation: self.channel.clone(), ts: self.ts, name: EmojiName::parse(name).unwrap(), add }
    }

    /// Ask `command` for the client's workspace: its answer, whether the handle gave it at once
    /// or the backend did.
    async fn ask(&mut self, command: Command) -> Envelope {
        self.ask_as(Some(self.ws.clone()), command).await
    }

    /// [`Run::ask`], for `workspace`.
    async fn ask_as(&mut self, workspace: Option<WorkspaceId>, command: Command) -> Envelope {
        self.next += 1;
        let request = Request { id: Generation(self.next), workspace, command };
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
        r.read_channel().await;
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
        r.read_channel().await;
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
        let mut r =
            Run::new(Some(Capabilities { demo: false, read_only: false, reactions: true, messages: false })).await;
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
fn the_slack_backend_reacts_only_while_reactions_are_on() {
    assert_eq!(CAPABILITIES, Capabilities { demo: false, read_only: true, reactions: true, messages: false });
    assert!(CAPABILITIES.allows(&Command::React {
        conversation: ConversationId::new("C1"),
        ts: Ts(1),
        name: EmojiName::parse("eyes").unwrap(),
        add: true,
    }));
    rt().block_on(async {
        // The setting off: refused, nothing sent.
        let mut r = Run::new(None).await;
        assert!(r.handle.capabilities.reactions);
        r.read_channel().await;
        r.governor.set_reactions(false);
        for add in [true, false] {
            let outcome = r.reacted(add, "rocket").await;
            assert!(matches!(outcome, WriteOutcome::Refused { .. }), "{outcome:?}");
        }
        assert_eq!(r.writes(), 0, "no write was sent");
        // `SLAKIO_WRITES=off` (the lock) wins over the setting on: refused, nothing sent.
        let mut locked = Run::new(None).await;
        locked.read_channel().await;
        locked.governor.lock_writes();
        locked.governor.set_reactions(true);
        for add in [true, false] {
            let outcome = locked.reacted(add, "rocket").await;
            assert!(matches!(outcome, WriteOutcome::Refused { .. }), "{outcome:?}");
        }
        assert_eq!(locked.writes(), 0, "no write was sent");
        // On, and not locked: exactly one request, applied.
        r.governor.set_reactions(true);
        assert_eq!(r.reacted(true, "rocket").await, WriteOutcome::Applied);
        assert_eq!(r.writes(), 1);
    });
}

/// Whether `e` answers reaction `id` as refused, nothing sent (`ReadOnly`, as a backend that may
/// not send it).
fn refused_unsent(e: &Envelope, id: u64) -> bool {
    matches!(&e.event, Event::Reacted(r) if r.request == Generation(id)
        && matches!(r.outcome, WriteOutcome::Refused { kind: FailKind::ReadOnly, .. }))
}

#[test]
fn a_reaction_for_another_workspace_or_an_unread_conversation_is_refused_unsent() {
    rt().block_on(async {
        // Nothing read yet: the conversation is not one this backend showed.
        let mut r = Run::new(Some(REACTING)).await;
        let e = r.ask(r.react(true, "rocket")).await;
        assert!(refused_unsent(&e, r.next), "{e:?}");
        assert!(r.fake.log().is_empty(), "nothing was sent");
        r.read_channel().await;
        let reads = r.fake.log().len();
        // Read now, but asked for another workspace, or for none.
        for ws in [Some(WorkspaceId::new("T-ELSEWHERE")), None] {
            let e = r.ask_as(ws.clone(), r.react(true, "rocket")).await;
            assert!(refused_unsent(&e, r.next), "{ws:?}: {e:?}");
        }
        // The client's workspace, but a conversation it never read.
        let (other, parent) = r.other.clone();
        let unread = Command::React {
            conversation: other.clone(),
            ts: parent,
            name: EmojiName::parse("eyes").unwrap(),
            add: true,
        };
        let e = r.ask(unread.clone()).await;
        assert!(refused_unsent(&e, r.next), "{e:?}");
        assert_eq!(r.fake.log().len(), reads, "nothing more was sent");
        assert_eq!(r.writes(), 0);
        // Its own workspace and a conversation read: sent.
        assert_eq!(r.reacted(true, "rocket").await, WriteOutcome::Applied);
        // A thread read is its conversation read: a reaction there is sent too.
        r.read(Target::Thread { workspace: r.ws.clone(), conversation: other, thread: parent }).await;
        let e = r.ask(unread).await;
        assert!(matches!(&e.event, Event::Reacted(x) if x.outcome == WriteOutcome::Applied), "{e:?}");
        assert_eq!(r.writes(), 2);
    });
}

#[test]
fn a_client_not_signed_in_to_a_team_sends_no_reaction() {
    rt().block_on(async {
        let mut r = Run::signed_in(Some(REACTING), false).await;
        let e = r.ask(r.react(true, "rocket")).await;
        assert!(refused_unsent(&e, r.next), "{e:?}");
        assert!(r.fake.log().is_empty(), "nothing was sent");
    });
}

#[test]
fn a_reaction_named_with_look_alike_letters_is_refused_unsent() {
    rt().block_on(async {
        let mut r = Run::new(Some(REACTING)).await;
        r.read_channel().await;
        let reads = r.fake.log().len();
        // `tada` with a Cyrillic a, `eyes` with a Greek epsilon, `+1` with a small plus.
        for raw in ["t\u{0430}da", "\u{03B5}yes", "\u{FE62}1::skin-tone-2"] {
            let name = EmojiName::parse(raw).unwrap();
            let command = Command::React { conversation: r.channel.clone(), ts: r.ts, name, add: true };
            let e = r.ask(command).await;
            assert!(refused_unsent(&e, r.next), "{raw:?}: {e:?}");
        }
        assert_eq!(r.fake.log().len(), reads, "nothing was sent");
    });
}

/// The backend checks the names it writes by an allowed set of its own, not a list of what to
/// refuse: a look-alike of a script no list names (Lisu, Canadian Syllabics), a blank, a capital
/// or another script is refused before anything is sent.
#[test]
fn a_reaction_named_with_letters_outside_the_allowed_set_is_refused_unsent() {
    rt().block_on(async {
        let mut r = Run::new(Some(REACTING)).await;
        r.read_channel().await;
        let reads = r.fake.log().len();
        for raw in ["t\u{A4EE}da", "\u{15C5}ok", "ta\u{2800}da", "Tada", "\u{0E01}\u{0E02}"] {
            let name = EmojiName::parse(raw).unwrap();
            let command = Command::React { conversation: r.channel.clone(), ts: r.ts, name, add: true };
            let e = r.ask(command).await;
            assert!(refused_unsent(&e, r.next), "{raw:?}: {e:?}");
        }
        assert_eq!(r.fake.log().len(), reads, "nothing was sent");
    });
}

/// A message read again to settle a reaction: a conversation's alone by `conversations.history`,
/// a reply with its thread by `conversations.replies`; each is answered with its page, and never
/// cancels the page of its target on its way.
#[test]
fn a_message_is_read_again_alone_or_with_its_thread() {
    rt().block_on(async {
        let mut r = Run::new(Some(REACTING)).await;
        let target = Target::Conversation { workspace: r.ws.clone(), conversation: r.channel.clone() };
        let e = r.ask(Command::Reread { target, at: r.ts }).await;
        let Event::History(page) = &e.event else { panic!("{e:?}") };
        assert_eq!(page.messages.iter().map(|m| m.ts).collect::<Vec<_>>(), [r.ts]);
        assert_eq!(r.fake.methods(), ["conversations.history"]);
        let (other, parent) = r.other.clone();
        let thread = Target::Thread { workspace: r.ws.clone(), conversation: other, thread: parent };
        let e = r.ask(Command::Reread { target: thread, at: parent }).await;
        let Event::History(page) = &e.event else { panic!("{e:?}") };
        assert_eq!(page.messages.first().map(|m| m.ts), Some(parent));
        assert_eq!(r.fake.methods().last().map(String::as_str), Some("conversations.replies"));
    });
}

/// A reply is read again alone, by one `conversations.replies` from and to it, even when its
/// thread is kept (read before): never served from what was kept.
#[test]
fn a_reply_is_read_again_alone_and_never_from_what_was_kept() {
    rt().block_on(async {
        let mut r = Run::new(Some(REACTING)).await;
        let (other, parent) = r.other.clone();
        let (replies, _) = World::new(7).thread(&other, parent, None, usize::MAX).unwrap();
        let reply = replies.iter().map(|m| m.ts).find(|ts| *ts != parent).expect("a reply");
        let thread = Target::Thread { workspace: r.ws.clone(), conversation: other.clone(), thread: parent };
        r.read(thread.clone()).await;
        let sent = r.fake.log().len();
        let e = r.ask(Command::Reread { target: thread, at: reply }).await;
        let Event::History(page) = &e.event else { panic!("{e:?}") };
        assert!(page.messages.iter().any(|m| m.ts == reply && page.read_now(m.ts)), "{page:?}");
        let log = r.fake.log();
        let asked: Vec<&slakio_fake::Logged> =
            log[sent..].iter().filter(|l| !l.method().starts_with("users.")).collect();
        assert_eq!(asked.len(), 1, "one request: {:?}", log[sent..].iter().map(|l| l.method()).collect::<Vec<_>>());
        assert_eq!(asked[0].method(), "conversations.replies");
        // The method's own fields (not the token and the client's marks every request carries).
        let mut fields: Vec<_> =
            asked[0].fields().into_iter().filter(|(k, _)| *k != "token" && !k.starts_with("_x_")).collect();
        fields.sort_unstable();
        let (at, ts) = (reply.to_string(), parent.to_string());
        let mut want = vec![
            ("channel", other.as_str()),
            ("inclusive", "true"),
            ("latest", at.as_str()),
            ("limit", "2"),
            ("oldest", at.as_str()),
            ("ts", ts.as_str()),
        ];
        want.sort_unstable();
        assert_eq!(fields, want);
    });
}
