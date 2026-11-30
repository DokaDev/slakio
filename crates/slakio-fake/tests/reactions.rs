//! The fake's reaction writes over its own wire (plain requests and a plain socket, no client):
//! what it checks, what it keeps, what it answers and what it pushes.

use serde_json::Value;
use slakio_core::model::{ConversationId, Ts};
use slakio_fake::{Echo, FakeSlack, Fault, reactions::DISTINCT_MAX};
use slakio_world::World;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

/// A conversation of the served workspace and a message of it without reactions.
fn target(world: &World) -> (ConversationId, Ts) {
    let ws = &world.snapshot().workspaces[0].id;
    for c in world.snapshot().conversations.iter().filter(|c| &c.workspace == ws) {
        for i in 0..world.message_count(&c.id) {
            let m = world.message(&c.id, i).unwrap();
            if m.reactions.is_empty() && m.system.is_none() {
                return (c.id.clone(), m.ts);
            }
        }
    }
    panic!("no message without reactions");
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// POST `method` with form `fields` to the fake: its JSON answer.
async fn post(fake: &FakeSlack, method: &str, fields: &[(&str, &str)]) -> Value {
    let body: Vec<String> = fields.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect();
    let body = format!("token=xo-TEST&{}", body.join("&"));
    let mut s = TcpStream::connect(fake.addr()).await.unwrap();
    let head = format!(
        "POST /api/{method}?_x_num_retries=0 HTTP/1.1\r\nhost: x\r\ncontent-type: application/x-www-form-urlencoded\r\ncontent-length: {}\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes()).await.unwrap();
    s.write_all(body.as_bytes()).await.unwrap();
    let mut got = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), s.read_to_end(&mut got)).await.unwrap().unwrap();
    let text = String::from_utf8(got).unwrap();
    let (_, body) = text.split_once("\r\n\r\n").unwrap();
    serde_json::from_str(body).unwrap()
}

async fn react(fake: &FakeSlack, add: bool, channel: &str, ts: &str, name: &str) -> Value {
    let method = if add { "reactions.add" } else { "reactions.remove" };
    post(fake, method, &[("channel", channel), ("timestamp", ts), ("name", name)]).await
}

fn error(v: &Value) -> Option<&str> {
    v.get("error").and_then(Value::as_str)
}

/// A socket opened on the fake, past its hello.
async fn socket(fake: &FakeSlack) -> TcpStream {
    let mut s = TcpStream::connect(fake.addr()).await.unwrap();
    let head = "GET /?token=xo-TEST HTTP/1.1\r\nhost: x\r\nupgrade: websocket\r\nconnection: Upgrade\r\n\
                sec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\nsec-websocket-version: 13\r\n\r\n";
    s.write_all(head.as_bytes()).await.unwrap();
    let mut got = Vec::new();
    while !got.windows(4).any(|w| w == b"\r\n\r\n") {
        let mut b = [0u8; 1];
        s.read_exact(&mut b).await.unwrap();
        got.push(b[0]);
    }
    assert!(String::from_utf8_lossy(&got).starts_with("HTTP/1.1 101"));
    assert_eq!(frame(&mut s).await.unwrap()["type"], "hello");
    s
}

/// The next text frame of `s` as JSON, `None` when none comes within half a second.
async fn frame(s: &mut TcpStream) -> Option<Value> {
    let read = async {
        let mut head = [0u8; 2];
        s.read_exact(&mut head).await.unwrap();
        let len = match head[1] & 0x7f {
            126 => {
                let mut n = [0u8; 2];
                s.read_exact(&mut n).await.unwrap();
                usize::from(u16::from_be_bytes(n))
            }
            n => usize::from(n),
        };
        let mut payload = vec![0u8; len];
        s.read_exact(&mut payload).await.unwrap();
        serde_json::from_slice(&payload).unwrap()
    };
    tokio::time::timeout(Duration::from_millis(500), read).await.ok()
}

/// The reactions a history read gives the message at `ts` of `channel`.
async fn shown(fake: &FakeSlack, channel: &str, ts: &str) -> Vec<Value> {
    let history = post(fake, "conversations.history", &[("channel", channel), ("limit", "1000")]).await;
    let list = history["messages"].as_array().unwrap();
    let m = list.iter().find(|m| m["ts"] == ts).expect("the message is read");
    m.get("reactions").and_then(Value::as_array).cloned().unwrap_or_default()
}

#[test]
fn reactions_add_applies_answers_ok_and_pushes_reaction_added() {
    rt().block_on(async {
        let world = World::new(7);
        let (channel, ts) = target(&world);
        let me = world.me(&world.snapshot().workspaces[0].id).unwrap().as_str().to_string();
        let fake = FakeSlack::start(world).await.unwrap();
        let (c, t) = (channel.as_str(), ts.to_string());
        let mut s = socket(&fake).await;
        assert_eq!(react(&fake, true, c, &t, "rocket").await, serde_json::json!({"ok": true}));
        let pushed = frame(&mut s).await.expect("the frame is pushed");
        assert_eq!(pushed["type"], "reaction_added");
        assert_eq!((pushed["user"].as_str(), pushed["reaction"].as_str()), (Some(me.as_str()), Some("rocket")));
        assert_eq!((pushed["item"]["channel"].as_str(), pushed["item"]["ts"].as_str()), (Some(c), Some(t.as_str())));
        // Kept: the reads after it show it, the user among its people.
        let r = shown(&fake, c, &t).await;
        assert_eq!(r, [serde_json::json!({"name": "rocket", "count": 1, "users": [me]})]);
        // A standard name's other spelling is the one Slack keeps; a skin tone is its own.
        assert_eq!(react(&fake, true, c, &t, "thumbsup").await["ok"], true);
        assert_eq!(react(&fake, true, c, &t, "+1::skin-tone-3").await["ok"], true);
        let names: Vec<String> = shown(&fake, c, &t).await.iter().map(|r| r["name"].to_string()).collect();
        assert_eq!(names, ["\"rocket\"", "\"+1\"", "\"+1::skin-tone-3\""]);
        assert_eq!(frame(&mut s).await.unwrap()["reaction"], "+1");
        assert_eq!(frame(&mut s).await.unwrap()["reaction"], "+1::skin-tone-3");
        // Removed: the mirror.
        assert_eq!(react(&fake, false, c, &t, "rocket").await["ok"], true);
        let pushed = frame(&mut s).await.unwrap();
        assert_eq!((pushed["type"].as_str(), pushed["reaction"].as_str()), (Some("reaction_removed"), Some("rocket")));
        assert_eq!(shown(&fake, c, &t).await.len(), 2);
        // A workspace's own emoji is a name too.
        assert_eq!(react(&fake, true, c, &t, "party-blob").await["ok"], true);
        assert!(frame(&mut s).await.is_some());
        // The frame before the answer, or never, as asked.
        fake.set_reaction_echo(Echo::First);
        assert_eq!(react(&fake, true, c, &t, "eyes").await["ok"], true);
        assert_eq!(frame(&mut s).await.unwrap()["reaction"], "eyes");
        fake.set_reaction_echo(Echo::Never);
        assert_eq!(react(&fake, false, c, &t, "eyes").await["ok"], true);
        assert!(frame(&mut s).await.is_none(), "no frame");
        // Every write is logged as it came.
        let writes = fake.methods().iter().filter(|m| m.starts_with("reactions.")).count();
        assert_eq!(writes, 7);
    });
}

#[test]
fn reactions_add_and_remove_error_codes() {
    rt().block_on(async {
        let world = World::new(7);
        let (channel, ts) = target(&world);
        let fake = FakeSlack::start(world).await.unwrap();
        let (c, t) = (channel.as_str(), ts.to_string());
        let mut s = socket(&fake).await;
        assert_eq!(error(&react(&fake, true, "C0NOPE", &t, "rocket").await), Some("channel_not_found"));
        assert_eq!(error(&react(&fake, false, "C0NOPE", &t, "rocket").await), Some("channel_not_found"));
        assert_eq!(error(&react(&fake, true, c, "1.000001", "rocket").await), Some("message_not_found"));
        assert_eq!(error(&react(&fake, true, c, "soon", "rocket").await), Some("bad_timestamp"));
        for bad in ["not_an_emoji_anywhere", "bad:name", "rocket::skin-tone-9", ""] {
            assert_eq!(error(&react(&fake, true, c, &t, bad).await), Some("invalid_name"), "{bad}");
        }
        assert_eq!(react(&fake, true, c, &t, "rocket").await["ok"], true);
        assert_eq!(error(&react(&fake, true, c, &t, "rocket").await), Some("already_reacted"));
        assert_eq!(error(&react(&fake, false, c, &t, "tada").await), Some("no_reaction"));
        assert_eq!(react(&fake, false, c, &t, "rocket").await["ok"], true);
        assert_eq!(error(&react(&fake, false, c, &t, "rocket").await), Some("no_reaction"));
        // At most 23 distinct emoji on one message.
        let names = [
            "rocket", "star", "heart", "smile", "sunny", "cloud", "coffee", "pizza", "apple", "banana", "cat", "dog",
            "frog", "whale", "octopus", "snail", "bee", "cactus", "tulip", "rose", "mushroom", "cherries", "grapes",
            "lemon", "peach",
        ];
        let mut answers = Vec::new();
        for name in names {
            answers.push(react(&fake, true, c, &t, name).await);
        }
        let ok = answers.iter().take_while(|a| a["ok"] == true).count();
        assert_eq!(ok, DISTINCT_MAX, "{answers:?}");
        assert_eq!(DISTINCT_MAX, 23);
        assert!(answers[ok..].iter().all(|a| error(a) == Some("too_many_emoji")), "{answers:?}");
        assert_eq!(shown(&fake, c, &t).await.len(), DISTINCT_MAX);
        // A refused write changes nothing and pushes nothing: one frame for each one applied.
        for _ in 0..2 + DISTINCT_MAX {
            assert!(frame(&mut s).await.is_some());
        }
        assert!(frame(&mut s).await.is_none(), "no frame for a refusal");
        // Both obey the queued faults.
        fake.fail_next("reactions.remove", Fault::Api("ratelimited".to_string()));
        assert_eq!(error(&react(&fake, false, c, &t, "star").await), Some("ratelimited"));
        assert_eq!(shown(&fake, c, &t).await.len(), DISTINCT_MAX, "the fault answered instead");
        fake.fail_next("reactions.add", Fault::Api("is_archived".to_string()));
        assert_eq!(error(&react(&fake, true, c, &t, "pear").await), Some("is_archived"));
    });
}
