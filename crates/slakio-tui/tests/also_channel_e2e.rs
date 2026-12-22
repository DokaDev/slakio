//! A thread reply sent to its conversation too, with the real binary in a pseudo terminal
//! against the tests' fake Slack: `Ctrl+T` in the thread's composer, and the reply reaches the
//! fake with `reply_broadcast=true` (kept there as a `thread_broadcast`), shows in the thread and
//! in the conversation from Slack's own copy, and the next reply goes to the thread only; `m r` on
//! that copy in the conversation replies in its thread. Unix only.
//!
//! Input is written as a person types it: at most three keys a write (a longer burst reads as
//! pasted), each piece waited for on screen. When `script` cannot start, the test prints a
//! visible `SKIPPED` line and passes; with `SLAKIO_REQUIRE_PTY=1` it fails instead.
#![cfg(unix)]

#[path = "support/pty.rs"]
mod pty;

use pty::{COOKIE, Run, TOKEN};
use slakio_core::model::ConversationId;
use slakio_fake::FakeSlack;
use slakio_world::World;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// What an empty composer says while it is written in, as far as a narrow one shows it.
const EMPTY: &str = "Shift+Enter sends here";
/// The first send's question.
const FIRST_SEND: &str = "Enter now sends to Slack as you";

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
        let dir = std::env::temp_dir().join(format!("slakio-also-{}-{name}", std::process::id()));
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

    /// Each post's `reply_broadcast` field as sent, in order.
    fn reply_broadcast(&self) -> Vec<Option<String>> {
        let log = self.fake.log();
        let sent = log.iter().filter(|l| l.method() == "chat.postMessage");
        sent.map(|l| l.fields().into_iter().find(|(k, _)| *k == "reply_broadcast").map(|(_, v)| v.to_string()))
            .collect()
    }

    /// Each post's `thread_ts` field as sent, in order.
    fn thread_ts(&self) -> Vec<Option<String>> {
        let log = self.fake.log();
        let sent = log.iter().filter(|l| l.method() == "chat.postMessage");
        sent.map(|l| l.fields().into_iter().find(|(k, _)| *k == "thread_ts").map(|(_, v)| v.to_string())).collect()
    }

    /// `#deploys`'s id.
    fn deploys(&self) -> ConversationId {
        let s = self.world.snapshot();
        let ws = &s.workspaces[0].id;
        let c = s.conversations.iter().find(|c| &c.workspace == ws && c.name.line().into_string() == "deploys");
        c.expect("#deploys").id.clone()
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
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

#[test]
fn a_broadcast_reply_sends_reply_broadcast_true_and_the_channel_shows_it_from_the_frame() {
    let m = Machine::new("broadcast");
    let Some(mut run) = m.start() else { return };
    // `#deploys` opened from the list, its newest message's thread beside it, written in.
    run.wait_for("the list", |t| t.contains("deploys"));
    let screen = run.output();
    let (row, line) = screen.lines().enumerate().find(|(_, l)| l.contains("deploys")).expect("the row");
    let (x, y) = (line[..line.find("deploys").unwrap()].chars().count() + 2, row + 1);
    run.type_bytes(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    run.wait_for("its first page", |t| t.contains("Message #deploys") && !t.contains("Loading"));
    run.type_bytes(b"k\r");
    run.wait_for("its thread", |t| t.contains("Reply in thread") && t.contains("[ ] Also send to #deploys"));
    run.type_bytes(b"i");
    run.wait_for("writing the reply", |t| t.contains("INSERT") && t.contains(EMPTY));
    // `Ctrl+T`: the reply goes to the conversation too.
    run.type_bytes(b"\x14");
    run.wait_for("on", |t| t.contains("[x] Also send to #deploys"));
    type_text(&mut run, "zq both");
    run.type_bytes(b"\r");
    run.wait_for("the first send's question", |t| t.contains(FIRST_SEND) && t.contains("conversation."));
    std::thread::sleep(Duration::from_millis(800));
    run.type_bytes(b"\r");
    wait_until("posted", || m.fake.posts().len() == 1);
    assert_eq!(m.reply_broadcast(), [Some("true".to_string())]);
    let kept = m.fake.posts();
    let root = m.world.history(&m.deploys(), None, 1).0[0].ts.to_string();
    assert_eq!(kept[0].1["subtype"], "thread_broadcast", "{}", kept[0].1);
    assert_eq!(kept[0].1["thread_ts"].as_str(), Some(root.as_str()));
    // Off again for the next reply; in the thread from Slack's copy.
    run.wait_for("in the thread, off again", |t| {
        t.contains("zq both") && t.contains("[ ] Also send to #deploys") && !t.contains("Sending\u{2026}")
    });
    // The conversation shows it too, from the same copy: its newest message once its view is
    // brought to the newest (`G`; the thread opened from a message there held the view).
    run.type_bytes(b"\x1b");
    run.wait_for("Normal mode", |t| t.contains("NORMAL"));
    run.type_bytes(b"\x08");
    run.wait_for("the conversation", |t| t.contains("NORMAL"));
    run.type_bytes(b"G");
    run.wait_for("in both panes", |t| t.matches("zq both").count() == 2);
    // The next reply, written in the thread again without `Ctrl+T`: to the thread only.
    run.type_bytes(b"\x0c");
    std::thread::sleep(Duration::from_millis(200));
    run.type_bytes(b"i");
    run.wait_for("writing the next reply", |t| t.contains("INSERT") && t.contains(EMPTY));
    type_text(&mut run, "zq only");
    run.type_bytes(b"\r");
    // Kept after its request is logged: that is what is read next.
    wait_until("posted again", || m.fake.posts().len() == 2);
    assert_eq!(m.reply_broadcast(), [Some("true".to_string()), None]);
    assert!(m.fake.posts()[1].1.get("subtype").is_none(), "{}", m.fake.posts()[1].1);
    run.wait_for("in the thread only", |t| t.matches("zq only").count() == 1 && !t.contains("Sending\u{2026}"));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(run.output().matches("zq only").count(), 1, "{}", run.output());
    assert_eq!(m.posts(), 2, "nothing sent twice");
    run.type_bytes(b"\x1b");
    run.wait_for("Normal mode", |t| t.contains("NORMAL"));
    run.quit();
}

/// The reply's copy in the conversation, selected there: `m r` goes to the thread it replies in
/// (open beside it), never to a thread under the copy, and a reply typed there reaches the fake
/// with that thread's own message as its `thread_ts`.
#[test]
fn m_r_on_the_copy_in_the_conversation_replies_in_its_thread() {
    let m = Machine::new("copy");
    let Some(mut run) = m.start() else { return };
    run.wait_for("the list", |t| t.contains("deploys"));
    let screen = run.output();
    let (row, line) = screen.lines().enumerate().find(|(_, l)| l.contains("deploys")).expect("the row");
    let (x, y) = (line[..line.find("deploys").unwrap()].chars().count() + 2, row + 1);
    run.type_bytes(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    run.wait_for("its first page", |t| t.contains("Message #deploys") && !t.contains("Loading"));
    run.type_bytes(b"k\r");
    run.wait_for("its thread", |t| t.contains("Reply in thread") && t.contains("[ ] Also send to #deploys"));
    run.type_bytes(b"i");
    run.wait_for("writing the reply", |t| t.contains("INSERT") && t.contains(EMPTY));
    run.type_bytes(b"\x14");
    run.wait_for("on", |t| t.contains("[x] Also send to #deploys"));
    type_text(&mut run, "zq both");
    run.type_bytes(b"\r");
    run.wait_for("the first send's question", |t| t.contains(FIRST_SEND));
    std::thread::sleep(Duration::from_millis(800));
    run.type_bytes(b"\r");
    wait_until("posted", || m.posts() == 1);
    run.wait_for("in the thread", |t| t.contains("zq both") && !t.contains("Sending\u{2026}"));
    // In the conversation, its copy is the newest message: `G` selects it.
    run.type_bytes(b"\x1b");
    run.wait_for("Normal mode", |t| t.contains("NORMAL"));
    run.type_bytes(b"\x08");
    run.wait_for("the conversation", |t| t.contains("NORMAL"));
    run.type_bytes(b"G");
    run.wait_for("in both panes", |t| t.matches("zq both").count() == 2);
    run.type_bytes(b"m");
    run.type_bytes(b"r");
    run.wait_for("writing in its thread", |t| t.contains("INSERT") && t.contains(EMPTY));
    type_text(&mut run, "zq again");
    run.type_bytes(b"\r");
    wait_until("posted again", || m.posts() == 2);
    let root = m.world.history(&m.deploys(), None, 1).0[0].ts.to_string();
    assert_eq!(m.thread_ts(), [Some(root.clone()), Some(root)], "both replies in the thread");
    assert_eq!(m.reply_broadcast(), [Some("true".to_string()), None]);
    run.wait_for("applied in the thread", |t| t.contains("zq again") && !t.contains("Sending\u{2026}"));
    run.type_bytes(b"\x1b");
    run.wait_for("Normal mode", |t| t.contains("NORMAL"));
    run.quit();
}
