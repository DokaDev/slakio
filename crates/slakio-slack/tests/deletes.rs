//! A message deleted or changed live, against the fake Slack: a thread kept from an earlier read
//! never serves it as it was, in no page of it; a thread's own message deleted with replies under
//! it is a placeholder in a page too, `hidden` or not. Events are synthetic, written here.

use serde_json::{Value, json};
use slakio_core::backend::{
    BackendHandle, Command, Event, Generation, Is, Live, MessageAt, MessageChange, Page, Request, What, WriteOutcome,
};
use slakio_core::model::{System, Target, Ts};
use slakio_core::secret::Credentials;
use slakio_fake::{FakeSlack, Fault};
use slakio_slack::governor::{FakeClock, Governor, Limits};
use slakio_slack::request::Endpoints;
use slakio_slack::{Client, Realtime};
use slakio_world::World;
use std::time::Duration;

const TOKEN: &str = concat!("xo", "xc-TEST");

struct Run {
    fake: FakeSlack,
    handle: BackendHandle,
    world: World,
    id: u64,
}

impl Run {
    /// Booted, its live updates arriving.
    async fn new() -> Self {
        let fake = FakeSlack::start(World::demo()).await.unwrap();
        let governor = Governor::new(Limits::default(), Box::new(FakeClock::default()), true);
        let client =
            Client::new(Credentials::new(TOKEN, "cookie-TEST"), Endpoints::local(fake.addr()).unwrap(), governor);
        let handle = slakio_slack::serve_live(client, Realtime::default());
        let mut r = Self { fake, handle, world: World::demo(), id: 0 };
        assert!(matches!(r.ask(Command::Boot).await, Event::Booted(_)));
        r.live(|l| matches!(l, Live::Connection { .. })).await;
        r
    }

    async fn next(&mut self) -> (Generation, Event) {
        let e = tokio::time::timeout(Duration::from_secs(20), self.handle.rx.recv()).await.expect("an event").unwrap();
        (e.generation, e.event)
    }

    async fn ask(&mut self, command: Command) -> Event {
        self.id += 1;
        self.handle.send(Request { id: Generation(self.id), workspace: None, command }).unwrap();
        loop {
            match self.next().await {
                (id, event) if id == Generation(self.id) => return event,
                _ => {}
            }
        }
    }

    async fn page(&mut self, target: &Target, before: Option<Ts>) -> Page {
        match self.ask(Command::History { target: target.clone(), before, limit: 200 }).await {
            Event::History(p) => *p,
            other => panic!("{other:?}"),
        }
    }

    /// The next live update `wanted` says yes to.
    async fn live(&mut self, wanted: impl Fn(&Live) -> bool) -> Live {
        loop {
            match self.next().await.1 {
                Event::Live(live) if wanted(&live) => return *live,
                _ => {}
            }
        }
    }

    /// The conversation `name`.
    fn target(&self, name: &str) -> Target {
        let s = self.world.snapshot();
        let c = s.conversations.iter().find(|c| c.workspace == s.workspaces[0].id && c.name == name).unwrap();
        Target::Conversation { workspace: c.workspace.clone(), conversation: c.id.clone() }
    }
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

/// A thread longer than one request reads: its older pages are always served from what was kept,
/// and so is all but the end of its newest page when it is opened again.
#[test]
fn a_deleted_reply_never_returns_from_a_kept_thread() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let parent = r.target("long-threads");
        let conv = parent.conversation().clone();
        let all = r.world.history(&conv, None, r.world.message_count(&conv)).0;
        let root = all.into_iter().find(|m| m.thread.is_some_and(|t| t.replies > 1000)).unwrap().ts;
        let thread = Target::Thread { workspace: parent.workspace().clone(), conversation: conv.clone(), thread: root };
        let newest = r.page(&thread, None).await;
        let older = r.page(&thread, Some(newest.messages[0].ts)).await;
        // One in each page, and one changed; no frame names their thread.
        let (gone, late) = (older.messages[50].ts, newest.messages[10].ts);
        let changed = older.messages[60].ts;
        for ts in [gone, late] {
            r.fake.push(&json!({"type": "message", "subtype": "message_deleted", "hidden": true,
                "channel": conv.as_str(), "ts": "1900000000.000100", "deleted_ts": ts.to_string()}));
        }
        r.fake.push(&json!({"type": "message", "subtype": "message_changed", "hidden": true,
            "channel": conv.as_str(), "ts": "1900000000.000200", "message": {"type": "message", "user": "U1",
                "text": "corrected", "ts": changed.to_string(), "edited": {"user": "U1", "ts": "1900000000.000000"}}}));
        r.live(|l| matches!(l, Live::Message { changed: true, .. })).await;
        let newest = r.page(&thread, None).await;
        let older = r.page(&thread, Some(newest.messages[1].ts)).await;
        assert_eq!(older.cached_before, Page::ALL_KEPT, "served from what was kept");
        for page in [&newest, &older] {
            assert!(page.messages.iter().all(|m| m.ts != gone && m.ts != late), "a deleted reply came back");
        }
        let copy = older.messages.iter().find(|m| m.ts == changed).expect("the changed reply");
        assert_eq!(copy.text.unsanitized(), "corrected");
        assert!(copy.edited);
    });
}

/// What was deleted while live updates were lost is learnt by reading again: a long thread kept
/// from before is not served once they are back, and nothing is read until it is asked for.
#[test]
fn a_reply_deleted_while_the_connection_was_lost_never_returns() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let parent = r.target("long-threads");
        let root = Ts(1_700_000_000_000_000);
        let thread = Target::Thread {
            workspace: parent.workspace().clone(),
            conversation: parent.conversation().clone(),
            thread: root,
        };
        // Slack's answer: `n` replies, but those of `gone`.
        let slack = |gone: &[u64]| {
            let one = |i: u64| {
                json!({"type": "message", "user": "UDEMOA001", "text": format!("reply {i}"),
                "ts": Ts(root.0 + i * 1_000_000).to_string(), "thread_ts": root.to_string()})
            };
            let messages: Vec<Value> = (0..=250).filter(|i| !gone.contains(i)).map(one).collect();
            Fault::Answer(json!({"ok": true, "has_more": false, "messages": messages}))
        };
        let gone = Ts(root.0 + 240_000_000);
        r.fake.fail_next("conversations.replies", slack(&[]));
        assert!(r.page(&thread, None).await.messages.iter().any(|m| m.ts == gone));
        let asked = |r: &Run| r.fake.methods().iter().filter(|m| *m == "conversations.replies").count();
        let before = asked(&r);
        r.fake.drop_sockets();
        let back = |l: &Live| {
            matches!(l, Live::Connection { state: slakio_core::backend::Connection::Connected { catch_up: true }, .. })
        };
        r.live(back).await;
        assert_eq!(asked(&r), before, "nothing is read for the reconnect itself");
        r.fake.fail_next("conversations.replies", slack(&[240]));
        let newest = r.page(&thread, None).await;
        assert_eq!(newest.cached_before, None, "read again");
        assert!(newest.messages.iter().all(|m| m.ts != gone), "it came back");
    });
}

#[test]
fn a_deleted_threads_own_message_is_a_placeholder_in_a_page_hidden_or_not() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let target = r.target("general");
        let left = |ts: &str, more: Value| {
            let mut v = json!({"type": "message", "subtype": "tombstone", "user": "USLACKBOT", "ts": ts,
                "text": "This message was deleted."});
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            v
        };
        let replies = |hidden: bool| json!({"hidden": hidden, "reply_count": 1, "latest_reply": "1700000400.000000"});
        let answer = json!({"ok": true, "has_more": false, "messages": [
            left("1700000300.000000", replies(true)),
            left("1700000200.000000", replies(false)),
            left("1700000100.000000", json!({"hidden": true})),
        ]});
        r.fake.fail_next("conversations.history", Fault::Answer(answer));
        let page = r.page(&target, Some(Ts(1_700_000_500_000_000))).await;
        let ts: Vec<Ts> = page.messages.iter().map(|m| m.ts).collect();
        assert_eq!(ts, [Ts(1_700_000_200_000_000), Ts(1_700_000_300_000_000)], "nothing stands for the third");
        assert!(page.messages.iter().all(|m| m.system.as_deref() == Some(&System::Deleted) && m.thread.is_some()));
    });
}

/// A deletion Slack confirmed, whose own frame never came: the reply leaves the thread kept from an
/// earlier read, and the cache and the UI are told as by that frame.
#[test]
fn a_reply_deleted_from_here_never_returns_from_a_kept_thread_though_no_frame_came() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.fake.set_change_echo(slakio_fake::Echo::Never);
        r.fake.set_admin(true);
        let parent = r.target("long-threads");
        let conv = parent.conversation().clone();
        let me = r.world.me(parent.workspace()).unwrap().clone();
        let all = r.world.history(&conv, None, r.world.message_count(&conv)).0;
        let root = all.into_iter().find(|m| m.thread.is_some_and(|t| t.replies > 1000)).unwrap().ts;
        let thread = Target::Thread { workspace: parent.workspace().clone(), conversation: conv, thread: root };
        let newest = r.page(&thread, None).await;
        let older = r.page(&thread, Some(newest.messages[0].ts)).await;
        // The world's replies are other people's: this one reads as the user's.
        let mine = older.messages[50].ts;
        let reply = json!({"type": "message", "ts": mine.to_string(), "thread_ts": root.to_string(),
            "user": me.as_str(), "text": "mine"});
        for _ in 0..2 {
            r.fake.fail_next("conversations.replies", Fault::Answer(json!({"ok": true, "messages": [reply]})));
        }
        let Event::Original(read) = r.ask(Command::Original(MessageAt::new(thread.clone(), mine, Some(root)))).await
        else {
            panic!()
        };
        let Is::Found(current) = read.is else { panic!("there") };
        let change = MessageChange {
            at: MessageAt::new(thread.clone(), mine, Some(root)),
            basis: current.basis,
            what: What::Delete,
        };
        r.id += 1;
        let request = Request {
            id: Generation(r.id),
            workspace: Some(thread.workspace().clone()),
            command: Command::Change(Box::new(change)),
        };
        r.handle.send(request).unwrap();
        let told = r.live(|l| matches!(l, Live::Deleted { .. })).await;
        assert!(matches!(told, Live::Deleted { thread: Some(t), ts, .. } if (t, ts) == (root, mine)));
        let (id, ended) = r.next().await;
        assert!(matches!(&ended, Event::Changed(c) if c.outcome == WriteOutcome::Applied), "{ended:?}");
        assert_eq!(id, Generation(r.id));
        let asked = r.fake.log().len();
        let again = r.page(&thread, Some(newest.messages[0].ts)).await;
        assert_eq!((again.cached_before, r.fake.log().len()), (Page::ALL_KEPT, asked), "served from what was kept");
        assert!(again.messages.iter().all(|m| m.ts != mine));
    });
}
