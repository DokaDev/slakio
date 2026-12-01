//! Who reacted, by name, with the real binary in a pseudo terminal against the tests' fake Slack:
//! the first three people of a reaction are looked up after the page is shown (one edge
//! `users/info` lookup, never the rest), so the reactions popup (`K`) and the tip over the
//! reaction name those Slack names; the others, one Slack has no name for among them, are
//! counted, never dropped. Unix only. The message is synthetic, written here.
//!
//! When `script` cannot start, each test prints a visible `SKIPPED` line and passes; with
//! `SLAKIO_REQUIRE_PTY=1` (CI on Linux and macOS) it fails instead.
#![cfg(unix)]

#[path = "support/pty.rs"]
mod pty;

use pty::{COOKIE, Run, TOKEN};
use slakio_fake::{FakeSlack, Fault};
use slakio_world::World;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Someone Slack has no name for.
const NOBODY: &str = "U0NOSUCH1";

struct Machine {
    _rt: tokio::runtime::Runtime,
    fake: FakeSlack,
    world: World,
    dir: PathBuf,
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Machine {
    fn new(name: &str) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let world = World::new(7);
        let fake = rt.block_on(FakeSlack::start(World::new(7))).unwrap();
        let dir = std::env::temp_dir().join(format!("slakio-reactors-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config = dir.join("config").join("slakio");
        std::fs::create_dir_all(&config).unwrap();
        let ws = &world.snapshot().workspaces[0];
        let file = format!(
            "[[workspace]]\nteam = \"{}\"\nname = \"Fake\"\nhost = \"example.slack.com\"\nuser = \"{}\"\n",
            ws.id, ws.me
        );
        std::fs::write(config.join("workspaces.toml"), file).unwrap();
        std::fs::write(dir.join("config.toml"), "icons = \"off\"\ncache = \"off\"\nlive = \"off\"\n").unwrap();
        Self { _rt: rt, fake, world, dir }
    }

    fn start(&self) -> Option<Run> {
        let ws = &self.world.snapshot().workspaces[0];
        let creds = format!("{}|{TOKEN}|{COOKIE}", ws.id);
        let addr = self.fake.addr().to_string();
        let env = [("SLAKIO_TEST_CREDENTIALS", creds.as_str()), ("SLAKIO_TEST_SLACK_ADDR", addr.as_str())];
        Run::spawn(&self.dir, &self.dir.join("config.toml"), &self.dir.join("typescript"), &env, (120, 40))
    }

    /// The ids asked for in each edge lookup, in order.
    fn lookups(&self) -> Vec<Vec<String>> {
        (self.fake.log().iter().filter(|l| l.method() == "users/info"))
            .map(|l| {
                let body: serde_json::Value = serde_json::from_str(&l.body).unwrap();
                body["updated_ids"].as_object().unwrap().keys().cloned().collect()
            })
            .collect()
    }

    /// Three people of the workspace nobody asked for yet: their ids and names.
    fn unasked(&self) -> Vec<(String, String)> {
        let s = self.world.snapshot();
        let ws = &s.workspaces[0];
        let asked: HashSet<String> = self.lookups().into_iter().flatten().collect();
        let people = s.users.iter().filter(|u| u.workspace == ws.id && u.id != ws.me && !u.bot);
        let found: Vec<(String, String)> = people
            .filter(|u| !asked.contains(u.id.as_str()))
            .map(|u| (u.id.to_string(), u.display_name.unsanitized().to_string()))
            .take(3)
            .collect();
        assert_eq!(found.len(), 3, "enough people nobody named");
        found
    }

    /// The channel's one message, the user's own, with five reactions of `:partyparrot:`: two
    /// people, one Slack has no name for, a third person (past the first three) and one more
    /// the message does not list.
    fn message(&self, people: &[(String, String)]) {
        let me = self.world.snapshot().workspaces[0].me.as_str().to_string();
        let users = [people[0].0.as_str(), people[1].0.as_str(), NOBODY, people[2].0.as_str()];
        let messages = serde_json::json!([{"type": "message", "ts": "1900000000.000100", "user": me,
            "text": "hello reactors", "reactions": [{"name": "partyparrot", "count": 5, "users": users}]}]);
        let history = serde_json::json!({"ok": true, "messages": messages, "has_more": false});
        let view = serde_json::json!({"ok": true, "history": history, "users": [], "channels": [], "emojis": {}});
        self.fake.fail_next("conversations.view", Fault::Answer(view));
        for _ in 0..4 {
            self.fake.fail_next("conversations.history", Fault::Answer(history.clone()));
        }
    }
}

/// Open the channel `deploys` with a click on its row; its message in, and selected.
fn open_deploys(run: &mut Run) {
    let screen = run.output();
    let (row, line) = screen.lines().enumerate().find(|(_, l)| l.contains("deploys")).expect("the row");
    let (x, y) = (line[..line.find("deploys").unwrap()].chars().count() + 2, row + 1);
    run.type_bytes(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    run.wait_for("the message", |t| t.contains("hello reactors") && t.contains(":partyparrot:"));
    run.type_bytes(b"k");
}

#[test]
fn who_reacted_is_named_in_the_popup_and_the_tip_the_rest_counted() {
    let m = Machine::new("named");
    let Some(mut run) = m.start() else { return };
    run.wait_for("the list", |t| t.contains("deploys"));
    let deadline = Instant::now() + Duration::from_secs(30);
    while m.lookups().is_empty() {
        assert!(Instant::now() < deadline, "the start's lookups");
        std::thread::sleep(Duration::from_millis(50));
    }
    let people = m.unasked();
    m.message(&people);
    let before = m.lookups().len();
    open_deploys(&mut run);
    let (a, b) = (&people[0].1, &people[1].1);

    // The popup: the two people Slack named, the other three counted.
    run.type_bytes(b"K");
    let names = format!("{a}, {b} and 3 others");
    run.wait_for("the popup names them", |t| t.contains(&names));
    assert!(!run.output().contains(&people[2].1), "past the first three: counted, not named");
    let lookups = m.lookups();
    let asked: HashSet<&str> = lookups[before..].iter().flatten().map(String::as_str).collect();
    let want: HashSet<&str> = [people[0].0.as_str(), people[1].0.as_str(), NOBODY].into_iter().collect();
    assert_eq!(asked, want, "the first three of the reaction, in {:?}", &lookups[before..]);
    run.type_bytes(b"\x1b");
    run.wait_for("the popup closed", |t| !t.contains(&names));

    // The tip over the reaction says the same.
    let screen = run.output();
    let (row, line) = (screen.lines().enumerate())
        .find(|(_, l)| l.contains(":partyparrot:") && !l.contains("hello"))
        .expect("the reaction");
    let (x, y) = (line[..line.find(":partyparrot:").unwrap()].chars().count() + 2, row + 1);
    run.type_bytes(format!("\x1b[<35;{x};{y}M").as_bytes());
    // It breaks before the emoji at this width.
    run.wait_for("the tip", |t| t.contains(&format!("{a}, {b} and 3 others reacted with")));
    run.quit();
}
