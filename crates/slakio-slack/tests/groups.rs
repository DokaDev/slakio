//! A workspace's user groups against the fake Slack: `usergroups.list` is one background request
//! of the budget, without the groups' members, read into each group's id and handle; Slack
//! refusing it (a missing scope) is remembered for the session, so asking again sends nothing and
//! never ends the sign-in; a failure of the network may be asked again.

use slakio_core::backend::{BackendHandle, Command, Envelope, Event, FailKind, Generation, Request};
use slakio_core::secret::Credentials;
use slakio_fake::{FakeSlack, Fault, USERGROUPS};
use slakio_slack::Client;
use slakio_slack::governor::{FakeClock, Governor, Limits};
use slakio_slack::request::Endpoints;
use slakio_world::World;
use std::sync::Arc;
use std::time::Duration;

const TOKEN: &str = concat!("xo", "xc-TEST");

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

struct Run {
    fake: FakeSlack,
    handle: BackendHandle,
    governor: Arc<Governor>,
    id: u64,
}

impl Run {
    async fn with(limits: Limits) -> Self {
        let fake = FakeSlack::start(World::demo()).await.unwrap();
        let governor = Governor::new(limits, Box::new(FakeClock::default()), true);
        let endpoints = Endpoints::local(fake.addr()).unwrap();
        let client = Client::new(Credentials::new(TOKEN, "cookie-TEST"), endpoints, Arc::clone(&governor));
        Self { fake, handle: slakio_slack::serve(client), governor, id: 0 }
    }

    async fn ask(&mut self, command: Command) -> Event {
        self.id += 1;
        self.handle.send(Request { id: Generation(self.id), workspace: None, command }).unwrap();
        let e: Envelope =
            tokio::time::timeout(Duration::from_secs(20), self.handle.rx.recv()).await.expect("an answer").unwrap();
        assert_eq!(e.generation, Generation(self.id));
        e.event
    }

    async fn groups(&mut self) -> Result<Vec<(String, String)>, FailKind> {
        match self.ask(Command::Groups).await {
            Event::Groups { groups } => Ok(groups.into_iter().map(|(id, h)| (id, h.line().into_string())).collect()),
            Event::Failed { kind, .. } => Err(kind),
            other => panic!("{other:?}"),
        }
    }

    fn asked(&self) -> Vec<slakio_fake::Logged> {
        self.fake.log().into_iter().filter(|l| l.method() == "usergroups.list").collect()
    }
}

#[test]
fn the_groups_are_one_background_request_without_their_members() {
    rt().block_on(async {
        let mut r = Run::with(Limits::default()).await;
        let groups = r.groups().await.unwrap();
        let want: Vec<(String, String)> = USERGROUPS.iter().map(|(i, h)| (i.to_string(), h.to_string())).collect();
        assert_eq!(groups, want);
        let asked = r.asked();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].fields().contains(&("include_users", "false")), "{:?}", asked[0].fields());
        assert_eq!(r.governor.sent(), 1, "one request counted");
    });
}

#[test]
fn the_groups_take_the_background_share() {
    rt().block_on(async {
        let limits = Limits { background_per_minute: 1, lane_background_per_minute: 1, ..Limits::default() };
        let mut r = Run::with(limits).await;
        assert!(r.groups().await.is_ok(), "the share's one request");
        assert_eq!(r.groups().await, Err(FailKind::CapReached), "the groups are background too");
        assert_eq!(r.asked().len(), 1);
    });
}

#[test]
fn a_refusal_is_remembered_sends_nothing_more_and_keeps_the_sign_in() {
    rt().block_on(async {
        let mut r = Run::with(Limits::default()).await;
        r.fake.fail_next("usergroups.list", Fault::Api("missing_scope".into()));
        let refused = Err(FailKind::Api { code: "missing_scope".into() });
        assert_eq!(r.groups().await, refused);
        for _ in 0..3 {
            assert_eq!(r.groups().await, refused, "the same refusal, nothing sent");
        }
        assert_eq!(r.asked().len(), 1, "asked once");
        // Not signed out: the workspace still boots.
        assert!(matches!(r.ask(Command::Boot).await, Event::Booted(_)));
    });
}

#[test]
fn a_refused_sign_in_for_the_groups_ends_nothing_and_is_not_asked_again() {
    rt().block_on(async {
        let mut r = Run::with(Limits::default()).await;
        r.fake.fail_next("usergroups.list", Fault::Api("invalid_auth".into()));
        assert!(r.groups().await.is_err());
        assert!(r.groups().await.is_err());
        assert_eq!(r.asked().len(), 1);
        assert!(matches!(r.ask(Command::Boot).await, Event::Booted(_)), "still signed in");
    });
}

#[test]
fn a_failure_of_the_network_may_be_asked_again() {
    rt().block_on(async {
        let mut r = Run::with(Limits::default()).await;
        r.fake.fail_next("usergroups.list", Fault::Status { status: 500, retry_after: None });
        assert!(matches!(r.groups().await, Err(FailKind::Network)));
        assert_eq!(r.groups().await.unwrap().len(), USERGROUPS.len());
        assert_eq!(r.asked().len(), 2);
    });
}
