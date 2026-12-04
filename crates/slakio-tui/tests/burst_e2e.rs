//! The real binary's `--demo` (network off) in a pseudo terminal: input read in bursts. Keys
//! written together are read as one burst, each run in a turn of its own (a frame drawn between
//! them), and a key written after it, with nothing else to wake the binary, is still read at
//! once. Unix only.

#![cfg(unix)]

#[path = "support/pty.rs"]
mod pty;

use pty::Run;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A scratch directory of its own, removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_key_after_a_burst_is_read_at_once() {
    let dir = std::env::temp_dir().join(format!("slakio-burst-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let scratch = Scratch(dir);
    let config = scratch.0.join("config.toml");
    std::fs::write(&config, "icons = \"off\"\ncache = \"off\"\n").unwrap();
    let out = scratch.0.join("typescript");
    let env = [("SLAKIO_NETWORK", "off")];
    let Some(mut run) = Run::spawn_with(&scratch.0, &config, &out, &env, (120, 40), "--demo") else { return };
    run.wait_for("the demo", |s| s.contains("backend"));
    // Whatever the start showed is gone: nothing is due, nothing wakes the binary but input.
    std::thread::sleep(Duration::from_secs(7));
    for round in 0..3 {
        // A burst: the command line opens and closes.
        run.type_bytes(b":\x1b");
        std::thread::sleep(Duration::from_millis(300));
        let asked = Instant::now();
        run.type_bytes(b":");
        while !run.output().contains("COMMAND") {
            assert!(asked.elapsed() < Duration::from_secs(5), "round {round}: the key was not read: {}", run.output());
            std::thread::sleep(Duration::from_millis(20));
        }
        run.type_bytes(b"\x1b");
        run.wait_for("the command line closed", |s| !s.contains("COMMAND"));
    }
    run.quit();
}

/// The frames drawn, as the binary last wrote them to its stats file (none before it did).
fn draws(stats: &Path) -> u64 {
    let text = std::fs::read_to_string(stats).unwrap_or_default();
    serde_json::from_str::<serde_json::Value>(text.trim()).ok().and_then(|v| v["draws"].as_u64()).unwrap_or(0)
}

#[test]
fn a_command_and_its_enter_in_one_burst_runs_a_key_a_frame() {
    let dir = std::env::temp_dir().join(format!("slakio-burst-qa-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let scratch = Scratch(dir);
    let config = scratch.0.join("config.toml");
    std::fs::write(&config, "icons = \"off\"\ncache = \"off\"\n").unwrap();
    let (out, stats) = (scratch.0.join("typescript"), scratch.0.join("stats.json"));
    let env = [("SLAKIO_NETWORK", "off"), ("SLAKIO_BENCH_STATS", stats.to_str().unwrap())];
    let Some(mut run) = Run::spawn_with(&scratch.0, &config, &out, &env, (120, 40), "--demo") else { return };
    run.wait_for("the demo", |s| s.contains("backend"));
    // The count is written at most once a second: a key alone, a second after the last count
    // written, has its frame written at once, so the count read next is the count drawn.
    let written = (0..5).any(|_| {
        let before = draws(&stats);
        std::thread::sleep(Duration::from_millis(1500));
        run.type_bytes(b"\x1b");
        let asked = Instant::now();
        while asked.elapsed() < Duration::from_secs(1) {
            if draws(&stats) > before {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    });
    assert!(written, "no frame of a key alone was counted");
    std::thread::sleep(Duration::from_millis(300));
    let drawn = draws(&stats);
    // Written at once, as `tmux send-keys ":qa" Enter` writes them: each key runs in a turn of its
    // own, a frame drawn after each but the Enter, which quits.
    run.type_bytes(b":qa\r");
    run.ended();
    assert!(draws(&stats) >= drawn + 3, "a frame for `:`, `q` and `a`: {drawn} then {}", draws(&stats));
}
