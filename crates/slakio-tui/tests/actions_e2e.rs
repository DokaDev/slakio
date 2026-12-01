//! The actions on a message with the real binary in a pseudo terminal, against the tests' fake
//! Slack: `m` then `1` sends one reaction, the first quick reaction; a right-click on a message
//! opens the menu of its actions and sends nothing, and Esc closes it; `c` puts a link to the
//! message on the clipboard, read here from what the binary writes to the terminal (OSC 52), so
//! no clipboard of the machine is touched. Unix only.
//!
//! When `script` cannot start, each test prints a visible `SKIPPED` line and passes; with
//! `SLAKIO_REQUIRE_PTY=1` (CI on Linux and macOS) it fails instead.
#![cfg(unix)]

#[path = "support/pty.rs"]
mod pty;

use pty::{COOKIE, Run, TOKEN};
use slakio_fake::FakeSlack;
use slakio_world::World;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The sloth: no reaction of the fake's world uses it, so it shows only where slakio offers it.
const SLOTH: &str = "\u{1F9A5}";
/// The menu's title.
const MENU: &str = "Message actions";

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
    /// A machine of its own for test `name` (tests run at once in one process). The user's
    /// "Frequently used" list puts the sloth first, so it is the first quick reaction.
    fn new(name: &str) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let world = World::new(7);
        let fake = rt.block_on(FakeSlack::start(World::new(7))).unwrap();
        let dir = std::env::temp_dir().join(format!("slakio-actions-{}-{name}", std::process::id()));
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
        let emoji_use = dir.join("state").join("slakio").join("emoji-use");
        std::fs::create_dir_all(&emoji_use).unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        std::fs::write(emoji_use.join(format!("{}.tsv", ws.id)), format!("sloth\t100\t{now}\n")).unwrap();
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

    /// The writes the fake was asked for (a reaction added or removed).
    fn writes(&self) -> usize {
        self.calls("reactions.add") + self.calls("reactions.remove")
    }

    /// `#deploys`' id in the fake's world.
    fn deploys(&self) -> String {
        let s = self.world.snapshot();
        s.conversations
            .iter()
            .find(|c| c.workspace == s.workspaces[0].id && c.name == "deploys")
            .unwrap()
            .id
            .to_string()
    }

    /// Everything the binary wrote to its terminal so far.
    fn written(&self) -> String {
        std::fs::read(self.dir.join("typescript")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
    }

    /// `#deploys` opened from the list, its first page in, its newest message selected, and the
    /// sloth offered (its file read).
    fn open_deploys(&self, run: &mut Run) {
        run.wait_for("the list", |t| t.contains("deploys"));
        let screen = run.output();
        let (row, line) = screen.lines().enumerate().find(|(_, l)| l.contains("deploys")).expect("the row");
        let (x, y) = (line[..line.find("deploys").unwrap()].chars().count() + 2, row + 1);
        run.type_bytes(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
        wait_until("the channel opened", || self.calls("conversations.view") >= 1);
        run.wait_for("its first page", |t| t.contains("Message #deploys") && !t.contains("Loading"));
        run.type_bytes(b"k");
        run.wait_for("the sloth offered on the selected message", |t| t.contains(SLOTH));
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// How long a test watches that nothing more happens (a write sent late).
const WATCH: Duration = Duration::from_secs(3);

/// `still` holds all through [`WATCH`] (checked as it goes).
fn holds_for_a_while(what: &str, still: impl Fn() -> bool) {
    let end = Instant::now() + WATCH;
    while Instant::now() < end {
        assert!(still(), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The text of each OSC 52 sequence (`ESC ] 52 ; c ; <base64> BEL`) in `t`, decoded.
fn clipboard(t: &str) -> Vec<String> {
    t.split("\x1b]52;c;").skip(1).filter_map(|rest| rest.split_once('\x07')).map(|(b64, _)| decode(b64)).collect()
}

/// Standard base64 with padding.
fn decode(b64: &str) -> String {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => panic!("not base64: {b64:?}"),
    };
    let mut out = Vec::new();
    for chunk in b64.trim_end_matches('=').as_bytes().chunks(4) {
        let bits = chunk.iter().enumerate().fold(0u32, |acc, (i, c)| acc | u32::from(value(*c)) << (18 - 6 * i));
        out.extend_from_slice(&bits.to_be_bytes()[1..chunk.len()]);
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn m_then_1_sends_the_first_quick_reaction_once() {
    let m = Machine::new("quick");
    let Some(mut run) = m.start() else { return };
    m.open_deploys(&mut run);
    run.type_bytes(b"m1");
    run.wait_for("applied", |t| t.contains("Reacted with :sloth:"));
    let adds: Vec<_> = m.fake.log().into_iter().filter(|l| l.method() == "reactions.add").collect();
    assert_eq!(adds.len(), 1);
    assert!(adds[0].body.split('&').any(|p| p == "name=sloth"), "{}", adds[0].body);
    holds_for_a_while("one write only", || m.writes() == 1);
    run.quit();
}

#[test]
fn right_click_opens_the_menu_and_sends_nothing() {
    let m = Machine::new("menu");
    let Some(mut run) = m.start() else { return };
    m.open_deploys(&mut run);
    // The selected message's header row (the strip offers the sloth there).
    let screen = run.output();
    let (row, line) = screen.lines().enumerate().find(|(_, l)| l.contains(SLOTH)).expect("the strip's row");
    let x = line[..line.find(SLOTH).unwrap()].chars().count().saturating_sub(10).max(1);
    let y = row + 1;
    run.type_bytes(format!("\x1b[<2;{x};{y}M\x1b[<2;{x};{y}m").as_bytes());
    run.wait_for("the menu", |t| t.contains(MENU) && t.contains("Copy a link to the message"));
    holds_for_a_while("nothing sent", || m.writes() == 0);
    run.type_bytes(b"\x1b");
    run.wait_for("the menu closed", |t| !t.contains(MENU));
    assert_eq!(m.writes(), 0);
    run.quit();
}

#[test]
fn c_puts_a_link_to_the_message_on_the_clipboard_through_the_terminal() {
    let m = Machine::new("copy-link");
    let Some(mut run) = m.start() else { return };
    m.open_deploys(&mut run);
    assert!(clipboard(&m.written()).is_empty(), "nothing copied before");
    run.type_bytes(b"c");
    wait_until("the link copied", || !clipboard(&m.written()).is_empty());
    let copied = clipboard(&m.written());
    assert_eq!(copied.len(), 1, "{copied:?}");
    let prefix = format!("https://example.slack.com/archives/{}/p", m.deploys());
    let digits = copied[0].strip_prefix(&prefix).unwrap_or_else(|| panic!("{:?} starts {prefix}", copied[0]));
    assert!(digits.len() == 16 && digits.bytes().all(|b| b.is_ascii_digit()), "{:?}", copied[0]);
    assert_eq!(m.writes(), 0);
    run.quit();
}
