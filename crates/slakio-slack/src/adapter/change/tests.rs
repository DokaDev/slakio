//! The backend's deletions against the in-process fake Slack, judged by the requests it received:
//! only the user's own message, looked at right before, goes, once; whatever changes between that
//! look and the first byte stops it.

use super::*;
use crate::adapter::serve;
use crate::governor::{FakeClock, Governor, Limits};
use crate::request::Endpoints;
use serde_json::json;
use slakio_core::backend::{
    BackendHandle, Basis, Command, Current, Kind, MessageAt, Original, Post, Request, UNREAD_CONVERSATION,
    UNREAD_THREAD,
};
use slakio_core::emoji_name::EmojiName;
use slakio_core::model::{ClientMsgId, ConversationId, Target, Ts, WorkspaceId};
use slakio_core::outgoing::{Broadcast, OutgoingText, Typed};
use slakio_core::secret::Credentials;
use slakio_fake::{FakeSlack, Fault, Logged, Placeholder};
use slakio_world::World;

/// How long the answer to the write ahead of a waiting deletion takes.
const AHEAD: Duration = Duration::from_millis(1500);

pub(in crate::adapter) fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

pub(in crate::adapter) struct Run {
    pub(in crate::adapter) fake: FakeSlack,
    pub(in crate::adapter) handle: BackendHandle,
    pub(in crate::adapter) governor: Arc<Governor>,
    pub(in crate::adapter) clock: FakeClock,
    pub(in crate::adapter) ws: WorkspaceId,
    pub(in crate::adapter) me: String,
    pub(in crate::adapter) channel: ConversationId,
    /// What the backend told unasked, so far.
    pub(in crate::adapter) told: Vec<Live>,
    next: u64,
}

impl Run {
    /// Signed in, and the conversation read.
    pub(in crate::adapter) async fn new() -> Self {
        Self::within(Limits::default()).await
    }

    async fn within(limits: Limits) -> Self {
        let world = World::new(7);
        let ws = world.snapshot().workspaces[0].id.clone();
        let mine = |c: &&slakio_core::model::Conversation| c.workspace == ws && world.message_count(&c.id) > 2;
        let channel = world.snapshot().conversations.iter().find(mine).unwrap().id.clone();
        let me = world.me(&ws).unwrap().as_str().to_string();
        let fake = FakeSlack::start(world).await.unwrap();
        let clock = FakeClock::default();
        let limits = Limits { write_spacing: Duration::ZERO, post_conversation_spacing: Duration::ZERO, ..limits };
        let governor = Governor::new(limits, Box::new(clock.clone()), true);
        let endpoints = Endpoints::local(fake.addr()).unwrap();
        let client = Client::new(Credentials::new("xo-TEST", "cookie-TEST"), endpoints, governor.clone());
        let mut r = Self { fake, handle: serve(client), governor, clock, ws, me, channel, told: Vec::new(), next: 0 };
        assert!(matches!(r.ask(Command::Boot).await, Event::Booted(_)));
        r.read(r.at()).await;
        r
    }

    pub(in crate::adapter) fn at(&self) -> Target {
        Target::Conversation { workspace: self.ws.clone(), conversation: self.channel.clone() }
    }

    pub(in crate::adapter) fn thread(&self, thread: Ts) -> Target {
        Target::Thread { workspace: self.ws.clone(), conversation: self.channel.clone(), thread }
    }

    pub(in crate::adapter) async fn read(&mut self, target: Target) {
        let e = self.ask(Command::Catchup { target, limit: 5 }).await;
        assert!(matches!(e, Event::History(_)), "{e:?}");
    }

    fn send_as(&mut self, workspace: Option<WorkspaceId>, command: Command) -> Generation {
        self.next += 1;
        self.handle.send(Request { id: Generation(self.next), workspace, command }).unwrap();
        Generation(self.next)
    }

    fn send(&mut self, command: Command) -> Generation {
        self.send_as(Some(self.ws.clone()), command)
    }

    /// The answer to request `id`; what is told unasked meanwhile is kept, other answers are not.
    async fn answer(&mut self, id: Generation) -> Event {
        loop {
            let e = tokio::time::timeout(Duration::from_secs(20), self.handle.rx.recv()).await.unwrap().unwrap();
            match e.event {
                Event::Live(live) => self.told.push(*live),
                event if e.generation == id => return event,
                _ => {}
            }
        }
    }

    pub(in crate::adapter) async fn ask(&mut self, command: Command) -> Event {
        let id = self.send(command);
        self.answer(id).await
    }

    /// The user's own message, posted to `target`.
    pub(in crate::adapter) async fn own(&mut self, target: Target) -> Ts {
        self.clock.advance(Duration::from_secs(60));
        let text = OutgoingText::from_typed(&Typed::new("mine"), Broadcast::Plain).unwrap();
        let client = ClientMsgId::random();
        match self.ask(Command::Post(Box::new(Post { target, text, client, also_channel: false }))).await {
            Event::Posted(p) => p.ts.expect("posted"),
            other => panic!("{other:?}"),
        }
    }

    /// Someone else's message.
    fn theirs(&self) -> Ts {
        Ts(crate::wire::ts(&self.fake.fill(self.channel.as_str(), 1)[0]).unwrap())
    }

    /// A message of the user's with one reply, its thread read.
    pub(in crate::adapter) async fn own_root(&mut self) -> (Ts, Ts) {
        let root = self.own(self.at()).await;
        self.read(self.thread(root)).await;
        (root, self.own(self.thread(root)).await)
    }

    pub(in crate::adapter) async fn original(&mut self, target: Target, ts: Ts) -> Original {
        match self.ask(Command::Original(MessageAt::new(target, ts, None))).await {
            Event::Original(o) => *o,
            other => panic!("{other:?}"),
        }
    }

    async fn current(&mut self, target: Target, ts: Ts) -> Current {
        match self.original(target, ts).await.is {
            Is::Found(current) => *current,
            other => panic!("not there: {}", matches!(other, Is::Gone)),
        }
    }

    /// How the change `id` ended.
    async fn ended(&mut self, id: Generation) -> (WriteOutcome, Option<NotChanged>) {
        match self.answer(id).await {
            Event::Changed(c) if c.request == id => (c.outcome, c.why),
            other => panic!("not a change's answer: {other:?}"),
        }
    }

    /// The user reads the message, then deletes it.
    pub(in crate::adapter) async fn delete(&mut self, target: Target, ts: Ts) -> (WriteOutcome, Option<NotChanged>) {
        let basis = self.current(target.clone(), ts).await.basis;
        let id = self.send(delete(target, ts, basis));
        self.ended(id).await
    }

    pub(in crate::adapter) fn sent(&self, method: &str) -> Vec<Logged> {
        self.fake.log().into_iter().filter(|l| l.method() == method).collect()
    }

    pub(in crate::adapter) fn deletions(&self) -> usize {
        self.sent("chat.delete").len()
    }

    /// The deletion of the user's own message at `ts`, checked and let through, waits behind a
    /// reaction whose answer is late: its request.
    async fn waiting(&mut self, ts: Ts) -> Generation {
        let basis = self.current(self.at(), ts).await.basis;
        self.fake.fail_next("reactions.add", Fault::Late(AHEAD));
        let name = EmojiName::parse("eyes").unwrap();
        let before = self.governor.writes_sent();
        self.send(Command::React { conversation: self.channel.clone(), ts, name, add: true });
        self.let_through(before + 1).await;
        let id = self.send(delete(self.at(), ts, basis));
        self.let_through(before + 2).await;
        assert_eq!(self.deletions(), 0, "it waits");
        id
    }

    /// `n` writes were let through.
    async fn let_through(&self, n: u32) {
        let through = async {
            while self.governor.writes_sent() < n {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), through).await.expect("let through");
    }
}

pub(in crate::adapter) fn delete(target: Target, ts: Ts, basis: Basis) -> Command {
    Command::Change(Box::new(MessageChange { at: MessageAt::new(target, ts, None), basis, what: What::Delete }))
}

fn refused(ended: &(WriteOutcome, Option<NotChanged>), why: NotChanged) -> bool {
    matches!(ended.0, WriteOutcome::Refused { .. }) && ended.1 == Some(why)
}

#[test]
fn the_users_own_message_is_read_again_then_deleted_once_and_told() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let ts = r.own(r.at()).await;
        let basis = r.current(r.at(), ts).await.basis;
        let before = r.fake.log().len();
        let id = r.send(delete(r.at(), ts, basis));
        assert_eq!(r.ended(id).await, (WriteOutcome::Applied, None));
        let asked: Vec<String> = r.fake.methods().split_off(before);
        assert_eq!(asked, ["conversations.history", "chat.delete"]);
        let (at, channel) = (ts.to_string(), r.channel.as_str().to_string());
        let sent = r.sent("chat.delete").remove(0);
        let fields = sent.fields();
        assert_eq!(fields[1..3], [("channel", channel.as_str()), ("ts", at.as_str())]);
        assert_eq!(fields.len(), 5);
        assert_eq!(r.fake.deleted(), [(channel, at)]);
        // Told before the answer, by the update Slack's own frame gives; no socket is open here.
        assert!(matches!(&r.told[..], [Live::Deleted { thread: None, ts: t, .. }] if *t == ts), "{:?}", r.told.len());
    });
}

#[test]
fn a_reply_is_deleted_in_its_thread_and_told_with_it() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let (root, reply) = r.own_root().await;
        assert_eq!(r.delete(r.thread(root), reply).await.0, WriteOutcome::Applied);
        assert!(matches!(r.told[..], [Live::Deleted { thread: Some(t), ts, .. }] if (t, ts) == (root, reply)));
    });
}

#[test]
fn an_admins_client_never_deletes_someone_elses_message() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.fake.set_admin(true);
        let ts = r.theirs();
        let theirs = r.current(r.at(), ts).await;
        assert!(!theirs.own);
        let ended = r.delete(r.at(), ts).await;
        assert!(refused(&ended, NotChanged::NotYours), "{ended:?}");
        assert_eq!((r.deletions(), r.fake.deleted().len()), (0, 0));
        // Slack would have: the look alone stood in the way.
        let own = r.own(r.at()).await;
        assert_eq!(r.delete(r.at(), own).await.0, WriteOutcome::Applied);
    });
}

#[test]
fn only_a_message_of_a_kind_a_person_writes_is_deleted() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let at = Ts(1_700_000_000_000_100);
        for (subtype, kind) in [
            (json!("channel_join"), Kind::Other),
            (json!("bot_message"), Kind::Other),
            (json!("something_new"), Kind::Other),
            (json!(null), Kind::Plain),
            (json!("me_message"), Kind::Me),
            (json!("thread_broadcast"), Kind::Broadcast),
        ] {
            r.clock.advance(Duration::from_secs(60));
            let before = r.deletions();
            let m = json!({"ok": true, "messages": [
                {"type": "message", "ts": at.to_string(), "user": r.me, "text": "x", "subtype": subtype}]});
            for _ in 0..2 {
                r.fake.fail_next("conversations.history", Fault::Answer(m.clone()));
            }
            let current = r.current(r.at(), at).await;
            assert_eq!((current.own, current.kind), (true, kind), "{subtype}");
            let id = r.send(delete(r.at(), at, current.basis));
            let ended = r.ended(id).await;
            let sent = r.deletions() - before;
            if kind == Kind::Other {
                assert!(refused(&ended, NotChanged::NotThisKind) && sent == 0, "{subtype}: {ended:?}");
            } else {
                assert_eq!(sent, 1, "{subtype}: {ended:?}");
            }
        }
    });
}

#[test]
fn another_workspaces_message_or_one_not_read_here_is_refused_before_anything_is_asked() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let ts = r.own(r.at()).await;
        let basis = r.current(r.at(), ts).await.basis;
        let (mine, other) = (Some(r.ws.clone()), WorkspaceId::new("T0OTHER"));
        let elsewhere = Target::Conversation { workspace: other.clone(), conversation: r.channel.clone() };
        let unread = Target::Conversation { workspace: r.ws.clone(), conversation: ConversationId::new("C0UNREAD") };
        // Reading one message is not reading its place.
        r.ask(Command::Original(MessageAt::new(unread.clone(), ts, None))).await;
        r.ask(Command::Original(MessageAt::new(r.thread(ts), ts, None))).await;
        let before = r.fake.log().len();
        for (workspace, target, why) in [
            (Some(other), r.at(), "not this backend's workspace"),
            (None, r.at(), "not this backend's workspace"),
            (mine.clone(), elsewhere, "not this backend's workspace"),
            (mine.clone(), unread, UNREAD_CONVERSATION),
            (mine, r.thread(ts), UNREAD_THREAD),
        ] {
            let id = r.send_as(workspace, delete(target, ts, basis));
            let (outcome, _) = r.ended(id).await;
            assert!(matches!(&outcome, WriteOutcome::Refused { detail, .. } if detail == why), "{why}: {outcome:?}");
        }
        assert_eq!(r.fake.log().len(), before, "nothing was even read");
    });
}

#[test]
fn a_message_changed_or_gone_since_the_user_looked_is_left_alone() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let ts = r.own(r.at()).await;
        let basis = r.current(r.at(), ts).await.basis;
        r.fake.change_elsewhere(r.channel.as_str(), ts, "corrected on the phone");
        let id = r.send(delete(r.at(), ts, basis));
        let ended = r.ended(id).await;
        assert!(refused(&ended, NotChanged::ChangedMeanwhile), "{ended:?}");
        assert!(r.told.is_empty());
        assert!(r.fake.delete_elsewhere(r.channel.as_str(), ts));
        let id = r.send(delete(r.at(), ts, basis));
        let ended = r.ended(id).await;
        assert!(refused(&ended, NotChanged::Gone), "{ended:?}");
        assert!(matches!(r.told[..], [Live::Deleted { .. }]), "its row goes all the same");
        assert_eq!(r.deletions(), 0);
    });
}

#[test]
fn a_message_that_cannot_be_read_properly_is_never_deleted() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let ts = r.own(r.at()).await;
        let basis = r.current(r.at(), ts).await.basis;
        let mine = json!({"type": "message", "ts": ts.to_string(), "user": r.me, "text": "mine"});
        for fault in [
            Fault::Answer(json!({"ok": true})),
            Fault::Answer(json!({"ok": true, "messages": null})),
            Fault::Answer(json!({"ok": true, "messages": {}})),
            Fault::Answer(json!({"ok": true, "messages": [mine, mine]})),
            Fault::Answer(json!({"ok": true, "messages": [{"user": r.me, "text": "mine"}]})),
            Fault::Api("channel_not_found".into()),
            Fault::Status { status: 500, retry_after: None },
            Fault::Malformed,
        ] {
            r.fake.fail_next("conversations.history", fault.clone());
            let id = r.send(delete(r.at(), ts, basis));
            let ended = r.ended(id).await;
            assert!(refused(&ended, NotChanged::NotChecked), "{fault:?}: {ended:?}");
        }
        assert_eq!((r.deletions(), r.told.len()), (0, 0));
    });
}

/// A write waits for the one ahead of it, whose answer may take long: what was looked at before
/// that wait is not what stands there after it.
#[test]
fn a_change_made_while_the_write_waited_for_its_turn_is_never_overwritten() {
    rt().block_on(async {
        for (waited, goes) in [(2000, true), (2001, false)] {
            let mut r = Run::new().await;
            let ts = r.own(r.at()).await;
            let id = r.waiting(ts).await;
            r.fake.change_elsewhere(r.channel.as_str(), ts, "corrected on the phone");
            r.clock.advance(Duration::from_millis(waited));
            let ended = r.ended(id).await;
            if goes {
                assert_eq!((ended.0, r.deletions()), (WriteOutcome::Applied, 1), "the most a look is good for");
            } else {
                assert!(refused(&ended, NotChanged::NotChecked), "{ended:?}");
                assert_eq!((r.deletions(), r.fake.deleted().len()), (0, 0));
            }
        }
    });
}

#[test]
fn switched_off_while_it_waited_it_never_leaves_and_off_before_nothing_is_read() {
    rt().block_on(async {
        let switches: [fn(&Governor); 3] = [|g| g.set_messages(false), Governor::lock_writes, Governor::stop];
        for (n, off) in switches.into_iter().enumerate() {
            let mut r = Run::new().await;
            let ts = r.own(r.at()).await;
            let id = r.waiting(ts).await;
            off(&r.governor);
            let (outcome, _) = r.ended(id).await;
            assert!(matches!(outcome, WriteOutcome::Refused { kind: FailKind::Offline, .. }), "{n}: {outcome:?}");
            let before = r.fake.log().len();
            let id = r.send(delete(r.at(), ts, Basis::new(1)));
            let (outcome, _) = r.ended(id).await;
            assert!(matches!(outcome, WriteOutcome::Refused { kind: FailKind::Offline, .. }), "{n}: {outcome:?}");
            assert_eq!((r.deletions(), r.fake.log().len()), (0, before), "{n}");
        }
    });
}

#[test]
fn signed_out_or_in_as_someone_else_while_it_waited_it_never_leaves() {
    rt().block_on(async {
        // Slack ends the sign-in: a read says so while the deletion waits.
        let mut r = Run::new().await;
        let ts = r.own(r.at()).await;
        let id = r.waiting(ts).await;
        r.fake.fail_next("conversations.history", Fault::Api("invalid_auth".into()));
        r.send(Command::Catchup { target: r.at(), limit: 5 });
        let (outcome, _) = r.ended(id).await;
        assert!(matches!(outcome, WriteOutcome::Refused { kind: FailKind::Auth, .. }), "{outcome:?}");
        assert_eq!(r.deletions(), 0);
        // The same workspace, another user or none of it: whose message it was is no longer known.
        for (user, team) in [("U0SOMEONE", None), ("", Some("T0OTHER"))] {
            let mut r = Run::new().await;
            let ts = r.own(r.at()).await;
            let id = r.waiting(ts).await;
            let (me, ws) = (r.me.clone(), r.ws.as_str().to_string());
            let user = if user.is_empty() { me.as_str() } else { user };
            let boot = json!({"ok": true, "self": {"id": user, "name": "x"},
                "team": {"id": team.unwrap_or(&ws), "name": "x", "domain": "x"}});
            r.fake.fail_next("client.userBoot", Fault::Answer(boot));
            r.send(Command::Boot);
            let ended = r.ended(id).await;
            assert!(matches!(ended.0, WriteOutcome::Refused { .. }), "{user} {team:?}: {ended:?}");
            assert_eq!(r.deletions(), 0, "{user} {team:?}");
        }
        // Signed in again, the backend before is dropped: what waited in it never leaves.
        let mut r = Run::new().await;
        let ts = r.own(r.at()).await;
        r.waiting(ts).await;
        let (gone, _) = BackendHandle::pair(r.handle.capabilities, 1);
        drop(std::mem::replace(&mut r.handle, gone));
        tokio::time::sleep(AHEAD + Duration::from_millis(300)).await;
        assert_eq!((r.deletions(), r.fake.deleted().len()), (0, 0));
    });
}

/// The look never needs a slot the write holds: one slot is enough for both.
#[test]
fn the_message_is_never_read_while_the_write_holds_a_slot() {
    rt().block_on(async {
        let mut r = Run::within(Limits { in_flight: 1, lane_in_flight: 1, ..Limits::default() }).await;
        let ts = r.own(r.at()).await;
        assert_eq!(r.delete(r.at(), ts).await.0, WriteOutcome::Applied);
    });
}

#[test]
fn a_lost_answer_is_settled_by_one_read_and_never_sent_again() {
    rt().block_on(async {
        for applied in [true, false] {
            let mut r = Run::new().await;
            let ts = r.own(r.at()).await;
            let basis = r.current(r.at(), ts).await.basis;
            r.fake.fail_next("chat.delete", if applied { Fault::AppliedThenHang } else { Fault::Hang });
            let id = r.send(delete(r.at(), ts, basis));
            while r.deletions() == 0 {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            r.governor.stop();
            let (outcome, why) = r.ended(id).await;
            assert!(matches!(outcome, WriteOutcome::Unknown { .. }) && why.is_none(), "{outcome:?}");
            assert!(r.told.is_empty(), "nothing is claimed");
            assert!(r.governor.switch(true));
            r.clock.advance(Duration::from_secs(3600));
            let before = r.fake.log().len();
            let read = r.original(r.at(), ts).await;
            assert_eq!((read.deleted(), r.told.len()), (applied, usize::from(applied)));
            assert_eq!(r.fake.methods().split_off(before), ["conversations.history"], "one read settles it");
            assert_eq!(r.deletions(), 1);
            if let Is::Found(current) = read.is {
                assert_eq!(current.basis, basis, "still there as it was");
            }
        }
    });
}

#[test]
fn an_unknown_delete_of_a_root_with_replies_is_known_as_done() {
    rt().block_on(async {
        for (hidden, authors) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut r = Run::new().await;
            r.fake.set_placeholder(Placeholder { hidden, authors });
            r.fake.set_delete_answer(json!({"ok": true}));
            let (root, _) = r.own_root().await;
            let (outcome, _) = r.delete(r.at(), root).await;
            assert!(matches!(outcome, WriteOutcome::Unknown { .. }), "an answer that names no message: {outcome:?}");
            for target in [r.at(), r.thread(root)] {
                r.told.clear();
                let read = r.original(target.clone(), root).await;
                assert!(matches!(read.is, Is::Placeholder(_)) && read.deleted(), "{hidden} {authors}");
                assert!(matches!(&r.told[..], [Live::Message { changed: true, message, .. }] if message.ts == root));
                // And it is no message to delete, though it may carry the user's own id.
                let id = r.send(delete(target, root, Basis::new(1)));
                let ended = r.ended(id).await;
                assert!(refused(&ended, NotChanged::Gone), "{ended:?}");
            }
            assert_eq!(r.deletions(), 1);
        }
    });
}

#[test]
fn one_gesture_is_one_request_whatever_the_failure() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let ts = r.own(r.at()).await;
        for (n, fault) in [
            Fault::Api("cant_delete_message".into()),
            Fault::Api("message_not_found".into()),
            Fault::Api("internal_error".into()),
            Fault::Status { status: 503, retry_after: Some("1".into()) },
            Fault::Malformed,
            Fault::Status { status: 429, retry_after: Some("1".into()) },
        ]
        .into_iter()
        .enumerate()
        {
            r.clock.advance(Duration::from_secs(3600));
            r.fake.fail_next("chat.delete", fault.clone());
            let (outcome, _) = r.delete(r.at(), ts).await;
            assert_ne!(outcome, WriteOutcome::Applied, "{fault:?}");
            r.clock.advance(Duration::from_secs(3600));
            tokio::time::sleep(Duration::from_millis(30)).await;
            assert_eq!(r.deletions(), n + 1, "{fault:?}");
        }
        assert!(r.told.is_empty(), "the message is not told gone");
    });
}

/// A look taken before the machine slept is old, though the clock that counts the run stood still;
/// and when the time of day was set back, how old it is is not known.
#[test]
fn a_look_from_before_the_machine_slept_is_too_old() {
    rt().block_on(async {
        // Asleep for so long, or the time of day set back; and whether it still goes.
        for (n, (asleep, goes)) in
            [(Some(2000), true), (Some(2001), false), (Some(8 * 3_600_000), false), (None, false)]
                .into_iter()
                .enumerate()
        {
            let mut r = Run::new().await;
            let ts = r.own(r.at()).await;
            let id = r.waiting(ts).await;
            match asleep {
                Some(ms) => r.clock.sleep(Duration::from_millis(ms)),
                None => r.clock.set_back(Duration::from_millis(1)),
            }
            let ended = r.ended(id).await;
            assert_eq!(r.deletions(), usize::from(goes), "{n}: {ended:?}");
            assert!(goes || refused(&ended, NotChanged::NotChecked), "{n}: {ended:?}");
            // Not worded as a network that is off.
            assert!(goes || matches!(ended.0, WriteOutcome::Refused { kind: FailKind::Busy, .. }), "{n}: {ended:?}");
        }
    });
}

/// Slack may have made a slow answer long before it came: the message can be another by then.
#[test]
fn a_look_whose_answer_took_long_is_too_old() {
    rt().block_on(async {
        for (took, goes) in [(5000, true), (5001, false)] {
            let mut r = Run::new().await;
            let ts = r.own(r.at()).await;
            let basis = r.current(r.at(), ts).await.basis;
            let asked = r.sent("conversations.history").len();
            r.fake.fail_next("conversations.history", Fault::Late(Duration::from_millis(500)));
            let id = r.send(delete(r.at(), ts, basis));
            while r.sent("conversations.history").len() == asked {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            r.clock.advance(Duration::from_millis(took));
            let ended = r.ended(id).await;
            assert_eq!(r.deletions(), usize::from(goes), "{took}: {ended:?}");
            assert!(goes || refused(&ended, NotChanged::NotChecked), "{took}: {ended:?}");
        }
    });
}

/// A conversation lists none of its threads' replies: one is looked for in its thread wherever it
/// is seen.
#[test]
fn a_reply_seen_in_its_conversation_is_looked_for_in_its_thread() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let (root, reply) = r.own_root().await;
        let at = MessageAt::new(r.at(), reply, Some(root));
        let Event::Original(read) = r.ask(Command::Original(at.clone())).await else { panic!("read") };
        assert!(r.told.is_empty(), "not told gone");
        let Is::Found(current) = read.is else { panic!("it is there") };
        let change = MessageChange { at, basis: current.basis, what: What::Delete };
        let id = r.send(Command::Change(Box::new(change)));
        assert_eq!(r.ended(id).await.0, WriteOutcome::Applied);
        assert!(matches!(r.told[..], [Live::Deleted { thread: Some(t), ts, .. }] if (t, ts) == (root, reply)));
    });
}
