//! Picking whom to mention, with the real binary in a pseudo terminal against the tests' fake
//! Slack: whoever is picked reaches the fake as Slack's mention of their id, once, in a
//! conversation and in a thread, a Korean name too; a name and an id only typed reach it as text.
//! An emoji picked for a `:` does too. The list has people of earlier runs too, and asks the fake only once who the people are whom a
//! conversation's messages name by id. Unix only.
//!
//! Input is written as a person types it: at most three keys a write (a longer burst reads as
//! pasted), each piece waited for on screen, and a moment before a key that picks. When `script`
//! cannot start, the test prints a visible `SKIPPED` line and passes; with
//! `SLAKIO_REQUIRE_PTY=1` it fails instead.
#![cfg(unix)]

#[path = "support/pty.rs"]
mod pty;

use pty::{COOKIE, Run, TOKEN};
use slakio_fake::FakeSlack;
use slakio_world::World;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// What an empty composer says while it is written in, as far as a narrow one shows it.
const EMPTY: &str = "Shift+Enter sends here";
/// The first send's question.
const FIRST_SEND: &str = "Enter now sends to Slack as you";
/// The bottom of the list while someone is highlighted, in a wide box and in a narrow one.
const PICK: &str = "Tab pick";
/// Past the hold of a key, and of a question.
const HOLD: Duration = Duration::from_millis(800);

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
        let dir = std::env::temp_dir().join(format!("slakio-mention-{}-{name}", std::process::id()));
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

    /// The binary started, `#deploys` opened from the list, its composer written in.
    fn writing_in_deploys(&self) -> Option<Run> {
        self.writing_in("deploys", 1, false)
    }

    /// Run `n` of the binary, keeping a cache or not, `#name` opened from the list and its
    /// composer written in.
    fn writing_in(&self, name: &str, n: usize, cache: bool) -> Option<Run> {
        let mut run = self.start(n, cache)?;
        run.wait_for("the list", |t| t.contains(name) && !t.contains("cached"));
        open(&mut run, name);
        write(&mut run);
        Some(run)
    }

    /// Run `n` of the binary, keeping a cache or not.
    fn start(&self, n: usize, cache: bool) -> Option<Run> {
        let creds = format!("{}|{TOKEN}|{COOKIE}", self.world.snapshot().workspaces[0].id.as_str());
        let addr = self.fake.addr().to_string();
        let env = [("SLAKIO_TEST_CREDENTIALS", creds.as_str()), ("SLAKIO_TEST_SLACK_ADDR", addr.as_str())];
        let config = self.dir.join(format!("config-{n}.toml"));
        let cache = if cache { "on" } else { "off" };
        std::fs::write(&config, format!("icons = \"off\"\ncache = \"{cache}\"\n")).unwrap();
        Run::spawn(&self.dir, &config, &self.dir.join(format!("typescript-{n}")), &env, (120, 40))
    }

    fn calls(&self, method: &str) -> usize {
        self.fake.methods().iter().filter(|m| *m == method).count()
    }

    /// The text of every message the fake kept from a post, in order.
    fn texts(&self) -> Vec<String> {
        self.fake.posts().into_iter().map(|(_, m)| m["text"].as_str().unwrap_or_default().to_string()).collect()
    }

    /// The id of whoever goes by `name`.
    fn id(&self, name: &str) -> String {
        let s = self.world.snapshot();
        let own = s.users.iter().find(|u| u.workspace == s.workspaces[0].id && u.display_name == name);
        own.expect("in the world").id.as_str().to_string()
    }
}

/// `#name` opened with a click on its row in the list.
fn open(run: &mut Run, name: &str) {
    let screen = run.output();
    let (row, line) = screen.lines().enumerate().find(|(_, l)| l.contains(name)).expect("the row");
    let (x, y) = (line[..line.find(name).unwrap()].chars().count() + 2, row + 1);
    run.type_bytes(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    read(run, name);
}

/// Slack's messages of `#name` are shown, not (only) those of the cache.
fn read(run: &Run, name: &str) {
    let composer = format!("Message #{name}");
    run.wait_for("its messages", |t| t.contains(&composer) && !t.contains("Loading") && !t.contains("cached"));
}

/// The composer written in.
fn write(run: &mut Run) {
    run.type_bytes(b"i");
    run.wait_for("writing", |t| t.contains("INSERT") && t.contains(EMPTY));
}

/// Nothing left unsent, which quitting would ask about.
fn clear(run: &mut Run) {
    run.type_bytes(b"\x15");
    run.wait_for("an empty composer", |t| t.contains(EMPTY));
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `text` as the screen holds it: a wide character's second cell is a blank of its own.
fn shown(text: &str) -> String {
    let wide = |c: char| unicode_width::UnicodeWidthChar::width(c) == Some(2);
    text.chars().flat_map(|c| std::iter::once(c).chain(wide(c).then_some(' '))).collect()
}

/// Type `text` after `before` in the composer as a person does, each piece drawn before the next
/// is written.
fn type_after(run: &mut Run, before: &str, text: &str) {
    let chars: Vec<char> = text.chars().collect();
    let mut typed = before.to_string();
    for piece in chars.chunks(3) {
        let piece: String = piece.iter().collect();
        run.type_bytes(piece.as_bytes());
        typed.push_str(&piece);
        let want = format!("\u{203a} {}", shown(&typed));
        run.wait_for("the text typed", |t| t.contains(want.trim_end()));
    }
}

/// `key` once the list has shown whoever it highlights for a moment, and `words` in the composer.
fn pick(run: &mut Run, key: &[u8], words: &str) {
    run.wait_for("the list", |t| t.contains(PICK));
    std::thread::sleep(Duration::from_millis(150));
    run.type_bytes(key);
    let want = format!("\u{203a} {}", shown(words));
    run.wait_for("picked", |t| t.contains(&want) && !t.contains(PICK));
}

/// `Enter`, and the first send's question answered yes.
fn send_first(run: &mut Run) {
    run.type_bytes(b"\r");
    run.wait_for("the first send's question", |t| t.contains(FIRST_SEND));
    std::thread::sleep(HOLD);
    run.type_bytes(b"\r");
}

fn leave(mut run: Run) {
    run.type_bytes(b"\x1b");
    run.wait_for("Normal mode", |t| t.contains("NORMAL"));
    run.quit();
}

#[test]
fn a_picked_person_reaches_the_fake_as_their_id_once() {
    let m = Machine::new("picked");
    let Some(mut run) = m.writing_in_deploys() else { return };
    let asked = m.fake.methods().len();
    type_after(&mut run, "", "cc @minsu");
    pick(&mut run, b"\r", "cc @Minsu Kim");
    assert_eq!(m.calls("chat.postMessage"), 0, "the Enter that picks sends nothing");
    assert_eq!(m.fake.methods().len(), asked, "the list asks Slack for nothing: {:?}", m.fake.methods());
    type_after(&mut run, "cc @Minsu Kim ", "a<b");
    std::thread::sleep(HOLD);
    send_first(&mut run);
    wait_until("posted", || m.calls("chat.postMessage") == 1);
    assert_eq!(m.texts(), [format!("cc <@{}> a&lt;b", m.id("Minsu Kim"))]);
    // In place, by their name, and never twice.
    run.wait_for("in place", |t| {
        t.contains(EMPTY) && t.contains("cc @Minsu Kim a<b") && !t.contains("Sending\u{2026}")
    });
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(m.calls("chat.postMessage"), 1);
    leave(run);
}

#[test]
fn a_typed_name_and_a_typed_id_reach_the_fake_as_text() {
    let m = Machine::new("typed");
    let Some(mut run) = m.writing_in_deploys() else { return };
    let typed = format!("<@{}> @nobody", m.id("Minsu Kim"));
    type_after(&mut run, "", &typed);
    run.wait_for("no one found", |t| t.contains("No one found"));
    run.type_bytes(b"\r");
    run.wait_for("said", |t| t.contains("This @ mentions no one") && !t.contains("No one found"));
    std::thread::sleep(HOLD);
    assert_eq!(m.calls("chat.postMessage"), 0, "the first Enter sends nothing");
    send_first(&mut run);
    wait_until("posted", || m.calls("chat.postMessage") == 1);
    assert_eq!(m.texts(), [format!("&lt;@{}&gt; @nobody", m.id("Minsu Kim"))]);
    run.wait_for("in place", |t| t.contains(EMPTY) && !t.contains("Sending\u{2026}"));
    leave(run);
}

#[test]
fn a_mention_in_a_thread_reply_reaches_the_fake() {
    let m = Machine::new("reply");
    let Some(mut run) = m.writing_in_deploys() else { return };
    run.type_bytes(b"\x1b");
    run.wait_for("Normal mode", |t| t.contains("NORMAL"));
    run.type_bytes(b"k\r");
    run.wait_for("its thread", |t| t.contains("Reply in thread"));
    run.type_bytes(b"i");
    run.wait_for("writing the reply", |t| t.contains("INSERT") && t.contains(EMPTY));
    type_after(&mut run, "", "@minsu");
    pick(&mut run, b"\t", "@Minsu Kim");
    send_first(&mut run);
    wait_until("posted", || m.calls("chat.postMessage") == 1);
    assert_eq!(m.texts(), [format!("<@{}>", m.id("Minsu Kim"))]);
    assert!(m.fake.posts()[0].1["thread_ts"].is_string(), "{}", m.fake.posts()[0].1);
    run.wait_for("in the thread", |t| t.contains(EMPTY) && !t.contains("Sending\u{2026}"));
    leave(run);
}

/// The last syllable comes with the `Enter`, as an input method commits it.
#[test]
fn a_korean_name_is_picked_through_the_pty() {
    // I SEO YEON; YEON committed with the Enter.
    let name = "\u{C774}\u{C11C}\u{C5F0}";
    let m = Machine::new("korean");
    let Some(mut run) = m.writing_in_deploys() else { return };
    type_after(&mut run, "", "@\u{C774}\u{C11C}");
    pick(&mut run, "\u{C5F0}\r".as_bytes(), &format!("@{name}"));
    std::thread::sleep(HOLD);
    assert_eq!(m.calls("chat.postMessage"), 0);
    send_first(&mut run);
    wait_until("posted", || m.calls("chat.postMessage") == 1);
    assert_eq!(m.texts(), [format!("<@{}>", m.id(name))]);
    run.wait_for("in place", |t| t.contains(EMPTY) && !t.contains("Sending\u{2026}"));
    leave(run);
}

/// One syllable, and the `Enter` that comes with it: whom it found is picked, not lost.
#[test]
fn a_syllable_and_its_enter_in_one_write_pick_whom_it_found() {
    // CHOE SO RA: the only CHOE.
    let name = "\u{CD5C}\u{C18C}\u{B77C}";
    let m = Machine::new("syllable");
    let Some(mut run) = m.writing_in_deploys() else { return };
    type_after(&mut run, "", "@");
    run.wait_for("the list", |t| t.contains("Esc keep text"));
    std::thread::sleep(Duration::from_millis(150));
    run.type_bytes("\u{CD5C}\r".as_bytes());
    let want = format!("\u{203a} {}", shown(&format!("@{name}")));
    run.wait_for("picked", |t| t.contains(&want) && !t.contains("Esc keep text"));
    assert_eq!(m.calls("chat.postMessage"), 0);
    std::thread::sleep(HOLD);
    send_first(&mut run);
    wait_until("posted", || m.calls("chat.postMessage") == 1);
    assert_eq!(m.texts(), [format!("<@{}>", m.id(name))]);
    run.wait_for("in place", |t| t.contains(EMPTY) && !t.contains("Sending\u{2026}"));
    leave(run);
}

/// Someone who wrote in `#backend` lately, and neither has a DM with the user nor is named in what
/// `#deploys` and `#alerts` show: their name and handle.
fn only_in_backend(world: &World) -> (String, String) {
    let s = world.snapshot();
    let ws = &s.workspaces[0];
    let newest = |name: &str| world.history(&world.find(ws.id.as_str(), name).expect("listed").id, None, 28).0;
    let others = [newest("deploys"), newest("alerts")].concat();
    let seen = |id: &str| {
        let named = |m: &slakio_core::model::Message| {
            m.user.as_str() == id
                || m.text.unsanitized().contains(id)
                || m.reactions.iter().any(|r| r.users.iter().any(|u| u.as_str() == id))
        };
        id == ws.me.as_str()
            || others.iter().any(named)
            || s.conversations.iter().any(|c| match &c.kind {
                slakio_core::model::ConversationKind::Dm { user } => user.as_str() == id,
                slakio_core::model::ConversationKind::GroupDm { users } => users.iter().any(|u| u.as_str() == id),
                slakio_core::model::ConversationKind::Channel { .. } => false,
            })
    };
    let wrote = newest("backend").into_iter().rev().map(|m| m.user).find(|u| !seen(u.as_str()));
    let id = wrote.expect("someone who wrote in #backend only");
    let u = s.users.iter().find(|u| u.workspace == ws.id && u.id == id).expect("listed");
    (u.display_name.unsanitized().to_string(), u.name.unsanitized().to_string())
}

/// Whoever wrote in a conversation read in one run is offered in another one in the next, and
/// their mention sent; without the cache nothing of them is left.
#[test]
fn someone_met_in_an_earlier_run_is_mentioned_in_the_next() {
    let m = Machine::new("earlier-run");
    let (name, handle) = only_in_backend(&m.world);
    let Some(run) = m.writing_in("backend", 1, true) else { return };
    leave(run);
    let first: String = handle.chars().take(6).collect();

    let mut run = m.writing_in("deploys", 2, true).expect("started before");
    type_after(&mut run, "", &format!("@{first}"));
    pick(&mut run, b"\t", &format!("@{name}"));
    type_after(&mut run, &format!("@{name} "), "hi");
    send_first(&mut run);
    wait_until("the message", || !m.texts().is_empty());
    assert_eq!(m.texts(), [format!("<@{}> hi", m.id(&name))]);
    leave(run);

    // Where nothing names them: the message just sent in `#deploys` does.
    let mut run = m.writing_in("alerts", 3, false).expect("started before");
    type_after(&mut run, "", &format!("@{handle}"));
    run.wait_for("no one found", |t| t.contains("No one found") && !t.contains(PICK));
    clear(&mut run);
    leave(run);
}

/// Someone an earlier run met is offered in the tab it left open, however slow Slack is: its
/// messages are then often answered before the start is.
#[test]
fn someone_met_in_an_earlier_run_is_offered_in_the_tab_left_open() {
    let m = Machine::new("tab-left-open");
    let (_, handle) = only_in_backend(&m.world);
    let Some(mut run) = m.writing_in("backend", 1, true) else { return };
    run.type_bytes(b"\x1b");
    run.wait_for("Normal mode", |t| t.contains("NORMAL"));
    open(&mut run, "deploys");
    run.quit();
    for (n, delay) in [(2, 0), (3, 100), (4, 1000)] {
        m.fake.set_delay(Duration::from_millis(delay));
        let mut run = m.start(n, true).expect("started before");
        read(&run, "deploys");
        write(&mut run);
        // A few tries, a moment apart: the cache is read once the messages are here. Whoever comes
        // to a list that found no one is there to choose, not to pick.
        let found = (0..5).any(|_| {
            type_after(&mut run, "", &format!("@{handle}"));
            let listed = |t: &str| t.contains(PICK) || t.contains("choose");
            run.wait_for("an answer of the list", |t| listed(t) || t.contains("No one found"));
            let found = listed(&run.output());
            clear(&mut run);
            std::thread::sleep(Duration::from_millis(200));
            found
        });
        assert!(found, "with every answer {delay} ms late");
        leave(run);
    }
}

/// Whom a message names by id only is asked for by the first `@`, once: named in the text then,
/// and listed at the next one.
#[test]
fn someone_a_message_mentions_is_asked_for_once_and_listed_at_the_next_at() {
    let m = Machine::new("asked-once");
    let (name, handle) = only_in_backend(&m.world);
    let (id, me) = (m.id(&name), m.world.snapshot().workspaces[0].me.clone());
    let message = serde_json::json!({
        "type": "message", "user": me.as_str(), "text": format!("ask <@{id}>"), "ts": "1767603600.000100"
    });
    let view = serde_json::json!({"ok": true, "users": [], "history": {"messages": [message], "has_more": false}});
    m.fake.fail_next("conversations.view", slakio_fake::Fault::Answer(view));
    let Some(mut run) = m.writing_in("deploys", 1, false) else { return };
    run.wait_for("the id", |t| t.contains(&format!("ask @{id}")) || t.contains(&id));
    let before = m.calls("users/info");
    type_after(&mut run, "", "@");
    // The list is over the message.
    clear(&mut run);
    run.wait_for("the name", |t| t.contains(&format!("ask @{}", shown(&name))));
    assert_eq!(m.calls("users/info"), before + 1);
    for _ in 0..3 {
        type_after(&mut run, "", &format!("@{handle}"));
        run.wait_for("the list", |t| t.contains(PICK));
        clear(&mut run);
    }
    assert_eq!(m.calls("users/info"), before + 1, "nothing more");
    leave(run);
}

/// An emoji picked for a `:` reaches the fake as its character, one of the workspace's own by its
/// name; the list asks the fake once for the workspace's own, whatever is typed on.
#[test]
fn an_emoji_picked_reaches_the_fake_as_slack_reads_it() {
    let (tada, m) = ("\u{1F389}", Machine::new("emoji"));
    let Some(mut run) = m.writing_in_deploys() else { return };
    type_after(&mut run, "", "go :tad");
    pick(&mut run, b"\r", &format!("go {tada}"));
    assert_eq!(m.calls("chat.postMessage"), 0, "the Enter that picks sends nothing");
    type_after(&mut run, &format!("go {tada} "), ":ship-i");
    pick(&mut run, b"\t", &format!("go {tada} :ship-it:"));
    assert!(m.calls("emoji.list") <= 1, "{:?}", m.fake.methods());
    send_first(&mut run);
    wait_until("posted", || m.calls("chat.postMessage") == 1);
    assert_eq!(m.texts(), [format!("go {tada} :ship-it:")]);
    run.wait_for("in place", |t| t.contains(EMPTY) && t.contains(tada) && !t.contains("Sending\u{2026}"));
    leave(run);
}
