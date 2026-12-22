//! People by name against the in-process fake Slack: the DMs' people at the start and a page's
//! authors, looked up by id in batches (never a directory listing), each id once a session; who
//! reacted, after the page (which never waits for them), each id asked once a session.

use slakio_core::backend::{BackendHandle, Command, Envelope, Event, Generation, Live, Request};
use slakio_core::model::{ConversationKind, Target, UserId};
use slakio_core::outgoing::Mentionable;
use slakio_core::secret::Credentials;
use slakio_fake::{FakeSlack, Fault};
use slakio_slack::Client;
use slakio_slack::adapter::LOOKUP_BATCH;
use slakio_slack::governor::{FakeClock, Governor, Limits};
use slakio_slack::request::Endpoints;
use slakio_world::World;
use std::collections::HashSet;
use std::time::Duration;

const TOKEN: &str = concat!("xo", "xc-TEST");

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

async fn next(handle: &mut BackendHandle) -> Envelope {
    tokio::time::timeout(Duration::from_secs(10), handle.rx.recv()).await.expect("an answer").expect("open")
}

fn ask(handle: &BackendHandle, id: u64, command: Command) {
    handle.send(Request { id: Generation(id), workspace: None, command }).unwrap();
}

/// The ids asked for in each edge lookup, in order.
fn lookups(fake: &FakeSlack) -> Vec<Vec<String>> {
    fake.log()
        .iter()
        .filter(|l| l.method() == "users/info")
        .map(|l| {
            let body: serde_json::Value = serde_json::from_str(&l.body).unwrap();
            body["updated_ids"].as_object().unwrap().keys().cloned().collect()
        })
        .collect()
}

#[test]
fn dms_and_authors_show_names_looked_up_in_batches_once() {
    rt().block_on(async {
        let fake = FakeSlack::start(World::new(7)).await.unwrap();
        let world = World::new(7);
        let s = world.snapshot();
        let ws = s.workspaces[0].clone();
        let governor = Governor::new(Limits::default(), Box::new(FakeClock::default()), true);
        let client = Client::new(Credentials::new(TOKEN, "c"), Endpoints::local(fake.addr()).unwrap(), governor);
        let mut handle = slakio_slack::serve(client);
        ask(&handle, 1, Command::Boot);
        let Event::Booted(snapshot) = next(&mut handle).await.event else { panic!("booted") };

        // Every DM is named after its person, not their id.
        for c in snapshot.conversations.iter().filter(|c| matches!(c.kind, ConversationKind::Dm { .. })) {
            let ConversationKind::Dm { user } = &c.kind else { unreachable!() };
            let person = s.users.iter().find(|u| &u.id == user).unwrap();
            assert_eq!(c.name.unsanitized(), person.display_name.unsanitized(), "{}", user.as_str());
        }
        let boot_lookups = lookups(&fake);
        assert!(!boot_lookups.is_empty());
        assert!(boot_lookups.iter().all(|b| b.len() <= LOOKUP_BATCH), "batches of at most {LOOKUP_BATCH}");

        // A page's authors come with their names; nobody is asked for twice.
        let channel = s.conversations.iter().find(|c| c.workspace == ws.id && world.message_count(&c.id) > 30).unwrap();
        let target = Target::Conversation { workspace: ws.id.clone(), conversation: channel.id.clone() };
        ask(&handle, 2, Command::History { target: target.clone(), before: None, limit: 28 });
        let Event::History(page) = next(&mut handle).await.event else { panic!("a page") };
        for m in page.messages.iter().filter(|m| m.user != ws.me) {
            let named =
                page.users.iter().find(|u| u.id == m.user).unwrap_or_else(|| panic!("{} named", m.user.as_str()));
            let person = s.users.iter().find(|u| u.id == m.user).unwrap();
            assert_eq!(named.display_name.unsanitized(), person.display_name.unsanitized());
        }
        let all = lookups(&fake);
        let mut seen = HashSet::new();
        for id in all.iter().flatten() {
            assert!(seen.insert(id.clone()), "{id} asked for twice");
        }
        assert!(all.len() <= boot_lookups.len() + 1, "a page's authors in one lookup at most: {all:?}");

        // The same page again: everyone is known, nothing more is asked.
        let before = all.len();
        ask(&handle, 3, Command::History { target, before: None, limit: 28 });
        let _ = next(&mut handle).await;
        assert_eq!(lookups(&fake).len(), before);
        assert!(fake.methods().iter().all(|m| m != "users.list"), "never a directory");
    });
}

/// People of the workspace of `world` no lookup asked for yet (by id), not the user, nor a bot.
fn unasked(world: &World, fake: &FakeSlack, n: usize) -> Vec<String> {
    let s = world.snapshot();
    let ws = &s.workspaces[0];
    let asked: HashSet<String> = lookups(fake).into_iter().flatten().collect();
    let people = s.users.iter().filter(|u| u.workspace == ws.id && u.id != ws.me && !u.bot);
    let ids: Vec<String> = people.map(|u| u.id.as_str().to_string()).filter(|id| !asked.contains(id)).take(n).collect();
    assert_eq!(ids.len(), n, "enough people not asked yet");
    ids
}

/// The people who reacted, named after their page: the next event, pushed.
async fn named_after(handle: &mut BackendHandle) -> Vec<slakio_core::model::User> {
    let e = next(handle).await;
    assert_eq!(e.generation, Generation::PUSHED, "pushed, not an answer");
    let Event::Live(live) = e.event else { panic!("who reacted, named") };
    let Live::Named { users, .. } = *live else { panic!("who reacted, named") };
    users
}

/// A client of `fake` booted, and how many lookups the start made.
async fn booted(fake: &FakeSlack) -> (BackendHandle, usize) {
    let governor = Governor::new(Limits::default(), Box::new(FakeClock::default()), true);
    let client = Client::new(Credentials::new(TOKEN, "c"), Endpoints::local(fake.addr()).unwrap(), governor);
    let mut handle = slakio_slack::serve(client);
    ask(&handle, 1, Command::Boot);
    let Event::Booted(_) = next(&mut handle).await.event else { panic!("booted") };
    (handle, lookups(fake).len())
}

/// `#general` of `world`'s workspace answering a page with `messages`.
fn general(world: &World, fake: &FakeSlack, messages: serde_json::Value) -> Target {
    fake.fail_next("conversations.history", Fault::Answer(serde_json::json!({"ok": true, "messages": messages})));
    let s = world.snapshot();
    let ws = &s.workspaces[0];
    let channel = s.conversations.iter().find(|c| c.workspace == ws.id && c.name == "general").unwrap();
    Target::Conversation { workspace: ws.id.clone(), conversation: channel.id.clone() }
}

/// A page whose message has many people on its reactions (more than one lookup holds), none
/// known: the page is answered after its author's lookup alone, and the people who reacted are
/// asked for after it. Their lookup never answers here: a page that waited for it never comes.
#[test]
fn the_page_never_waits_for_who_reacted() {
    rt().block_on(async {
        let fake = FakeSlack::start(World::new(7)).await.unwrap();
        let world = World::new(7);
        let (mut handle, boot_lookups) = booted(&fake).await;
        let author = unasked(&world, &fake, 1).remove(0);
        let reactions: Vec<serde_json::Value> = (0..30)
            .map(|r| {
                let users: Vec<String> = (0..3).map(|i| format!("U0REACT{:03}", r * 3 + i)).collect();
                serde_json::json!({"name": "eyes", "count": 3, "users": users})
            })
            .collect();
        let message = serde_json::json!({"type": "message", "ts": "1700000100.000000", "user": author,
            "text": "hi", "reactions": reactions});
        let target = general(&world, &fake, serde_json::json!([message]));
        fake.fail_next("users/info", Fault::Pass);
        fake.fail_next("users/info", Fault::Hang);
        ask(
            &handle,
            2,
            Command::History { target, before: Some(slakio_core::model::Ts(1_800_000_000_000_000)), limit: 28 },
        );
        let Event::History(page) = next(&mut handle).await.event else { panic!("a page") };
        assert!(page.users.iter().any(|u| u.id.as_str() == author), "the author named with the page");
        assert_eq!(page.messages[0].reactions.len(), 30, "every reaction kept");
        let all = lookups(&fake);
        assert_eq!(all[boot_lookups], [author], "only the author before the page: {:?}", &all[boot_lookups..]);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while lookups(&fake).len() < boot_lookups + 2 {
            assert!(std::time::Instant::now() < deadline, "who reacted, asked after the page");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let after = &lookups(&fake)[boot_lookups + 1];
        assert!(after.iter().all(|id| id.starts_with("U0REACT")), "who reacted, after the page: {after:?}");
    });
}

/// Someone Slack has no name for, on two pages (and on a reaction live): asked once a session.
#[test]
fn who_reacted_without_a_name_is_asked_once_a_session() {
    rt().block_on(async {
        let fake = FakeSlack::start(World::new(7)).await.unwrap();
        let world = World::new(7);
        let (mut handle, boot_lookups) = booted(&fake).await;
        let me = world.snapshot().workspaces[0].me.as_str().to_string();
        let people = unasked(&world, &fake, 2);
        let page = |ts: &str, users: [&str; 2]| {
            serde_json::json!([{"type": "message", "ts": ts, "user": me, "text": "hi",
                "reactions": [{"name": "eyes", "count": 2, "users": users}]}])
        };
        let before = Some(slakio_core::model::Ts(1_800_000_000_000_000));
        for (id, (ts, person)) in
            [("1700000100.000000", &people[0]), ("1700000200.000000", &people[1])].into_iter().enumerate()
        {
            let target = general(&world, &fake, page(ts, ["U0NOSUCH1", person]));
            ask(&handle, 2 + id as u64, Command::History { target, before, limit: 28 });
            let Event::History(_) = next(&mut handle).await.event else { panic!("a page") };
            let users = named_after(&mut handle).await;
            let named: Vec<&str> = users.iter().map(|u| u.id.as_str()).collect();
            assert_eq!(named, [person.as_str()], "the one Slack names, the one not asked before");
        }
        let all = lookups(&fake);
        let nobody = all.iter().flatten().filter(|id| *id == "U0NOSUCH1").count();
        assert_eq!(nobody, 1, "asked once: {:?}", &all[boot_lookups..]);
        assert_eq!(all.len(), boot_lookups + 2, "one lookup a page: {:?}", &all[boot_lookups..]);
    });
}

#[test]
fn who_reacted_is_looked_up_after_the_page_the_first_three_of_a_reaction() {
    rt().block_on(async {
        let fake = FakeSlack::start(World::new(7)).await.unwrap();
        let world = World::new(7);
        let s = world.snapshot();
        let ws = s.workspaces[0].clone();
        let governor = Governor::new(Limits::default(), Box::new(FakeClock::default()), true);
        let client = Client::new(Credentials::new(TOKEN, "c"), Endpoints::local(fake.addr()).unwrap(), governor);
        let mut handle = slakio_slack::serve(client);
        ask(&handle, 1, Command::Boot);
        let Event::Booted(_) = next(&mut handle).await.event else { panic!("booted") };
        let boot_lookups = lookups(&fake).len();

        // The user's own message, with five people on one reaction and the user and one more on
        // another: of the first, three are looked up; of the second, the one other than the user.
        let people = unasked(&world, &fake, 6);
        let me = ws.me.as_str();
        let message = serde_json::json!({"type": "message", "ts": "1700000100.000000", "user": me, "text": "hi",
        "reactions": [
            {"name": "eyes", "count": 5, "users": people[..5]},
            {"name": "wave", "count": 2, "users": [me, people[5].as_str()]},
        ]});
        fake.fail_next("conversations.history", Fault::Answer(serde_json::json!({"ok": true, "messages": [message]})));
        let channel = s.conversations.iter().find(|c| c.workspace == ws.id && c.name == "general").unwrap();
        let target = Target::Conversation { workspace: ws.id.clone(), conversation: channel.id.clone() };
        let before = Some(slakio_core::model::Ts(1_800_000_000_000_000));
        ask(&handle, 2, Command::History { target, before, limit: 28 });
        let Event::History(page) = next(&mut handle).await.event else { panic!("a page") };
        let users = named_after(&mut handle).await;

        let all = lookups(&fake);
        assert_eq!(all.len(), boot_lookups + 1, "who reacted in one lookup: {all:?}");
        let asked: HashSet<&String> = all[boot_lookups].iter().collect();
        let want: HashSet<&String> = [&people[0], &people[1], &people[2], &people[5]].into_iter().collect();
        assert_eq!(asked, want, "the first three of a reaction, never the user");
        for id in [&people[0], &people[1], &people[2], &people[5]] {
            let named = users.iter().find(|u| u.id.as_str() == id).unwrap_or_else(|| panic!("{id} named"));
            let person = s.users.iter().find(|u| u.id.as_str() == id).unwrap();
            assert_eq!(named.display_name.unsanitized(), person.display_name.unsanitized());
        }
        for id in &people[3..5] {
            assert!(users.iter().all(|u| u.id.as_str() != id), "{id} past the first three: not looked up");
        }
        let r = &page.messages[0].reactions[0];
        assert_eq!((r.count, r.users.len()), (5, 5), "everyone who reacted is kept, named or not");
    });
}

/// People asked for by id (whom a conversation's messages mention): one request for as many as it
/// holds, each id once a session whatever the answer, those known already with them.
#[test]
fn people_asked_for_by_id_are_named_by_one_request_at_most() {
    rt().block_on(async {
        let (world, fake) = (World::new(7), FakeSlack::start(World::new(7)).await.unwrap());
        let (mut handle, before) = booted(&fake).await;
        let known = lookups(&fake).concat().remove(0);
        let ids = unasked(&world, &fake, 3);
        let who = |ids: &[String]| ids.iter().map(|id| Mentionable::new(&UserId::new(id)).unwrap()).collect();
        let named = |e: Envelope| {
            let Event::Names { users } = e.event else { panic!("names") };
            users.iter().map(|u| u.id.as_str().to_string()).collect::<HashSet<_>>()
        };
        let asked = [&ids[..], &["U0NOSUCH".to_string(), known.clone()]].concat();
        ask(&handle, 2, Command::Names { who: who(&asked) });
        let found = named(next(&mut handle).await);
        assert_eq!(found, ids.iter().cloned().chain([known.clone()]).collect());
        assert_eq!(lookups(&fake).len(), before + 1);
        let last: HashSet<String> = lookups(&fake).pop().unwrap().into_iter().collect();
        assert_eq!(last, ids.iter().cloned().chain(["U0NOSUCH".to_string()]).collect(), "not whoever is known");
        // Again, one Slack does not know too: nothing more is asked.
        ask(&handle, 3, Command::Names { who: who(&asked) });
        assert_eq!(named(next(&mut handle).await).len(), 4);
        assert_eq!(lookups(&fake).len(), before + 1);
        // More than a request holds: one all the same.
        let many: Vec<String> = (0..200).map(|i| format!("U0MANY{i:03}")).collect();
        ask(&handle, 4, Command::Names { who: who(&many) });
        assert!(named(next(&mut handle).await).is_empty());
        assert_eq!((lookups(&fake).len(), lookups(&fake).pop().unwrap().len()), (before + 2, LOOKUP_BATCH));
    });
}

/// They are asked for in the background share: with none left nothing is sent, which fails
/// nothing, and what the user opens is still read. Nor does a page wait for their answer.
#[test]
fn people_asked_for_by_id_take_the_background_share_and_hold_back_no_page() {
    rt().block_on(async {
        let (world, fake) = (World::new(7), FakeSlack::start(World::new(7)).await.unwrap());
        let who = vec![Mentionable::new(&UserId::new("U0SOMEONE")).unwrap()];
        let limits = Limits { background_per_hour: 0, ..Limits::default() };
        let governor = Governor::new(limits, Box::new(FakeClock::default()), true);
        let client = Client::new(Credentials::new(TOKEN, "c"), Endpoints::local(fake.addr()).unwrap(), governor);
        let mut handle = slakio_slack::serve(client);
        ask(&handle, 1, Command::Boot);
        while !matches!(next(&mut handle).await.event, Event::Booted(_)) {}
        let before = lookups(&fake).len();
        ask(&handle, 2, Command::Names { who: who.clone() });
        assert_eq!(next(&mut handle).await.event, Event::Names { users: Vec::new() });
        assert_eq!(lookups(&fake).len(), before);

        let (mut handle, _) = booted(&fake).await;
        fake.fail_next("users/info", Fault::Hang);
        ask(&handle, 2, Command::Names { who });
        let s = world.snapshot();
        let dm = s.conversations.iter().find(|c| matches!(c.kind, ConversationKind::Dm { .. })).unwrap();
        let target = Target::Conversation { workspace: dm.workspace.clone(), conversation: dm.id.clone() };
        ask(&handle, 3, Command::History { target, before: None, limit: 28 });
        let e = next(&mut handle).await;
        assert!(e.generation == Generation(3) && matches!(e.event, Event::History(_)), "{e:?}");
    });
}
