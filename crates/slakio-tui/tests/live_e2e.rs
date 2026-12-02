//! Live updates with the real binary in a pseudo terminal, against the tests' fake Slack, at
//! 120x40 and 80x24: once the workspace started its socket opens and the status line says so; a
//! message posted shows in the open conversation, its edit replaces it, its deletion takes it
//! away; a dropped socket is said, marked in the status line until it opens again by itself, and
//! the open conversation is read again (one page and the unread counts, nothing more); with the
//! network off no socket ever opens, nor with live updates switched off (the rest works); `:net
//! off` closes the socket and sends nothing more, `:net on` opens it again and catches up. Unix
//! only.
//!
//! When `script` cannot start, each test prints a visible `SKIPPED` line and passes; with
//! `SLAKIO_REQUIRE_PTY=1` (CI on Linux and macOS) it fails instead.
#![cfg(unix)]

#[path = "support/pty.rs"]
mod pty;

use pty::{COOKIE, Run, TOKEN};
use serde_json::json;
use slakio_core::i18n::{Label, Lang, Msg};
use slakio_fake::FakeSlack;
use slakio_world::World;
use std::path::PathBuf;
use std::time::{Duration, Instant};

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
        let dir = std::env::temp_dir().join(format!("slakio-live-{}-{name}", std::process::id()));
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

    fn start(&self, size: (u16, u16), extra: &[(&str, &str)]) -> Option<Run> {
        let ws = &self.world.snapshot().workspaces[0];
        let creds = format!("{}|{TOKEN}|{COOKIE}", ws.id);
        let addr = self.fake.addr().to_string();
        let mut env = vec![("SLAKIO_TEST_CREDENTIALS", creds.as_str()), ("SLAKIO_TEST_SLACK_ADDR", addr.as_str())];
        env.extend_from_slice(extra);
        Run::spawn(&self.dir, &self.dir.join("config.toml"), &self.dir.join("typescript"), &env, size)
    }

    fn calls(&self, method: &str) -> usize {
        self.fake.methods().iter().filter(|m| *m == method).count()
    }

    fn channel(&self, name: &str) -> String {
        let s = self.world.snapshot();
        s.conversations.iter().find(|c| c.workspace == s.workspaces[0].id && c.name == name).unwrap().id.to_string()
    }

    fn other(&self) -> String {
        let s = self.world.snapshot();
        let ws = &s.workspaces[0];
        s.users.iter().find(|u| u.workspace == ws.id && u.id != ws.me && !u.bot).unwrap().id.to_string()
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Wait until the conversation opened has its first page in, drawn in `lang`. A message posted
/// live before it is not added (the page carries it, coming from Slack; the fake's does not), so
/// a message is posted only after.
fn page_in(run: &Run, lang: Lang) {
    let i18n = slakio_core::i18n::I18n::new(lang);
    let composer = i18n.msg(&Msg::ComposerMessage { name: "#deploys".into() }).replace(' ', "");
    let loading = i18n.label(Label::PaneLoading).replace(' ', "");
    run.wait_for("its first page", |t| {
        let t = t.replace(' ', "");
        t.contains(&composer) && !t.contains(&loading)
    });
}

/// Click the list row that shows `name`.
fn click(run: &mut Run, name: &str) {
    let screen = run.output();
    let (row, line) = screen.lines().enumerate().find(|(_, l)| l.contains(name)).expect("the row on screen");
    let col = line[..line.find(name).unwrap()].chars().count() + 1;
    let (x, y) = (col + 1, row + 1);
    run.type_bytes(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
}

#[test]
fn messages_arrive_live_and_a_dropped_socket_comes_back_and_catches_up() {
    for size in [(120, 40), (80, 24)] {
        let m = Machine::new(&format!("live-{}x{}", size.0, size.1));
        let Some(mut run) = m.start(size, &[]) else { return };
        run.wait_for("the list", |t| t.contains("deploys"));
        run.wait_for("live updates on", |t| t.contains("Live updates on"));
        assert_eq!(m.fake.upgrades().len(), 1);
        click(&mut run, "deploys");
        wait_until("the channel opened", || m.calls("conversations.view") >= 1);
        page_in(&run, Lang::En);
        let (c, who) = (m.channel("deploys"), m.other());
        m.fake.push(
            &json!({"type": "message", "channel": c, "user": who, "text": "live hello", "ts": "1900000000.000100"}),
        );
        run.wait_for("the new message", |t| t.contains("live hello"));
        m.fake.push(&json!({"type": "message", "subtype": "message_changed", "channel": c, "hidden": true,
            "message": {"user": who, "text": "live hello, edited", "ts": "1900000000.000100",
                "edited": {"ts": "1900000001.000000"}}}));
        run.wait_for("the edit", |t| t.contains("live hello, edited"));
        m.fake.push(&json!({"type": "message", "subtype": "message_deleted", "channel": c,
            "deleted_ts": "1900000000.000100"}));
        run.wait_for("the deletion", |t| !t.contains("live hello"));
        // The network goes away: said, then back by itself, and the open conversation read again.
        let before = m.fake.log().len();
        m.fake.refuse_sockets(2);
        m.fake.drop_sockets();
        run.wait_for("lost", |t| t.contains("Live updates lost: reconnecting") && t.contains("live off"));
        run.wait_for("back", |t| t.contains("Live updates back"));
        run.wait_for("the mark gone", |t| !t.contains("live off"));
        wait_until("caught up", || m.calls("conversations.history") == 1);
        std::thread::sleep(Duration::from_millis(500));
        let after: Vec<String> = m.fake.methods()[before..].to_vec();
        assert!(after.len() <= 3, "one page, the counts (and its names at most): {after:?}");
        assert_eq!(after.iter().filter(|m| *m == "client.counts").count(), 1, "{after:?}");
        assert_eq!(m.fake.upgrades().len(), 4, "two refused, then open again");
        assert_eq!(m.calls("conversations.view"), 1, "not opened again");
        run.quit();
    }
}

#[test]
fn with_the_network_off_no_socket_ever_opens() {
    let m = Machine::new("off");
    let Some(run) = m.start((120, 40), &[("SLAKIO_NETWORK", "off")]) else { return };
    run.wait_for("the screen", |t| t.contains("read only") || t.contains("Offline"));
    std::thread::sleep(Duration::from_secs(3));
    assert!(m.fake.upgrades().is_empty(), "no socket");
    assert!(m.fake.log().is_empty(), "no request");
    assert!(!run.output().contains("Live updates") && !run.output().contains("live off"), "{}", run.output());
    run.quit();
}

#[test]
fn with_live_updates_off_no_socket_opens_and_the_rest_works() {
    let m = Machine::new("live-off");
    std::fs::write(m.dir.join("config.toml"), "icons = \"off\"\ncache = \"off\"\nlive = \"off\"\n").unwrap();
    let Some(mut run) = m.start((120, 40), &[]) else { return };
    run.wait_for("the list", |t| t.contains("deploys"));
    click(&mut run, "deploys");
    wait_until("the channel opened", || m.calls("conversations.view") >= 1);
    run.wait_for("its messages", |t| t.contains("Message #deploys"));
    std::thread::sleep(Duration::from_secs(2));
    assert!(m.fake.upgrades().is_empty(), "no socket");
    assert!(!run.output().contains("Live updates") && !run.output().contains("live off"), "{}", run.output());
    run.quit();
}

#[test]
fn net_off_closes_the_socket_and_sends_nothing_net_on_opens_it_again_and_catches_up() {
    let m = Machine::new("net");
    let Some(mut run) = m.start((80, 24), &[]) else { return };
    run.wait_for("the list", |t| t.contains("deploys"));
    run.wait_for("live updates on", |t| t.contains("Live updates on"));
    click(&mut run, "deploys");
    wait_until("the channel opened", || m.calls("conversations.view") >= 1);
    run.wait_for("its messages", |t| t.contains("Message #deploys"));
    run.type_bytes(b":net off\r");
    run.wait_for("off", |t| t.contains("Network off: nothing is sent") && t.contains("Offline"));
    wait_until("the socket closed", || m.fake.open_sockets() == 0);
    let (requests, sockets) = (m.fake.log().len(), m.fake.upgrades().len());
    // Reading back, asking again: nothing goes out.
    run.type_bytes(b"gg");
    // `:retry` is offered once the older page was refused: written at once, both would be read
    // as one burst before that.
    run.wait_for("the older page refused", |t| t.contains("Older messages not loaded"));
    run.type_bytes(b":retry\r");
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!((m.fake.log().len(), m.fake.upgrades().len()), (requests, sockets), "nothing went out");
    assert!(run.output().contains("Offline"), "{}", run.output());
    run.type_bytes(b":net on\r");
    run.wait_for("the mark gone", |t| !t.contains("Offline"));
    wait_until("the socket open again", || m.fake.open_sockets() == 1);
    wait_until("caught up", || m.calls("conversations.history") >= 1 && m.calls("client.counts") >= 2);
    assert_eq!(m.fake.upgrades().len(), sockets + 1);
    run.quit();
}

#[test]
fn a_link_opens_through_the_opener_with_its_address_as_one_argument_and_nothing_goes_to_slack() {
    let m = Machine::new("open-link");
    // The tests' stand-in for the system's opener: it writes what it is handed, one per line.
    let (opener, record) = (m.dir.join("opener.sh"), m.dir.join("opened.txt"));
    std::fs::write(
        &opener,
        format!("#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\" >> '{}'; done\n", record.display()),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&opener, std::fs::Permissions::from_mode(0o700)).unwrap();
    let opener_path = opener.to_string_lossy().into_owned();
    let Some(mut run) = m.start((100, 30), &[("SLAKIO_TEST_OPENER", &opener_path)]) else { return };
    run.wait_for("live updates on", |t| t.contains("Live updates on"));
    click(&mut run, "deploys");
    wait_until("the channel opened", || m.calls("conversations.view") >= 1);
    page_in(&run, Lang::En);
    let (c, who) = (m.channel("deploys"), m.other());
    let text = "read <https://docs.example.com/run?a=1&b=$(id)|the runbook> or <javascript:alert(1)|that>";
    m.fake.push(&json!({"type": "message", "channel": c, "user": who, "text": text, "ts": "1900000000.000100"}));
    run.wait_for("the message", |t| t.contains("the runbook"));
    let asked = m.fake.log().len();
    // The pane gets the keyboard (`Ctrl+L`), its newest message selected.
    run.type_bytes(b"\x0c");
    run.type_bytes(b"G");
    run.type_bytes(b"o");
    run.wait_for("said", |t| t.contains("Opening docs.example.com"));
    wait_until("the opener ran", || std::fs::read_to_string(&record).is_ok_and(|r| r.lines().count() == 1));
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "https://docs.example.com/run?a=1&b=$(id)\n");
    // An address typed that runs code: refused, the opener not run.
    run.type_bytes(b":open javascript:alert(2)\r");
    run.wait_for("refused", |t| t.contains("Not opened: only web links open"));
    // A link whose text names another host: asked first, the real host shown, then opened.
    let text = "<https://login.evil.test/x|https://docs.example.com/login>";
    m.fake.push(&json!({"type": "message", "channel": c, "user": who, "text": text, "ts": "1900000000.000200"}));
    // Below the message selected: said on the composer's border.
    run.wait_for("the second message", |t| t.contains("↓ 1 new"));
    run.type_bytes(b"G");
    run.type_bytes(b"o");
    run.wait_for("the question", |t| t.contains("Open this link?") && t.contains("login.evil.test"));
    run.type_bytes(b"y");
    wait_until("opened after yes", || std::fs::read_to_string(&record).is_ok_and(|r| r.lines().count() == 2));
    assert!(std::fs::read_to_string(&record).unwrap().ends_with("https://login.evil.test/x\n"));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(m.fake.log().len(), asked, "nothing went to Slack: {:?}", m.fake.methods());
    run.quit();
}

/// A stand-in for the system's opener in `m`'s directory that records each argument it is
/// handed, one per line, and where it records them.
fn recorder(m: &Machine) -> (String, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let (opener, record) = (m.dir.join("opener.sh"), m.dir.join("opened.txt"));
    let script = format!("#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\" >> '{}'; done\n", record.display());
    std::fs::write(&opener, script).unwrap();
    std::fs::set_permissions(&opener, std::fs::Permissions::from_mode(0o700)).unwrap();
    (opener.to_string_lossy().into_owned(), record)
}

fn recorded(record: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(record).unwrap_or_default().lines().map(str::to_string).collect()
}

#[test]
fn several_links_are_picked_by_their_letters_and_clicked_and_refused_ones_get_none() {
    for (size, lang) in [((120, 40), "en"), ((80, 24), "en"), ((120, 40), "ko"), ((80, 24), "ko")] {
        let m = Machine::new(&format!("pick-{}-{lang}", size.0));
        std::fs::write(m.dir.join("config.toml"), format!("icons = \"off\"\ncache = \"off\"\nlanguage = \"{lang}\"\n"))
            .unwrap();
        let (opener, record) = recorder(&m);
        let Some(mut run) = m.start(size, &[("SLAKIO_TEST_OPENER", &opener)]) else { return };
        run.wait_for("the list", |t| t.contains("deploys"));
        click(&mut run, "deploys");
        wait_until("the channel opened", || m.calls("conversations.view") >= 1);
        page_in(&run, if lang == "ko" { Lang::Ko } else { Lang::En });
        let (c, who) = (m.channel("deploys"), m.other());
        let text = "a <javascript:alert(1)|click> b <https://one.example.org/1|first> c <file:///etc/x|f> \
                    d <https://two.example.net/2|second> e <https://three.example.com/3|third>";
        m.fake.push(&json!({"type": "message", "channel": c, "user": who, "text": text, "ts": "1900000000.000100"}));
        run.wait_for("the message", |t| t.contains("second"));
        let asked = m.fake.log().len();
        run.type_bytes(b"\x0c");
        run.type_bytes(b"G");
        run.type_bytes(b"o");
        // A wide character is drawn with a blank after it here: blanks are left out to compare.
        let has = |t: &str, w: &str| t.replace(' ', "").contains(&w.replace(' ', ""));
        let i18n = slakio_core::i18n::I18n::new(if lang == "ko" { Lang::Ko } else { Lang::En });
        let pick = format!("a/s/d {}", i18n.label(Label::HintOpen));
        // The letters are drawn over the links' first cells (`s` over `second` reads the same).
        run.wait_for("the letters", |t| t.contains("airst") && t.contains("dhird") && has(t, &pick));
        let screen = run.output();
        // The refused links get no letters.
        let before = |w: &str| screen.find(w).and_then(|i| screen[..i].chars().next_back());
        assert!(screen.contains("second") && before("click") == Some(' '), "{lang} {size:?}: {screen}");
        run.type_bytes(b"s");
        wait_until("the second opened", || recorded(&record).len() == 1);
        assert_eq!(recorded(&record), ["https://two.example.net/2"], "{lang} {size:?}");
        run.wait_for("the letters gone", |t| !t.contains("airst") && t.contains("first"));
        // Esc stops picking: nothing more opens.
        run.type_bytes(b"o");
        run.wait_for("picking", |t| t.contains("airst"));
        run.type_bytes(b"\x1b");
        run.wait_for("stopped", |t| !t.contains("airst"));
        // A click just after the links moved only selects: wait that out.
        std::thread::sleep(Duration::from_millis(500));
        // A click on a link opens it; on a refused one it says why.
        click(&mut run, "third");
        wait_until("the third opened", || recorded(&record).len() == 2);
        assert_eq!(recorded(&record)[1], "https://three.example.com/3", "{lang} {size:?}");
        click(&mut run, "click");
        let refused = i18n.label(Label::OpenRefused).to_string();
        run.wait_for("refused", |t| has(t, &refused));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(recorded(&record).len(), 2, "{lang} {size:?}");
        assert_eq!(m.fake.log().len(), asked, "nothing went to Slack: {:?}", m.fake.methods());
        run.quit();
    }
}

/// A reaction someone adds to the newest message of the open conversation shows on its chip at
/// once, and goes when they take it back, with no history read for it (synthetic ids).
#[test]
fn a_pushed_reaction_shows_on_the_chip_without_a_read() {
    use slakio_fake::frames::{reaction_added, reaction_removed};
    const SLOTH: &str = "\u{1F9A5}";
    for size in [(120, 40), (80, 24)] {
        let m = Machine::new(&format!("reaction-{}x{}", size.0, size.1));
        let Some(mut run) = m.start(size, &[]) else { return };
        run.wait_for("the list", |t| t.contains("deploys"));
        run.wait_for("live updates on", |t| t.contains("Live updates on"));
        click(&mut run, "deploys");
        wait_until("the channel opened", || m.calls("conversations.view") >= 1);
        page_in(&run, Lang::En);
        let (c, who) = (m.channel("deploys"), m.other());
        let id = slakio_core::model::ConversationId::new(c.clone());
        let (messages, _) = m.world.history(&id, None, 1);
        let newest = messages.last().expect("a message").ts.to_string();
        assert!(!run.output().contains(SLOTH), "no such reaction before");
        let reads = || ["conversations.history", "conversations.replies", "conversations.view"].map(|x| m.calls(x));
        let before = reads();
        m.fake.push(&reaction_added(&who, "sloth", &c, &newest));
        let chip = |t: &str| t.lines().any(|l| l.split(SLOTH).nth(1).is_some_and(|r| r.trim_start().starts_with('1')));
        run.wait_for("the chip", chip);
        m.fake.push(&reaction_removed(&who, "sloth", &c, &newest));
        run.wait_for("the chip gone", |t| !t.contains(SLOTH));
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(reads(), before, "no history read for it");
        run.quit();
    }
}
