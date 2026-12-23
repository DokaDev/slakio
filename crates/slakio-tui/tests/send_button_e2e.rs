//! A click on a composer's Send button (`↵ Send`) with the real binary in a pseudo terminal,
//! against the tests' fake Slack: it sends as `Enter` does, so the first send in the workspace
//! asks first; a click on the button while that question is up sends nothing; the question's
//! `Enter` then sends the text once. Text and a click written together, as pasted bytes bring
//! them, send nothing and ask nothing. Unix only.
//!
//! Input is written as a person types it: at most three keys a write (a longer burst reads as
//! pasted), each piece waited for on screen; a click is a press, then its release in a later
//! write, as a hand lets go. When `script` cannot start, the test prints a visible `SKIPPED`
//! line and passes; with `SLAKIO_REQUIRE_PTY=1` it fails instead.
#![cfg(unix)]

#[path = "support/pty.rs"]
mod pty;

use pty::{COOKIE, Run, TOKEN};
use slakio_fake::FakeSlack;
use slakio_world::World;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The first send's question.
const FIRST_SEND: &str = "Enter now sends to Slack as you";
/// What an empty composer says while it is written in (the test's terminal answers no query of
/// the kitty keyboard protocol).
const EMPTY: &str = "Shift+Enter sends here";
/// The button.
const SEND: &str = "\u{21B5} Send";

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
    /// A machine of its own for test `name`, signed in to the fake's workspace.
    fn new(name: &str) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let world = World::new(7);
        let fake = rt.block_on(FakeSlack::start(World::new(7))).unwrap();
        let dir = std::env::temp_dir().join(format!("slakio-button-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("config").join("slakio")).unwrap();
        let ws = &world.snapshot().workspaces[0];
        let file = format!(
            "[[workspace]]\nteam = \"{}\"\nname = \"Fake\"\nhost = \"example.slack.com\"\nuser = \"{}\"\n",
            ws.id, ws.me
        );
        std::fs::write(dir.join("config").join("slakio").join("workspaces.toml"), file).unwrap();
        Self { _rt: rt, fake, world, dir }
    }

    fn start(&self) -> Option<Run> {
        let creds = format!("{}|{TOKEN}|{COOKIE}", self.world.snapshot().workspaces[0].id.as_str());
        let addr = self.fake.addr().to_string();
        let env = [("SLAKIO_TEST_CREDENTIALS", creds.as_str()), ("SLAKIO_TEST_SLACK_ADDR", addr.as_str())];
        let config = self.dir.join("config-1.toml");
        std::fs::write(&config, "icons = \"off\"\ncache = \"off\"\n").unwrap();
        Run::spawn(&self.dir, &config, &self.dir.join("typescript-1"), &env, (120, 40))
    }

    fn posts(&self) -> usize {
        self.fake.methods().iter().filter(|m| *m == "chat.postMessage").count()
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `still` holds all through a second and a half (checked as it goes).
fn holds_for_a_while(what: &str, still: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_millis(1_500);
    while Instant::now() < end {
        assert!(still(), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A left click at cell `(x, y)` (from 0), as the terminal reports a hand's: the press, then the
/// release in a later write.
fn click(run: &mut Run, (x, y): (usize, usize)) {
    let (x, y) = (x + 1, y + 1);
    run.type_bytes(format!("\x1b[<0;{x};{y}M").as_bytes());
    std::thread::sleep(Duration::from_millis(100));
    run.type_bytes(format!("\x1b[<0;{x};{y}m").as_bytes());
}

/// The pointer moved onto cell `(x, y)` (from 0), as the terminal reports it: input, so a click
/// right after is never the first after a long idle.
fn point(run: &mut Run, (x, y): (usize, usize)) {
    let (x, y) = (x + 1, y + 1);
    run.type_bytes(format!("\x1b[<35;{x};{y}M").as_bytes());
}

/// The cell in the middle of the Send button on the row that also shows `text`.
fn button(run: &Run, text: &str) -> (usize, usize) {
    let screen = run.output();
    let (row, line) = screen.lines().enumerate().find(|(_, l)| l.contains(text) && l.contains(SEND)).expect("it");
    (line[..line.find(SEND).unwrap()].chars().count() + 3, row)
}

/// Type `text` in the composer as a person does, each piece drawn before the next is written.
fn type_text(run: &mut Run, text: &str) {
    let chars: Vec<char> = text.chars().collect();
    let mut typed = String::new();
    for piece in chars.chunks(3) {
        let piece: String = piece.iter().collect();
        run.type_bytes(piece.as_bytes());
        typed.push_str(&piece);
        let want = format!("\u{203a} {typed}");
        run.wait_for("the text typed", |t| t.contains(&want));
    }
}

/// `#deploys` opened from the list, `text` typed in its composer, its Send button settled: the
/// button's cell.
fn written(run: &mut Run, text: &str) -> (usize, usize) {
    run.wait_for("the list", |t| t.contains("deploys"));
    let screen = run.output();
    let (row, line) = screen.lines().enumerate().find(|(_, l)| l.contains("deploys")).expect("the row");
    click(run, (line[..line.find("deploys").unwrap()].chars().count() + 1, row));
    run.wait_for("its first page", |t| t.contains("Message #deploys") && !t.contains("Loading"));
    run.type_bytes(b"i");
    run.wait_for("writing", |t| t.contains("INSERT") && t.contains(EMPTY) && !t.contains(SEND));
    type_text(run, text);
    run.wait_for("the Send button", |t| t.lines().any(|l| l.contains(text) && l.contains(SEND)));
    // Past the button's settle.
    std::thread::sleep(Duration::from_millis(600));
    button(run, text)
}

#[test]
fn a_click_on_send_asks_the_first_send_question_and_a_click_while_it_is_up_sends_nothing() {
    let m = Machine::new("first");
    let Some(mut run) = m.start() else { return };
    // The pointer onto the button, then the click.
    let at = written(&mut run, "zq clicked");
    point(&mut run, at);
    click(&mut run, at);
    run.wait_for("the first send's question", |t| t.contains(FIRST_SEND));
    assert_eq!(m.posts(), 0, "nothing before its yes");
    // A click on the button while the question is up: nothing answered, nothing sent.
    std::thread::sleep(Duration::from_millis(600));
    click(&mut run, at);
    holds_for_a_while("nothing sent while it is asked", || m.posts() == 0 && run.output().contains(FIRST_SEND));
    // Its yes sends the text, once.
    run.type_bytes(b"\r");
    wait_until("posted", || m.fake.posts().len() == 1);
    let kept = m.fake.posts();
    assert_eq!(kept[0].1["text"].as_str(), Some("zq clicked"), "{}", kept[0].1);
    run.wait_for("sent, the composer empty", |t| {
        t.contains("zq clicked") && !t.contains("Sending\u{2026}") && !t.contains(SEND) && !t.contains(FIRST_SEND)
    });
    holds_for_a_while("sent once", || m.posts() == 1);
    run.type_bytes(b"\x1b");
    run.wait_for("Normal mode", |t| t.contains("NORMAL"));
    run.quit();
}

#[test]
fn text_and_a_click_on_send_written_together_send_nothing_and_ask_nothing() {
    let m = Machine::new("together");
    let Some(mut run) = m.start() else { return };
    let at = written(&mut run, "zq typed");
    point(&mut run, at);
    // Text, a press and its release on the button in one write, as pasted bytes bring them.
    let (x, y) = (at.0 + 1, at.1 + 1);
    run.type_bytes(format!(" evil\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    run.wait_for("the text in the composer", |t| t.contains("zq typed evil"));
    holds_for_a_while("nothing sent, nothing asked", || m.posts() == 0 && !run.output().contains(FIRST_SEND));
    // A click: the first send's question; its yes sends the text, once.
    point(&mut run, at);
    click(&mut run, at);
    run.wait_for("the first send's question", |t| t.contains(FIRST_SEND));
    std::thread::sleep(Duration::from_millis(800));
    run.type_bytes(b"\r");
    wait_until("posted", || m.fake.posts().len() == 1);
    assert_eq!(m.fake.posts()[0].1["text"].as_str(), Some("zq typed evil"));
    holds_for_a_while("sent once", || m.posts() == 1);
    run.type_bytes(b"\x1b");
    run.wait_for("Normal mode", |t| t.contains("NORMAL"));
    run.quit();
}
