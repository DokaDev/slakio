//! The backend's post path against the in-process fake Slack: one request per post, answered as
//! `Posted`, never `Failed`; nothing sent where the user did not read, nor while messages are
//! switched off.

use super::*;
use crate::adapter::serve;
use crate::governor::{FakeClock, Governor, Limits};
use crate::request::Endpoints;
use slakio_core::backend::{
    BackendHandle, Command, FailKind, RECHECK_PAGES, Rechecked, UNREAD_CONVERSATION, UNREAD_THREAD,
};
use slakio_core::model::{ClientMsgId, ConversationId, WorkspaceId};
use slakio_core::outgoing::{Broadcast, OutgoingText, Typed};
use slakio_core::secret::Credentials;
use slakio_fake::{FakeSlack, Fault};
use slakio_world::World;
use std::time::Duration;

const TEXT: &str = "a < b & c POST-RECOGNISABLE";
const ID: &str = "0f8e2c1a-5b3d-4e6f-9a7b-1c2d3e4f5a6b";

pub(super) fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

pub(super) struct Run {
    pub(super) fake: FakeSlack,
    pub(super) handle: BackendHandle,
    pub(super) governor: Arc<Governor>,
    pub(super) clock: FakeClock,
    /// The fake's workspace, the client's.
    pub(super) ws: WorkspaceId,
    /// A conversation of the workspace with a thread in it, and that thread's own message.
    pub(super) channel: ConversationId,
    pub(super) root: Ts,
    /// Another conversation of the workspace.
    pub(super) other: ConversationId,
    pub(super) next: u64,
}

impl Run {
    pub(super) async fn new() -> Self {
        Self::signed_in(true).await
    }

    /// [`Run::new`], the client signed in to its team when `team`.
    pub(super) async fn signed_in(team: bool) -> Self {
        let world = World::new(7);
        let ws = world.snapshot().workspaces[0].id.clone();
        let mine = || world.snapshot().conversations.iter().filter(|c| c.workspace == ws);
        let (channel, root) = mine()
            .find_map(|c| {
                let m = (0..world.message_count(&c.id))
                    .filter_map(|i| world.message(&c.id, i))
                    .find(|m| m.thread.is_some())?;
                Some((c.id.clone(), m.ts))
            })
            .unwrap();
        let other = mine().find(|c| c.id != channel && world.message_count(&c.id) > 0).unwrap().id.clone();
        let fake = FakeSlack::start(world).await.unwrap();
        let clock = FakeClock::default();
        let limits =
            Limits { write_spacing: Duration::ZERO, post_conversation_spacing: Duration::ZERO, ..Limits::default() };
        let governor = Governor::new(limits, Box::new(clock.clone()), true);
        let client = Client::new(
            Credentials::new("xo-TEST", "cookie-TEST"),
            Endpoints::local(fake.addr()).unwrap(),
            governor.clone(),
        );
        if team {
            client.set_team(ws.as_str());
        }
        Self { fake, handle: serve(client), governor, clock, ws, channel, root, other, next: 0 }
    }

    /// Conversation `c` of the workspace.
    pub(super) fn at(&self, c: &ConversationId) -> Target {
        Target::Conversation { workspace: self.ws.clone(), conversation: c.clone() }
    }

    /// The thread under [`Run::root`].
    pub(super) fn thread(&self) -> Target {
        Target::Thread { workspace: self.ws.clone(), conversation: self.channel.clone(), thread: self.root }
    }

    /// Read the newest messages of `target` (a catch-up), as a pane does before it shows them.
    pub(super) async fn read(&mut self, target: Target) {
        let e = self.ask(Command::Catchup { target, limit: 5 }).await;
        assert!(matches!(e.event, Event::History(_)), "{e:?}");
    }

    /// Ask `command` for the client's workspace: its answer, whether the handle gave it at once
    /// or the backend did.
    pub(super) async fn ask(&mut self, command: Command) -> Envelope {
        self.ask_as(Some(self.ws.clone()), command).await
    }

    /// [`Run::ask`], for `workspace`.
    pub(super) async fn ask_as(&mut self, workspace: Option<WorkspaceId>, command: Command) -> Envelope {
        self.next += 1;
        let request = Request { id: Generation(self.next), workspace, command };
        if let Err(at_once) = self.handle.send(request) {
            return at_once;
        }
        let answer = tokio::time::timeout(Duration::from_secs(10), self.handle.rx.recv()).await;
        answer.expect("an answer").expect("open")
    }

    /// How post `target` of [`TEXT`] ended; it must be answered as `Posted`, of this request.
    pub(super) async fn posted(&mut self, target: Target) -> Posted {
        let e = self.ask(post(target.clone())).await;
        match e.event {
            Event::Posted(p) if p.request == Generation(self.next) && e.generation == p.request => {
                assert_eq!((&p.target, p.client), (&target, ClientMsgId::parse(ID).unwrap()));
                *p
            }
            other => panic!("not a post's answer: {other:?}"),
        }
    }

    /// The posts the fake was sent.
    pub(super) fn posts(&self) -> usize {
        self.fake.methods().iter().filter(|m| *m == "chat.postMessage").count()
    }
}

/// A post of [`TEXT`] to `target`, sent as [`ID`].
pub(super) fn post(target: Target) -> Command {
    post_also(target, false)
}

/// [`post`], also to the conversation when `also_channel`.
fn post_also(target: Target, also_channel: bool) -> Command {
    let text = OutgoingText::from_typed(&Typed::new(TEXT), Broadcast::Plain).unwrap();
    Command::Post(Box::new(Post { target, text, client: ClientMsgId::parse(ID).unwrap(), also_channel }))
}

/// Whether `e` answers post `id` as refused, nothing sent (`ReadOnly`, as a backend that may not
/// send it).
fn refused_unsent(e: &Envelope, id: u64) -> bool {
    matches!(&e.event, Event::Posted(p) if p.request == Generation(id) && p.ts.is_none()
        && matches!(p.outcome, WriteOutcome::Refused { kind: FailKind::ReadOnly, .. }))
}

#[test]
fn a_post_for_another_workspace_an_unread_conversation_or_unread_thread_is_refused_unsent() {
    rt().block_on(async {
        // A client not signed in to a team sends nothing.
        let mut lone = Run::signed_in(false).await;
        let e = lone.ask(post(lone.at(&lone.channel))).await;
        assert!(refused_unsent(&e, lone.next), "{e:?}");
        assert!(lone.fake.log().is_empty(), "nothing was sent");
        // Nothing read yet: the conversation is not one this backend showed.
        let mut r = Run::new().await;
        let e = r.ask(post(r.at(&r.channel))).await;
        assert!(refused_unsent(&e, r.next), "{e:?}");
        assert!(r.fake.log().is_empty(), "nothing was sent");
        r.read(r.at(&r.channel)).await;
        let reads = r.fake.log().len();
        // Read now, but asked for another workspace, or for none.
        for ws in [Some(WorkspaceId::new("T-ELSEWHERE")), None] {
            let e = r.ask_as(ws.clone(), post(r.at(&r.channel))).await;
            assert!(refused_unsent(&e, r.next), "{ws:?}: {e:?}");
        }
        // Asked for this workspace, to a place the post names in another.
        let elsewhere =
            Target::Conversation { workspace: WorkspaceId::new("T-ELSEWHERE"), conversation: r.channel.clone() };
        let e = r.ask(post(elsewhere)).await;
        assert!(refused_unsent(&e, r.next), "{e:?}");
        // A conversation never read, and a reply under a thread never read (its conversation read).
        for target in [r.at(&r.other.clone()), r.thread()] {
            let e = r.ask(post(target.clone())).await;
            assert!(refused_unsent(&e, r.next), "{target:?}: {e:?}");
        }
        assert_eq!(r.fake.log().len(), reads, "nothing more was sent");
        // Its own workspace and a conversation read: sent; a thread read, a reply under it too.
        assert_eq!(r.posted(r.at(&r.channel)).await.outcome, WriteOutcome::Applied);
        r.read(r.thread()).await;
        assert_eq!(r.posted(r.thread()).await.outcome, WriteOutcome::Applied);
        assert_eq!(r.posts(), 2);
    });
}

/// The detail post `e` was refused with, nothing sent.
fn unsent_detail(e: &Envelope) -> Option<String> {
    match &e.event {
        Event::Posted(p) => match &p.outcome {
            WriteOutcome::Refused { kind: FailKind::ReadOnly, detail } if p.ts.is_none() => Some(detail.clone()),
            _ => None,
        },
        _ => None,
    }
}

#[test]
fn a_post_refused_for_a_place_not_read_says_which_and_a_read_of_one_message_there_lets_it_go() {
    rt().block_on(async {
        let mut r = Run::new().await;
        // Never read: refused, saying it was not read (what the app reads again for).
        let e = r.ask(post(r.at(&r.channel))).await;
        assert_eq!(unsent_detail(&e).as_deref(), Some(UNREAD_CONVERSATION), "{e:?}");
        // One message of it read again (as the app does after such a refusal): the post goes.
        let e = r.ask(Command::Reread { target: r.at(&r.channel), at: r.root }).await;
        assert!(matches!(e.event, Event::History(_)), "{e:?}");
        assert_eq!(r.posted(r.at(&r.channel)).await.outcome, WriteOutcome::Applied);
        // A reply under a thread not read: refused, saying so; its own message read, it goes.
        let e = r.ask(post(r.thread())).await;
        assert_eq!(unsent_detail(&e).as_deref(), Some(UNREAD_THREAD), "{e:?}");
        let e = r.ask(Command::Reread { target: r.thread(), at: r.root }).await;
        assert!(matches!(e.event, Event::History(_)), "{e:?}");
        assert_eq!(r.posted(r.thread()).await.outcome, WriteOutcome::Applied);
        assert_eq!(r.posts(), 2);
    });
}

#[test]
fn a_post_failure_arrives_as_posted_never_failed_and_is_sent_once() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let target = r.at(&r.channel);
        r.read(target.clone()).await;
        let faults = [
            (Fault::Status { status: 503, retry_after: None }, false),
            (Fault::Malformed, false),
            (Fault::Api("is_archived".into()), true),
            (Fault::Status { status: 429, retry_after: Some("2".into()) }, true),
            (Fault::Api("internal_error".into()), false),
            (Fault::Api("something_new".into()), false),
        ];
        for (n, (fault, definite)) in faults.into_iter().enumerate() {
            r.fake.fail_next("chat.postMessage", fault.clone());
            let posted = r.posted(target.clone()).await;
            match (&posted.outcome, definite) {
                (WriteOutcome::Refused { .. }, true) | (WriteOutcome::Unknown { .. }, false) => {}
                _ => panic!("{fault:?}: {posted:?}"),
            }
            assert_eq!(posted.ts, None, "{fault:?}");
            // Past every pause and backoff: the backend never sends it again, and nothing else
            // comes for it.
            r.clock.advance(Duration::from_secs(3600));
            let more = tokio::time::timeout(Duration::from_millis(100), r.handle.rx.recv()).await;
            assert!(more.is_err(), "{fault:?}: one answer only");
            assert_eq!(r.posts(), n + 1, "{fault:?}: one request");
        }
        // Asked again (a new command, as a new gesture would): one more request, no more.
        let posted = r.posted(target.clone()).await;
        assert!(posted.outcome == WriteOutcome::Applied && posted.ts.is_some(), "{posted:?}");
        assert_eq!(r.posts(), 7);
        // Refused before it is sent (here, paused): a `Posted` too, and nothing sent.
        r.fake.fail_next("chat.postMessage", Fault::Api("ratelimited".into()));
        r.posted(target.clone()).await;
        let paused = r.posted(target).await;
        assert!(
            matches!(paused.outcome, WriteOutcome::Refused { kind: FailKind::RateLimited { .. }, .. }),
            "{paused:?}"
        );
        assert_eq!(r.posts(), 8);
    });
}

#[test]
fn the_slack_backend_posts_only_while_messages_are_on() {
    rt().block_on(async {
        // Switched off: refused, nothing sent; reactions are not touched.
        let mut r = Run::new().await;
        assert!(r.handle.capabilities.messages);
        r.read(r.at(&r.channel)).await;
        r.governor.set_messages(false);
        let off = r.posted(r.at(&r.channel)).await;
        assert!(matches!(off.outcome, WriteOutcome::Refused { kind: FailKind::Offline, .. }), "{off:?}");
        assert!(r.governor.reactions_on());
        // `SLAKIO_WRITES=off` (the lock) wins over the switch on.
        r.governor.set_messages(true);
        r.governor.lock_writes();
        let locked = r.posted(r.at(&r.channel)).await;
        assert!(matches!(locked.outcome, WriteOutcome::Refused { .. }), "{locked:?}");
        assert_eq!(r.posts(), 0, "no post was sent");
        // On, and not locked: exactly one request, applied.
        let mut on = Run::new().await;
        on.read(on.at(&on.channel)).await;
        assert_eq!(on.posted(on.at(&on.channel)).await.outcome, WriteOutcome::Applied);
        assert_eq!(on.posts(), 1);
    });
}

#[test]
fn a_post_reaches_the_fake_with_parse_none_its_thread_ts_and_client_msg_id() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.read(r.thread()).await;
        let reply = r.posted(r.thread()).await;
        let top = r.posted(r.at(&r.channel)).await;
        let log = r.fake.log();
        let sent: Vec<_> = log.iter().filter(|l| l.method() == "chat.postMessage").collect();
        assert_eq!(sent.len(), 2);
        let field =
            |i: usize, key: &str| sent[i].fields().into_iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string());
        let root = r.root.to_string();
        for i in 0..2 {
            assert_eq!(field(i, "parse").as_deref(), Some("none"));
            assert_eq!(field(i, "client_msg_id").as_deref(), Some(ID));
            assert_eq!(field(i, "channel").as_deref(), Some(r.channel.as_str()));
            assert_eq!(field(i, "reply_broadcast"), None, "never sent to the channel too");
        }
        assert_eq!(field(0, "thread_ts").as_deref(), Some(root.as_str()), "a reply under its root");
        assert_eq!(field(1, "thread_ts"), None, "a message in the conversation");
        // Kept as sent: the escaped text, and the `ts` the answer gave.
        let kept = r.fake.posts();
        let kept: Vec<_> = kept.iter().filter(|(c, m)| c == r.channel.as_str() && m["client_msg_id"] == ID).collect();
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].1["text"], "a &lt; b &amp; c POST-RECOGNISABLE");
        assert_eq!(kept[0].1["thread_ts"], root.as_str());
        for (posted, (_, m)) in [reply, top].iter().zip(kept) {
            assert_eq!(posted.outcome, WriteOutcome::Applied);
            assert_eq!(posted.ts.map(|t| t.to_string()).as_deref(), m["ts"].as_str());
        }
    });
}

#[test]
fn a_reply_also_sent_to_the_channel_carries_reply_broadcast_and_a_conversation_post_with_it_is_refused_unsent() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.read(r.thread()).await;
        // A conversation post asked to go "also to the conversation": refused before it is sent.
        let e = r.ask(post_also(r.at(&r.channel), true)).await;
        assert!(refused_unsent(&e, r.next), "{e:?}");
        assert_eq!(r.posts(), 0, "never reached Slack");
        // A reply with it: sent once, with `reply_broadcast=true` after its `thread_ts`.
        let e = r.ask(post_also(r.thread(), true)).await;
        assert!(matches!(&e.event, Event::Posted(p) if p.outcome == WriteOutcome::Applied), "{e:?}");
        let log = r.fake.log();
        let sent: Vec<_> = log.iter().filter(|l| l.method() == "chat.postMessage").collect();
        assert_eq!(sent.len(), 1);
        let keys: Vec<&str> = sent[0].fields().into_iter().map(|(k, _)| k).collect();
        let field = |key: &str| sent[0].fields().into_iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string());
        assert_eq!(field("reply_broadcast").as_deref(), Some("true"));
        assert_eq!(field("thread_ts"), Some(r.root.to_string()));
        let at = |k: &str| keys.iter().position(|x| *x == k).unwrap();
        assert!(at("thread_ts") < at("reply_broadcast") && at("reply_broadcast") < at("client_msg_id"), "{keys:?}");
        // Kept by Slack as a reply shown in the conversation too.
        let kept = r.fake.posts();
        let (_, m) = kept.iter().find(|(c, m)| c == r.channel.as_str() && m["client_msg_id"] == ID).unwrap();
        assert_eq!(m["subtype"], "thread_broadcast");
        assert_eq!(m["thread_ts"], r.root.to_string().as_str());
    });
}

/// What a recheck of `target` from `oldest` answered.
async fn rechecked(r: &mut Run, target: Target, oldest: Option<Ts>) -> Rechecked {
    let e = r.ask(Command::Recheck { target, oldest }).await;
    match e.event {
        Event::Rechecked(x) if e.generation == Generation(r.next) => *x,
        other => panic!("not a recheck's answer: {other:?}"),
    }
}

/// The requests sent since the `since`th: each method with its own fields (not the token nor the
/// client's marks every request carries), sorted.
fn asked(r: &Run, since: usize) -> Vec<(String, Vec<(String, String)>)> {
    let log = r.fake.log();
    let own = |l: &slakio_fake::Logged| {
        let mut f: Vec<(String, String)> = (l.fields().into_iter())
            .filter(|(k, _)| *k != "token" && !k.starts_with("_x_"))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        f.sort();
        f
    };
    log[since..].iter().map(|l| (l.method().to_string(), own(l))).collect()
}

/// `fields` as owned pairs, sorted.
fn want(fields: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut f: Vec<(String, String)> = fields.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    f.sort();
    f
}

/// A minute before `ts`, as the UI asks a recheck from.
fn minute_before(ts: Ts) -> Ts {
    Ts(ts.0 - 60_000_000)
}

#[test]
fn more_than_five_pages_without_the_post_stays_unknown() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let target = r.at(&r.channel);
        r.read(target.clone()).await;
        let ts = r.posted(target.clone()).await.ts.expect("placed");
        r.fake.fill(r.channel.as_str(), 600);
        let since = r.fake.log().len();
        let oldest = minute_before(ts);
        let back = rechecked(&mut r, target, Some(oldest)).await;
        assert!(!back.covers, "five pages did not reach back to it");
        assert_eq!(back.messages.len(), 500);
        assert!(back.messages.windows(2).all(|w| w[0].ts < w[1].ts), "oldest first");
        assert!(!back.messages.iter().any(|m| m.ts == ts || m.client_msg_id.is_some()), "the post is past them");
        let pages = asked(&r, since);
        assert_eq!(pages.len(), RECHECK_PAGES, "{pages:?}");
        let from = oldest.to_string();
        for (i, (method, fields)) in pages.iter().enumerate() {
            assert_eq!(method, "conversations.history");
            let mut f =
                vec![("channel", r.channel.as_str()), ("oldest", &from), ("inclusive", "true"), ("limit", "100")];
            // The fields as sent, still form-encoded (`:` is `%3A`).
            let cursor = format!("aGlzdG9yeQ%3A{}", i * 100);
            if i > 0 {
                f.push(("cursor", &cursor));
            }
            assert_eq!(fields, &want(&f), "page {i}");
        }
    });
}

#[test]
fn a_recheck_covers_only_when_has_more_is_false() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let target = r.at(&r.channel);
        r.read(target.clone()).await;
        let ts = r.posted(target.clone()).await.ts.expect("placed");
        r.fake.fill(r.channel.as_str(), 150);
        let since = r.fake.log().len();
        let back = rechecked(&mut r, target.clone(), Some(minute_before(ts))).await;
        assert!(back.covers, "the second page said nothing more is left");
        let id = ClientMsgId::parse(ID).unwrap();
        assert!(back.messages.iter().any(|m| m.ts == ts && m.client_msg_id == Some(id)), "found, by its id");
        assert_eq!(asked(&r, since).len(), 2, "one page more after the first said more");
        // Slack's word missing, or more said without a cursor: the read ends, and covers nothing.
        let unsaid = serde_json::json!({"ok": true, "messages": []});
        let no_way_on = serde_json::json!({"ok": true, "messages": [], "has_more": true,
            "response_metadata": {"next_cursor": ""}});
        for answer in [unsaid, no_way_on] {
            r.fake.fail_next("conversations.history", Fault::Answer(answer.clone()));
            let since = r.fake.log().len();
            let back = rechecked(&mut r, target.clone(), Some(minute_before(ts))).await;
            assert!(!back.covers, "{answer}");
            assert_eq!(asked(&r, since).len(), 1, "{answer}");
        }
        // A message at the time asked from is not Slack's word: while it says more are left, the
        // read covers nothing (here it has no cursor to read on by).
        let at = serde_json::json!({"ok": true, "has_more": true, "response_metadata": {"next_cursor": ""},
            "messages": [{"type": "message", "ts": ts.to_string(), "user": "U0OTHER", "text": "x"}]});
        r.fake.fail_next("conversations.history", Fault::Answer(at));
        let since = r.fake.log().len();
        assert!(!rechecked(&mut r, target, Some(ts)).await.covers);
        assert_eq!(asked(&r, since).len(), 1);
    });
}

#[test]
fn a_recheck_without_an_anchor_never_covers() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let target = r.at(&r.channel);
        r.read(target.clone()).await;
        let ts = r.posted(target.clone()).await.ts.expect("placed");
        let since = r.fake.log().len();
        let back = rechecked(&mut r, target.clone(), None).await;
        assert!(!back.covers);
        assert!(back.messages.iter().any(|m| m.ts == ts), "the newest are read");
        let pages = asked(&r, since);
        let f = [("channel", r.channel.as_str()), ("inclusive", "true"), ("limit", "100")];
        assert_eq!(pages, vec![("conversations.history".to_string(), want(&f))], "one page, from the newest");
        // Not even when Slack says nothing more is left.
        r.fake.fail_next(
            "conversations.history",
            Fault::Answer(serde_json::json!({"ok": true, "messages": [], "has_more": false})),
        );
        assert!(!rechecked(&mut r, target, None).await.covers);
    });
}

#[test]
fn a_thread_recheck_reads_replies_directly_never_the_kept_thread() {
    rt().block_on(async {
        let mut r = Run::new().await;
        // Read, so the thread is kept; then a reply under it.
        r.read(r.thread()).await;
        let ts = r.posted(r.thread()).await.ts.expect("placed");
        let since = r.fake.log().len();
        let oldest = minute_before(ts);
        let thread = r.thread();
        let back = rechecked(&mut r, thread, Some(oldest)).await;
        let (root, from) = (r.root.to_string(), oldest.to_string());
        let f = [
            ("channel", r.channel.as_str()),
            ("ts", root.as_str()),
            ("oldest", from.as_str()),
            ("inclusive", "true"),
            ("limit", "100"),
        ];
        assert_eq!(asked(&r, since), vec![("conversations.replies".to_string(), want(&f))], "asked of Slack, once");
        assert!(back.covers, "Slack said nothing more is left");
        let id = ClientMsgId::parse(ID).unwrap();
        assert!(back.messages.iter().any(|m| m.ts == ts && m.client_msg_id == Some(id)), "the reply, by its id");
        assert!(!back.messages.iter().any(|m| m.ts == r.root), "the thread's own message left out");
        assert!(matches!(back.target, Target::Thread { thread, .. } if thread == r.root));
    });
}

#[test]
fn a_thread_recheck_covers_only_once_slack_says_nothing_more_is_left() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.read(r.thread()).await;
        let ts = r.posted(r.thread()).await.ts.expect("placed");
        let oldest = minute_before(ts);
        let (root, at, mine) = (r.root.to_string(), oldest.to_string(), ts.to_string());
        let message = |ts: &str, user: &str| {
            serde_json::json!({"type": "message", "ts": ts, "thread_ts": root, "user": user, "text": "x"})
        };
        // Replies come oldest first: a reply at the time asked from, on a first page that says
        // more are left, is where the read starts, not a sign it reached back past it.
        let first = serde_json::json!({"ok": true, "has_more": true, "response_metadata": {"next_cursor": "bmV4dA=="},
            "messages": [message(&root, "U0OTHER"), message(&at, "U0OTHER")]});
        let mut reply = message(&mine, "U0OTHER");
        reply["client_msg_id"] = serde_json::json!(ID);
        let last = serde_json::json!({"ok": true, "has_more": false, "messages": [reply]});
        r.fake.fail_next("conversations.replies", Fault::Answer(first));
        r.fake.fail_next("conversations.replies", Fault::Answer(last));
        let since = r.fake.log().len();
        let thread = r.thread();
        let back = rechecked(&mut r, thread, Some(oldest)).await;
        assert_eq!(asked(&r, since).len(), 2, "read on to the page that says nothing more is left");
        assert!(back.covers);
        assert!(back.messages.iter().any(|m| m.ts == ts), "the reply on the second page");
        // Slack never says nothing more is left: five pages, and not covered.
        let more = serde_json::json!({"ok": true, "has_more": true, "response_metadata": {"next_cursor": "bmV4dA=="},
            "messages": [message(&at, "U0OTHER")]});
        for _ in 0..RECHECK_PAGES {
            r.fake.fail_next("conversations.replies", Fault::Answer(more.clone()));
        }
        let since = r.fake.log().len();
        let thread = r.thread();
        let back = rechecked(&mut r, thread, Some(oldest)).await;
        assert_eq!(asked(&r, since).len(), RECHECK_PAGES);
        assert!(!back.covers, "not known");
    });
}
