//! Posts against the in-process fake Slack: where refused, applied and unknown fall, one request
//! per post whatever happens, and nothing of the message, the sign-in or its ids printed or
//! logged.

use super::*;
use crate::governor::{FakeClock, Governor, Limits};
use crate::request::Endpoints;
use slakio_core::model::{ClientMsgId, ConversationId};
use slakio_core::outgoing::{Broadcast, OutgoingText, Typed};
use slakio_core::secret::Credentials;
use slakio_fake::{FakeSlack, Fault};
use slakio_world::World;
use std::sync::Arc;
use std::time::Duration;

const TOKEN: &str = concat!("xo", "xc-POST-TOKEN-RECOGNISABLE");
const COOKIE: &str = concat!("xo", "xd-POST-COOKIE-RECOGNISABLE");
const TEXT: &str = "POST-TEXT-RECOGNISABLE";
const ID: &str = "0f8e2c1a-5b3d-4e6f-9a7b-1c2d3e4f5a6b";

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

struct Run {
    fake: FakeSlack,
    client: Client,
    governor: Arc<Governor>,
    clock: FakeClock,
    channel: ConversationId,
}

impl Run {
    async fn new() -> Self {
        let world = World::new(7);
        let ws = world.snapshot().workspaces[0].id.clone();
        let channel = world.snapshot().conversations.iter().find(|c| c.workspace == ws).unwrap().id.clone();
        let fake = FakeSlack::start(world).await.unwrap();
        let clock = FakeClock::default();
        let limits =
            Limits { write_spacing: Duration::ZERO, post_conversation_spacing: Duration::ZERO, ..Limits::default() };
        let governor = Governor::new(limits, Box::new(clock.clone()), true);
        let endpoints = Endpoints::local(fake.addr()).unwrap();
        let client =
            Client::new(Credentials::new(TOKEN, COOKIE).with_ds("ds-RECOGNISABLE"), endpoints, Arc::clone(&governor));
        client.set_team(ws.as_str());
        Self { fake, client, governor, clock, channel }
    }

    fn post(&self) -> PostCall {
        let text = OutgoingText::from_typed(&Typed::new(TEXT), Broadcast::Plain).unwrap();
        PostCall::new(&self.channel, &text, None, false, ClientMsgId::parse(ID).unwrap()).unwrap()
    }

    /// The posts the fake was sent.
    fn posts(&self) -> usize {
        self.fake.methods().iter().filter(|m| *m == "chat.postMessage").count()
    }

    /// Answer the next post with `answer`.
    fn answer(&self, answer: serde_json::Value) {
        self.fake.fail_next("chat.postMessage", Fault::Answer(answer));
    }
}

fn unknown(o: &PostOutcome) -> bool {
    matches!(o, PostOutcome::Unknown(_))
}

#[test]
fn post_answer_codes_map_to_refused_unknown_pause_and_sign_out() {
    rt().block_on(async {
        let r = Run::new().await;
        let api = |code: &str| SlackError::Api { code: code.into() };
        for code in REFUSED.iter().copied() {
            r.clock.advance(Duration::from_secs(60));
            r.fake.fail_next("chat.postMessage", Fault::Api(code.into()));
            assert_eq!(r.client.post(&r.post()).await, PostOutcome::Refused(api(code)), "{code}");
        }
        for code in [
            "internal_error",
            "fatal_error",
            "request_timeout",
            "service_unavailable",
            "duplicate_message_not_found",
            "thread_not_found",
            "thread_locked",
            "slack_connect_something_new",
            "something_new",
            "no_error_code",
        ] {
            r.clock.advance(Duration::from_secs(60));
            r.fake.fail_next("chat.postMessage", Fault::Api(code.into()));
            assert_eq!(r.client.post(&r.post()).await, PostOutcome::Unknown(api(code)), "{code}");
        }
        r.answer(serde_json::json!({"ok": false}));
        assert_eq!(r.client.post(&r.post()).await, PostOutcome::Unknown(api("no_error_code")));
        assert_eq!(r.posts(), REFUSED.len() + 10 + 1, "one request each");
        // Both rate-limit codes refuse and pause every write.
        for code in ["rate_limited", "ratelimited"] {
            r.fake.fail_next("chat.postMessage", Fault::Api(code.into()));
            let outcome = r.client.post(&r.post()).await;
            assert!(matches!(outcome, PostOutcome::Refused(SlackError::RateLimited { .. })), "{code}: {outcome:?}");
            assert!(r.governor.writes_open(WriteMethod::ReactionsAdd).is_err(), "{code}: paused");
            r.clock.advance(Duration::from_secs(3600));
        }
        // A sign-in code refuses and signs the client out: nothing more is sent.
        r.fake.fail_next("chat.postMessage", Fault::Api("token_expired".into()));
        assert!(matches!(r.client.post(&r.post()).await, PostOutcome::Refused(SlackError::Auth { .. })));
        let sent = r.posts();
        assert!(matches!(r.client.post(&r.post()).await, PostOutcome::Refused(SlackError::Auth { .. })));
        assert_eq!(r.posts(), sent);
    });
}

#[test]
fn ok_without_a_usable_ts_is_applied_unplaced() {
    rt().block_on(async {
        let r = Run::new().await;
        let c = r.channel.as_str();
        for odd in [
            serde_json::json!({"ok": true}),
            serde_json::json!({"ok": true, "channel": c}),
            serde_json::json!({"ok": true, "channel": c, "ts": "soon"}),
            serde_json::json!({"ok": true, "channel": c, "ts": 1_700_000_000}),
            serde_json::json!({"ok": true, "channel": "C-ELSEWHERE", "ts": "1700000000.000100"}),
            serde_json::json!({"ok": true, "ts": "1700000000.000100"}),
        ] {
            r.answer(odd.clone());
            assert_eq!(r.client.post(&r.post()).await, PostOutcome::Applied { ts: None }, "{odd}");
        }
        r.answer(
            serde_json::json!({"ok": true, "channel": c, "ts": "1700000000.000100", "warning": "message_truncated",
            "message": {"client_msg_id": 7}}),
        );
        assert_eq!(r.client.post(&r.post()).await, PostOutcome::Applied { ts: Some(Ts(1_700_000_000_000_100)) });
        r.answer(serde_json::json!({"ok": "yes"}));
        assert!(unknown(&r.client.post(&r.post()).await));
    });
}

#[test]
fn net_off_while_a_post_is_on_the_wire_is_unknown() {
    rt().block_on(async {
        let r = Run::new().await;
        r.fake.fail_next("chat.postMessage", Fault::Hang);
        let call = r.post();
        let stop = async {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
            while r.posts() == 0 && tokio::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            r.governor.stop();
        };
        let (outcome, ()) = tokio::join!(r.client.post(&call), stop);
        assert_eq!(
            outcome,
            PostOutcome::Unknown(SlackError::Offline { why: "the network was switched off while sending" })
        );
        assert_eq!(r.posts(), 1);
        // Off: refused before anything is sent.
        assert!(matches!(r.client.post(&call).await, PostOutcome::Refused(SlackError::Offline { .. })));
        assert_eq!(r.posts(), 1);
    });
}

#[test]
fn one_post_is_one_request_after_timeout_429_5xx_malformed_and_a_clock_advance() {
    rt().block_on(async {
        let r = Run::new().await;
        let faults = [
            Fault::Status { status: 429, retry_after: Some("5".into()) },
            Fault::Status { status: 503, retry_after: None },
            Fault::Status { status: 500, retry_after: Some("1".into()) },
            Fault::Malformed,
            Fault::Api("internal_error".into()),
            Fault::Api("something_new".into()),
            Fault::Answer(serde_json::json!({"ok": true})),
        ];
        for (n, fault) in faults.into_iter().enumerate() {
            r.fake.fail_next("chat.postMessage", fault.clone());
            let outcome = r.client.post(&r.post()).await;
            assert!(!matches!(outcome, PostOutcome::Applied { ts: Some(_) }), "{fault:?}: {outcome:?}");
            assert_eq!(r.posts(), n + 1, "{fault:?}: one request");
            r.clock.advance(Duration::from_secs(3600));
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert_eq!(r.posts(), n + 1, "{fault:?}: never again on its own");
        }
        // A 429 pauses every write: the next post and reaction are refused unsent.
        r.fake.fail_next("chat.postMessage", Fault::Status { status: 429, retry_after: Some("5".into()) });
        r.client.post(&r.post()).await;
        let sent = r.fake.log().len();
        assert!(matches!(r.client.post(&r.post()).await, PostOutcome::Refused(SlackError::RateLimited { .. })));
        assert_eq!(r.fake.log().len(), sent, "nothing sent while paused");
        // A timeout (an answer that never comes, cut off): unknown, sent once.
        r.clock.advance(Duration::from_secs(5));
        r.fake.fail_next("chat.postMessage", Fault::Hang);
        let before = r.posts();
        let stop = async {
            while r.posts() == before {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            r.governor.stop();
        };
        let call = r.post();
        let (outcome, ()) =
            tokio::time::timeout(Duration::from_secs(10), async { tokio::join!(r.client.post(&call), stop) })
                .await
                .unwrap();
        assert!(unknown(&outcome), "{outcome:?}");
        assert!(r.governor.switch(true));
        r.clock.advance(Duration::from_secs(3600));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(r.posts(), before + 1);
    });
}

#[test]
fn a_post_never_logs_its_text_token_cookie_or_ids() {
    rt().block_on(async {
        let dir = std::env::temp_dir().join(format!("slakio-post-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut r = Run::new().await;
        let diag = slakio_core::diag::Diag::to(dir.join("pictures.log"));
        r.client = r.client.with_diag(diag.clone());
        let errors = slakio_core::fault::ErrorLog::new(Some(dir.join("errors.log")));
        let mut printed = Vec::new();
        let c = r.channel.as_str().to_string();
        let faults = [
            Some(Fault::Answer(serde_json::json!({"ok": true, "channel": c, "ts": "1700000000.000100"}))),
            Some(Fault::Api("not_in_channel".into())),
            Some(Fault::Api("something_new".into())),
            Some(Fault::Status { status: 503, retry_after: None }),
            Some(Fault::Status { status: 429, retry_after: Some("1".into()) }),
            Some(Fault::Malformed),
            Some(Fault::Api("invalid_auth".into())),
        ];
        for fault in faults {
            r.clock.advance(Duration::from_secs(600));
            if let Some(f) = fault {
                r.fake.fail_next("chat.postMessage", f);
            }
            let call = r.post();
            let outcome = r.client.post(&call).await;
            printed.push(format!("{call:?} {outcome:?} {:?}", call.client()));
            if let PostOutcome::Refused(e) | PostOutcome::Unknown(e) = &outcome {
                errors.record("post", &slakio_core::fault::Fault::other(format!("chat.postMessage: {}", e.detail())));
                printed.push(e.detail());
            }
        }
        diag.flush();
        // The fake did get them, where they belong.
        assert!(r.fake.log().iter().all(|l| l.body.contains(TOKEN) && l.body.contains(TEXT) && l.body.contains(ID)));
        let errors = std::fs::read_to_string(dir.join("errors.log")).unwrap_or_default();
        let diag = std::fs::read_to_string(dir.join("pictures.log")).unwrap_or_default();
        assert!(errors.contains("chat.postMessage"), "{errors}");
        for (what, text) in
            [("error log", errors.as_str()), ("diagnostics", diag.as_str()), ("prints", &printed.join("\n"))]
        {
            for secret in [TOKEN, COOKIE, "ds-RECOGNISABLE", TEXT, ID, c.as_str(), "1700000000", "000100"] {
                assert!(!text.contains(secret), "{what} holds {secret}: {text}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn a_post_reaches_the_fake_once_with_the_escaped_text_and_parse_none() {
    rt().block_on(async {
        let r = Run::new().await;
        let text = OutgoingText::from_typed(&Typed::new("a <b> & @here <!channel>"), Broadcast::Plain).unwrap();
        let call = PostCall::new(&r.channel, &text, None, false, ClientMsgId::parse(ID).unwrap()).unwrap();
        let outcome = r.client.post(&call).await;
        assert!(matches!(outcome, PostOutcome::Applied { ts: Some(_) }), "{outcome:?}");
        assert_eq!(r.posts(), 1);
        let sent = r.fake.log().into_iter().find(|l| l.method() == "chat.postMessage").unwrap();
        let fields = sent.fields();
        let names: Vec<&str> = fields.iter().map(|(k, _)| *k).collect();
        assert_eq!(names, ["token", "channel", "text", "parse", "client_msg_id", "_x_sonic", "_x_app_name"]);
        let get = |k: &str| fields.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        // Form-encoded: `a &lt;b&gt; &amp; @here &lt;!channel&gt;`.
        assert_eq!(get("text").as_deref(), Some("a+%26lt%3Bb%26gt%3B+%26amp%3B+%40here+%26lt%3B%21channel%26gt%3B"));
        assert_eq!(get("parse").as_deref(), Some("none"));
        assert_eq!(get("client_msg_id").as_deref(), Some(ID));
        assert!(r.fake.broadcasts().is_empty(), "nothing typed notified anyone");
        assert!(r.fake.post_extra_fields().is_empty());
        let (_, stored) = r.fake.posts().pop().unwrap();
        assert_eq!(stored["client_msg_id"], ID);
    });
}

/// A reaction of `name` on a message of the fake's `channel` (its time does not matter here).
fn reaction(channel: &ConversationId, name: &str) -> crate::request::WriteCall {
    crate::request::WriteCall::react(
        channel,
        slakio_core::model::Ts(1),
        &slakio_core::emoji_name::EmojiName::parse(name).unwrap(),
    )
}

/// Send post `call` while the answer is held back past the transport's timeout: the time runs on
/// by hand once the fake has the request (`sent` says when).
async fn timed_out<T>(send: impl std::future::Future<Output = T>, sent: impl Fn() -> bool) -> T {
    let late = async {
        while !sent() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::pause();
        tokio::time::advance(crate::http::TIMEOUT + Duration::from_secs(1)).await;
    };
    let (outcome, ()) = tokio::join!(send, late);
    tokio::time::resume();
    outcome
}

/// A write that never left this machine is refused, whatever it is (a post or a reaction): an
/// address the wire never reaches, or a server that cannot be connected to. One whose request
/// left and whose answer was cut off, or came too late, stays unknown.
#[test]
fn pre_connect_failures_are_refused_by_kind_and_a_cut_off_answer_stays_unknown() {
    use crate::client::WriteOutcome;
    rt().block_on(async {
        let r = Run::new().await;
        let team = r.client.team().unwrap();
        // A "server on this machine" that is not on it, and a port nothing listens on.
        let mut far = Endpoints::local(r.fake.addr()).unwrap();
        far.server = crate::request::Server::Local("192.0.2.1:9".parse().unwrap());
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        for (endpoints, why) in [
            (far, "only a server on this machine can be reached"),
            (Endpoints::local(closed).unwrap(), "could not connect"),
        ] {
            let client = Client::new(Credentials::new(TOKEN, COOKIE), endpoints, Arc::clone(&r.governor));
            client.set_team(&team);
            let posted = client.post(&r.post()).await;
            assert!(matches!(&posted, PostOutcome::Refused(e) if e.detail() == why), "{why}: {posted:?}");
            let reacted = client.write(&reaction(&r.channel, "eyes")).await;
            assert!(matches!(&reacted, WriteOutcome::Refused(e) if e.detail() == why), "{why}: {reacted:?}");
        }
        assert!(r.fake.log().is_empty(), "nothing reached the fake");
        // The answer cut off part way: unknown.
        let cut = Fault::Raw {
            status: 200,
            headers: vec![("content-length".into(), "64".into())],
            body: b"{\"ok\":tr".to_vec(),
        };
        r.fake.fail_next("chat.postMessage", cut.clone());
        let posted = r.client.post(&r.post()).await;
        assert!(matches!(&posted, PostOutcome::Unknown(SlackError::Network { .. })), "{posted:?}");
        r.fake.fail_next("reactions.add", cut);
        let reacted = r.client.write(&reaction(&r.channel, "eyes")).await;
        assert!(matches!(&reacted, WriteOutcome::Unknown(SlackError::Network { .. })), "{reacted:?}");
        // No answer within the timeout: unknown.
        let late = || Fault::Late(crate::http::TIMEOUT * 4);
        let timeout = SlackError::Network { detail: "timed out".to_string() };
        r.fake.fail_next("chat.postMessage", late());
        let call = r.post();
        let posted = timed_out(r.client.post(&call), || r.posts() == 2).await;
        assert_eq!(posted, PostOutcome::Unknown(timeout.clone()));
        r.fake.fail_next("reactions.add", late());
        let react = reaction(&r.channel, "eyes");
        let reacted = timed_out(r.client.write(&react), || {
            r.fake.methods().iter().filter(|m| *m == "reactions.add").count() == 2
        })
        .await;
        assert_eq!(reacted, WriteOutcome::Unknown(timeout));
        assert_eq!(r.posts(), 2, "each sent once");
    });
}
