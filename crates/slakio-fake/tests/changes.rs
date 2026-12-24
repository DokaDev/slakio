//! The fake's deletion over its own wire (plain requests and a plain socket, no client): what it
//! checks, what the reads after it show, what it answers and what it pushes.

use serde_json::{Value, json};
use slakio_core::model::{ConversationId, Ts};
use slakio_fake::{Echo, FakeSlack, Fault, Placeholder};
use slakio_world::World;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

struct Run {
    fake: FakeSlack,
    channel: String,
}

impl Run {
    async fn new() -> Self {
        let world = World::new(7);
        let s = world.snapshot();
        let of = |c: &&slakio_core::model::Conversation| c.workspace == s.workspaces[0].id;
        let channel = s.conversations.iter().filter(of).find(|c| world.message_count(&c.id) > 2).unwrap();
        let channel = channel.id.as_str().to_string();
        Self { fake: FakeSlack::start(world).await.unwrap(), channel }
    }

    async fn send(&self, method: &str, fields: &[(&str, &str)]) -> TcpStream {
        let fields: String = fields.iter().map(|(k, v)| format!("&{k}={v}")).collect();
        let body = format!("token=xo-TEST{fields}&_x_sonic=true&_x_app_name=client");
        let mut s = TcpStream::connect(self.fake.addr()).await.unwrap();
        let head = format!("POST /api/{method} HTTP/1.1\r\nhost: x\r\ncontent-length: {}\r\n\r\n{body}", body.len());
        s.write_all(head.as_bytes()).await.unwrap();
        s
    }

    async fn ask(&self, method: &str, fields: &[(&str, &str)]) -> Value {
        let mut got = Vec::new();
        let mut s = self.send(method, fields).await;
        tokio::time::timeout(Duration::from_secs(10), s.read_to_end(&mut got)).await.unwrap().unwrap();
        let got = String::from_utf8(got).unwrap();
        serde_json::from_str(got.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    /// The user's own message, posted now (a reply under `thread` when given): its `ts`.
    async fn own(&self, thread: Option<&str>) -> String {
        let mut fields = vec![("channel", self.channel.as_str()), ("text", "mine"), ("parse", "none")];
        fields.extend(thread.map(|t| ("thread_ts", t)));
        self.ask("chat.postMessage", &fields).await["ts"].as_str().unwrap().to_string()
    }

    async fn delete(&self, ts: &str) -> Value {
        self.ask("chat.delete", &[("channel", &self.channel), ("ts", ts)]).await
    }

    /// The one message `conversations.history` gives at `ts`.
    async fn at(&self, ts: &str) -> Value {
        let fields = [("channel", self.channel.as_str()), ("latest", ts), ("inclusive", "true"), ("limit", "1")];
        self.ask("conversations.history", &fields).await["messages"][0].clone()
    }
}

fn error(code: &str) -> Value {
    json!({"ok": false, "error": code})
}

#[test]
fn a_deleted_message_is_in_no_read_after_it() {
    rt().block_on(async {
        let r = Run::new().await;
        let older = r.fake.fill(&r.channel, 1).remove(0);
        let ts = r.own(None).await;
        assert_eq!(r.at(&ts).await["ts"], ts.as_str());
        assert_eq!(r.delete(&ts).await, json!({"ok": true, "channel": r.channel, "ts": ts}));
        assert_eq!(r.at(&ts).await["ts"], older.as_str(), "the next older one, as Slack gives it");
        let view = r.ask("conversations.view", &[("channel", &r.channel), ("count", "5")]).await;
        assert!(view["history"]["messages"].as_array().unwrap().iter().all(|m| m["ts"] != ts.as_str()));
        assert_eq!(r.delete(&ts).await, error("message_not_found"), "once");
        assert_eq!(r.fake.deleted(), [(r.channel.clone(), ts)]);
    });
}

#[test]
fn only_an_admin_deletes_someone_elses_and_a_refusal_changes_nothing() {
    rt().block_on(async {
        let r = Run::new().await;
        let (theirs, mine) = (r.fake.fill(&r.channel, 1).remove(0), r.own(None).await);
        assert_eq!(r.delete(&theirs).await, error("cant_delete_message"));
        r.fake.set_delete_forbidden(true);
        assert_eq!(r.delete(&mine).await, error("cant_delete_message"));
        r.fake.set_delete_forbidden(false);
        assert_eq!(r.delete("1.000001").await, error("message_not_found"));
        let e = r.ask("chat.delete", &[("channel", "C0NOWHERE"), ("ts", &mine)]).await;
        assert_eq!(e, error("channel_not_found"));
        let e = r.ask("chat.delete", &[("channel", &r.channel), ("ts", &mine), ("as_user", "true")]).await;
        assert_eq!((e, r.fake.delete_extra_fields()), (error("invalid_arguments"), vec!["as_user".to_string()]));
        assert!(r.fake.deleted().is_empty());
        r.fake.set_admin(true);
        assert_eq!(r.delete(&theirs).await["ok"], true, "Slack lets an admin's session");
    });
}

#[test]
fn a_root_leaves_a_placeholder_until_its_last_reply_went() {
    rt().block_on(async {
        for (hidden, authors) in [(false, false), (true, false), (false, true), (true, true)] {
            let r = Run::new().await;
            r.fake.set_placeholder(Placeholder { hidden, authors });
            let root = r.own(None).await;
            let (one, two) = (r.own(Some(&root)).await, r.own(Some(&root)).await);
            let mine = r.at(&root).await["user"].clone();
            r.delete(&one).await;
            assert_eq!(r.at(&root).await["reply_count"], 1);
            r.delete(&root).await;
            let left = r.at(&root).await;
            assert_eq!((&left["subtype"], &left["reply_count"]), (&json!("tombstone"), &json!(1)));
            assert_eq!((left["hidden"] == true, left["user"] == mine), (hidden, authors));
            let thread = [("channel", r.channel.as_str()), ("ts", root.as_str())];
            let listed = r.ask("conversations.replies", &thread).await;
            let listed: Vec<&Value> = listed["messages"].as_array().unwrap().iter().map(|m| &m["ts"]).collect();
            assert_eq!(listed, [&json!(root), &json!(two)]);
            r.delete(&two).await;
            assert_eq!(r.ask("conversations.replies", &thread).await, error("thread_not_found"));
            assert_ne!(r.at(&root).await["ts"], root.as_str());
        }
    });
}

#[test]
fn a_message_of_the_world_and_a_reply_in_it_are_found() {
    rt().block_on(async {
        let r = Run::new().await;
        r.fake.set_admin(true);
        let world = World::new(7);
        let ws = world.snapshot().workspaces[0].id.clone();
        let (c, root) = world
            .snapshot()
            .conversations
            .iter()
            .filter(|c| c.workspace == ws)
            .find_map(|c| {
                let mut all = (0..world.message_count(&c.id)).filter_map(|i| world.message(&c.id, i));
                Some((c.id.as_str().to_string(), all.find(|m| m.thread.is_some())?.ts))
            })
            .unwrap();
        let (all, _) = world.thread(&ConversationId::new(c.as_str()), root, None, usize::MAX).unwrap();
        let reply = all.last().unwrap().ts.to_string();
        assert_eq!(r.ask("chat.delete", &[("channel", &c), ("ts", &reply)]).await["ok"], true);
        let thread = [("channel", c.as_str()), ("ts", &root.to_string()), ("limit", "1000")];
        let listed = r.ask("conversations.replies", &thread).await;
        assert_eq!(listed["messages"].as_array().unwrap().len(), all.len() - 1);
    });
}

#[test]
fn a_message_may_change_and_go_between_two_requests() {
    rt().block_on(async {
        let r = Run::new().await;
        let ts = r.own(None).await;
        let (s, us) = ts.split_once('.').unwrap();
        let at = Ts(s.parse::<u64>().unwrap() * 1_000_000 + us.parse::<u64>().unwrap());
        r.fake.change_elsewhere(&r.channel, at, "corrected");
        let now = r.at(&ts).await;
        assert_eq!((&now["text"], now["edited"].is_object()), (&json!("corrected"), true));
        assert!(r.fake.delete_elsewhere(&r.channel, at) && !r.fake.delete_elsewhere(&r.channel, at));
        assert_ne!(r.at(&ts).await["ts"], ts.as_str());
    });
}

#[test]
fn an_answer_may_be_lost_or_name_another_message_after_the_deletion() {
    rt().block_on(async {
        let r = Run::new().await;
        let (one, two) = (r.own(None).await, r.own(None).await);
        r.fake.fail_next("chat.delete", Fault::AppliedThenHang);
        let hung = r.send("chat.delete", &[("channel", &r.channel), ("ts", &one)]).await;
        tokio::time::timeout(Duration::from_secs(10), async {
            while r.fake.deleted().is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        drop(hung);
        r.fake.set_delete_answer(json!({"ok": true}));
        assert_eq!(r.delete(&two).await, json!({"ok": true}));
        assert_eq!(r.fake.deleted().len(), 2);
    });
}

/// The text of the next frame the server sends on `s` (short ones, as the server sends them).
async fn frame(s: &mut TcpStream) -> Value {
    let read = async {
        let mut head = [0u8; 2];
        s.read_exact(&mut head).await.unwrap();
        let length = match head[1] {
            126 => u64::from(s.read_u16().await.unwrap()),
            127 => s.read_u64().await.unwrap(),
            n => u64::from(n),
        };
        let mut body = vec![0u8; usize::try_from(length).unwrap()];
        s.read_exact(&mut body).await.unwrap();
        serde_json::from_slice(&body).unwrap()
    };
    tokio::time::timeout(Duration::from_secs(5), read).await.unwrap()
}

#[test]
fn a_deletion_pushes_its_frame_before_after_or_never() {
    rt().block_on(async {
        let r = Run::new().await;
        r.fake.set_hello(false);
        r.fake.set_post_echo(Echo::Never);
        let mut s = TcpStream::connect(r.fake.addr()).await.unwrap();
        let open = "GET /?token=xo-TEST HTTP/1.1\r\nhost: x\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-version: 13\r\nsec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
        s.write_all(open.as_bytes()).await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(s.read_u8().await.unwrap());
        }
        let root = r.own(None).await;
        let reply = r.own(Some(&root)).await;
        r.fake.set_change_echo(Echo::First);
        r.delete(&root).await;
        let changed = frame(&mut s).await;
        assert_eq!((&changed["subtype"], &changed["message"]["subtype"]), (&json!("message_changed"), &json!("tombstone")));
        r.fake.set_change_echo(Echo::Never);
        let unsaid = r.own(None).await;
        r.delete(&unsaid).await;
        r.fake.set_change_echo(Echo::After(Duration::from_millis(5)));
        r.delete(&reply).await;
        let deleted = frame(&mut s).await;
        assert_eq!((&deleted["subtype"], &deleted["deleted_ts"]), (&json!("message_deleted"), &json!(reply)));
        assert_eq!(deleted["previous_message"]["thread_ts"], root.as_str());
    });
}

/// A page after the first that lost all it held is an empty page: what is on the others stays.
#[test]
fn a_later_page_whose_every_message_went_is_empty_and_the_rest_is_still_there() {
    rt().block_on(async {
        let r = Run::new().await;
        let root = r.own(None).await;
        let replies = [r.own(Some(&root)).await, r.own(Some(&root)).await, r.own(Some(&root)).await];
        let world = World::new(7);
        let long = world.snapshot().conversations.iter().filter(|c| c.workspace == world.snapshot().workspaces[0].id);
        let (c, first, all) = long
            .filter_map(|c| {
                let root = (0..world.message_count(&c.id)).filter_map(|i| world.message(&c.id, i));
                let root = root.into_iter().find(|m| m.thread.is_some_and(|t| t.replies >= 2))?.ts;
                Some((c.id.as_str().to_string(), root, world.thread(&c.id, root, None, usize::MAX)?.0))
            })
            .next()
            .unwrap();
        let at = first.to_string();
        let page = |cursor: String| {
            let (r, c, at) = (&r, c.clone(), at.clone());
            async move {
                let fields =
                    [("channel", c.as_str()), ("ts", at.as_str()), ("limit", "2"), ("cursor", cursor.as_str())];
                r.ask("conversations.replies", &fields).await
            }
        };
        let cursor = page(String::new()).await["response_metadata"]["next_cursor"].as_str().unwrap().to_string();
        for m in &all[2..4.min(all.len())] {
            assert!(r.fake.delete_elsewhere(&c, m.ts));
        }
        let later = page(cursor).await;
        assert_eq!((&later["ok"], &later["messages"]), (&json!(true), &json!([])));
        assert_eq!(page(String::new()).await["messages"].as_array().unwrap().len(), 2);

        // A history: two a page, the second page's two gone.
        let history = |cursor: String| {
            let r = &r;
            async move {
                let fields = [("channel", r.channel.as_str()), ("limit", "2"), ("cursor", cursor.as_str())];
                r.ask("conversations.history", &fields).await
            }
        };
        let own = [r.own(None).await, r.own(None).await, r.own(None).await];
        let next = |page: &Value| page["response_metadata"]["next_cursor"].as_str().unwrap().to_string();
        let second = next(&history(String::new()).await);
        let was = history(second.clone()).await;
        for ts in [&own[0], &root] {
            r.delete(ts).await;
        }
        for ts in &replies {
            r.delete(ts).await;
        }
        let now = history(second).await;
        assert_eq!((&now["messages"], next(&now)), (&json!([]), next(&was)), "the page after it is as it was");
    });
}
