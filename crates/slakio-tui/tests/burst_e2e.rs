//! The real binary's `--demo` (network off) in a pseudo terminal: input read in bursts. Keys
//! written together are read as one burst, and a key written after it, with nothing else to wake
//! the binary, is still read at once. Unix only.

#![cfg(unix)]

#[path = "support/pty.rs"]
mod pty;

use pty::Run;
use std::path::PathBuf;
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
