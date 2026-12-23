//! The look at the names in the user's own messages against the fake Slack: a page opened and a
//! message that arrives live are counted, with not one request more than without the look; off,
//! nothing is written.

#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;

use serde_json::{Value, json};
use slakio_core::backend::{Command, Connection, Event, Generation, Live, Request};
use slakio_core::diag::{BLOCKS_ENV, DEBUG_ENV, Diag};
use slakio_core::model::Target;
use slakio_core::secret::Credentials;
use slakio_fake::{FakeSlack, Fault};
use slakio_slack::governor::{FakeClock, Governor, Limits};
use slakio_slack::request::Endpoints;
use slakio_slack::{BlockNames, Client, Realtime};
use slakio_world::World;
use std::path::Path;
use std::time::Duration;

/// A message of `user`: a list in a list, a quote, and a key and an element slakio does not know.
fn message(user: &str, ts: &str) -> Value {
    let item = |t: &str| json!({"type": "rich_text_section", "elements": [{"type": "text", "text": t}]});
    json!({"type": "message", "user": user, "ts": ts, "text": "secret words", "blocks": [{
    "type": "rich_text", "block_id": "sEcr3", "elements": [
        {"type": "rich_text_list", "style": "bullet", "indent": 0, "elements": [item("secret one")]},
        {"type": "rich_text_list", "style": "ordered", "indent": 1, "elements": [item("secret two")]},
        {"type": "rich_text_quote", "elements": [{"type": "text", "text": "secret", "made_up_key": "secret"}]},
        {"type": "rich_text_section", "elements": [{"type": "made_up_element", "id": "U0SECRET"}]},
    ]}]})
}

/// Boot, open a conversation and get a message live, with the switch `env` set to `1`: the
/// methods asked, in order of their names.
async fn run(env: &str, path: &Path) -> Vec<String> {
    let world = World::demo();
    let s = world.snapshot();
    let me = s.workspaces[0].me.as_str().to_string();
    let c = s.conversations.iter().find(|c| c.workspace == s.workspaces[0].id && c.name == "design-review").unwrap();
    let other = s.users.iter().find(|u| u.workspace == s.workspaces[0].id && u.id.as_str() != me).unwrap();
    let fake = FakeSlack::start(World::demo()).await.unwrap();
    let governor = Governor::new(Limits::default(), Box::new(FakeClock::default()), true);
    let diag = Diag::from_switch(BLOCKS_ENV, |k| (k == env).then(|| "1".to_string()), Some(path.to_path_buf()));
    let credentials = Credentials::new(concat!("xo", "xc-TEST"), "cookie-TEST");
    let client = Client::new(credentials, Endpoints::local(fake.addr()).unwrap(), governor)
        .with_block_names(BlockNames::new(diag.clone()).of(&me));
    let mut handle = slakio_slack::serve_live(client, Realtime::default());
    let plain = json!({"type": "message", "user": me, "ts": "1700000002.000100", "text": "secret plain"});
    let messages = [message(&me, "1700000003.000100"), plain, message(other.id.as_str(), "1700000001.000100")];
    let view = json!({"ok": true, "users": [], "history": {"has_more": false, "messages": messages}});
    fake.fail_next("conversations.view", Fault::Answer(view));
    let target = Target::Conversation { workspace: c.workspace.clone(), conversation: c.id.clone() };
    let ask = |n, command| Request { id: Generation(n), workspace: None, command };
    handle.send(ask(1, Command::Boot)).unwrap();
    let (mut booted, mut connected, mut opened, mut posted) = (false, false, false, false);
    while !(opened && posted) {
        let e = tokio::time::timeout(Duration::from_secs(20), handle.rx.recv()).await.expect("an event").unwrap();
        match e.event {
            Event::Booted(_) => {
                booted = true;
                handle.send(ask(2, Command::History { target: target.clone(), before: None, limit: 20 })).unwrap();
            }
            Event::History(page) if e.generation == Generation(2) => {
                assert_eq!(page.messages.len(), 3);
                opened = true;
            }
            Event::Live(live) => match *live {
                Live::Connection { state: Connection::Connected { .. }, .. } => connected = true,
                Live::Message { .. } => posted = true,
                _ => {}
            },
            _ => {}
        }
        if booted && connected && opened && !posted {
            connected = false;
            let mut live = message(&me, "1700000004.000100");
            live["channel"] = json!(c.id.as_str());
            fake.push(&live);
        }
    }
    // What the start asks for in the background.
    tokio::time::sleep(Duration::from_millis(500)).await;
    diag.flush();
    let mut methods = fake.methods();
    methods.sort_unstable();
    methods
}

#[test]
fn own_messages_read_are_counted_and_slack_is_asked_for_nothing_more() {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let dir = scratch::folder("block-names-it");
        let path = dir.join("state").join("blocks.log");
        // Off, also with the pictures' switch on.
        let without = run(DEBUG_ENV, &path).await;
        assert!(!dir.exists(), "no file, no folder");
        let with = run(BLOCKS_ENV, &path).await;
        assert_eq!(with, without);
        let text = std::fs::read_to_string(&path).unwrap();
        let said: Vec<&str> = text.lines().map(|l| l.split_once(' ').unwrap().1).collect();
        let want = [
            "blocks field unknown_element in=section name=made_up_element messages=1",
            "blocks field unknown_key in=quote.text name=made_up_key messages=1",
            "blocks counted messages looked=2 with_blocks=1 all_known=0 unknown=1",
            "blocks field unknown_element in=section name=made_up_element messages=2",
            "blocks field unknown_key in=quote.text name=made_up_key messages=2",
            "blocks counted messages looked=3 with_blocks=2 all_known=0 unknown=2",
        ];
        assert_eq!(said, want, "{text}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
    });
}
