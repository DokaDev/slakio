//! `SLAKIO_WRITES`, as the binary reads it at start: a value it does not understand stops it
//! before anything else happens (a typo must not leave writes on), and `off` is understood.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// A scratch directory of its own, removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("slakio-writes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir)
}

/// `slakio logout` (it ends at once, after the switches are read) with `SLAKIO_WRITES=writes`,
/// every directory inside `dir`, credentials in memory, the network off; killed after 30 s.
fn logout(dir: &Path, writes: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_slakio"))
        .arg("logout")
        .env("SLAKIO_WRITES", writes)
        .env("SLAKIO_NETWORK", "off")
        .env("SLAKIO_SECRET_STORE", "memory")
        .env("SLAKIO_TEST_OPENER", if cfg!(windows) { "hostname.exe" } else { "/usr/bin/false" })
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("LC_ALL", "en_US.UTF-8")
        .env_remove("SLAKIO_TEST_SLACK_ADDR")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

#[test]
fn slakio_writes_bad_value_exits_and_off_wins() {
    let dir = scratch("bad");
    let out = logout(&dir.0, "maybe");
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{said}");
    assert!(said.contains("SLAKIO_WRITES=maybe is not understood (on or off)"), "{said}");
    assert!(String::from_utf8_lossy(&out.stdout).is_empty(), "nothing else happened");
    for understood in ["off", "OFF", "on"] {
        let out = logout(&dir.0, understood);
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{understood}: {said}");
        assert!(!said.contains("SLAKIO_WRITES"), "{understood}: {said}");
    }
}
