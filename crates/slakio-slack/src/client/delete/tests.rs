//! Deletions against the in-process fake Slack: where refused, applied and unknown fall, one
//! request per deletion whatever happens, the last look, and who may ask for one.

use super::*;
use crate::governor::{FakeClock, Governor, Limits};
use crate::request::Endpoints;
use serde_json::json;
use slakio_core::model::Ts;
use slakio_core::secret::Credentials;
use slakio_fake::{FakeSlack, Fault};
use slakio_world::World;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const AT: &str = "1700000000.000100";

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

struct Run {
    fake: FakeSlack,
    client: Client,
    governor: Arc<Governor>,
    clock: FakeClock,
    call: DeleteCall,
}

impl Run {
    async fn new() -> Self {
        let world = World::new(7);
        let ws = world.snapshot().workspaces[0].id.clone();
        let channel = world.snapshot().conversations.iter().find(|c| c.workspace == ws).unwrap().id.clone();
        let fake = FakeSlack::start(world).await.unwrap();
        let clock = FakeClock::default();
        let limits = Limits { write_spacing: Duration::ZERO, delete_per_process: 1000, ..Limits::default() };
        let governor = Governor::new(limits, Box::new(clock.clone()), true);
        let endpoints = Endpoints::local(fake.addr()).unwrap();
        let client = Client::new(Credentials::new("xo-TEST", "cookie-TEST"), endpoints, Arc::clone(&governor));
        client.set_team(ws.as_str());
        Self { fake, client, governor, clock, call: DeleteCall::new(&channel, Ts(1_700_000_000_000_100)) }
    }

    /// A deletion answered with `fault`, an hour after the one before.
    async fn answered(&self, fault: Fault) -> WriteOutcome {
        self.clock.advance(Duration::from_secs(3600));
        self.fake.fail_next("chat.delete", fault);
        self.client.delete(&self.call, &|| Ok(())).await
    }

    fn deletions(&self) -> usize {
        self.fake.methods().iter().filter(|m| *m == "chat.delete").count()
    }
}

#[test]
fn only_an_ok_that_names_the_message_is_applied() {
    rt().block_on(async {
        let r = Run::new().await;
        let c = r.call.channel().as_str();
        let ok = r.answered(Fault::Answer(json!({"ok": true, "channel": c, "ts": AT, "more": 1}))).await;
        assert_eq!(ok, WriteOutcome::Applied);
        for odd in [
            json!({"ok": true}),
            json!({"ok": true, "channel": c}),
            json!({"ok": true, "ts": AT}),
            json!({"ok": true, "channel": "C0OTHER", "ts": AT}),
            json!({"ok": true, "channel": c, "ts": "1700000000.000200"}),
            json!({"ok": "yes", "channel": c, "ts": AT}),
            json!({"channel": c, "ts": AT}),
        ] {
            let outcome = r.answered(Fault::Answer(odd.clone())).await;
            assert!(matches!(outcome, WriteOutcome::Unknown(_)), "{odd}: {outcome:?}");
        }
    });
}

#[test]
fn only_a_documented_refusal_is_refused_and_each_failure_is_one_request() {
    rt().block_on(async {
        let r = Run::new().await;
        for code in REFUSED {
            let api = SlackError::Api { code: (*code).into() };
            assert_eq!(r.answered(Fault::Api((*code).into())).await, WriteOutcome::Refused(api));
        }
        let before = r.deletions();
        assert_eq!(before, REFUSED.len());
        let unknown = [
            Fault::Api("internal_error".into()),
            Fault::Api("fatal_error".into()),
            Fault::Api("request_timeout".into()),
            Fault::Api("service_unavailable".into()),
            Fault::Api("something_new".into()),
            Fault::Status { status: 500, retry_after: Some("1".into()) },
            Fault::Malformed,
            Fault::Raw {
                status: 200,
                headers: vec![("content-length".into(), "64".into())],
                body: b"{\"ok\":t".to_vec(),
            },
        ];
        for (n, fault) in unknown.into_iter().enumerate() {
            let outcome = r.answered(fault.clone()).await;
            assert!(matches!(outcome, WriteOutcome::Unknown(_)), "{fault:?}: {outcome:?}");
            r.clock.advance(Duration::from_secs(3600));
            tokio::time::sleep(Duration::from_millis(20)).await;
            assert_eq!(r.deletions(), before + n + 1, "{fault:?}: once, never again by itself");
        }
    });
}

#[test]
fn a_rate_limit_pauses_every_write_and_a_refused_sign_in_ends_it() {
    rt().block_on(async {
        for slow in [
            Fault::Status { status: 429, retry_after: Some("5".into()) },
            Fault::Api("ratelimited".into()),
            Fault::Api("rate_limited".into()),
        ] {
            let r = Run::new().await;
            assert!(matches!(r.answered(slow).await, WriteOutcome::Refused(SlackError::RateLimited { .. })));
            for method in WriteMethod::ALL {
                assert!(matches!(r.governor.writes_open(*method), Err(SlackError::RateLimited { .. })), "{method:?}");
            }
        }
        let r = Run::new().await;
        assert!(matches!(r.answered(Fault::Api("token_revoked".into())).await, WriteOutcome::Refused(_)));
        let again = r.client.delete(&r.call, &|| Ok(())).await;
        assert!(matches!(again, WriteOutcome::Refused(SlackError::Auth { .. })), "{again:?}");
        assert_eq!(r.deletions(), 1);
    });
}

/// The look is taken before connecting and again once connected: a no at either sends nothing.
#[test]
fn a_look_that_no_longer_holds_once_connected_sends_nothing() {
    rt().block_on(async {
        let r = Run::new().await;
        let no = SlackError::Offline { why: "looked at too long ago" };
        for held in [0, 1] {
            let asked = AtomicUsize::new(0);
            let last = || if asked.fetch_add(1, Ordering::SeqCst) < held { Ok(()) } else { Err(no.clone()) };
            assert_eq!(r.client.delete(&r.call, &last).await, WriteOutcome::Refused(no.clone()), "{held}");
            assert_eq!(asked.into_inner(), held + 1);
        }
        // Switched off between the two looks: refused too, whatever `last` says.
        let asked = AtomicUsize::new(0);
        let last = || {
            if asked.fetch_add(1, Ordering::SeqCst) == 0 {
                r.governor.lock_writes();
            }
            Ok(())
        };
        let outcome = r.client.delete(&r.call, &last).await;
        assert_eq!(outcome, WriteOutcome::Refused(crate::governor::WRITES_LOCKED));
        assert!(r.fake.log().is_empty(), "not one request");
    });
}

/// What protects other people's messages is the look the adapter takes first: nothing else may
/// ask for a deletion.
#[test]
fn only_the_change_module_names_the_deletion_call() {
    fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let mut naming: Vec<String> = files
        .iter()
        .filter(|f| !f.ends_with("tests.rs"))
        .filter(|f| {
            let text = std::fs::read_to_string(f).unwrap();
            ["DeleteCall", "prepare_delete", ".delete("].iter().any(|name| text.contains(name))
        })
        .map(|f| f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/"))
        .collect();
    naming.sort_unstable();
    assert_eq!(naming, ["adapter/change.rs", "client/delete.rs", "request.rs", "request/delete.rs"]);
}
