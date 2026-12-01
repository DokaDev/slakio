//! Reacting with the real binary in a pseudo terminal, against the tests' fake Slack: `:react`
//! and `:unreact` on the newest message of the open conversation each send one write and the
//! chip follows, and so does an emoji picked in the picker by its Korean name; with the network
//! switched off while a write is on its way, the status line says it is not sure the reaction
//! was sent, and nothing is sent again. Unix only.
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
use std::time::{Duration, Instant};

/// The sloth: no reaction of the fake's world uses it.
const SLOTH: &str = "\u{1F9A5}";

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
    /// A machine of its own for test `name` (tests run at once in one process).
    fn new(name: &str) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let world = World::new(7);
        let fake = rt.block_on(FakeSlack::start(World::new(7))).unwrap();
        let dir = std::env::temp_dir().join(format!("slakio-react-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config = dir.join("config").join("slakio");
        std::fs::create_dir_all(&config).unwrap();
        let ws = &world.snapshot().workspaces[0];
        let file = format!(
            "[[workspace]]\nteam = \"{}\"\nname = \"Fake\"\nhost = \"example.slack.com\"\nuser = \"{}\"\n",
            ws.id, ws.me
        );
        std::fs::write(config.join("workspaces.toml"), file).unwrap();
        std::fs::write(dir.join("config.toml"), "icons = \"off\"\ncache = \"off\"\n").unwrap();
        Self { _rt: rt, fake, world, dir }
    }

    fn start(&self) -> Option<Run> {
        let ws = &self.world.snapshot().workspaces[0];
        let creds = format!("{}|{TOKEN}|{COOKIE}", ws.id);
        let addr = self.fake.addr().to_string();
        let env = [("SLAKIO_TEST_CREDENTIALS", creds.as_str()), ("SLAKIO_TEST_SLACK_ADDR", addr.as_str())];
        Run::spawn(&self.dir, &self.dir.join("config.toml"), &self.dir.join("typescript"), &env, (120, 40))
    }

    fn calls(&self, method: &str) -> usize {
        self.fake.methods().iter().filter(|m| *m == method).count()
    }

    /// `#deploys` opened from the list, its first page in, its newest message selected.
    fn open_deploys(&self, run: &mut Run) {
        run.wait_for("the list", |t| t.contains("deploys"));
        let screen = run.output();
        let (row, line) = screen.lines().enumerate().find(|(_, l)| l.contains("deploys")).expect("the row");
        let (x, y) = (line[..line.find("deploys").unwrap()].chars().count() + 2, row + 1);
        run.type_bytes(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
        wait_until("the channel opened", || self.calls("conversations.view") >= 1);
        run.wait_for("its first page", |t| t.contains("Message #deploys") && !t.contains("Loading"));
        run.type_bytes(b"k");
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// How long a test watches that nothing more happens (a write sent late, an echo counted twice).
const WATCH: Duration = Duration::from_secs(3);

/// `still` holds all through [`WATCH`] (checked as it goes): a send or a redraw that comes late
/// is seen, and nothing waits for it to fail.
fn holds_for_a_while(what: &str, still: impl Fn() -> bool) {
    let end = Instant::now() + WATCH;
    while Instant::now() < end {
        assert!(still(), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A sloth chip with the count `n` on screen.
fn chip(t: &str, n: u32) -> bool {
    t.lines().any(|l| l.split(SLOTH).nth(1).is_some_and(|r| r.trim_start().starts_with(&n.to_string())))
}

#[test]
fn react_and_unreact_round_trip_against_the_fake() {
    let m = Machine::new("round-trip");
    let Some(mut run) = m.start() else { return };
    m.open_deploys(&mut run);
    assert!(!run.output().contains(SLOTH), "no such reaction before");
    run.type_bytes(b":react sloth\r");
    run.wait_for("applied", |t| t.contains("Reacted with :sloth:") && chip(t, 1));
    assert_eq!(m.calls("reactions.add"), 1);
    run.type_bytes(b":unreact :sloth:\r");
    run.wait_for("removed", |t| t.contains("Removed your :sloth:") && !t.contains(SLOTH));
    assert_eq!(m.calls("reactions.remove"), 1);
    // The echoes of both come over the socket: counted once, nothing more sent.
    holds_for_a_while("no chip back, no write more", || {
        !run.output().contains(SLOTH) && (m.calls("reactions.add"), m.calls("reactions.remove")) == (1, 1)
    });
    run.quit();
}

#[test]
fn pick_an_emoji_by_korean_name_and_it_reaches_the_fake() {
    let m = Machine::new("picker");
    let Some(mut run) = m.start() else { return };
    m.open_deploys(&mut run);
    run.type_bytes(b"e");
    run.wait_for("the picker", |t| t.contains("Frequently used"));
    // The sloth's Korean name, typed as text.
    run.type_bytes("\u{B098}\u{BB34}\u{B298}\u{BCF4}".as_bytes());
    run.wait_for("found", |t| t.contains(":sloth:"));
    run.type_bytes(b"\r");
    run.wait_for("applied", |t| t.contains("Reacted with :sloth:") && chip(t, 1));
    let adds: Vec<_> = m.fake.log().into_iter().filter(|l| l.method() == "reactions.add").collect();
    assert_eq!(adds.len(), 1);
    assert!(adds[0].body.split('&').any(|p| p == "name=sloth"), "{}", adds[0].body);
    holds_for_a_while("one write only", || m.calls("reactions.add") == 1);
    run.quit();
}

#[test]
fn net_off_mid_write_shows_unknown() {
    let m = Machine::new("net-off");
    let Some(mut run) = m.start() else { return };
    m.open_deploys(&mut run);
    // The write is answered only long after every wait below gives up: only switching the
    // network off ends it, however slow the machine is.
    m.fake.fail_next("reactions.add", Fault::Late(Duration::from_secs(120)));
    run.type_bytes(b":react sloth\r");
    wait_until("the write sent", || m.calls("reactions.add") == 1);
    run.wait_for("drawn at once", |t| chip(t, 1));
    run.type_bytes(b":net off\r");
    run.wait_for("not sure", |t| t.contains("Not sure the reaction was sent"));
    assert!(chip(&run.output(), 1), "the user's last word stays drawn");
    // Nothing is sent again, nor read: the network is off. The gesture says so, then `r` and
    // the help's key are handled in order (the help showing says `r` was).
    let asked = m.fake.log().len();
    run.type_bytes(b":react sloth\r");
    run.wait_for("the gesture refused", |t| t.contains("Network is off: nothing was sent"));
    run.type_bytes(b"r?");
    run.wait_for("r handled", |t| t.contains("Enter run · / search"));
    holds_for_a_while("nothing sent nor read", || m.fake.log().len() == asked);
    assert_eq!(m.calls("reactions.add"), 1);
    run.type_bytes(b"?");
    run.wait_for("the help closed", |t| !t.contains("Enter run · / search"));
    run.quit();
}
