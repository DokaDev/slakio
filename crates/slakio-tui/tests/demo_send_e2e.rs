//! The real binary's `--demo` in a pseudo terminal, with the tests' fake Slack listening and the
//! binary pointed at it: a message sent in the demo stands in place on screen, asked nothing, and
//! the fake hears nothing at all. Unix only.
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
use std::time::{Duration, Instant};

/// What an empty composer says while it is written in: the test's terminal answers no query of
/// the kitty keyboard protocol, so there `Shift+Enter` sends, as `Enter` does.
const EMPTY: &str = "Shift+Enter sends here \u{b7} Ctrl+J newline";
const TEXT: &str = "zq from the demo";

/// A scratch directory of its own, removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn demo_posts_nothing_to_a_listening_fake() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let world = World::new(7);
    let fake = rt.block_on(FakeSlack::start(World::new(7))).unwrap();
    let dir = std::env::temp_dir().join(format!("slakio-demo-send-{}", std::process::id()));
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
    run.type_bytes(b"i");
    run.wait_for("writing", |t| t.contains("INSERT") && t.contains(EMPTY));
    // Typed as a person types (a longer burst reads as pasted), each piece drawn first.
    let chars: Vec<char> = TEXT.chars().collect();
    let mut typed = String::new();
    for piece in chars.chunks(3) {
        let piece: String = piece.iter().collect();
        run.type_bytes(piece.as_bytes());
        typed.push_str(&piece);
        run.wait_for("typed", |t| t.contains(&format!("\u{203a} {typed}")));
    }
    // Sent at once (the demo asks nothing), and in place: no row of it left.
    run.type_bytes(b"\r");
    run.wait_for("in place", |t| t.contains(EMPTY) && t.contains(TEXT) && !t.contains("Sending\u{2026}"));
    let end = Instant::now() + Duration::from_millis(500);
    while Instant::now() < end {
        assert_eq!(run.output().matches(TEXT).count(), 1, "shown once: {}", run.output());
        std::thread::sleep(Duration::from_millis(50));
    }
    run.type_bytes(b"\x1b");
    run.wait_for("Normal mode", |t| t.contains("NORMAL"));
    run.quit();
    assert!(fake.log().is_empty(), "the fake heard nothing: {:?}", fake.methods());
}
