//! Writes against the in-process fake Slack: where the line between refused and unknown falls,
//! one request per write whatever happens, and nothing secret printed or logged.

use super::*;
use crate::governor::{FakeClock, Governor, Limits, WRITES_LOCKED, WRITES_OFF};
use crate::request::Endpoints;
use slakio_core::emoji_name::EmojiName;
use slakio_core::model::{ConversationId, Ts};
use slakio_core::secret::Credentials;
use slakio_fake::{FakeSlack, Fault};
use slakio_world::World;
use std::sync::Arc;
use std::time::Duration;

/// Synthetic credentials one can recognise (spelled in parts so no file holds a token-shaped
/// string).
const TOKEN: &str = concat!("xo", "xc-WRITE-TOKEN-RECOGNISABLE");
const COOKIE: &str = concat!("xo", "xd-WRITE-COOKIE-RECOGNISABLE");

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

struct Run {
    fake: FakeSlack,
    client: Client,
    governor: Arc<Governor>,
    clock: FakeClock,
    /// A message of the fake's workspace without reactions.
    channel: ConversationId,
    ts: Ts,
}

impl Run {
    async fn new() -> Self {
        Self::signed_in(true).await
    }

    async fn signed_in(team: bool) -> Self {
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
        let endpoints = Endpoints::local(fake.addr()).unwrap();
        let client =
            Client::new(Credentials::new(TOKEN, COOKIE).with_ds("ds-RECOGNISABLE"), endpoints, Arc::clone(&governor));
        if team {
            client.set_team(ws.as_str());
        }
        Self { fake, client, governor, clock, channel, ts }
    }

    fn react(&self, name: &str) -> WriteCall {
        WriteCall::react(&self.channel, self.ts, &EmojiName::parse(name).unwrap())
    }

    fn unreact(&self, name: &str) -> WriteCall {
        WriteCall::unreact(&self.channel, self.ts, &EmojiName::parse(name).unwrap())
    }

    /// The writes the fake was sent.
    fn writes(&self) -> usize {
        self.fake.methods().iter().filter(|m| m.starts_with("reactions.")).count()
    }
}

fn refused(o: &WriteOutcome) -> bool {
    matches!(o, WriteOutcome::Refused(_))
}

fn unknown(o: &WriteOutcome) -> bool {
    matches!(o, WriteOutcome::Unknown(_))
}

#[test]
fn outcome_is_refused_before_send_and_unknown_after_send_starts() {
    rt().block_on(async {
        // Before anything is sent: refused, and the fake heard nothing.
        let r = Run::signed_in(false).await;
        assert!(matches!(r.client.write(&r.react("rocket")).await, WriteOutcome::Refused(SlackError::Offline { .. })));
        let r = Run::new().await;
        r.governor.lock_writes();
        assert_eq!(r.client.write(&r.react("rocket")).await, WriteOutcome::Refused(WRITES_LOCKED));
        let r2 = Run::new().await;
        r2.governor.stop();
        assert!(matches!(
            r2.client.write(&r2.react("rocket")).await,
            WriteOutcome::Refused(SlackError::Offline { .. })
        ));
        let r3 = Run::new().await;
        r3.client.sign_out();
        assert!(matches!(r3.client.write(&r3.react("rocket")).await, WriteOutcome::Refused(SlackError::Auth { .. })));
        assert_eq!((r.fake.log().len(), r2.fake.log().len(), r3.fake.log().len()), (0, 0, 0));
        // Sent: what the answer says, and unknown when it says nothing.
        let r = Run::new().await;
        assert_eq!(r.client.write(&r.react("rocket")).await, WriteOutcome::Applied);
        assert_eq!(r.client.write(&r.unreact("rocket")).await, WriteOutcome::Applied);
        let code = |c: &str| WriteOutcome::Refused(SlackError::Api { code: c.to_string() });
        assert_eq!(r.client.write(&r.unreact("rocket")).await, code("no_reaction"), "mapped by the backend, not here");
        r.client.write(&r.react("rocket")).await;
        assert_eq!(r.client.write(&r.react("rocket")).await, code("already_reacted"));
        r.fake.fail_next("reactions.add", Fault::Status { status: 503, retry_after: None });
        assert!(unknown(&r.client.write(&r.react("eyes")).await));
        r.fake.fail_next("reactions.add", Fault::Malformed);
        assert!(unknown(&r.client.write(&r.react("eyes")).await));
        r.fake.fail_next("reactions.add", Fault::Answer(serde_json::json!({"error": "x"})));
        assert!(unknown(&r.client.write(&r.react("eyes")).await), "no `ok`: not Slack's answer");
        let reset = Fault::Raw {
            status: 200,
            headers: vec![("content-length".into(), "100".into())],
            body: b"{\"ok\"".to_vec(),
        };
        r.fake.fail_next("reactions.add", reset);
        assert!(unknown(&r.client.write(&r.react("eyes")).await), "an answer cut off");
        r.fake.fail_next("reactions.remove", Fault::Status { status: 429, retry_after: Some("3".into()) });
        let limited = r.client.write(&r.unreact("rocket")).await;
        assert_eq!(
            limited,
            WriteOutcome::Refused(SlackError::RateLimited { retry_after: Some(Duration::from_secs(3)) })
        );
        assert_eq!(r.writes(), 10);
    });
}

#[test]
fn net_off_while_a_write_is_on_the_wire_is_unknown() {
    rt().block_on(async {
        let r = Run::new().await;
        r.fake.fail_next("reactions.add", Fault::Hang);
        let call = r.react("rocket");
        let stop = async {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
            while r.writes() == 0 && tokio::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            r.governor.stop();
        };
        let (outcome, ()) = tokio::join!(r.client.write(&call), stop);
        assert_eq!(
            outcome,
            WriteOutcome::Unknown(SlackError::Offline { why: "the network was switched off while sending" })
        );
        assert_eq!(r.writes(), 1);
    });
}

#[test]
fn an_ok_answer_that_is_not_the_expected_type_is_applied() {
    rt().block_on(async {
        let r = Run::new().await;
        for odd in [
            serde_json::json!({"ok": true}),
            serde_json::json!({"ok": true, "channel": 7, "ts": ["x"], "message": null}),
            serde_json::json!({"ok": true, "error": "ignored", "warning": {"deep": [1, 2]}}),
        ] {
            r.fake.fail_next("reactions.add", Fault::Answer(odd.clone()));
            assert_eq!(r.client.write(&r.react("rocket")).await, WriteOutcome::Applied, "{odd}");
        }
        r.fake.fail_next("reactions.add", Fault::Answer(serde_json::json!({"ok": "yes"})));
        assert!(unknown(&r.client.write(&r.react("rocket")).await));
        r.fake.fail_next("reactions.add", Fault::Answer(serde_json::json!({"ok": false})));
        let e = r.client.write(&r.react("rocket")).await;
        assert_eq!(e, WriteOutcome::Refused(SlackError::Api { code: "no_error_code".into() }));
    });
}

#[test]
fn one_write_is_one_request_after_timeout_429_5xx_and_malformed() {
    rt().block_on(async {
        let r = Run::new().await;
        let faults = [
            Fault::Status { status: 429, retry_after: Some("5".into()) },
            Fault::Api("ratelimited".into()),
            Fault::Status { status: 503, retry_after: None },
            Fault::Status { status: 500, retry_after: Some("1".into()) },
            Fault::Malformed,
            Fault::Api("internal_error".into()),
        ];
        for (n, fault) in faults.into_iter().enumerate() {
            r.fake.fail_next("reactions.add", fault.clone());
            let outcome = r.client.write(&r.react("rocket")).await;
            assert!(refused(&outcome) || unknown(&outcome), "{fault:?}: {outcome:?}");
            assert_eq!(r.writes(), n + 1, "{fault:?}: one request");
            // Past every pause and window: nothing is sent again by itself.
            r.clock.advance(Duration::from_secs(3600));
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert_eq!(r.writes(), n + 1, "{fault:?}: never again on its own");
        }
        // Paused: refused without a request until the pause is over, for both writes.
        r.fake.fail_next("reactions.add", Fault::Status { status: 429, retry_after: Some("5".into()) });
        r.client.write(&r.react("rocket")).await;
        let sent = r.writes();
        assert!(matches!(
            r.client.write(&r.unreact("rocket")).await,
            WriteOutcome::Refused(SlackError::RateLimited { .. })
        ));
        assert!(matches!(
            r.client.write(&r.react("eyes")).await,
            WriteOutcome::Refused(SlackError::RateLimited { .. })
        ));
        assert_eq!(r.writes(), sent, "nothing sent while paused");
        // A read is not paused by it.
        let _: serde_json::Value =
            r.client.call_named("client.counts", &[], crate::governor::Priority::User).await.unwrap();
        r.clock.advance(Duration::from_secs(5));
        assert_eq!(r.client.write(&r.react("rocket")).await, WriteOutcome::Applied);
        // Cut off in flight (the network switched off): unknown, sent once.
        r.fake.fail_next("reactions.remove", Fault::Hang);
        let call = r.unreact("rocket");
        let before = r.writes();
        let stop = async {
            while r.writes() == before {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            r.governor.stop();
        };
        let (outcome, ()) =
            tokio::time::timeout(Duration::from_secs(10), async { tokio::join!(r.client.write(&call), stop) })
                .await
                .unwrap();
        assert!(unknown(&outcome), "{outcome:?}");
        assert!(r.governor.switch(true));
        r.clock.advance(Duration::from_secs(3600));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(r.writes(), before + 1);
    });
}

#[test]
fn a_server_failure_code_is_unknown_and_a_definite_code_is_refused() {
    rt().block_on(async {
        let r = Run::new().await;
        for code in ["internal_error", "fatal_error", "request_timeout", "service_unavailable"] {
            r.fake.fail_next("reactions.add", Fault::Api(code.into()));
            let outcome = r.client.write(&r.react("rocket")).await;
            assert_eq!(outcome, WriteOutcome::Unknown(SlackError::Api { code: code.into() }), "{code}");
        }
        r.fake.fail_next("reactions.add", Fault::Api("is_archived".into()));
        let outcome = r.client.write(&r.react("rocket")).await;
        assert_eq!(outcome, WriteOutcome::Refused(SlackError::Api { code: "is_archived".into() }));
        assert_eq!(r.writes(), 5);
    });
}

#[test]
fn write_auth_failure_signs_the_client_out() {
    rt().block_on(async {
        let r = Run::new().await;
        r.fake.fail_next("reactions.add", Fault::Api("invalid_auth".into()));
        let outcome = r.client.write(&r.react("rocket")).await;
        assert_eq!(outcome, WriteOutcome::Refused(SlackError::Auth { code: "invalid_auth".into() }));
        tokio::time::timeout(Duration::from_secs(1), r.client.signed_out()).await.expect("signed out");
        assert!(refused(&r.client.write(&r.react("eyes")).await));
        let read = r.client.call_named("client.counts", &[], crate::governor::Priority::User).await;
        assert!(matches!(read, Err(SlackError::Auth { .. })));
        assert_eq!(r.fake.log().len(), 1, "nothing more was sent");
    });
}

/// Poll `f` once: `true` when it is done.
async fn poll_once<F: std::future::Future>(mut f: std::pin::Pin<&mut F>) -> bool {
    std::future::poll_fn(|cx| std::task::Poll::Ready(f.as_mut().poll(cx).is_ready())).await
}

#[test]
fn writes_locked_while_a_write_waits_for_its_turn_send_nothing() {
    rt().block_on(async {
        let r = Run::new().await;
        r.fake.fail_next("reactions.add", Fault::Hang);
        let (one, two) = (r.react("rocket"), r.react("eyes"));
        let mut first = Box::pin(r.client.write(&one));
        // The first is on the wire, holding the lane's one write slot.
        let on_the_wire = async {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
            while r.writes() == 0 && tokio::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::select! {
            o = &mut first => panic!("a hung write ended: {o:?}"),
            () = on_the_wire => {}
        }
        assert_eq!(r.writes(), 1);
        // The second is let through (counted) and waits for the slot.
        let mut second = Box::pin(r.client.write(&two));
        assert!(!poll_once(second.as_mut()).await, "waits for the first");
        assert_eq!(r.governor.writes_sent(), 2);
        r.governor.lock_writes();
        drop(first);
        let outcome = tokio::time::timeout(Duration::from_secs(10), second).await.unwrap();
        assert_eq!(outcome, WriteOutcome::Refused(WRITES_LOCKED));
        assert_eq!(r.writes(), 1, "the second was never sent");
    });
}

#[test]
fn reactions_switched_off_leave_the_write_on_the_wire_and_send_no_other() {
    rt().block_on(async {
        let r = Run::new().await;
        // The first is answered late: it is sending when reactions are switched off.
        r.fake.fail_next("reactions.add", Fault::Late(Duration::from_millis(300)));
        let (one, two) = (r.react("rocket"), r.react("eyes"));
        let mut first = Box::pin(r.client.write(&one));
        let on_the_wire = async {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
            while r.writes() == 0 && tokio::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::select! {
            o = &mut first => panic!("a late write ended early: {o:?}"),
            () = on_the_wire => {}
        }
        // The second is let through and waits for the lane's one write slot.
        let mut second = Box::pin(r.client.write(&two));
        assert!(!poll_once(second.as_mut()).await, "waits for the first");
        r.governor.set_reactions(false);
        let first = tokio::time::timeout(Duration::from_secs(10), first).await.unwrap();
        assert_eq!(first, WriteOutcome::Applied, "the one sending finishes");
        let second = tokio::time::timeout(Duration::from_secs(10), second).await.unwrap();
        assert_eq!(second, WriteOutcome::Refused(WRITES_OFF), "the one waiting is never sent");
        // Off: a new one is refused before anything is sent.
        assert_eq!(r.client.write(&r.react("tada")).await, WriteOutcome::Refused(WRITES_OFF));
        assert_eq!(r.writes(), 1, "only the first was sent");
        // On again: writes go.
        r.governor.set_reactions(true);
        assert_eq!(r.client.write(&r.react("eyes")).await, WriteOutcome::Applied);
        assert_eq!(r.writes(), 2);
        // The lock wins over the switch.
        r.governor.lock_writes();
        r.governor.set_reactions(true);
        assert_eq!(r.client.write(&r.react("tada")).await, WriteOutcome::Refused(WRITES_LOCKED));
        assert_eq!(r.writes(), 2);
    });
}

#[test]
fn a_write_waiting_when_another_signs_the_client_out_sends_nothing() {
    rt().block_on(async {
        let r = Run::new().await;
        r.fake.fail_next("reactions.add", Fault::Api("invalid_auth".into()));
        let (one, two) = (r.react("rocket"), r.react("eyes"));
        let mut first = Box::pin(r.client.write(&one));
        assert!(!poll_once(first.as_mut()).await, "on its way");
        let mut second = Box::pin(r.client.write(&two));
        assert!(!poll_once(second.as_mut()).await, "waits for the first");
        let first = tokio::time::timeout(Duration::from_secs(10), first).await.unwrap();
        assert_eq!(first, WriteOutcome::Refused(SlackError::Auth { code: "invalid_auth".into() }));
        let outcome = tokio::time::timeout(Duration::from_secs(10), second).await.unwrap();
        assert!(matches!(outcome, WriteOutcome::Refused(SlackError::Auth { .. })), "{outcome:?}");
        assert_eq!(r.fake.log().len(), 1, "the second was never sent");
    });
}

#[test]
fn a_write_waiting_when_another_is_rate_limited_sends_nothing() {
    rt().block_on(async {
        let r = Run::new().await;
        r.fake.fail_next("reactions.add", Fault::Status { status: 429, retry_after: Some("30".into()) });
        let (one, two) = (r.react("rocket"), r.react("eyes"));
        let mut first = Box::pin(r.client.write(&one));
        assert!(!poll_once(first.as_mut()).await, "on its way");
        let mut second = Box::pin(r.client.write(&two));
        assert!(!poll_once(second.as_mut()).await, "waits for the first");
        assert_eq!(r.governor.writes_sent(), 2, "both were let through");
        let first = tokio::time::timeout(Duration::from_secs(10), first).await.unwrap();
        assert!(matches!(first, WriteOutcome::Refused(SlackError::RateLimited { .. })), "{first:?}");
        let outcome = tokio::time::timeout(Duration::from_secs(10), second).await.unwrap();
        assert!(matches!(outcome, WriteOutcome::Refused(SlackError::RateLimited { .. })), "{outcome:?}");
        assert_eq!(r.fake.log().len(), 1, "the second was never sent");
    });
}

#[test]
fn a_write_never_logs_the_token_or_cookie() {
    rt().block_on(async {
        let dir = std::env::temp_dir().join(format!("slakio-write-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut r = Run::new().await;
        let diag = slakio_core::diag::Diag::to(dir.join("pictures.log"));
        r.client = r.client.with_diag(diag.clone());
        let errors = slakio_core::fault::ErrorLog::new(Some(dir.join("errors.log")));
        let mut printed = Vec::new();
        let faults = [
            None,
            Some(Fault::Api("is_archived".into())),
            Some(Fault::Status { status: 503, retry_after: None }),
            Some(Fault::Status { status: 429, retry_after: Some("1".into()) }),
            Some(Fault::Malformed),
            Some(Fault::Api("invalid_auth".into())),
        ];
        for fault in faults {
            r.clock.advance(Duration::from_secs(600));
            if let Some(f) = fault {
                r.fake.fail_next("reactions.add", f);
            }
            let call = r.react("rocket");
            let outcome = r.client.write(&call).await;
            printed.push(format!("{call:?} {outcome:?}"));
            if let WriteOutcome::Refused(e) | WriteOutcome::Unknown(e) = &outcome {
                errors.record("reaction", &slakio_core::fault::Fault::other(format!("reactions.add: {}", e.detail())));
                printed.push(e.detail());
            }
        }
        diag.flush();
        // The fake did get them: the recognisable strings were sent, where they belong.
        assert!(r.fake.log().iter().all(|l| l.body.contains(TOKEN)));
        let errors = std::fs::read_to_string(dir.join("errors.log")).unwrap_or_default();
        let diag = std::fs::read_to_string(dir.join("pictures.log")).unwrap_or_default();
        assert!(errors.contains("reactions.add"), "{errors}");
        for (what, text) in
            [("error log", errors.as_str()), ("diagnostics", diag.as_str()), ("prints", &printed.join("\n"))]
        {
            for secret in [TOKEN, COOKIE, "ds-RECOGNISABLE", "WRITE-TOKEN", "WRITE-COOKIE"] {
                assert!(!text.contains(secret), "{what} holds {secret}: {text}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    });
}
