//! `SLAKIO_DEBUG_BLOCKS=1` with the real binary in a pseudo terminal, against the tests' fake
//! Slack: a message of the signed-in user's is counted in `blocks.log` in the state folder;
//! without the switch there is no such file. Unix only.
//!
//! When `script` cannot start, the test prints a visible `SKIPPED` line and passes; with
//! `SLAKIO_REQUIRE_PTY=1` (CI on Linux and macOS) it fails instead.
#![cfg(unix)]

#[path = "support/pty.rs"]
mod pty;

use pty::{COOKIE, Run, TOKEN};
use serde_json::json;
use slakio_fake::FakeSlack;
use slakio_world::World;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Start with `extra` set, get a message of the user's live, and quit; `None` when `script`
/// cannot start.
fn run(dir: &Path, extra: &[(&str, &str)]) -> Option<()> {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let world = World::new(7);
    let fake = rt.block_on(FakeSlack::start(World::new(7))).unwrap();
    let s = world.snapshot();
    let ws = &s.workspaces[0];
    let config = dir.join("config").join("slakio");
    std::fs::create_dir_all(&config).unwrap();
    let file = format!(
        "[[workspace]]\nteam = \"{}\"\nname = \"Fake\"\nhost = \"example.slack.com\"\nuser = \"{}\"\n",
        ws.id, ws.me
    );
    std::fs::write(config.join("workspaces.toml"), file).unwrap();
    std::fs::write(dir.join("config.toml"), "icons = \"off\"\ncache = \"off\"\n").unwrap();
    let (creds, addr) = (format!("{}|{TOKEN}|{COOKIE}", ws.id), fake.addr().to_string());
    let mut env = vec![("SLAKIO_TEST_CREDENTIALS", creds.as_str()), ("SLAKIO_TEST_SLACK_ADDR", addr.as_str())];
    env.extend_from_slice(extra);
    // A record of its own: the one before's screen says the live updates are on already.
    let screen = dir.join(format!("typescript-{}", extra.len()));
    let run = Run::spawn(dir, &dir.join("config.toml"), &screen, &env, (120, 40))?;
    run.wait_for("live updates on", |t| t.contains("Live updates on"));
    let channel = s.conversations.iter().find(|c| c.workspace == ws.id && c.name == "deploys").unwrap();
    let section = json!({"type": "rich_text_section", "elements": [{"type": "text", "text": "hi", "made_up": 1}]});
    fake.push(&json!({"type": "message", "channel": channel.id.as_str(), "user": ws.me.as_str(), "text": "hi",
        "ts": "1900000000.000100", "blocks": [{"type": "rich_text", "elements": [section]}]}));
    let deadline = Instant::now() + Duration::from_secs(if extra.is_empty() { 1 } else { 30 });
    while !log(dir).contains("counted") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    run.quit();
    Some(())
}

fn log(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("state").join("slakio").join("blocks.log")).unwrap_or_default()
}

#[test]
fn the_switch_writes_the_names_in_ones_own_messages_and_nothing_without_it() {
    let dir = Folder(std::env::temp_dir().join(format!("slakio-block-names-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    let Some(()) = run(&dir.0, &[]) else { return };
    assert!(!dir.0.join("state").join("slakio").join("blocks.log").exists());
    let Some(()) = run(&dir.0, &[("SLAKIO_DEBUG_BLOCKS", "1")]) else { return };
    let text = log(&dir.0);
    assert!(text.contains(" blocks field unknown_key in=section.text name=made_up messages=1\n"), "{text}");
    assert!(text.ends_with(" blocks counted messages looked=1 with_blocks=1 all_known=0 unknown=1\n"), "{text}");
}
