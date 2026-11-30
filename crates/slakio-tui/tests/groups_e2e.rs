//! User groups named by their ids alone, with the real binary in a pseudo terminal against the
//! tests' fake Slack: a message's `<!subteam^S…>` and a rich-text `usergroup` element show the
//! group's `@handle`, read with one `usergroups.list` (without the members) however often they are
//! drawn, and a group the list lacks shows its id; when Slack refuses the list (a missing scope),
//! every group shows its id and the list is not asked for again. Never a word that names no group.
//! Unix only. The messages are synthetic, written here.
//!
//! When `script` cannot start, each test prints a visible `SKIPPED` line and passes; with
//! `SLAKIO_REQUIRE_PTY=1` (CI on Linux and macOS) it fails instead.
#![cfg(unix)]

#[path = "support/pty.rs"]
mod pty;

use pty::{COOKIE, Run, TOKEN};
use slakio_fake::{FakeSlack, Fault};
use slakio_world::World;
use std::path::PathBuf;
use std::time::Duration;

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
        let dir = std::env::temp_dir().join(format!("slakio-groups-{}-{name}", std::process::id()));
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

    fn lists(&self) -> Vec<slakio_fake::Logged> {
        self.fake.log().into_iter().filter(|l| l.method() == "usergroups.list").collect()
    }

    /// The channel's messages, whatever it is: one naming two groups in its text, one naming a
    /// group in its rich text only.
    fn messages(&self) {
        let me = self.world.snapshot().workspaces[0].me.as_str().to_string();
        let rich = serde_json::json!([{"type": "rich_text", "elements": [{"type": "rich_text_section", "elements": [
            {"type": "text", "text": "rich ping "}, {"type": "usergroup", "usergroup_id": "S0FAKE2"}]}]}]);
        let messages = serde_json::json!([
            {"type": "message", "ts": "1900000000.000200", "user": me, "text": "", "blocks": rich},
            {"type": "message", "ts": "1900000000.000100", "user": me,
                "text": "text ping <!subteam^S0FAKE1> and <!subteam^S0NOSUCH>"},
        ]);
        let history = serde_json::json!({"ok": true, "messages": messages, "has_more": false});
        let view = serde_json::json!({"ok": true, "history": history, "users": [], "channels": [], "emojis": {}});
        self.fake.fail_next("conversations.view", Fault::Answer(view));
        for _ in 0..4 {
            self.fake.fail_next("conversations.history", Fault::Answer(history.clone()));
        }
    }
}

/// Open the channel `deploys` with a click on its row.
fn open_deploys(run: &mut Run) {
    run.wait_for("the list", |t| t.contains("deploys"));
    let screen = run.output();
    let (row, line) = screen.lines().enumerate().find(|(_, l)| l.contains("deploys")).expect("the row");
    let (x, y) = (line[..line.find("deploys").unwrap()].chars().count() + 2, row + 1);
    run.type_bytes(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
}

/// Redraw a few times (the selection moved), each frame showing the groups again.
fn redraw(run: &mut Run) {
    for key in [b"k", b"j", b"k", b"j"] {
        run.type_bytes(key);
        std::thread::sleep(Duration::from_millis(150));
    }
}

#[test]
fn a_group_by_its_id_shows_its_handle_read_once() {
    let m = Machine::new("known");
    m.messages();
    let Some(mut run) = m.start() else { return };
    open_deploys(&mut run);
    run.wait_for("the handles", |t| {
        t.contains("text ping @fake-handle and @S0NOSUCH") && t.contains("rich ping @fake-oncall")
    });
    redraw(&mut run);
    assert!(!run.output().contains("@group"), "{}", run.output());
    let lists = m.lists();
    assert_eq!(lists.len(), 1, "one list: {:?}", m.fake.methods());
    assert!(lists[0].fields().contains(&("include_users", "false")), "{:?}", lists[0].fields());
    run.quit();
}

#[test]
fn a_refused_list_shows_the_ids_and_is_not_asked_again() {
    let m = Machine::new("refused");
    m.messages();
    m.fake.fail_next("usergroups.list", Fault::Api("missing_scope".into()));
    let Some(mut run) = m.start() else { return };
    open_deploys(&mut run);
    run.wait_for("the ids", |t| t.contains("text ping @S0FAKE1 and @S0NOSUCH") && t.contains("rich ping @S0FAKE2"));
    redraw(&mut run);
    std::thread::sleep(Duration::from_millis(500));
    let screen = run.output();
    assert!(!screen.contains("@group"), "{screen}");
    assert!(screen.contains("text ping @S0FAKE1"), "still the ids: {screen}");
    assert_eq!(m.lists().len(), 1, "asked once: {:?}", m.fake.methods());
    run.quit();
}
