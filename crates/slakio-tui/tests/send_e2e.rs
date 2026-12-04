//! Sending messages with the real binary in a pseudo terminal, against the tests' fake Slack:
//! text typed in the composer reaches the fake once, escaped, as typed (Korean committed with the
//! Enter too), a reply under its thread; a post whose answer is lost is read back and never sent
//! twice; `SLAKIO_WRITES=off` and the setting send nothing; the first send asks once per
//! account in each workspace until a logout; a paste never sends and never carries a control character; a
//! broadcast goes only once confirmed; nothing typed or sent is written to disk. Unix only.
//!
//! Input is written as a person types it: a burst of more than three keys reads as pasted, so
//! text goes in short pieces, each waited for on screen, and its Enter in a write of its own. A
//! question whose yes sends holds that answer for 300 ms after it appears, so it is answered
//! after a pause past that.
//!
//! When `script` cannot start, each test prints a visible `SKIPPED` line and passes; with
//! `SLAKIO_REQUIRE_PTY=1` (CI on Linux and macOS) it fails instead.
#![cfg(unix)]

#[path = "support/pty.rs"]
mod pty;

use pty::{COOKIE, Run, TOKEN, dirs};
use serde_json::Value;
use slakio_fake::{Broadcast, Echo, FakeSlack, Fault};
use slakio_world::World;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The first send's question.
const FIRST_SEND: &str = "Enter now sends to Slack as you";
/// What the first send's question and an empty composer written in say: the test's terminal
/// answers no query of the kitty keyboard protocol, so there `Shift+Enter` sends, as `Enter` does.
const SHIFT_ENTER: &str = "Shift+Enter sends here \u{b7} Ctrl+J newline";
/// What an empty composer says while it is written in, as far as a narrow one shows it (the
/// thread beside cuts the newline key).
const EMPTY: &str = "Shift+Enter sends here";
/// What an empty composer says while it is written in and sending is off.
const SENDING_OFF: &str = "Sending is off: Enter keeps the text";
/// The config every run gets: no icons, no cache (a test that wants one writes its own).
const CONFIG: &str = "icons = \"off\"\ncache = \"off\"\n";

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
        let dir = std::env::temp_dir().join(format!("slakio-send-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("config").join("slakio")).unwrap();
        let m = Self { _rt: rt, fake, world, dir };
        m.sign_in();
        m
    }

    /// The workspaces file names the fake's workspace (as a sign-in writes it).
    fn sign_in(&self) {
        let ws = &self.world.snapshot().workspaces[0];
        let file = format!(
            "[[workspace]]\nteam = \"{}\"\nname = \"Fake\"\nhost = \"example.slack.com\"\nuser = \"{}\"\n",
            ws.id, ws.me
        );
        std::fs::write(self.dir.join("config").join("slakio").join("workspaces.toml"), file).unwrap();
    }

    fn team(&self) -> String {
        self.world.snapshot().workspaces[0].id.as_str().to_string()
    }

    /// Run `n` of the binary with `config` and `extra` in its environment.
    fn start_with(&self, n: usize, config: &str, extra: &[(&str, &str)]) -> Option<Run> {
        let creds = format!("{}|{TOKEN}|{COOKIE}", self.team());
        let addr = self.fake.addr().to_string();
        let mut env = vec![("SLAKIO_TEST_CREDENTIALS", creds.as_str()), ("SLAKIO_TEST_SLACK_ADDR", addr.as_str())];
        env.extend_from_slice(extra);
        let file = self.dir.join(format!("config-{n}.toml"));
        std::fs::write(&file, config).unwrap();
        Run::spawn(&self.dir, &file, &self.dir.join(format!("typescript-{n}")), &env, (120, 40))
    }

    fn start(&self) -> Option<Run> {
        self.start_with(1, CONFIG, &[])
    }

    fn calls(&self, method: &str) -> usize {
        self.fake.methods().iter().filter(|m| *m == method).count()
    }

    /// Every message the fake kept from a post, in order.
    fn posts(&self) -> Vec<Value> {
        self.fake.posts().into_iter().map(|(_, m)| m).collect()
    }

    /// `#deploys`'s id.
    fn deploys(&self) -> String {
        let s = self.world.snapshot();
        let ws = &s.workspaces[0].id;
        let c = s.conversations.iter().find(|c| &c.workspace == ws && c.name.line().into_string() == "deploys");
        c.expect("#deploys").id.as_str().to_string()
    }

    /// The flag of the first send of the user signed in to the fake's workspace.
    fn flag(&self) -> PathBuf {
        let me = &self.world.snapshot().workspaces[0].me;
        self.flags().join(format!("{}.{me}", self.team()))
    }

    /// The folder of the first-send flags.
    fn flags(&self) -> PathBuf {
        self.dir.join("state").join("slakio").join("first-send")
    }

    /// `#deploys` opened from the list, its first page in, the keyboard in its composer.
    fn write_in_deploys(&self, run: &mut Run) {
        run.wait_for("the list", |t| t.contains("deploys"));
        let screen = run.output();
        let (row, line) = screen.lines().enumerate().find(|(_, l)| l.contains("deploys")).expect("the row");
        let (x, y) = (line[..line.find("deploys").unwrap()].chars().count() + 2, row + 1);
        run.type_bytes(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
        run.wait_for("its first page", |t| t.contains("Message #deploys") && !t.contains("Loading"));
        run.type_bytes(b"i");
        run.wait_for("writing", |t| t.contains("INSERT") && (t.contains(SHIFT_ENTER) || t.contains(SENDING_OFF)));
    }

    /// `slakio logout` as a user runs it.
    fn logout(&self) -> String {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_slakio"));
        cmd.arg("logout").env("SLAKIO_TEST_SLACK_ADDR", self.fake.addr().to_string());
        dirs(&mut cmd, &self.dir);
        let out = cmd.stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// How long a test watches that nothing more happens (a post sent late, or twice).
const WATCH: Duration = Duration::from_secs(3);

/// `still` holds all through [`WATCH`] (checked as it goes).
fn holds_for_a_while(what: &str, still: impl Fn() -> bool) {
    let end = Instant::now() + WATCH;
    while Instant::now() < end {
        assert!(still(), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `text` as the screen holds it: a wide character's second cell is a blank of its own.
fn shown(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            let wide = unicode_width::UnicodeWidthChar::width(c) == Some(2);
            std::iter::once(c).chain(wide.then_some(' '))
        })
        .collect()
}

/// Type `text` as a person does: at most three keys a write (a longer burst reads as pasted),
/// each piece drawn after `prefix` before the next is written.
fn type_after(run: &mut Run, prefix: &str, text: &str) {
    let chars: Vec<char> = text.chars().collect();
    let mut typed = String::new();
    for piece in chars.chunks(3) {
        let piece: String = piece.iter().collect();
        run.type_bytes(piece.as_bytes());
        typed.push_str(&piece);
        let want = format!("{prefix}{}", shown(&typed));
        run.wait_for("the text typed", |t| t.contains(&want));
    }
}

/// Type `text` in the composer.
fn type_text(run: &mut Run, text: &str) {
    type_after(run, "\u{203a} ", text);
}

/// Run command `cmd` from the command line, typed as a person does (a command written in one go
/// reads as pasted, and so would the composer's next `Enter` within a moment of it).
fn command(run: &mut Run, cmd: &str) {
    run.type_bytes(b":");
    run.wait_for("the command line", |t| t.contains("COMMAND"));
    type_after(run, ": ", cmd);
    run.type_bytes(b"\r");
    run.wait_for("the command run", |t| !t.contains("COMMAND"));
}

/// The question titled `title` is up: wait past its hold, then answer it with `key`.
fn answer(run: &mut Run, title: &str, key: &[u8]) {
    run.wait_for(title, |t| t.contains(title));
    std::thread::sleep(Duration::from_millis(400));
    run.type_bytes(key);
    run.wait_for("the question answered", |t| !t.contains(title));
}

/// `Enter` in the composer, and the first send's question answered yes.
fn send_first(run: &mut Run) {
    run.type_bytes(b"\r");
    // The question says it too (the composer holds the text: not from there).
    run.wait_for("Shift+Enter in the question", |t| t.contains(FIRST_SEND) && t.contains(SHIFT_ENTER));
    answer(run, FIRST_SEND, b"\r");
}

/// `text` sent stands in place: the composer empty, no row of it left.
fn in_place(t: &str, text: &str) -> bool {
    t.contains(EMPTY) && t.contains(&shown(text)) && no_mark(t)
}

/// No row of a message sent from here says what is known of it: on its way, sent but not placed
/// (`Sent` beside its text or on a row of its own), not known, or not sent.
fn no_mark(t: &str) -> bool {
    let sent = |l: &str| l.trim_end_matches(|c: char| c.is_whitespace() || c == '\u{2502}').ends_with(" Sent");
    !t.contains("Sending\u{2026}") && !t.contains("Not sure") && !t.contains("Not sent") && !t.lines().any(sent)
}

/// Out of the composer: `Esc` alone, then Normal mode.
fn normal(run: &mut Run) {
    run.type_bytes(b"\x1b");
    run.wait_for("Normal mode", |t| t.contains("NORMAL"));
}

/// `:qa` with a message not sent: asked, quit anyway.
fn quit_unsent(mut run: Run) {
    normal(&mut run);
    run.type_bytes(b":qa\r");
    run.wait_for("asked", |t| t.contains("Quit slakio?"));
    run.type_bytes(b"y");
    run.ended();
}

#[test]
fn a_typed_message_reaches_the_fake_once_with_the_escaped_text() {
    let m = Machine::new("typed");
    let Some(mut run) = m.start() else { return };
    m.write_in_deploys(&mut run);
    type_text(&mut run, "a < b & c");
    send_first(&mut run);
    wait_until("posted", || m.calls("chat.postMessage") == 1);
    run.wait_for("in place", |t| in_place(t, "a < b & c"));
    let posts = m.posts();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0]["text"], "a &lt; b &amp; c", "escaped once, as Slack wants it");
    assert!(posts[0]["client_msg_id"].is_string(), "{}", posts[0]);
    assert!(posts[0].get("thread_ts").is_none(), "to the conversation: {}", posts[0]);
    assert_eq!(m.fake.posts()[0].0, m.deploys());
    let sent: Vec<_> = m.fake.log().into_iter().filter(|l| l.method() == "chat.postMessage").collect();
    assert!(sent[0].body.split('&').any(|p| p == "parse=none"), "{}", sent[0].body);
    assert!(m.fake.post_extra_fields().is_empty());
    holds_for_a_while("posted once, shown once", || {
        m.calls("chat.postMessage") == 1 && run.output().matches("a < b & c").count() == 1
    });
    normal(&mut run);
    run.quit();
}

#[test]
fn a_thread_reply_reaches_the_fake_with_thread_ts_and_shows_in_the_thread() {
    let m = Machine::new("reply");
    let Some(mut run) = m.start() else { return };
    m.write_in_deploys(&mut run);
    // The newest message, its thread opened beside, written in.
    normal(&mut run);
    run.type_bytes(b"k\r");
    run.wait_for("its thread", |t| t.contains("Reply in thread"));
    run.type_bytes(b"i");
    run.wait_for("writing the reply", |t| t.contains("INSERT") && t.contains(EMPTY));
    type_text(&mut run, "zq on it");
    send_first(&mut run);
    wait_until("posted", || m.calls("chat.postMessage") == 1);
    run.wait_for("in the thread", |t| in_place(t, "zq on it"));
    let deploys = slakio_core::model::ConversationId::new(m.deploys());
    let root = m.world.history(&deploys, None, 1).0[0].ts;
    let posts = m.posts();
    assert_eq!(posts.len(), 1);
    assert_eq!(
        (posts[0]["thread_ts"].as_str(), posts[0]["text"].as_str()),
        (Some(&*root.to_string()), Some("zq on it"))
    );
    assert!(posts[0].get("subtype").is_none(), "a reply only, not also sent to the channel");
    holds_for_a_while("posted once, shown once", || {
        m.calls("chat.postMessage") == 1 && run.output().matches("zq on it").count() == 1
    });
    normal(&mut run);
    run.quit();
}

#[test]
fn korean_typed_through_the_pty_is_sent_whole() {
    // "Hello" in Korean: the first syllables as an input method commits them, the last one in
    // the same write as the Enter.
    const HELLO: &str = "\u{C548}\u{B155}\u{D558}\u{C138}\u{C694}";
    let m = Machine::new("korean");
    let Some(mut run) = m.start() else { return };
    m.write_in_deploys(&mut run);
    type_text(&mut run, "\u{C548}\u{B155}\u{D558}\u{C138}");
    run.type_bytes("\u{C694}\r".as_bytes());
    answer(&mut run, FIRST_SEND, b"\r");
    wait_until("posted", || m.calls("chat.postMessage") == 1);
    run.wait_for("in place", |t| in_place(t, HELLO));
    assert_eq!(m.posts()[0]["text"], HELLO, "whole: the last syllable too");
    holds_for_a_while("posted once", || m.calls("chat.postMessage") == 1);
    normal(&mut run);
    run.quit();
}

#[test]
fn a_hung_post_shows_unknown_then_sent_from_the_reread_and_is_never_posted_twice() {
    let m = Machine::new("hung");
    // Kept by the fake, its answer never sent; and no live copy of it.
    m.fake.fail_next("chat.postMessage", Fault::AppliedThenHang);
    m.fake.set_post_echo(Echo::Never);
    let Some(mut run) = m.start() else { return };
    m.write_in_deploys(&mut run);
    type_text(&mut run, "zq is it there");
    send_first(&mut run);
    wait_until("posted", || m.calls("chat.postMessage") == 1);
    run.wait_for("on its way", |t| t.contains("Sending\u{2026}"));
    // A busy channel: what the catch-up after the network comes back reads is newer than it.
    m.fake.fill(&m.deploys(), 30);
    normal(&mut run);
    command(&mut run, "net off");
    run.wait_for("not known", |t| t.contains("Not sure it was sent"));
    command(&mut run, "net on");
    // Read back from before it was sent, 5 s on: there, by its id; sent.
    run.wait_for("sent", |t| t.contains("zq is it there") && no_mark(t));
    let reads = m.fake.log().into_iter().filter(|l| l.method() == "conversations.history");
    let rechecks = reads.filter(|l| l.body.split('&').any(|p| p.starts_with("oldest="))).count();
    assert_eq!(rechecks, 1, "read back once, from before it was sent");
    assert_eq!(m.posts().iter().filter(|p| p["text"] == "zq is it there").count(), 1);
    holds_for_a_while("never posted again", || {
        m.calls("chat.postMessage") == 1 && run.output().matches("zq is it there").count() == 1
    });
    run.quit();
}

#[test]
fn with_slakio_writes_off_nothing_is_posted() {
    let m = Machine::new("writes-off");
    let Some(mut run) = m.start_with(1, CONFIG, &[("SLAKIO_WRITES", "off")]) else { return };
    m.write_in_deploys(&mut run);
    assert!(run.output().contains(SENDING_OFF), "the empty composer says so: {}", run.output());
    type_text(&mut run, "stay here");
    run.type_bytes(b"\r");
    run.wait_for("says why", |t| t.contains("Sending is switched off for this run"));
    assert!(run.output().contains("\u{203a} stay here"), "the text kept: {}", run.output());
    holds_for_a_while("nothing posted", || m.calls("chat.postMessage") == 0 && !run.output().contains(FIRST_SEND));
    quit_unsent(run);
    // The setting, through the binary: off sends nothing, on sends.
    let Some(mut run) = m.start_with(2, CONFIG, &[]) else { return };
    m.write_in_deploys(&mut run);
    normal(&mut run);
    command(&mut run, "set messages=off");
    run.type_bytes(b"i");
    run.wait_for("writing", |t| t.contains("INSERT"));
    type_text(&mut run, "zq not now");
    run.type_bytes(b"\r");
    run.wait_for("says why", |t| t.contains("Sending messages is off: :set messages=on"));
    holds_for_a_while("nothing posted", || m.calls("chat.postMessage") == 0);
    normal(&mut run);
    command(&mut run, "set messages=on");
    run.type_bytes(b"i");
    run.wait_for("writing", |t| t.contains("INSERT") && t.contains("\u{203a} zq not now"));
    send_first(&mut run);
    wait_until("posted", || m.calls("chat.postMessage") == 1);
    run.wait_for("in place", |t| in_place(t, "zq not now"));
    normal(&mut run);
    run.quit();
}

#[test]
fn the_first_send_asks_once_per_workspace_and_logout_forgets_it() {
    let m = Machine::new("first-send");
    let Some(mut run) = m.start_with(1, CONFIG, &[]) else { return };
    m.write_in_deploys(&mut run);
    type_text(&mut run, "zq first");
    send_first(&mut run);
    run.wait_for("in place", |t| in_place(t, "zq first"));
    normal(&mut run);
    run.quit();
    assert_eq!(std::fs::read(m.flag()).unwrap(), b"accepted\n", "the yes kept, and nothing else");
    assert!(!m.flags().join(m.team()).exists(), "kept for the user, not the whole workspace");
    // The next run sends at once: nothing asked.
    let Some(mut run) = m.start_with(2, CONFIG, &[]) else { return };
    m.write_in_deploys(&mut run);
    type_text(&mut run, "zq second");
    run.type_bytes(b"\r");
    wait_until("posted without a question", || m.calls("chat.postMessage") == 2);
    run.wait_for("in place", |t| in_place(t, "zq second"));
    assert!(!run.output().contains(FIRST_SEND));
    normal(&mut run);
    run.quit();
    // Signed out: the yes goes with the sign-in; signed in again, the first send asks again.
    assert!(m.logout().contains("Signed out"));
    assert!(!m.flag().exists(), "the flag is removed");
    // A flag an earlier slakio kept for the whole workspace (in a folder of the user's own) does
    // not say who said yes: it asks.
    std::os::unix::fs::DirBuilderExt::mode(std::fs::DirBuilder::new().recursive(true), 0o700)
        .create(m.flags())
        .unwrap();
    std::fs::write(m.flags().join(m.team()), b"accepted\n").unwrap();
    m.sign_in();
    let Some(mut run) = m.start_with(3, CONFIG, &[]) else { return };
    m.write_in_deploys(&mut run);
    type_text(&mut run, "zq third");
    run.type_bytes(b"\r");
    answer(&mut run, FIRST_SEND, b"\x1b");
    assert!(run.output().contains("\u{203a} zq third"), "back to editing, the text kept: {}", run.output());
    holds_for_a_while("nothing more posted", || m.calls("chat.postMessage") == 2);
    quit_unsent(run);
}

#[test]
fn a_pasted_escape_sequence_never_reaches_the_fake() {
    let m = Machine::new("paste-escape");
    let Some(mut run) = m.start() else { return };
    m.write_in_deploys(&mut run);
    // A bracketed paste of coloured text with a bell: only the text lands in the composer.
    run.type_bytes(b"\x1b[200~\x1b[31mzqred\x1b[0m\x07\x1b[201~");
    run.wait_for("pasted", |t| t.contains("\u{203a} zqred"));
    send_first(&mut run);
    wait_until("posted", || m.calls("chat.postMessage") == 1);
    let text = m.posts()[0]["text"].as_str().unwrap().to_string();
    assert_eq!(text, "zqred");
    assert!(!text.chars().any(|c| (c < ' ' && c != '\n') || c == '\u{FFFD}' || c == '\u{7f}'), "{text:?}");
    let sent: Vec<_> = m.fake.log().into_iter().filter(|l| l.method() == "chat.postMessage").collect();
    let body = sent[0].body.to_ascii_uppercase();
    assert!(!body.contains("%1B") && !body.contains("%07"), "{}", sent[0].body);
    run.wait_for("in place", |t| in_place(t, "zqred"));
    normal(&mut run);
    run.quit();
}

#[test]
fn a_short_non_bracketed_paste_through_the_pty_never_sends() {
    let m = Machine::new("paste-short");
    let Some(mut run) = m.start() else { return };
    m.write_in_deploys(&mut run);
    // A code pasted without brackets, its line end with it: one burst.
    run.type_bytes(b"482913\r");
    run.wait_for("kept, and said", |t| t.contains("Pasted text: press Enter to send") && t.contains("\u{203a} 482913"));
    holds_for_a_while("nothing sent, nothing asked", || {
        m.calls("chat.postMessage") == 0 && !run.output().contains(FIRST_SEND)
    });
    quit_unsent(run);
}

#[test]
fn an_enter_with_super_in_a_paste_through_the_pty_never_sends() {
    let m = Machine::new("paste-super-enter");
    let Some(mut run) = m.start() else { return };
    m.write_in_deploys(&mut run);
    type_text(&mut run, "zq draft");
    // `Ctrl+U`, `ok` and kitty's Super+Enter (`ESC [ 13 ; 9 u`, which the binary decodes whatever
    // the keyboard mode) in one write: one burst, read as pasted.
    run.type_bytes(b"\x15ok\x1b[13;9u");
    run.wait_for("kept, and said", |t| t.contains("Pasted text: press Enter to send") && t.contains("\u{203a} ok"));
    holds_for_a_while("nothing sent, nothing asked", || {
        m.calls("chat.postMessage") == 0 && !run.output().contains(FIRST_SEND)
    });
    quit_unsent(run);
}

#[test]
fn a_confirmed_at_channel_is_the_only_broadcast_the_fake_sees() {
    let m = Machine::new("broadcast");
    let Some(mut run) = m.start() else { return };
    m.write_in_deploys(&mut run);
    // `@here` asked about, and not sent.
    type_text(&mut run, "@here lunch?");
    send_first(&mut run);
    answer(&mut run, "Notify everyone?", b"\x1b");
    holds_for_a_while("nothing sent", || m.calls("chat.postMessage") == 0);
    // `Ctrl+U` empties the line; `@channel` confirmed.
    run.type_bytes(b"\x15");
    run.wait_for("emptied", |t| t.contains(EMPTY));
    type_text(&mut run, "@channel deploy at noon");
    run.type_bytes(b"\r");
    answer(&mut run, "Notify everyone?", b"\r");
    wait_until("posted", || m.calls("chat.postMessage") == 1);
    run.wait_for("in place", |t| in_place(t, "@channel deploy at noon"));
    let want = Broadcast { conversation: m.deploys(), word: "channel".to_string(), token: true };
    assert_eq!(m.fake.broadcasts(), [want], "Slack's own token, once");
    assert_eq!(m.posts()[0]["text"], "<!channel> deploy at noon");
    holds_for_a_while("one post", || m.calls("chat.postMessage") == 1);
    normal(&mut run);
    run.quit();
}

/// The directories the binary may write in, inside `dir` (not the test's own files).
fn own_dirs(dir: &Path) -> Vec<PathBuf> {
    ["config", "data", "state", "cache", "downloads"].into_iter().map(|d| dir.join(d)).collect()
}

/// Every file under `roots` that holds `text`.
fn files_holding(roots: &[PathBuf], text: &str) -> Vec<PathBuf> {
    fn walk(path: &Path, out: &mut Vec<PathBuf>) {
        if path.is_dir() {
            for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
                walk(&entry.path(), out);
            }
        } else if path.is_file() {
            out.push(path.to_path_buf());
        }
    }
    let mut files = Vec::new();
    for root in roots {
        walk(root, &mut files);
    }
    let needle = text.as_bytes();
    assert!(!needle.is_empty());
    files.retain(|f| std::fs::read(f).is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle)));
    files
}

/// In `#deploys`: `sent` sent (when given), `refused` sent and refused by Slack, `draft` typed
/// and left; then quit anyway.
fn write_three(m: &Machine, run: &mut Run, sent: Option<&str>, refused: &str, draft: &str) {
    m.write_in_deploys(run);
    if let Some(sent) = sent {
        type_text(run, sent);
        send_first(run);
        run.wait_for("in place", |t| in_place(t, sent));
    }
    m.fake.set_not_member(&m.deploys());
    type_text(run, refused);
    run.type_bytes(b"\r");
    run.wait_for("refused", |t| t.contains("Not sent:") && t.contains(EMPTY));
    type_text(run, draft);
}

#[test]
fn drafts_and_sent_text_are_never_written_to_disk() {
    let m = Machine::new("disk");
    let (sent, refused, draft) = ("sentzq marker", "refusedzq marker", "draftzq marker");
    let Some(mut run) = m.start() else { return };
    write_three(&m, &mut run, Some(sent), refused, draft);
    quit_unsent(run);
    for text in [sent, refused, draft] {
        assert_eq!(files_holding(&own_dirs(&m.dir), text), Vec::<PathBuf>::new(), "{text}");
    }
    // With the cache on too: it keeps what was read from Slack, never a draft or a message Slack
    // refused.
    let config = "icons = \"off\"\ncache = \"on\"\n";
    let Some(mut run) = m.start_with(2, config, &[]) else { return };
    let (refused2, draft2) = ("refusedzq again", "draftzq again");
    write_three(&m, &mut run, None, refused2, draft2);
    quit_unsent(run);
    // The scan sees into the cache: a message read from Slack is there.
    let deploys = slakio_core::model::ConversationId::new(m.deploys());
    let read = m.world.history(&deploys, None, 20).0;
    let words = read.iter().map(|x| x.text.unsanitized()).find(|t| t.len() > 12 && t.is_ascii()).expect("a text");
    assert!(!files_holding(&[m.dir.join("cache")], words).is_empty(), "the cache keeps what was read");
    for text in [refused, draft, refused2, draft2] {
        assert_eq!(files_holding(&own_dirs(&m.dir), text), Vec::<PathBuf>::new(), "{text}");
    }
}
