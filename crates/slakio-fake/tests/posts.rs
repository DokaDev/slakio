//! The fake's post over its own wire (plain requests and a plain socket, no client): what it
//! checks, what it keeps, what it answers and what it pushes.

use serde_json::{Value, json};
use slakio_core::model::{ConversationId, Ts};
use slakio_fake::{Broadcast, Echo, FakeSlack, Fault, posts::TEXT_MAX};
use slakio_world::World;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const UUID: &str = "0f8e7d6c-5b4a-4392-8170-a1b2c3d4e5f6";

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

/// The served workspace's conversations with messages, and the user's id.
fn conversations(world: &World) -> (Vec<ConversationId>, String) {
    let ws = &world.snapshot().workspaces[0].id;
    let list = world
        .snapshot()
        .conversations
        .iter()
        .filter(|c| &c.workspace == ws && world.message_count(&c.id) > 2)
        .map(|c| c.id.clone())
        .collect();
    (list, world.me(ws).unwrap().as_str().to_string())
}

/// A message of `c` without a thread (to start one under).
fn plain_root(world: &World, c: &ConversationId) -> Ts {
    (0..world.message_count(c))
        .rev()
        .filter_map(|i| world.message(c, i))
        .find(|m| m.thread.is_none() && m.system.is_none())
        .expect("a message without a thread")
        .ts
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Send `method` with form `fields` to the fake: the open connection.
async fn send(fake: &FakeSlack, method: &str, fields: &[(&str, &str)]) -> TcpStream {
    let body: Vec<String> = fields.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect();
    let body = format!("token=xo-TEST&{}&_x_sonic=true&_x_app_name=client", body.join("&"));
    let mut s = TcpStream::connect(fake.addr()).await.unwrap();
    let head = format!(
        "POST /api/{method}?_x_num_retries=0 HTTP/1.1\r\nhost: x\r\ncontent-type: application/x-www-form-urlencoded\r\ncontent-length: {}\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes()).await.unwrap();
    s.write_all(body.as_bytes()).await.unwrap();
    s
}

/// The whole answer to `method` as text (head and body).
async fn raw(fake: &FakeSlack, method: &str, fields: &[(&str, &str)]) -> String {
    let mut s = send(fake, method, fields).await;
    let mut got = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), s.read_to_end(&mut got)).await.unwrap().unwrap();
    String::from_utf8(got).unwrap()
}

/// POST `method` with form `fields`: its JSON answer.
async fn post(fake: &FakeSlack, method: &str, fields: &[(&str, &str)]) -> Value {
    let text = raw(fake, method, fields).await;
    serde_json::from_str(text.split_once("\r\n\r\n").unwrap().1).unwrap()
}

async fn chat(fake: &FakeSlack, fields: &[(&str, &str)]) -> Value {
    post(fake, "chat.postMessage", fields).await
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
            126 => usize::from(s.read_u16().await.unwrap()),
            127 => usize::try_from(s.read_u64().await.unwrap()).unwrap(),
            n => usize::from(n),
        };
        let mut payload = vec![0u8; len];
        s.read_exact(&mut payload).await.unwrap();
        serde_json::from_slice(&payload).unwrap()
    };
    tokio::time::timeout(Duration::from_millis(500), read).await.ok()
}

async fn history(fake: &FakeSlack, channel: &str, limit: &str) -> Value {
    post(fake, "conversations.history", &[("channel", channel), ("limit", limit)]).await
}

async fn replies(fake: &FakeSlack, channel: &str, ts: &str) -> Vec<Value> {
    let answer = post(fake, "conversations.replies", &[("channel", channel), ("ts", ts), ("limit", "1000")]).await;
    assert_eq!(answer["ok"], true, "{answer}");
    answer["messages"].as_array().unwrap().clone()
}

fn found<'a>(list: &'a Value, ts: &str) -> &'a Value {
    list["messages"].as_array().unwrap().iter().find(|m| m["ts"] == ts).expect("listed")
}

#[test]
fn chat_post_message_applies_answers_and_pushes_the_message_frame() {
    rt().block_on(async {
        let world = World::new(7);
        let (list, me) = conversations(&world);
        let channel = list[0].clone();
        let root = plain_root(&world, &channel);
        let newest = world.message(&channel, world.message_count(&channel) - 1).unwrap().ts;
        let fake = FakeSlack::start(world).await.unwrap();
        let (c, r) = (channel.as_str(), root.to_string());
        let mut s = socket(&fake).await;

        // A top-level post: kept, answered with the stored message, pushed.
        let answer = chat(&fake, &[("channel", c), ("text", "hello there"), ("client_msg_id", UUID)]).await;
        assert_eq!(answer["ok"], true, "{answer}");
        let ts = answer["ts"].as_str().unwrap().to_string();
        assert!(ts.parse::<f64>().unwrap() > newest.to_string().parse::<f64>().unwrap());
        assert_eq!(answer["channel"], c);
        let m = &answer["message"];
        assert_eq!((m["type"].as_str(), m["user"].as_str()), (Some("message"), Some(me.as_str())));
        assert_eq!((m["text"].as_str(), m["client_msg_id"].as_str()), (Some("hello there"), Some(UUID)));
        assert_eq!(m["ts"], ts.as_str());
        assert!(m["team"].is_string() && answer.get("fake_unknown_field").is_some());
        let pushed = frame(&mut s).await.expect("the message frame");
        assert_eq!((pushed["type"].as_str(), pushed["channel"].as_str()), (Some("message"), Some(c)));
        assert_eq!((pushed["ts"].as_str(), pushed["client_msg_id"].as_str()), (Some(ts.as_str()), Some(UUID)));
        // A later history read lists it first, with its client id.
        let h = history(&fake, c, "5").await;
        assert_eq!(h["messages"][0]["ts"], ts.as_str());
        assert_eq!(h["messages"][0]["client_msg_id"], UUID);
        assert_eq!(h["messages"].as_array().unwrap().len(), 5);

        threads(&fake, &mut s, c, &r, &ts).await;
        controls(&fake, &mut s, c, &me).await;
    });
}

/// A reply, a broadcast and a reply under a post: each kept where the reads look for it.
async fn threads(fake: &FakeSlack, s: &mut TcpStream, c: &str, r: &str, ts: &str) {
    // A reply: in its thread, the root counting it, not in the history.
    let before = replies(fake, c, r).await.len();
    let reply = chat(fake, &[("channel", c), ("text", "a reply"), ("thread_ts", r)]).await;
    assert_eq!(reply["ok"], true, "{reply}");
    let reply_ts = reply["ts"].as_str().unwrap().to_string();
    assert_eq!(reply["message"]["thread_ts"], r);
    let pushed = frame(s).await.unwrap();
    assert_eq!((pushed["ts"].as_str(), pushed["thread_ts"].as_str()), (Some(reply_ts.as_str()), Some(r)));
    let changed = frame(s).await.expect("the root's change");
    assert_eq!(changed["subtype"], "message_replied");
    assert_eq!(changed["message"]["ts"], r);
    assert_eq!(changed["message"]["reply_count"], 1);
    assert_eq!(changed["message"]["latest_reply"], reply_ts.as_str());
    let thread = replies(fake, c, r).await;
    assert_eq!(thread.len(), before + 1);
    assert_eq!((thread[0]["ts"].as_str(), thread[0]["reply_count"].as_u64()), (Some(r), Some(1)));
    assert_eq!(thread.last().unwrap()["ts"], reply_ts.as_str());
    let h = history(fake, c, "1000").await;
    assert_eq!(found(&h, r)["reply_count"], 1);
    assert!(h["messages"].as_array().unwrap().iter().all(|m| m["ts"] != reply_ts.as_str()));

    // A broadcast: in the thread and in the history, marked so.
    let b = chat(fake, &[("channel", c), ("text", "to all"), ("thread_ts", r), ("reply_broadcast", "true")]).await;
    assert_eq!(b["message"]["subtype"], "thread_broadcast", "{b}");
    let b_ts = b["ts"].as_str().unwrap().to_string();
    let pushed = frame(s).await.unwrap();
    assert_eq!((pushed["subtype"].as_str(), pushed["root"]["ts"].as_str()), (Some("thread_broadcast"), Some(r)));
    assert_eq!(frame(s).await.unwrap()["message"]["reply_count"], 2);
    let h = history(fake, c, "1000").await;
    assert_eq!(
        (h["messages"][0]["ts"].as_str(), h["messages"][0]["subtype"].as_str()),
        (Some(b_ts.as_str()), Some("thread_broadcast"))
    );
    assert_eq!(found(&h, r)["reply_count"], 2);
    assert_eq!(replies(fake, c, r).await.last().unwrap()["ts"], b_ts.as_str());

    // A reply under a post: the post's own thread.
    let under = chat(fake, &[("channel", c), ("text", "under it"), ("thread_ts", ts)]).await;
    assert_eq!(under["ok"], true, "{under}");
    let thread = replies(fake, c, ts).await;
    assert_eq!(thread.len(), 2);
    assert_eq!((thread[0]["reply_count"].as_u64(), thread[1]["text"].as_str()), (Some(1), Some("under it")));
    assert!(frame(s).await.is_some() && frame(s).await.is_some());
}

/// The echo, the filled messages and the clock set apart.
async fn controls(fake: &FakeSlack, s: &mut TcpStream, c: &str, me: &str) {
    // The frame before the answer, or never, as asked.
    fake.set_post_echo(Echo::First);
    assert_eq!(chat(fake, &[("channel", c), ("text", "first")]).await["ok"], true);
    assert_eq!(frame(s).await.unwrap()["text"], "first");
    fake.set_post_echo(Echo::Never);
    assert_eq!(chat(fake, &[("channel", c), ("text", "never")]).await["ok"], true);
    assert!(frame(s).await.is_none(), "no frame");

    // Filled messages come after the newest, by someone else, and page.
    let filled = fake.fill(c, 3);
    let h = history(fake, c, "2").await;
    assert_eq!(h["has_more"], true);
    assert_eq!(h["messages"][0]["ts"], filled[2].as_str());
    assert_eq!(h["messages"][0]["text"], "filler 3");
    assert_ne!(h["messages"][0]["user"], me);
    let older = post(fake, "conversations.history", &[("channel", c), ("limit", "2"), ("latest", &filled[1])]).await;
    assert_eq!(older["messages"][0]["ts"], filled[0].as_str());

    // The clock set apart: a post a day ahead.
    fake.set_post_clock_offset(86_400);
    let ahead = chat(fake, &[("channel", c), ("text", "ahead")]).await;
    let secs: u64 = ahead["ts"].as_str().unwrap().split('.').next().unwrap().parse().unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    assert!(secs >= now + 86_000, "{secs} {now}");

    // Every post is logged as it came.
    assert_eq!(fake.methods().iter().filter(|m| *m == "chat.postMessage").count(), 7);
    assert_eq!(fake.posts().len(), 10);
}

#[test]
fn chat_post_message_error_codes_and_unknown_fields_are_refused_and_recorded() {
    rt().block_on(async {
        let world = World::new(7);
        let (list, _) = conversations(&world);
        let root = plain_root(&world, &list[0]);
        let fake = FakeSlack::start(world).await.unwrap();
        let (c, r) = (list[0].as_str(), root.to_string());
        let mut s = socket(&fake).await;
        let extra = [
            "link_names",
            "blocks",
            "as_user",
            "unfurl_links",
            "unfurl_media",
            "mrkdwn",
            "attachments",
            "username",
            "icon_emoji",
            "icon_url",
        ];
        for name in extra {
            let answer = chat(&fake, &[("channel", c), ("text", "x"), (name, "true")]).await;
            assert_eq!(error(&answer), Some("invalid_arguments"), "{name}");
        }
        assert_eq!(fake.post_extra_fields(), extra);
        assert_eq!(error(&chat(&fake, &[("channel", "C0NOPE"), ("text", "x")]).await), Some("channel_not_found"));
        fake.set_not_member(list[1].as_str());
        fake.set_archived(list[2].as_str());
        fake.set_restricted(list[3].as_str());
        for (i, code) in [(1, "not_in_channel"), (2, "is_archived"), (3, "restricted_action")] {
            assert_eq!(error(&chat(&fake, &[("channel", list[i].as_str()), ("text", "x")]).await), Some(code));
        }
        assert_eq!(error(&chat(&fake, &[("channel", c)]).await), Some("no_text"));
        assert_eq!(error(&chat(&fake, &[("channel", c), ("text", "  \n ")]).await), Some("no_text"));
        let refused: [&[(&str, &str)]; 8] = [
            &[("thread_ts", "1.000001")],
            &[("thread_ts", "soon")],
            &[("thread_ts", "")],
            &[("thread_ts", &r), ("reply_broadcast", "1")],
            &[("reply_broadcast", "true")],
            &[("client_msg_id", "0F8E7D6C-5B4A-4392-8170-A1B2C3D4E5F6")],
            &[("client_msg_id", "0f8e7d6c5b4a43928170a1b2c3d4e5f6")],
            &[("client_msg_id", "")],
        ];
        for fields in refused {
            let mut all = vec![("channel", c), ("text", "x")];
            all.extend_from_slice(fields);
            assert_eq!(error(&chat(&fake, &all).await), Some("invalid_arguments"), "{fields:?}");
        }
        // A refusal keeps nothing and pushes nothing.
        assert!(fake.posts().is_empty());
        assert!(frame(&mut s).await.is_none(), "no frame for a refusal");

        // Too long: cut, kept, answered ok with a warning (never `msg_too_long`).
        let long = "a".repeat(TEXT_MAX + 1);
        let answer = chat(&fake, &[("channel", c), ("text", &long), ("parse", "none")]).await;
        assert_eq!((answer["ok"].as_bool(), answer["warning"].as_str()), (Some(true), Some("message_truncated")));
        assert_eq!(answer["message"]["text"].as_str().unwrap().len(), TEXT_MAX);
        let exact = chat(&fake, &[("channel", c), ("text", &long[1..])]).await;
        assert_eq!((exact["ok"].as_bool(), exact.get("warning")), (Some(true), None));

        // The queued faults answer instead, and keep nothing.
        fake.fail_next("chat.postMessage", Fault::Api("ratelimited".to_string()));
        assert_eq!(error(&chat(&fake, &[("channel", c), ("text", "x")]).await), Some("ratelimited"));
        let status = Fault::Status { status: 429, retry_after: Some("3".to_string()) };
        fake.fail_next("chat.postMessage", status);
        let text = raw(&fake, "chat.postMessage", &[("channel", c), ("text", "x")]).await;
        assert!(text.starts_with("HTTP/1.1 429") && text.contains("retry-after: 3"), "{text}");
        fake.fail_next("chat.postMessage", Fault::Answer(json!({"ok": true})));
        assert_eq!(chat(&fake, &[("channel", c), ("text", "x")]).await, json!({"ok": true}));
        fake.fail_next("chat.postMessage", Fault::Malformed);
        let text = raw(&fake, "chat.postMessage", &[("channel", c), ("text", "x")]).await;
        assert!(text.ends_with("{\"ok\": tr"));
        assert_eq!(fake.posts().len(), 2);
    });
}

#[test]
fn no_bare_broadcast_word_is_a_broadcast_with_parse_none() {
    rt().block_on(async {
        let world = World::new(7);
        let (list, _) = conversations(&world);
        let fake = FakeSlack::start(world).await.unwrap();
        let c = list[0].as_str();
        // Each text, and the word it broadcasts when parsed the worst way.
        let table = [
            ("@here", Some("here")),
            ("ping @Channel now", Some("channel")),
            ("(@everyone)", Some("everyone")),
            ("&lt;!channel&gt;", None),
            ("name@channel", None),
        ];
        for (text, _) in table {
            let answer = chat(&fake, &[("channel", c), ("text", text), ("parse", "none")]).await;
            assert_eq!(answer["message"]["text"], text, "kept as sent");
        }
        assert_eq!(fake.broadcasts(), [], "parse=none: no bare word broadcasts");
        let link = chat(&fake, &[("channel", c), ("text", "see https://example.com/x"), ("parse", "none")]).await;
        assert_eq!(link["message"]["text"], "see https://example.com/x", "parse=none: no link made");

        for (text, word) in table {
            let before = fake.broadcasts().len();
            let answer = chat(&fake, &[("channel", c), ("text", text)]).await;
            assert_eq!(answer["ok"], true);
            let want: Vec<Broadcast> = word.iter().map(|w| broadcast(c, w, false)).collect();
            assert_eq!(fake.broadcasts()[before..], want, "{text}");
            if let Some(w) = word {
                assert!(answer["message"]["text"].as_str().unwrap().contains(&format!("<!{w}>")), "{answer}");
            }
        }
        let link = chat(&fake, &[("channel", c), ("text", "see https://example.com/x")]).await;
        assert_eq!(link["message"]["text"], "see <https://example.com/x>", "parsed: a link made");

        // Slack's own token is a broadcast whatever parse says, told apart from a bare word.
        for parse in [Some("none"), None] {
            let before = fake.broadcasts().len();
            let mut fields = vec![("channel", c), ("text", "<!channel> and <!here|here>")];
            fields.extend(parse.map(|p| ("parse", p)));
            assert_eq!(chat(&fake, &fields).await["ok"], true);
            assert_eq!(fake.broadcasts()[before..], [broadcast(c, "channel", true), broadcast(c, "here", true)]);
        }
    });
}

fn broadcast(c: &str, word: &str, token: bool) -> Broadcast {
    Broadcast { conversation: c.to_string(), word: word.to_string(), token }
}

#[test]
fn chat_post_message_applied_then_hang_keeps_the_post_and_never_answers() {
    rt().block_on(async {
        let world = World::new(7);
        let (list, _) = conversations(&world);
        let fake = FakeSlack::start(world).await.unwrap();
        let c = list[0].as_str();
        let mut s = socket(&fake).await;
        // Refused but the answer lost: plain `Hang`, nothing kept.
        fake.fail_next("chat.postMessage", Fault::Hang);
        let mut lost =
            send(&fake, "chat.postMessage", &[("channel", c), ("text", "lost"), ("client_msg_id", UUID)]).await;
        let mut byte = [0u8; 1];
        assert!(tokio::time::timeout(Duration::from_millis(300), lost.read(&mut byte)).await.is_err(), "no answer");
        drop(lost);
        assert!(fake.posts().is_empty());
        assert!(frame(&mut s).await.is_none());
        // Applied but the answer lost: kept, pushed, never answered.
        fake.fail_next("chat.postMessage", Fault::AppliedThenHang);
        let mut hung =
            send(&fake, "chat.postMessage", &[("channel", c), ("text", "kept"), ("client_msg_id", UUID)]).await;
        assert!(tokio::time::timeout(Duration::from_millis(300), hung.read(&mut byte)).await.is_err(), "no answer");
        let pushed = frame(&mut s).await.expect("the frame is pushed");
        assert_eq!((pushed["text"].as_str(), pushed["client_msg_id"].as_str()), (Some("kept"), Some(UUID)));
        let posts = fake.posts();
        assert_eq!(posts.len(), 1);
        assert_eq!((posts[0].0.as_str(), posts[0].1["client_msg_id"].as_str()), (c, Some(UUID)));
        let h = history(&fake, c, "3").await;
        assert_eq!(
            (h["messages"][0]["text"].as_str(), h["messages"][0]["client_msg_id"].as_str()),
            (Some("kept"), Some(UUID))
        );
        drop(hung);
        for _ in 0..100 {
            if fake.hangs_closed() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(fake.hangs_closed(), 2);
        assert_eq!(fake.methods().iter().filter(|m| *m == "chat.postMessage").count(), 2);
    });
}

/// One `conversations.history` page of `c` (at most 100), with `fields` too.
async fn history_page(fake: &FakeSlack, c: &str, fields: &[(&str, &str)]) -> Value {
    let mut all = vec![("channel", c), ("limit", "100")];
    all.extend_from_slice(fields);
    post(fake, "conversations.history", &all).await
}

/// The times of `page`'s messages, in its order.
fn times(page: &Value) -> Vec<String> {
    page["messages"].as_array().unwrap().iter().map(|m| m["ts"].as_str().unwrap().to_string()).collect()
}

/// The cursor of the page after `page` (empty: none).
fn next_cursor(page: &Value) -> String {
    page["response_metadata"]["next_cursor"].as_str().unwrap_or_default().to_string()
}

/// A message time as (seconds, microseconds), for ordering.
fn instant(ts: &str) -> (u64, u64) {
    let (s, m) = ts.split_once('.').unwrap();
    (s.parse().unwrap(), m.parse().unwrap())
}

/// One `conversations.history` page after another, by the cursor each names, as Slack pages it:
/// newest first, each page older than the one before, the kept messages first (they are the
/// newest), `has_more` and the next cursor until the last; within `oldest` too.
#[test]
fn history_pages_by_cursor_newest_first_and_says_has_more() {
    rt().block_on(async {
        let world = World::new(7);
        let c = conversations(&world).0[0].clone();
        let in_world = world.message_count(&c);
        let fake = FakeSlack::start(world).await.unwrap();
        let filled = fake.fill(c.as_str(), 150);
        // The first page: the newest hundred, all kept, newest first.
        let first = history_page(&fake, c.as_str(), &[]).await;
        assert_eq!(first["ok"], true, "{first}");
        assert_eq!(times(&first), filled.iter().rev().take(100).cloned().collect::<Vec<_>>());
        assert_eq!((first["has_more"].as_bool(), next_cursor(&first).is_empty()), (Some(true), false));
        // Page after page to the start: each older, every message once.
        let (mut seen, mut cursor, mut pages) = (times(&first), next_cursor(&first), 1);
        while !cursor.is_empty() {
            let page = history_page(&fake, c.as_str(), &[("cursor", &cursor)]).await;
            assert!(!times(&page).is_empty() && times(&page).len() <= 100, "{page}");
            assert_eq!(page["has_more"].as_bool(), Some(!next_cursor(&page).is_empty()), "{page}");
            seen.extend(times(&page));
            (cursor, pages) = (next_cursor(&page), pages + 1);
        }
        assert_eq!(seen.len(), 150 + in_world, "every message");
        assert!(seen.windows(2).all(|w| instant(&w[0]) > instant(&w[1])), "newest first, none twice");
        assert_eq!(pages, (150 + in_world).div_ceil(100));
        // Within `oldest` (inclusive): from the hundredth kept on, one page, nothing more.
        let bounded = history_page(&fake, c.as_str(), &[("oldest", &filled[99]), ("inclusive", "true")]).await;
        assert_eq!(times(&bounded), filled[99..].iter().rev().cloned().collect::<Vec<_>>());
        assert_eq!((bounded["has_more"].as_bool(), next_cursor(&bounded)), (Some(false), String::new()));
        // A cursor this fake never gave is refused.
        let bad = history_page(&fake, c.as_str(), &[("cursor", "bm90LW91cnM=")]).await;
        assert_eq!(error(&bad), Some("invalid_cursor"), "{bad}");
    });
}
