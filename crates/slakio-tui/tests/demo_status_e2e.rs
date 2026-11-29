//! The real binary's `--demo` (network off) in a pseudo terminal, on this machine's clock: the
//! demo's statuses that end are moved to after the run's own date, so the DMs list still shows
//! Minsu Kim's 🌴 whenever the test runs. Unix only.

#![cfg(unix)]

#[path = "support/pty.rs"]
mod pty;

use pty::Run;
use std::path::PathBuf;

/// A scratch directory of its own, removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_demo_status_holds_on_the_run_clock() {
    let dir = std::env::temp_dir().join(format!("slakio-demo-status-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let scratch = Scratch(dir);
    let config = scratch.0.join("config.toml");
    std::fs::write(&config, "icons = \"off\"\ncache = \"off\"\n").unwrap();
    let out = scratch.0.join("typescript");
    let env = [("SLAKIO_NETWORK", "off")];
    let Some(mut run) = Run::spawn_with(&scratch.0, &config, &out, &env, (120, 40), "--demo") else { return };
    run.wait_for("the demo", |s| s.contains("backend"));
    run.type_bytes(b" d");
    run.wait_for("the DMs", |s| s.contains(" DMs ") && s.contains("Minsu Kim"));
    let screen = run.output();
    let row = screen.lines().find(|l| l.contains("Minsu Kim")).unwrap_or_default();
    assert!(row.contains('\u{1f334}'), "Minsu Kim's status shows on the run's clock: {row:?}\n{screen}");
    run.quit();
}
