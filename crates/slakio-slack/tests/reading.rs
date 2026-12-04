//! Reading a workspace for real, against the fake Slack: mute, do not disturb, Slack Connect and
//! unread counts at the start; older pages of a conversation and their edges (duplicates,
//! deleted messages, an empty page, the end); a thread read forward by cursor and served
//! backwards; Block Kit and bots. The edge answers are synthetic, written here.

use serde_json::json;
use slakio_core::backend::{BackendHandle, Command, Envelope, Event, Generation, Page, Request, Snapshot};
use slakio_core::model::{ConversationKind, FILE_HOST, Org, Presence, Target, Ts};
use slakio_core::secret::Credentials;
use slakio_fake::{FakeSlack, Fault};
use slakio_slack::Client;
use slakio_slack::governor::{FakeClock, Governor, Limits};
use slakio_slack::request::Endpoints;
use slakio_world::World;
use std::time::Duration;

const TOKEN: &str = concat!("xo", "xc-TEST");

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

struct Run {
    fake: FakeSlack,
    handle: BackendHandle,
    world: World,
    id: u64,
}

impl Run {
    async fn new() -> Self {
        Self::with(Limits::default()).await
    }

    async fn with(limits: Limits) -> Self {
        let fake = FakeSlack::start(World::demo()).await.unwrap();
        let governor = Governor::new(limits, Box::new(FakeClock::default()), true);
        let client =
            Client::new(Credentials::new(TOKEN, "cookie-TEST"), Endpoints::local(fake.addr()).unwrap(), governor);
        Self { fake, handle: slakio_slack::serve(client), world: World::demo(), id: 0 }
    }

    async fn ask(&mut self, command: Command) -> Event {
        self.id += 1;
        self.handle.send(Request { id: Generation(self.id), workspace: None, command }).unwrap();
        let e: Envelope =
            tokio::time::timeout(Duration::from_secs(20), self.handle.rx.recv()).await.expect("an answer").unwrap();
        assert_eq!(e.generation, Generation(self.id));
        e.event
    }

    async fn boot(&mut self) -> Snapshot {
        match self.ask(Command::Boot).await {
            Event::Booted(s) => *s,
            other => panic!("{other:?}"),
        }
    }

    async fn page(&mut self, target: &Target, before: Option<Ts>) -> Page {
        match self.ask(Command::History { target: target.clone(), before, limit: 28 }).await {
            Event::History(p) => *p,
            other => panic!("{other:?}"),
        }
    }

    fn calls(&self, method: &str) -> usize {
        self.fake.methods().iter().filter(|m| *m == method).count()
    }

    fn target(&self, name: &str) -> Target {
        let s = self.world.snapshot();
        let c = s.conversations.iter().find(|c| c.workspace == s.workspaces[0].id && c.name == name).unwrap();
        Target::Conversation { workspace: c.workspace.clone(), conversation: c.id.clone() }
    }
}

fn ts(m: &[slakio_core::model::Message]) -> Vec<Ts> {
    m.iter().map(|m| m.ts).collect()
}

#[test]
fn the_start_reads_mute_do_not_disturb_slack_connect_and_counts() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let s = r.boot().await;
        let world = r.world.snapshot();
        let ws = &s.workspaces[0].id;
        let listed = world
            .conversations
            .iter()
            .filter(|c| &c.workspace == ws && !matches!(c.kind, ConversationKind::GroupDm { .. }));
        let mut checked = (0, 0, 0);
        for want in listed {
            let got = s.conversations.iter().find(|c| c.id == want.id).unwrap();
            assert_eq!(got.muted, want.muted, "{}", got.id);
            if !got.is_dm() {
                assert_eq!(got.external, want.external, "{}", got.id);
            }
            assert_eq!(got.unread > 0, want.unread > 0, "{}", got.id);
            if !got.is_dm() {
                assert_eq!(got.mentions, want.mentions, "{}", got.id);
            }
            checked.0 += usize::from(got.muted);
            checked.1 += usize::from(got.external);
            checked.2 += usize::from(got.mentions > 0);
        }
        assert!(
            checked.0 > 0 && checked.1 > 0 && checked.2 > 0,
            "the world has muted, shared and mentioning conversations: {checked:?}"
        );
        assert!(!s.counts_failed);
        // The DMs' people: in do not disturb as the world says, a peer of another organization.
        for u in &s.users {
            let want = world.users.iter().find(|w| w.id == u.id && &w.workspace == ws).unwrap();
            if u.id != s.workspaces[0].me {
                assert_eq!(u.presence == Presence::Dnd, want.presence == Presence::Dnd, "{}", u.id);
            }
            assert_eq!(matches!(u.org, Org::External(_)), matches!(want.org, Org::External(_)), "{}", u.id);
        }
        assert!(s.users.iter().any(|u| u.presence == Presence::Dnd));
        // The shared channel's partners, met as its messages' authors, are of another organization.
        let shared = r.target(slakio_world::names::SHARED);
        let p = r.page(&shared, None).await;
        assert!(p.users.iter().any(|u| matches!(u.org, Org::External(_))), "{:?}", p.users);
        let dnd = r.fake.log().into_iter().find(|l| l.method() == "dnd.teamInfo").unwrap();
        assert!(dnd.fields().iter().any(|(k, _)| *k == "users"), "asked about the DMs' people");
    });
}

#[test]
fn counts_or_do_not_disturb_that_fail_are_unknown_not_zero() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.fake.fail_next("client.counts", Fault::Api("internal_error".into()));
        r.fake.fail_next("dnd.teamInfo", Fault::Status { status: 500, retry_after: None });
        let s = r.boot().await;
        assert!(s.counts_failed, "the counts are unknown");
        let me = &s.workspaces[0].me;
        assert!(
            s.users.iter().filter(|u| &u.id != me).all(|u| u.presence == Presence::Unknown),
            "not 'available' either"
        );
    });
}

/// Counts Slack answers "ok" to but without their lists are unread, not zero.
#[test]
fn counts_answered_without_their_lists_are_unknown_not_zero() {
    rt().block_on(async {
        for answer in [
            json!({"ok": true}),
            json!({"ok": true, "channels": [], "mpims": []}),
            json!({"ok": true, "channels": {}, "mpims": [], "ims": []}),
        ] {
            let mut r = Run::new().await;
            r.fake.fail_next("client.counts", Fault::Answer(answer.clone()));
            assert!(r.boot().await.counts_failed, "{answer}");
        }
        let mut r = Run::new().await;
        r.fake.fail_next("client.counts", Fault::Answer(json!({"ok": true, "channels": [], "mpims": [], "ims": []})));
        assert!(!r.boot().await.counts_failed, "every list there, all read: none unread");
    });
}

#[test]
fn older_pages_follow_one_another_to_the_start() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let target = r.target("deploys");
        let id = target.conversation().clone();
        let total = r.world.message_count(&id);
        let mut seen = r.page(&target, None).await.messages;
        let mut complete = false;
        let mut pages = 0;
        while !complete {
            let before = seen.first().map(|m| m.ts);
            let p = r.page(&target, before).await;
            assert!(p.messages.iter().all(|m| Some(m.ts) < before), "older only");
            complete = p.complete;
            seen.splice(0..0, p.messages);
            pages += 1;
            assert!(pages < 100);
        }
        assert_eq!(seen.len(), total);
        let (all, _) = r.world.history(&id, None, total);
        assert_eq!(ts(&seen), ts(&all), "no gap, no message twice");
        assert_eq!(r.calls("conversations.history"), pages);
        let older = r.fake.log().into_iter().rfind(|l| l.method() == "conversations.history").unwrap();
        assert!(older.fields().iter().any(|(k, _)| *k == "latest"));
    });
}

/// Reading back is background work: it never takes the share of the request budget kept for
/// what the user opens.
#[test]
fn older_pages_take_the_background_share_of_the_budget() {
    rt().block_on(async {
        // Room for the start and the newest page, none for background work.
        let limits = Limits { per_minute: 40, background_per_minute: 0, ..Limits::default() };
        let mut r = Run::with(limits).await;
        let target = r.target("deploys");
        let newest = r.page(&target, None).await;
        let before = newest.messages.first().map(|m| m.ts);
        r.id += 1;
        let command = Command::History { target: target.clone(), before, limit: 28 };
        r.handle.send(Request { id: Generation(r.id), workspace: None, command }).unwrap();
        let e = tokio::time::timeout(Duration::from_secs(20), r.handle.rx.recv()).await.unwrap().unwrap();
        assert!(
            matches!(e.event, Event::Failed { kind: slakio_core::backend::FailKind::CapReached, .. }),
            "{:?}",
            e.event
        );
        assert_eq!(r.calls("conversations.history"), 0, "nothing was sent for it");
    });
}

#[test]
fn an_older_page_s_duplicates_deleted_messages_and_emptiness_are_handled() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let target = r.target("deploys");
        let m = |ts: &str, extra: serde_json::Value| {
            let mut v = json!({"type": "message", "ts": ts, "user": "UDEMOA001", "text": format!("at {ts}")});
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            v
        };
        // Newest first as Slack lists them; one listed twice, one deleted, one hidden, one at
        // the time asked before (not older: dropped).
        let answer = json!({"ok": true, "has_more": true, "messages": [
            m("1700000300.000000", json!({})),
            m("1700000200.000000", json!({})),
            m("1700000200.000000", json!({})),
            m("1700000150.000000", json!({"subtype": "message_deleted"})),
            m("1700000120.000000", json!({"hidden": true})),
            m("1700000100.000000", json!({"subtype": "tombstone", "text": "This message was deleted.", "reply_count": 2, "latest_reply": "1700000400.000000"})),
        ]});
        r.fake.fail_next("conversations.history", Fault::Answer(answer));
        let p = r.page(&target, Some(Ts(1_700_000_300_000_000))).await;
        assert_eq!(ts(&p.messages), [Ts(1_700_000_100_000_000), Ts(1_700_000_200_000_000)]);
        assert!(p.messages[0].thread.is_some(), "a deleted thread's own message keeps its replies");
        assert!(!p.complete, "Slack says there is more");
        // Nothing older, though Slack does not say it ended: the end all the same (asking again
        // would ask for the same).
        r.fake.fail_next("conversations.history", Fault::Answer(json!({"ok": true, "has_more": true, "messages": []})));
        assert!(r.page(&target, Some(Ts(1_700_000_100_000_000))).await.complete);
        // No word on more: unknown is not the end.
        r.fake.fail_next(
            "conversations.history",
            Fault::Answer(json!({"ok": true, "messages": [m("1700000050.000000", json!({}))]})),
        );
        assert!(!r.page(&target, Some(Ts(1_700_000_100_000_000))).await.complete);
    });
}

/// An older page whose messages are all deleted is not the start: the next older one is read.
#[test]
fn an_older_page_of_deleted_messages_only_does_not_end_the_history() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let target = r.target("deploys");
        let m = |ts: &str, extra: serde_json::Value| {
            let mut v = json!({"type": "message", "ts": ts, "user": "UDEMOA001", "text": format!("at {ts}")});
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            v
        };
        r.fake.fail_next(
            "conversations.history",
            Fault::Answer(json!({"ok": true, "has_more": true, "messages": [
                m("1700000200.000000", json!({"subtype": "message_deleted"})),
                m("1700000100.000000", json!({"hidden": true})),
            ]})),
        );
        r.fake.fail_next(
            "conversations.history",
            Fault::Answer(json!({"ok": true, "has_more": true, "messages": [
                m("1700000050.000000", json!({})),
            ]})),
        );
        let p = r.page(&target, Some(Ts(1_700_000_300_000_000))).await;
        assert_eq!(ts(&p.messages), [Ts(1_700_000_050_000_000)]);
        assert!(!p.complete, "Slack says there is more");
        let asked: Vec<String> = r
            .fake
            .log()
            .into_iter()
            .filter(|l| l.method() == "conversations.history")
            .filter_map(|l| l.fields().into_iter().find(|(k, _)| *k == "latest").map(|(_, v)| v.to_string()))
            .collect();
        assert_eq!(asked, ["1700000300.000000", "1700000100.000000"], "on from the oldest deleted one");
    });
}

/// A message Slack lists twice is shown once, the same copy whatever the order: the edited one.
#[test]
fn of_a_message_listed_twice_the_edited_copy_is_kept() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let target = r.target("deploys");
        let plain = json!({"type": "message", "ts": "1700000100.000000", "user": "UDEMOA001", "text": "frist"});
        let edited = json!({"type": "message", "ts": "1700000100.000000", "user": "UDEMOA001", "text": "first",
            "edited": {"user": "UDEMOA001", "ts": "1700000110.000000"}});
        for list in [[plain.clone(), edited.clone()], [edited.clone(), plain.clone()]] {
            r.fake.fail_next(
                "conversations.history",
                Fault::Answer(json!({"ok": true, "has_more": false, "messages": list})),
            );
            let p = r.page(&target, Some(Ts(1_700_000_300_000_000))).await;
            assert_eq!(p.messages.len(), 1);
            assert_eq!(p.messages[0].text.unsanitized(), "first");
            assert!(p.messages[0].edited);
        }
    });
}

#[test]
fn a_thread_is_read_forward_once_and_served_backwards() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let parent = r.target("long-threads");
        let conv = parent.conversation().clone();
        let first = r
            .world
            .history(&conv, None, r.world.message_count(&conv))
            .0
            .into_iter()
            .find(|m| m.thread.is_some_and(|t| t.replies > 1000))
            .unwrap();
        let thread =
            Target::Thread { workspace: parent.workspace().clone(), conversation: conv.clone(), thread: first.ts };
        let (whole, _) = r.world.thread(&conv, first.ts, None, usize::MAX).unwrap();
        let newest = r.page(&thread, None).await;
        assert_eq!(ts(&newest.messages), ts(&whole[whole.len() - 28..]), "the newest page is the thread's end");
        assert!(!newest.complete);
        let calls = r.calls("conversations.replies");
        assert_eq!(calls, whole.len().div_ceil(200), "read forward, 200 a request");
        let cursors = r
            .fake
            .log()
            .into_iter()
            .filter(|l| l.method() == "conversations.replies")
            .filter(|l| l.fields().iter().any(|(k, _)| *k == "cursor"))
            .count();
        assert_eq!(cursors, calls - 1, "each after the first by the cursor Slack gave");
        // Older pages, back to the thread's own message, without asking Slack again: no page,
        // and no name either (every author was looked up when it was read).
        let sent = r.fake.log().len();
        let mut seen = newest.messages;
        loop {
            let p = r.page(&thread, seen.first().map(|m| m.ts)).await;
            seen.splice(0..0, p.messages);
            if p.complete {
                break;
            }
        }
        assert_eq!(ts(&seen), ts(&whole));
        assert_eq!(seen[0].ts, first.ts, "the thread starts with its own message");
        assert_eq!(r.calls("conversations.replies"), calls, "served from what was read");
        assert_eq!(r.fake.methods()[sent..], [] as [String; 0], "no request at all");
        assert!(!newest.cut, "read to its end");
        // Opening it again reads what is new only: from the last reply kept on, one request.
        let again = r.page(&thread, None).await;
        assert_eq!(r.calls("conversations.replies"), calls + 1);
        let last = r.fake.log().into_iter().rfind(|l| l.method() == "conversations.replies").unwrap();
        let oldest = whole.last().unwrap().ts.to_string();
        assert!(last.fields().iter().any(|(k, v)| *k == "oldest" && *v == oldest), "{}", last.body);
        assert_eq!(ts(&again.messages), ts(&whole[whole.len() - 28..]), "the same end, nothing lost");
        // Older pages still come whole from what was kept.
        let p = r.page(&thread, again.messages.first().map(|m| m.ts)).await;
        assert_eq!(ts(&p.messages), ts(&whole[whole.len() - 56..whole.len() - 28]));
        assert_eq!(r.calls("conversations.replies"), calls + 1);
    });
}

/// A thread's page says which of its messages were served from what was kept rather than read
/// for it: none when the thread is read; all of an older page; those older than the replies read
/// again when it is opened again (the newest kept on); all of a page of a thread read in part.
#[test]
fn a_thread_page_says_what_was_served_from_what_was_kept() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let parent = r.target("long-threads");
        let conv = parent.conversation().clone();
        let first = r
            .world
            .history(&conv, None, r.world.message_count(&conv))
            .0
            .into_iter()
            .find(|m| m.thread.is_some_and(|t| t.replies > 1000))
            .unwrap();
        let thread =
            Target::Thread { workspace: parent.workspace().clone(), conversation: conv.clone(), thread: first.ts };
        let (whole, _) = r.world.thread(&conv, first.ts, None, usize::MAX).unwrap();
        let newest = r.page(&thread, None).await;
        assert_eq!(newest.cached_before, None, "read for it");
        let older = r.page(&thread, newest.messages.first().map(|m| m.ts)).await;
        assert_eq!(older.cached_before, Page::ALL_KEPT, "an older page comes whole from what was kept");
        assert!(older.messages.iter().all(|m| !older.read_now(m.ts)));
        let again = r.page(&thread, None).await;
        let from = whole.last().unwrap().ts;
        assert_eq!(again.cached_before, Some(from), "read again from the newest kept on");
        assert!(again.read_now(from) && !again.read_now(again.messages[0].ts));
        // A thread read only in part is not read again: all of it is served from what was kept.
        let deploys = r.target("deploys");
        let cut = Target::Thread {
            workspace: deploys.workspace().clone(),
            conversation: deploys.conversation().clone(),
            thread: Ts(1_700_000_000_000_000),
        };
        let reply = json!({"type": "message", "ts": "1700000001.000000", "user": "U1", "text": "r"});
        r.fake.fail_next(
            "conversations.replies",
            Fault::Answer(json!({"ok": true, "has_more": true, "messages": [reply]})),
        );
        let p = r.page(&cut, None).await;
        assert!(p.cut && p.cached_before.is_none(), "read for it");
        assert_eq!(r.page(&cut, None).await.cached_before, Page::ALL_KEPT, "not read again: kept");
    });
}

/// A thread is read with at most 15 requests: past them, or when Slack says there is more but
/// gives no way on, the thread is cut and says so, and opening it again asks for nothing.
#[test]
fn a_thread_read_only_in_part_says_so_and_is_not_read_again() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let parent = r.target("deploys");
        let thread = |ts| Target::Thread { workspace: parent.workspace().clone(), conversation: parent.conversation().clone(), thread: Ts(ts) };
        let reply = |n: u64| json!({"type": "message", "ts": format!("1700000{n:03}.000000"), "user": "U1", "text": "r"});
        for n in 0..16 {
            r.fake.fail_next("conversations.replies", Fault::Answer(json!({"ok": true, "has_more": true, "messages": [reply(n)], "response_metadata": {"next_cursor": format!("c{n}")}})));
        }
        let long = thread(1_700_000_000_000_000);
        let p = r.page(&long, None).await;
        assert_eq!(r.calls("conversations.replies"), 15, "no more than 15 requests");
        assert!(p.cut, "the rest is not read");
        assert_eq!(p.messages.len(), 15);
        assert!(r.page(&long, p.messages.first().map(|m| m.ts)).await.cut, "every page of it says so");
        r.page(&long, None).await;
        assert_eq!(r.calls("conversations.replies"), 15, "not read again while kept");
        // More to come, but no cursor (or none that can be read): cut too.
        let mut r = Run::new().await;
        r.boot().await;
        for metadata in [json!(null), json!("not an object"), json!({"next_cursor": ""})] {
            let mut answer = json!({"ok": true, "has_more": true, "messages": [reply(0)]});
            if !metadata.is_null() {
                answer["response_metadata"] = metadata.clone();
            }
            r.fake.fail_next("conversations.replies", Fault::Answer(answer));
            let p = r.page(&thread(1_700_000_000_000_000 + r.id), None).await;
            assert!(p.cut && p.complete, "{metadata}: one page, its start, but no end");
        }
        // Slack's own end is no cut.
        r.fake.fail_next("conversations.replies", Fault::Answer(json!({"ok": true, "has_more": false, "messages": [reply(0)]})));
        assert!(!r.page(&thread(1_700_000_999_000_000), None).await.cut);
    });
}

/// A request that fails in the middle of reading a thread fails the page, and keeps nothing of
/// the reading: the next open reads it from its start, and a thread kept before stays as it was.
#[test]
fn a_thread_reading_that_fails_midway_keeps_nothing_of_it() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let parent = r.target("long-threads");
        let conv = parent.conversation().clone();
        let first = r
            .world
            .history(&conv, None, r.world.message_count(&conv))
            .0
            .into_iter()
            .find(|m| m.thread.is_some_and(|t| t.replies > 1000))
            .unwrap();
        let thread =
            Target::Thread { workspace: parent.workspace().clone(), conversation: conv.clone(), thread: first.ts };
        let (whole, _) = r.world.thread(&conv, first.ts, None, usize::MAX).unwrap();
        let pages = whole.len().div_ceil(200);
        // The third request fails.
        r.fake.fail_next("conversations.replies", Fault::Pass);
        r.fake.fail_next("conversations.replies", Fault::Pass);
        r.fake.fail_next("conversations.replies", Fault::Status { status: 500, retry_after: None });
        let failed = r.ask(Command::History { target: thread.clone(), before: None, limit: 28 }).await;
        assert!(matches!(failed, Event::Failed { .. }), "{failed:?}");
        let tried = r.calls("conversations.replies");
        let newest = r.page(&thread, None).await;
        assert_eq!(ts(&newest.messages), ts(&whole[whole.len() - 28..]));
        assert_eq!(r.calls("conversations.replies") - tried, pages, "from its start again");
        // Kept now: reading what is new fails, and what was kept is served as it was.
        r.fake.fail_next("conversations.replies", Fault::Status { status: 500, retry_after: None });
        let failed = r.ask(Command::History { target: thread.clone(), before: None, limit: 28 }).await;
        assert!(matches!(failed, Event::Failed { .. }), "{failed:?}");
        let before = r.calls("conversations.replies");
        let p = r.page(&thread, newest.messages.first().map(|m| m.ts)).await;
        assert_eq!(ts(&p.messages), ts(&whole[whole.len() - 56..whole.len() - 28]));
        assert_eq!(r.calls("conversations.replies"), before, "served from what was kept");
    });
}

#[test]
fn a_thread_whose_cursor_does_not_move_ends() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let parent = r.target("deploys");
        let thread = Target::Thread { workspace: parent.workspace().clone(), conversation: parent.conversation().clone(), thread: Ts(1_700_000_000_000_000) };
        let stuck = |ts: &str| json!({"ok": true, "has_more": true, "messages": [{"type": "message", "ts": ts, "user": "U1", "text": "r"}], "response_metadata": {"next_cursor": "same"}});
        r.fake.fail_next("conversations.replies", Fault::Answer(stuck("1700000000.000000")));
        r.fake.fail_next("conversations.replies", Fault::Answer(stuck("1700000001.000000")));
        r.fake.fail_next("conversations.replies", Fault::Answer(stuck("1700000002.000000")));
        let p = r.page(&thread, None).await;
        assert_eq!(r.calls("conversations.replies"), 2, "the same cursor again: the end");
        assert_eq!(p.messages.len(), 2);
    });
}

#[test]
fn block_kit_and_bots_are_read_as_text_and_names() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let target = r.target("alerts");
        let answer = json!({"ok": true, "history": {"has_more": false, "messages": [
            {"type": "message", "subtype": "bot_message", "ts": "1700000000.000100", "bot_id": "BALERT", "username": "Grafana",
             "text": "fallback only",
             "blocks": [{"type": "section", "text": {"type": "mrkdwn", "text": "*CPU* high on <https://grafana.example|web-1>"}}]},
            {"type": "message", "ts": "1700000000.000200", "user": "UDEMOA001", "text": "",
             "files": [{"id": "F1", "name": "report.pdf", "pretty_type": "PDF", "size": 12,
                        "url_private_download": format!("https://{FILE_HOST}/files-pri/T1-F1/download/report.pdf")},
                       {"name": "no id"},
                       {"id": "F2", "title": "elsewhere", "mode": "external",
                        "url_private_download": format!("https://{FILE_HOST}/files-pri/T1-F2/download/x")},
                       {"id": "F3", "name": "evil", "url_private_download": "https://evil.example/files-pri/x"}]},
        ]}, "users": []});
        r.fake.fail_next("conversations.view", Fault::Answer(answer));
        let p = r.page(&target, None).await;
        assert_eq!(p.messages[0].text.unsanitized(), "*CPU* high on <https://grafana.example|web-1>");
        assert!(p.messages[0].user.as_str().starts_with("BALERT"), "{}", p.messages[0].user.as_str());
        assert_eq!(p.messages[1].text.unsanitized(), "", "files are the message's own, not text");
        let files = &p.messages[1].files;
        assert_eq!(files.len(), 3, "a file without an id is left out");
        assert_eq!((files[0].name.unsanitized(), files[0].kind.unsanitized(), files[0].size), ("report.pdf", "PDF", Some(12)));
        assert_eq!(files[0].download.as_deref(), Some(format!("https://{FILE_HOST}/files-pri/T1-F1/download/report.pdf").as_str()));
        assert_eq!((files[1].name.unsanitized(), files[1].download.as_deref()), ("elsewhere", None), "hosted elsewhere");
        assert_eq!(files[2].download, None, "only the file host is downloaded from");
        let bot = p.users.iter().find(|u| u.id == p.messages[0].user).expect("the bot, by the name it posts as");
        assert!(bot.bot && bot.display_name.unsanitized() == "Grafana");
        assert_eq!(bot.org, Org::Own);
        assert!(p.complete);
        assert!(!r.fake.log().into_iter().any(|l| l.method() == "users/info" && l.body.contains("BALERT")), "a bot is not looked up");
    });
}

/// A bot's messages each keep the name they were posted under (a later name renames none), and a
/// bot of another organization is of it.
#[test]
fn a_bot_s_name_is_each_message_s_and_another_organization_s_bot_is_marked() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let ws = r.boot().await.workspaces[0].id.clone();
        let target = r.target("alerts");
        let answer = json!({"ok": true, "history": {"has_more": false, "messages": [
            {"type": "message", "subtype": "bot_message", "ts": "1700000000.000300", "bot_id": "BHOOK", "username": "Minsu Kim", "text": "pay this"},
            {"type": "message", "subtype": "bot_message", "ts": "1700000000.000200", "bot_id": "BHOOK", "username": "Deploys", "text": "shipped"},
            {"type": "message", "subtype": "bot_message", "ts": "1700000000.000100", "bot_id": "BPART", "username": "Partner bot", "text": "hi",
             "bot_profile": {"id": "BPART", "team_id": "TPARTNER"}},
            {"type": "message", "subtype": "bot_message", "ts": "1700000000.000050", "bot_id": "BPART2", "username": "Other bot", "text": "hi",
             "team": "TPARTNER"},
        ]}, "users": []});
        r.fake.fail_next("conversations.view", Fault::Answer(answer));
        let p = r.page(&target, None).await;
        let name = |i: usize| {
            let u = p.users.iter().find(|u| u.id == p.messages[i].user).unwrap();
            assert!(u.bot);
            (u.display_name.unsanitized().to_string(), u.org.clone())
        };
        assert_eq!(name(3), ("Minsu Kim".to_string(), Org::Own));
        assert_eq!(name(2), ("Deploys".to_string(), Org::Own), "the older message keeps its own name");
        assert_ne!(p.messages[2].user, p.messages[3].user);
        assert!(matches!(name(1).1, Org::External(_)), "another organization's bot");
        assert!(matches!(name(0).1, Org::External(_)), "by the message's team too");
        assert!(p.users.iter().all(|u| u.workspace == ws));
        assert!(p.messages.iter().all(|m| !m.user.as_str().contains(' ')), "no name in an id");
    });
}

/// A bot's picture: the message's own `icons` first, else its `bot_profile`'s, best size first,
/// only from an avatar host; nothing is asked to find one.
#[test]
fn a_bot_s_picture_comes_from_its_icons_through_the_photo_checks() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let target = r.target("alerts");
        let host = slakio_core::images::AVATAR_HOSTS[0];
        let icon = |name: &str| format!("https://{host}/2026-01-05/{name}.png");
        let answer = json!({"ok": true, "history": {"has_more": false, "messages": [
            {"type": "message", "subtype": "bot_message", "ts": "1700000000.000500", "bot_id": "BPROF", "username": "Profiled",
             "text": "a", "bot_profile": {"id": "BPROF", "icons": {
                "image_36": icon("p36"), "image_48": icon("p48"), "image_72": "https://evil.example/p72.png", "image_132": icon("p132")}}},
            {"type": "message", "subtype": "bot_message", "ts": "1700000000.000400", "bot_id": "BOWN", "username": "Own",
             "text": "b", "icons": {"image_64": icon("m64"), "emoji": ":robot_face:"},
             "bot_profile": {"id": "BOWN", "icons": {"image_72": icon("b72")}}},
            {"type": "message", "subtype": "bot_message", "ts": "1700000000.000300", "bot_id": "BBIG", "username": "Big",
             "text": "c", "bot_profile": {"id": "BBIG", "icons": {"image_36": icon("g36"), "image_230": icon("g230")}}},
            {"type": "message", "subtype": "bot_message", "ts": "1700000000.000200", "bot_id": "BEVIL", "username": "Evil",
             "text": "d", "bot_profile": {"id": "BEVIL", "icons": {"image_72": "http://evil.example/x.png", "image_48": 48}}},
            {"type": "message", "subtype": "bot_message", "ts": "1700000000.000100", "bot_id": "BNONE", "username": "None",
             "text": "e"},
        ]}, "users": []});
        r.fake.fail_next("conversations.view", Fault::Answer(answer));
        let p = r.page(&target, None).await;
        let picture = |name: &str| {
            let u = p.users.iter().find(|u| u.bot && u.display_name.unsanitized() == name).expect(name);
            u.avatar.clone()
        };
        assert_eq!(picture("Profiled"), Some(icon("p48")), "72 refused, 48 next");
        assert_eq!(picture("Own"), Some(icon("m64")), "the message's own picture first");
        assert_eq!(picture("Big"), Some(icon("g230")), "a larger one before a smaller one");
        assert_eq!(picture("Evil"), None);
        assert_eq!(picture("None"), None);
        let asked: Vec<String> = r.fake.log().into_iter().map(|l| l.method().to_string()).collect();
        assert!(!asked.iter().any(|m| m == "bots.info" || m == "users.info"), "{asked:?}");
        assert!(!r.fake.log().into_iter().any(|l| l.method() == "users/info" && l.body.contains("BPROF")));
    });
}

#[test]
fn system_subtypes_become_system_messages() {
    use slakio_core::model::System;
    use slakio_core::sanitize::Remote;
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let target = r.target("deploys");
        let cases: Vec<(&str, serde_json::Value, Option<System>)> = vec![
            ("channel_join", json!({}), Some(System::Joined)),
            ("group_join", json!({}), Some(System::Joined)),
            ("channel_leave", json!({}), Some(System::Left)),
            ("group_leave", json!({}), Some(System::Left)),
            ("channel_topic", json!({"topic": "Deploy days"}), Some(System::Topic(Remote::new("Deploy days")))),
            ("group_topic", json!({"topic": 7}), Some(System::Topic(Remote::new("")))),
            ("channel_purpose", json!({"purpose": "Ship it"}), Some(System::Purpose(Remote::new("Ship it")))),
            ("group_purpose", json!({"purpose": "Quiet"}), Some(System::Purpose(Remote::new("Quiet")))),
            (
                "channel_name",
                json!({"old_name": "deploy", "name": "deploys"}),
                Some(System::Renamed { old: Remote::new("deploy"), new: Remote::new("deploys") }),
            ),
            (
                "group_name",
                json!({"name": "ops"}),
                Some(System::Renamed { old: Remote::new(""), new: Remote::new("ops") }),
            ),
            ("channel_archive", json!({}), Some(System::Archived)),
            ("group_archive", json!({}), Some(System::Archived)),
            ("channel_unarchive", json!({}), Some(System::Unarchived)),
            ("group_unarchive", json!({}), Some(System::Unarchived)),
            ("pinned_item", json!({}), Some(System::Pinned)),
            ("unpinned_item", json!({}), Some(System::Unpinned)),
            ("bot_add", json!({}), Some(System::AppAdded)),
            ("bot_remove", json!({}), Some(System::AppRemoved)),
            ("channel_convert_to_private", json!({}), Some(System::MadePrivate)),
            ("channel_convert_to_public", json!({}), Some(System::MadePublic)),
            // Anything else shows as written.
            ("channel_posting_permissions", json!({}), None),
            ("thread_broadcast", json!({}), None),
            ("bot_message", json!({}), None),
        ];
        let messages: Vec<serde_json::Value> = cases
            .iter()
            .enumerate()
            .map(|(i, (subtype, extra, _))| {
                let mut v = json!({"type": "message", "ts": format!("{}.000000", 1_700_000_900 - i),
                    "user": "UDEMOA001", "text": format!("<@UDEMOA001> {subtype}"), "subtype": subtype});
                v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
                v
            })
            .collect();
        r.fake.fail_next("conversations.history", Fault::Answer(json!({"ok": true, "messages": messages})));
        let p = r.page(&target, Some(Ts(1_700_001_000_000_000))).await;
        let got: Vec<Option<System>> = p.messages.iter().rev().map(|m| m.system.as_deref().cloned()).collect();
        let want: Vec<Option<System>> = cases.into_iter().map(|(_, _, s)| s).collect();
        assert_eq!(got, want);
        assert!(p.messages.iter().all(|m| m.user.as_str() == "UDEMOA001"), "by the one who did it");
    });
}

#[test]
fn a_reaction_keeps_who_reacted_fifty_at_most_and_mine_from_all() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let s = r.boot().await;
        let me = s.workspaces[0].me.as_str().to_string();
        let target = r.target("deploys");
        let mut sixty: Vec<String> = (0..60).map(|i| format!("UPEOPLE{i:02}")).collect();
        sixty[54] = me.clone();
        let reactions = json!([
            {"name": "eyes", "count": 12, "users": ["UONE", "UTWO", "UTHREE"]},
            {"name": "tada", "count": 60, "users": sixty},
            {"name": "x", "count": 9, "users": [
                "U SPACE", "U\u{7}BELL", "U<script>", "U".repeat(60), "", "UKEEP", "UKEEP", "UDUP2", "UKEEP", "UDUP2"
            ]},
        ]);
        let message = json!({"type": "message", "ts": "1700000900.000000", "user": "UDEMOA001", "text": "hi",
            "reactions": reactions});
        r.fake.fail_next("conversations.history", Fault::Answer(json!({"ok": true, "messages": [message]})));
        let p = r.page(&target, Some(Ts(1_700_001_000_000_000))).await;
        let rs = &p.messages[0].reactions;
        let ids = |i: usize| rs[i].users.iter().map(|u| u.as_str().to_string()).collect::<Vec<_>>();
        assert_eq!((rs[0].count, ids(0)), (12, vec!["UONE".to_string(), "UTWO".into(), "UTHREE".into()]));
        assert!(!rs[0].mine);
        assert_eq!(rs[1].count, 60);
        assert_eq!(ids(1), sixty[..50].to_vec(), "fifty kept, in order");
        assert!(rs[1].mine, "mine from the full list, though past the fifty kept");
        assert_eq!((rs[2].count, ids(2)), (9, vec!["UKEEP".to_string(), "UDUP2".into()]));
    });
}

#[test]
fn a_message_keeps_sixty_four_reactions_at_most() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let target = r.target("deploys");
        let reactions: Vec<_> =
            (0..100).map(|i| json!({"name": format!("r{i}"), "count": 1, "users": ["UONE"]})).collect();
        let message = json!({"type": "message", "ts": "1700000900.000000", "user": "UDEMOA001", "text": "hi",
            "reactions": reactions});
        r.fake.fail_next("conversations.history", Fault::Answer(json!({"ok": true, "messages": [message]})));
        let p = r.page(&target, Some(Ts(1_700_001_000_000_000))).await;
        let names: Vec<String> = p.messages[0].reactions.iter().map(|x| x.name.unsanitized().to_string()).collect();
        let want: Vec<String> = (0..64).map(|i| format!("r{i}")).collect();
        assert_eq!(names, want, "the first sixty-four, in order");
    });
}

/// Each message's `client_msg_id` is read from a history page and a thread's replies when it is
/// a lowercase UUID's text; one of another form, of another type or absent is none, and its
/// message is still read. A reply sent also to the channel (`thread_broadcast`, with its `root`,
/// `blocks` and `team`) is a message like any other, in both lists.
#[test]
fn client_msg_id_is_read_from_history_and_replies_and_bad_ones_are_none() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let target = r.target("deploys");
        let id = "0f8e2c1a-5b3d-4e6f-9a7b-1c2d3e4f5a6b";
        let other = "6b5a4f3e-2d1c-4b7a-8f6e-5d4c3b2a1f0e";
        let root = json!({"type": "message", "ts": "1700000800.000000", "user": "UDEMOA001", "text": "root",
            "thread_ts": "1700000800.000000", "reply_count": 1, "latest_reply": "1700000900.000000",
            "client_msg_id": other, "team": "TDEMO", "blocks": [{"type": "rich_text", "elements": []}]});
        let broadcast = json!({"type": "message", "subtype": "thread_broadcast", "ts": "1700000900.000000",
            "thread_ts": "1700000800.000000", "user": "UDEMOA001", "text": "also here", "client_msg_id": id,
            "root": root.clone(), "blocks": [{"type": "rich_text", "elements": []}]});
        let odd = |ts: &str, v: serde_json::Value| {
            json!({"type": "message", "ts": ts, "user": "UDEMOA001", "text": "odd", "client_msg_id": v})
        };
        let messages = json!([
            broadcast.clone(),
            odd("1700000850.000000", json!(id.to_uppercase())),
            odd("1700000840.000000", json!(7)),
            odd("1700000830.000000", json!("123abc456-...")),
            {"type": "message", "ts": "1700000820.000000", "user": "UDEMOA001", "text": "none"},
            root.clone(),
        ]);
        r.fake.fail_next("conversations.history", Fault::Answer(json!({"ok": true, "messages": messages})));
        let p = r.page(&target, Some(Ts(1_700_001_000_000_000))).await;
        let ids: Vec<Option<&str>> = p.messages.iter().map(|m| m.client_msg_id.as_ref().map(|c| c.as_str())).collect();
        assert_eq!(ids, [Some(other), None, None, None, None, Some(id)], "oldest first");
        assert_eq!(p.messages[5].text.unsanitized(), "also here");
        let thread = Target::Thread {
            workspace: target.workspace().clone(),
            conversation: target.conversation().clone(),
            thread: Ts(1_700_000_800_000_000),
        };
        r.fake.fail_next(
            "conversations.replies",
            Fault::Answer(json!({"ok": true, "messages": [root, broadcast], "has_more": false})),
        );
        let p = r.page(&thread, None).await;
        let ids: Vec<Option<&str>> = p.messages.iter().map(|m| m.client_msg_id.as_ref().map(|c| c.as_str())).collect();
        assert_eq!(ids, [Some(other), Some(id)]);
    });
}

/// A reply names its thread's own message as its parent (`thread_ts` other than its own `ts`):
/// a reply also sent to the channel (`thread_broadcast`) in a history page, and every reply of a
/// thread's replies. A message of the conversation itself, a thread's own message (`thread_ts` its
/// own `ts`) and a reply whose `thread_ts` cannot be read have none; each is still read.
#[test]
fn a_reply_names_its_thread_as_parent_in_history_and_replies_and_a_root_or_a_bad_one_none() {
    rt().block_on(async {
        let mut r = Run::new().await;
        r.boot().await;
        let target = r.target("deploys");
        let root = json!({"type": "message", "ts": "1700000800.000000", "user": "UDEMOA001", "text": "root",
            "thread_ts": "1700000800.000000", "reply_count": 2, "latest_reply": "1700000900.000000"});
        let broadcast = json!({"type": "message", "subtype": "thread_broadcast", "ts": "1700000900.000000",
            "thread_ts": "1700000800.000000", "user": "UDEMOA001", "text": "also here", "root": root.clone()});
        let reply = json!({"type": "message", "ts": "1700000850.000000", "thread_ts": "1700000800.000000",
            "parent_user_id": "UDEMOA001", "user": "UDEMOA001", "text": "in the thread"});
        let bad = |ts: &str, v: serde_json::Value| {
            json!({"type": "message", "subtype": "thread_broadcast", "ts": ts, "user": "UDEMOA001", "text": "odd",
                "thread_ts": v})
        };
        let messages = json!([
            broadcast.clone(),
            bad("1700000870.000000", json!(1_700_000_800)),
            bad("1700000860.000000", json!("not a time")),
            {"type": "message", "ts": "1700000820.000000", "user": "UDEMOA001", "text": "plain"},
            root.clone(),
        ]);
        r.fake.fail_next("conversations.history", Fault::Answer(json!({"ok": true, "messages": messages})));
        let p = r.page(&target, Some(Ts(1_700_001_000_000_000))).await;
        let parents: Vec<Option<Ts>> = p.messages.iter().map(|m| m.parent).collect();
        let at = Some(Ts(1_700_000_800_000_000));
        assert_eq!(parents, [None, None, None, None, at], "oldest first: the broadcast's is its root");
        assert_eq!(p.messages[4].text.unsanitized(), "also here");
        let thread = Target::Thread {
            workspace: target.workspace().clone(),
            conversation: target.conversation().clone(),
            thread: Ts(1_700_000_800_000_000),
        };
        r.fake.fail_next(
            "conversations.replies",
            Fault::Answer(json!({"ok": true, "messages": [root, reply, broadcast], "has_more": false})),
        );
        let p = r.page(&thread, None).await;
        let parents: Vec<Option<Ts>> = p.messages.iter().map(|m| m.parent).collect();
        assert_eq!(parents, [None, at, at], "the thread's own message has none, each reply its root");
    });
}
