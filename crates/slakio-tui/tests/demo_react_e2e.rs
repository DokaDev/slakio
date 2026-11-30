//! The real binary's `--demo` in a pseudo terminal, with the tests' fake Slack listening and the
//! binary pointed at it: reacting in the demo changes the chip on screen and sends the fake
//! nothing at all. Unix only.
//!
//! When `script` cannot start, the test prints a visible `SKIPPED` line and passes; with
//! `SLAKIO_REQUIRE_PTY=1` (CI on Linux and macOS) it fails instead.
#![cfg(unix)]

#[path = "support/pty.rs"]
mod pty;

use pty::{COOKIE, Run, TOKEN};
use slakio_fake::FakeSlack;
use slakio_world::World;
use std::path::PathBuf;
use std::time::Duration;

/// The sloth: no reaction of the demo's world uses it.
const SLOTH: &str = "\u{1F9A5}";

/// A scratch directory of its own, removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A sloth chip with the count `n` on screen.
fn chip(t: &str, n: u32) -> bool {
    t.lines().any(|l| l.split(SLOTH).nth(1).is_some_and(|r| r.trim_start().starts_with(&n.to_string())))
}

#[test]
fn a_demo_reaction_sends_nothing_to_a_listening_fake() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let world = World::new(7);
    let fake = rt.block_on(FakeSlack::start(World::new(7))).unwrap();
    let dir = std::env::temp_dir().join(format!("slakio-demo-react-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let scratch = Scratch(dir);
    let config = scratch.0.join("config.toml");
    std::fs::write(&config, "icons = \"off\"\ncache = \"off\"\n").unwrap();
    // Everything a run against the fake would be given: the demo must use none of it.
    let creds = format!("{}|{TOKEN}|{COOKIE}", world.snapshot().workspaces[0].id);
    let addr = fake.addr().to_string();
    let env = [("SLAKIO_TEST_CREDENTIALS", creds.as_str()), ("SLAKIO_TEST_SLACK_ADDR", addr.as_str())];
    let out = scratch.0.join("typescript");
    let Some(mut run) = Run::spawn_with(&scratch.0, &config, &out, &env, (120, 40), "--demo") else { return };
    run.wait_for("the list", |t| t.contains("deploys") && t.contains("demo"));
    let screen = run.output();
    let (row, line) = screen.lines().enumerate().find(|(_, l)| l.contains("deploys")).expect("the row");
    let (x, y) = (line[..line.find("deploys").unwrap()].chars().count() + 2, row + 1);
    run.type_bytes(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    run.wait_for("its messages", |t| t.contains("Message #deploys") && !t.contains("Loading"));
    run.type_bytes(b"k");
    assert!(!run.output().contains(SLOTH), "no such reaction before");
    run.type_bytes(b":react sloth\r");
    run.wait_for("the chip", |t| t.contains("Reacted with :sloth:") && chip(t, 1));
    run.type_bytes(b":unreact sloth\r");
    run.wait_for("the chip gone", |t| t.contains("Removed your :sloth:") && !t.contains(SLOTH));
    std::thread::sleep(Duration::from_millis(500));
    run.quit();
    assert!(fake.log().is_empty(), "the fake heard nothing: {:?}", fake.methods());
}
