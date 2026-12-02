//! Two workspaces signed in at once, with the real binary in a pseudo terminal against two fake
//! Slacks (one per workspace, each on its own address): both boot, the switcher moves between
//! them at 120x40 and 80x24; one that Slack refuses leaves the other working; signing in again
//! with a paste keeps the other workspace; signing out of one keeps the other, its cache part
//! too; each workspace's list comes back from the cache with the network off. Unix only.
#![cfg(unix)]

#[path = "support/pty.rs"]
mod pty;

use pty::{COOKIE, Run, TOKEN, dirs};
use slakio_core::model::ConversationKind;
use slakio_fake::{FakeSlack, Fault};
use slakio_world::World;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// Two fakes (A and B) and the scratch directory every run of one test shares.
struct Machine {
    _rt: tokio::runtime::Runtime,
    fakes: [FakeSlack; 2],
    world: World,
    dir: PathBuf,
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const HOSTS: [&str; 2] = ["a-team.slack.com", "b-team.slack.com"];

impl Machine {
    /// Signed in to the workspaces `signed` (0: A, 1: B) as the workspaces file names them.
    fn new(tag: &str, signed: &[usize]) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let world = World::new(7);
        let fakes = [0, 1].map(|i| rt.block_on(FakeSlack::start_team(World::new(7), i)).unwrap());
        let dir = std::env::temp_dir().join(format!("slakio-two-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("config").join("slakio")).unwrap();
        std::fs::write(dir.join("config.toml"), "icons = \"off\"\n").unwrap();
        let m = Self { _rt: rt, fakes, world, dir };
        let file: String = signed.iter().map(|&i| m.entry(i)).collect();
        std::fs::write(m.workspaces_file(), file).unwrap();
        m
    }

    fn entry(&self, i: usize) -> String {
        let ws = &self.world.snapshot().workspaces[i];
        format!(
            "[[workspace]]\nteam = \"{}\"\nname = \"{}\"\nhost = \"{}\"\nuser = \"{}\"\n",
            ws.id,
            self.name(i),
            HOSTS[i],
            ws.me
        )
    }

    fn workspaces_file(&self) -> PathBuf {
        self.dir.join("config").join("slakio").join("workspaces.toml")
    }

    fn name(&self, i: usize) -> String {
        self.world.snapshot().workspaces[i].name.line().into_string()
    }

    /// A channel of workspace `i` (its name as the list shows it).
    fn channel(&self, i: usize) -> String {
        let s = self.world.snapshot();
        let ws = &s.workspaces[i].id;
        let c =
            s.conversations.iter().find(|c| &c.workspace == ws && matches!(c.kind, ConversationKind::Channel { .. }));
        c.unwrap().name.line().into_string()
    }

    fn methods(&self, i: usize) -> Vec<String> {
        self.fakes[i].methods()
    }

    /// The environment that signs in to both fakes (credentials for both in memory).
    fn env(&self) -> (String, String) {
        let s = self.world.snapshot();
        let creds = format!("{}|{TOKEN}|{COOKIE};{}|{TOKEN}|{COOKIE}", s.workspaces[0].id, s.workspaces[1].id);
        let addrs = format!("{}={},{}={}", HOSTS[0], self.fakes[0].addr(), HOSTS[1], self.fakes[1].addr());
        (creds, addrs)
    }

    fn start(&self, run: usize, size: (u16, u16), extra: &[(&str, &str)]) -> Option<Run> {
        let (creds, addrs) = self.env();
        let mut env: Vec<(&str, &str)> = vec![("SLAKIO_TEST_CREDENTIALS", &creds), ("SLAKIO_TEST_SLACK_ADDR", &addrs)];
        env.extend_from_slice(extra);
        let config = self.dir.join(format!("config-{run}.toml"));
        std::fs::copy(self.dir.join("config.toml"), &config).unwrap();
        Run::spawn(&self.dir, &config, &self.dir.join(format!("typescript-{run}")), &env, size)
    }

    /// `slakio <args>` as a user runs it, `stdin` piped in, signing in to the fakes.
    fn cli(&self, args: &[&str], stdin: &str) -> Output {
        use std::io::Write;
        let (_, addrs) = self.env();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_slakio"));
        cmd.args(args).env("SLAKIO_TEST_SLACK_ADDR", addrs);
        dirs(&mut cmd, &self.dir);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.workspaces_file()).unwrap_or_default()
    }
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Both workspaces boot and the switcher moves between them, at `size`.
fn both_boot_and_switch(tag: &str, size: (u16, u16)) {
    let m = Machine::new(tag, &[0, 1]);
    let Some(mut run) = m.start(1, size, &[]) else { return };
    let (a, b) = (m.channel(0), m.channel(1));
    run.wait_for("A's channels", |t| t.contains(&a));
    wait_until("both boots", || {
        m.methods(0).iter().any(|x| x == "client.userBoot") && m.methods(1).iter().any(|x| x == "client.userBoot")
    });
    // Each fake was asked only for its own workspace's start.
    assert_eq!(m.methods(0).iter().filter(|x| *x == "client.userBoot").count(), 1);
    assert_eq!(m.methods(1).iter().filter(|x| *x == "client.userBoot").count(), 1);
    let name_b = m.name(1);
    run.type_bytes(b" W");
    run.wait_for("the switcher with both workspaces", |t| t.contains(&m.name(0)) && t.contains(&name_b));
    run.type_bytes(b"j\r");
    run.wait_for("B's channels", |t| t.contains(&b) && !t.contains(&a));
    run.type_bytes(b" Wk\r");
    run.wait_for("A again", |t| t.contains(&a));
    run.quit();
}

#[test]
fn two_workspaces_boot_side_by_side_and_the_switcher_moves_between_them_at_120x40() {
    both_boot_and_switch("switch-120", (120, 40));
}

#[test]
fn two_workspaces_boot_side_by_side_and_the_switcher_moves_between_them_at_80x24() {
    both_boot_and_switch("switch-80", (80, 24));
}

#[test]
fn a_workspace_slack_refuses_leaves_the_other_working() {
    let m = Machine::new("one-refused", &[0, 1]);
    m.fakes[1].fail_next("client.userBoot", Fault::Api("invalid_auth".into()));
    let Some(mut run) = m.start(1, (120, 40), &[]) else { return };
    let a = m.channel(0);
    run.wait_for("A's channels", |t| t.contains(&a));
    let name_b = m.name(1);
    run.wait_for("whose start failed", |t| t.contains(&format!("{name_b}: signed out, run slakio login")));
    run.type_bytes(b" Wj\r");
    run.wait_for("B's list says it could not be loaded", |t| t.contains("Could not load"));
    // A still opens a conversation.
    run.type_bytes(b" Wk\r");
    run.wait_for("A's channels", |t| t.contains(&a));
    run.type_bytes(b"\r");
    wait_until("A's conversation", || m.methods(0).iter().any(|x| x == "conversations.view"));
    assert!(!m.methods(1).iter().any(|x| x == "conversations.view"), "nothing asked of B");
    run.quit();
}

#[test]
fn a_hung_workspace_never_holds_the_other_back() {
    let m = Machine::new("one-hung", &[0, 1]);
    m.fakes[1].fail_next("client.userBoot", Fault::Hang);
    let Some(mut run) = m.start(1, (100, 30), &[]) else { return };
    let a = m.channel(0);
    run.wait_for("A's channels while B hangs", |t| t.contains(&a));
    run.type_bytes(b" Wj\r");
    run.wait_for("B still loading", |t| t.contains("Loading"));
    run.quit();
}

#[test]
fn signing_in_again_with_a_paste_keeps_the_other_workspace() {
    let m = Machine::new("relogin", &[0]);
    let paste = format!(
        "curl 'https://{}/api/client.counts' \\\n  -H 'cookie: b=1; d={COOKIE}' \\\n  --data-raw 'token={TOKEN}'",
        HOSTS[1]
    );
    let out = m.cli(&["login", "--paste"], &paste);
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains(&format!("Signed in to {}", m.name(1))), "{}", text(&out));
    let file = m.file();
    let (ta, tb) = (&m.world.snapshot().workspaces[0].id, &m.world.snapshot().workspaces[1].id);
    let (at_a, at_b) = (file.find(&format!("team = \"{ta}\"")), file.find(&format!("team = \"{tb}\"")));
    assert!(at_a.is_some() && at_b.is_some() && at_a < at_b, "A kept, B added after it: {file}");
    // The same paste again: B is updated, not listed twice.
    assert!(m.cli(&["login"], &paste).status.success());
    assert_eq!(m.file().matches("[[workspace]]").count(), 2, "{}", m.file());
    // Started, both are listed and boot.
    let Some(mut run) = m.start(1, (120, 40), &[]) else { return };
    run.wait_for("A's channels", |t| t.contains(&m.channel(0)));
    run.type_bytes(b" Wj\r");
    run.wait_for("B's channels", |t| t.contains(&m.channel(1)));
    run.quit();
}

#[test]
fn signing_out_of_one_workspace_keeps_the_other_and_its_cache() {
    let m = Machine::new("logout-one", &[0, 1]);
    let Some(mut run) = m.start(1, (100, 30), &[]) else { return };
    let (a, b) = (m.channel(0), m.channel(1));
    run.wait_for("A's channels", |t| t.contains(&a));
    wait_until("B booted", || m.methods(1).iter().any(|x| x == "client.userBoot"));
    run.type_bytes(b" Wj\r");
    run.wait_for("B's channels", |t| t.contains(&b));
    run.quit();
    // Each workspace's "Frequently used" emoji, kept on this machine.
    let emoji_use = m.dir.join("state").join("slakio").join("emoji-use");
    let ids: Vec<String> = m.world.snapshot().workspaces[..2].iter().map(|w| w.id.as_str().to_string()).collect();
    std::fs::create_dir_all(&emoji_use).unwrap();
    for id in &ids {
        std::fs::write(emoji_use.join(format!("{id}.tsv")), "eyes\t1\t5\n").unwrap();
    }
    // Several signed in, none named: nothing is signed out, both are listed.
    let out = m.cli(&["logout"], "");
    assert!(!out.status.success());
    let said = text(&out);
    assert!(said.contains("Signed in to several workspaces") && said.contains(&m.name(0)), "{said}");
    assert!(said.contains(&format!("{} ({})", m.name(1), HOSTS[1])), "{said}");
    assert_eq!(m.file().matches("[[workspace]]").count(), 2);
    let out = m.cli(&["logout", "nothing-like-it"], "");
    assert!(!out.status.success() && text(&out).contains("Not signed in to a workspace named"), "{}", text(&out));
    // B by its host's first part.
    let out = m.cli(&["logout", "b-team"], "");
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains(&format!("Signed out of {}", m.name(1))), "{}", text(&out));
    assert!(!m.file().contains(HOSTS[1]) && m.file().contains(HOSTS[0]), "{}", m.file());
    assert!(!emoji_use.join(format!("{}.tsv", ids[1])).exists(), "B's emoji use goes with it");
    assert!(emoji_use.join(format!("{}.tsv", ids[0])).exists(), "A's stays");
    // A's part of the cache is still there: with the network off it is drawn from it.
    let before = m.methods(0).len();
    let Some(mut run) = m.start(2, (100, 30), &[("SLAKIO_NETWORK", "off")]) else { return };
    run.wait_for("A from the cache", |t| t.contains(&a) && t.contains("cached"));
    run.type_bytes(b" W");
    run.wait_for("the switcher", |t| t.contains(&m.name(0)) && t.contains("Esc"));
    assert!(!run.output().contains(&m.name(1)), "B is not listed: {}", run.output());
    run.type_bytes(b"\x1b");
    std::thread::sleep(Duration::from_millis(300));
    run.quit();
    assert_eq!(m.methods(0).len(), before, "nothing was asked");
    // The last one: everything goes.
    let out = m.cli(&["logout", "--all"], "");
    assert!(out.status.success(), "{}", text(&out));
    assert!(!m.workspaces_file().exists());
    assert!(!emoji_use.exists(), "every emoji use goes");
}

#[test]
fn each_workspaces_list_comes_back_from_the_cache_with_the_network_off() {
    let m = Machine::new("cache-two", &[0, 1]);
    let Some(run) = m.start(1, (100, 30), &[]) else { return };
    let (a, b) = (m.channel(0), m.channel(1));
    run.wait_for("A's channels", |t| t.contains(&a));
    wait_until("B booted", || m.methods(1).iter().any(|x| x == "client.userBoot"));
    // B's answer is kept before quitting.
    std::thread::sleep(Duration::from_millis(500));
    run.quit();
    let asked = (m.methods(0).len(), m.methods(1).len());
    let Some(mut run) = m.start(2, (100, 30), &[("SLAKIO_NETWORK", "off")]) else { return };
    run.wait_for("A from the cache", |t| t.contains(&a) && t.contains("cached"));
    run.type_bytes(b" Wj\r");
    run.wait_for("B from the cache", |t| t.contains(&b) && t.contains("cached"));
    run.quit();
    assert_eq!((m.methods(0).len(), m.methods(1).len()), asked, "the network off: nothing asked of either");
}

#[test]
fn signing_in_from_the_app_adds_the_workspace_and_keeps_the_one_signed_in_to() {
    let m = Machine::new("app-login", &[0]);
    let (creds, addrs) = m.env();
    let env = [("SLAKIO_TEST_CREDENTIALS", creds.as_str()), ("SLAKIO_TEST_SLACK_ADDR", addrs.as_str())];
    let config = m.dir.join("config-1.toml");
    std::fs::copy(m.dir.join("config.toml"), &config).unwrap();
    let Some(mut run) = Run::spawn_with(&m.dir, &config, &m.dir.join("typescript-1"), &env, (120, 40), "login") else {
        return;
    };
    run.wait_for("the paste screen", |t| t.contains("Waiting for the paste"));
    run.wait_for("it says A stays", |t| t.contains("this adds another workspace") && t.contains(&m.name(0)));
    let paste = format!(
        "curl 'https://{}/api/client.counts' -H 'cookie: b=1; d={COOKIE}' --data-raw 'token={TOKEN}'",
        HOSTS[1]
    );
    run.type_bytes(format!("\x1b[200~{paste}\x1b[201~").as_bytes());
    run.wait_for("signed in to B", |t| t.contains(&format!("Signed in to {}", m.name(1))));
    // Both are listed and booted, A (signed in to before) first; B, just added, is shown.
    wait_until("B booted", || m.methods(1).iter().filter(|x| *x == "client.userBoot").count() >= 2);
    run.wait_for("B's channels", |t| t.contains(&m.channel(1)));
    run.type_bytes(b" Wk\r");
    run.wait_for("A's channels", |t| t.contains(&m.channel(0)));
    run.quit();
    let file = m.file();
    assert!(file.contains(HOSTS[0]) && file.contains(HOSTS[1]), "{file}");
    assert!(!file.contains(TOKEN) && !file.contains(COOKIE));
}

#[test]
fn signing_out_of_one_workspace_while_a_slakio_runs_changes_nothing_and_says_to_quit_it() {
    let m = Machine::new("logout-running", &[0, 1]);
    let Some(run) = m.start(1, (100, 30), &[]) else { return };
    run.wait_for("A's channels", |t| t.contains(&m.channel(0)));
    let file = m.file();
    let out = m.cli(&["logout", "b-team"], "");
    assert!(!out.status.success());
    assert!(text(&out).contains("A slakio is still running"), "{}", text(&out));
    assert_eq!(m.file(), file, "still signed in to both: nothing is left half done");
    run.quit();
    // Quit: now it goes.
    let out = m.cli(&["logout", "b-team"], "");
    assert!(out.status.success(), "{}", text(&out));
    assert!(!m.file().contains(HOSTS[1]));
}

#[test]
fn signing_out_of_all_while_a_slakio_runs_says_the_cache_once_and_names_both_workspaces_shown() {
    let m = Machine::new("logout-all-running", &[0, 1]);
    let Some(run) = m.start(1, (100, 30), &[]) else { return };
    run.wait_for("A's channels", |t| t.contains(&m.channel(0)));
    let out = m.cli(&["logout", "--all"], "");
    let said = text(&out);
    assert!(!out.status.success(), "{said}");
    for i in 0..2 {
        let line = format!("Signed out of {}: its credentials are removed from the keychain\n", m.name(i));
        assert!(said.contains(&line), "{said}");
    }
    assert_eq!(said.matches("cache is deleted").count(), 1, "one cache, said once: {said}");
    assert!(said.contains("The local cache is deleted"), "{said}");
    assert!(said.contains("still shows these workspaces: quit it"), "{said}");
    run.quit();
}

#[test]
fn signing_out_of_one_workspace_holds_the_cache_from_before_its_credentials_go() {
    let m = Machine::new("logout-held", &[0, 1]);
    let Some(run) = m.start(1, (100, 30), &[]) else { return };
    run.wait_for("A's channels", |t| t.contains(&m.channel(0)));
    wait_until("B booted", || m.methods(1).iter().any(|x| x == "client.userBoot"));
    std::thread::sleep(Duration::from_millis(500));
    run.quit();
    // Another sign-in changes the workspaces file meanwhile: the logout waits for it.
    let held = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(m.workspaces_file().with_extension("lock"))
        .unwrap();
    held.lock().unwrap();
    let (_, addrs) = m.env();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_slakio"));
    cmd.args(["logout", "b-team"]).env("SLAKIO_TEST_SLACK_ADDR", addrs);
    dirs(&mut cmd, &m.dir);
    let child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    // Before B's credentials go, the cache is held: no slakio that starts now can write B's part.
    let cache = m.dir.join("cache").join("slakio");
    wait_until("the logout holds the cache", || slakio_store::db::in_use(&cache));
    assert!(m.file().contains(HOSTS[1]), "still signed in to B while it waits");
    drop(held);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("its part of the local cache is deleted"), "{}", text(&out));
    assert!(!m.file().contains(HOSTS[1]) && m.file().contains(HOSTS[0]), "{}", m.file());
}

#[test]
fn a_workspace_whose_credentials_are_gone_is_left_out_and_the_error_log_says_so() {
    let m = Machine::new("no-secret", &[0, 1]);
    let s = m.world.snapshot();
    let only_a = format!("{}|{TOKEN}|{COOKIE}", s.workspaces[0].id);
    let Some(run) = m.start(1, (100, 30), &[("SLAKIO_TEST_CREDENTIALS", &only_a)]) else { return };
    run.wait_for("A's channels", |t| t.contains(&m.channel(0)));
    run.quit();
    let log = std::fs::read_to_string(m.dir.join("state").join("slakio").join("errors.log")).unwrap_or_default();
    let b = s.workspaces[1].id.as_str();
    assert!(log.lines().any(|l| l.contains(b) && l.contains("no credentials")), "{log}");
    assert!(m.methods(1).is_empty(), "B is not asked");
}

#[test]
fn signing_in_from_the_app_never_holds_up_the_screen_while_the_cache_is_slow() {
    let m = Machine::new("app-login-slow", &[0]);
    let (creds, addrs) = m.env();
    let env = [
        ("SLAKIO_TEST_CREDENTIALS", creds.as_str()),
        ("SLAKIO_TEST_SLACK_ADDR", addrs.as_str()),
        ("SLAKIO_TEST_CLAIM_DELAY_MS", "2000"),
    ];
    let config = m.dir.join("config-1.toml");
    std::fs::copy(m.dir.join("config.toml"), &config).unwrap();
    let Some(mut run) = Run::spawn_with(&m.dir, &config, &m.dir.join("typescript-1"), &env, (120, 40), "login") else {
        return;
    };
    run.wait_for("the paste screen", |t| t.contains("Waiting for the paste"));
    let paste = format!(
        "curl 'https://{}/api/client.counts' -H 'cookie: b=1; d={COOKIE}' --data-raw 'token={TOKEN}'",
        HOSTS[1]
    );
    run.type_bytes(format!("\x1b[200~{paste}\x1b[201~").as_bytes());
    // Slack accepted it; each workspace's part of the cache is now claimed, slowly.
    wait_until("B checked", || m.methods(1).iter().any(|x| x == "client.userBoot"));
    std::thread::sleep(Duration::from_millis(300));
    let asked = Instant::now();
    run.type_bytes(b"?");
    run.wait_for("the help", |t| t.contains("Keys —"));
    assert!(asked.elapsed() < Duration::from_millis(1500), "the screen answered after {:?}", asked.elapsed());
    run.type_bytes(b"\x1b");
    run.wait_for("signed in to B", |t| t.contains(&format!("Signed in to {}", m.name(1))));
    run.quit();
}

/// A new sign-in of A (spelled in parts so no file holds a token-shaped string).
const NEW_TOKEN: &str = concat!("xo", "xc-1-2-NEWTOKEN");

/// A's paste with the new sign-in.
fn new_sign_in() -> String {
    format!("curl 'https://{}/api/client.counts' -H 'cookie: b=1; d={COOKIE}' --data-raw 'token={NEW_TOKEN}'", HOSTS[0])
}

/// A page of A's first channel with one message, newer than any, posted while A was signed out.
fn posted_meanwhile(m: &Machine) -> serde_json::Value {
    let me = m.world.snapshot().workspaces[0].me.as_str().to_string();
    serde_json::json!({
        "ok": true,
        "messages": [{"type": "message", "ts": "1900000000.000100", "user": me, "text": "posted while signed out"}],
        "has_more": true,
    })
}

/// The first words of the newest message of A's first channel, as its pane shows them.
fn newest_words(m: &Machine) -> String {
    let s = m.world.snapshot();
    let ws = &s.workspaces[0].id;
    let c = m.world.find(ws.as_str(), &m.channel(0)).unwrap();
    let (newest, _) = m.world.history(&c.id, None, 1);
    newest[0].text.unsanitized().split_whitespace().take(3).collect::<Vec<_>>().join(" ")
}

fn boots(m: &Machine, i: usize) -> usize {
    m.methods(i).iter().filter(|x| *x == "client.userBoot").count()
}

/// Slack signs A out while slakio runs (`by_socket`: it ends A's socket and refuses it opening
/// again; else the next request is refused): A stays on screen, marked, and nothing more goes to
/// its fake; `:login` and a paste sign in to it again: A alone boots again, its socket opens again
/// and its open conversation stays; B is asked nothing all along. At `size`.
fn signed_out_while_running(tag: &str, size: (u16, u16), by_socket: bool) {
    let m = Machine::new(tag, &[0, 1]);
    let Some(mut run) = m.start(1, size, &[]) else { return };
    let a = m.channel(0);
    run.wait_for("A's channels", |t| t.contains(&a));
    wait_until("both booted, both sockets open", || {
        boots(&m, 0) == 1 && boots(&m, 1) == 1 && m.fakes[0].open_sockets() == 1 && m.fakes[1].open_sockets() == 1
    });
    // A's first conversation open, its messages loaded.
    let words = newest_words(&m);
    run.type_bytes(b"\r");
    run.wait_for("A's conversation", |t| t.contains(&format!("Message #{a}")) && t.contains(&words));
    let (b_asked, b_sockets) = (m.methods(1).len(), m.fakes[1].upgrades().len());
    m.fakes[0].revoke(TOKEN, by_socket);
    if !by_socket {
        // Reading back asks for an older page: refused for the sign-in.
        run.type_bytes(b"gg");
    }
    run.wait_for("the mark", |t| t.contains("signed out, :login"));
    wait_until("A's socket closed", || m.fakes[0].open_sockets() == 0);
    let a_sent = (m.fakes[0].log().len(), m.fakes[0].upgrades().len());
    // However long it waits, and whatever is asked there, nothing more goes to A.
    run.type_bytes(b"gg");
    // `:retry` is offered once the older page was refused: written at once, both would be read
    // as one burst before that.
    run.wait_for("the older page refused", |t| t.contains("Older messages not loaded"));
    run.type_bytes(b":retry\r");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!((m.fakes[0].log().len(), m.fakes[0].upgrades().len()), a_sent, "{:?}", m.methods(0));
    assert!(run.output().contains(&format!("Message #{a}")), "the pane stays: {}", run.output());
    // Posted while A was signed out: read when A's open conversation is caught up (its older page,
    // asked again, gets the same page and adds nothing older).
    if !by_socket {
        for _ in 0..2 {
            m.fakes[0].fail_next("conversations.history", Fault::Answer(posted_meanwhile(&m)));
        }
    }
    // Signed in again from the app.
    run.type_bytes(b":login\r");
    run.wait_for("the paste screen over the app", |t| t.contains("Waiting for the paste") && t.contains("Esc back"));
    run.type_bytes(format!("\x1b[200~{}\x1b[201~", new_sign_in()).as_bytes());
    run.wait_for("signed in to A", |t| t.contains(&format!("Signed in to {}", m.name(0))));
    // The check, then A's own boot; its socket open again with the new sign-in.
    wait_until("A booted again, its socket open", || boots(&m, 0) == 3 && m.fakes[0].open_sockets() == 1);
    let opened = m.fakes[0].upgrades();
    assert!(opened.last().unwrap().query.contains(NEW_TOKEN), "the new sign-in's socket");
    run.wait_for("the mark gone, the conversation kept", |t| {
        !t.contains("signed out, :login") && t.contains(&format!("Message #{a}"))
    });
    if !by_socket {
        run.wait_for("what was posted meanwhile", |t| t.contains("posted while signed out"));
    }
    assert_eq!((m.methods(1).len(), m.fakes[1].upgrades().len()), (b_asked, b_sockets), "B: {:?}", m.methods(1));
    assert_eq!(m.fakes[1].open_sockets(), 1, "B's socket stayed open");
    run.quit();
}

#[test]
fn a_workspace_slack_signs_out_by_its_socket_signs_in_again_alone_at_120x40() {
    signed_out_while_running("gone-socket-120", (120, 40), true);
}

#[test]
fn a_workspace_slack_signs_out_by_a_request_signs_in_again_alone_at_80x24() {
    signed_out_while_running("gone-request-80", (80, 24), false);
}

#[test]
fn signing_in_again_as_another_user_keeps_the_other_workspace_and_its_cache() {
    let m = Machine::new("gone-other-user", &[0, 1]);
    let Some(mut run) = m.start(1, (100, 30), &[]) else { return };
    let (a, b) = (m.channel(0), m.channel(1));
    run.wait_for("A's channels", |t| t.contains(&a));
    wait_until("both booted", || boots(&m, 0) == 1 && boots(&m, 1) == 1);
    // A's first conversation open, its newest message shown (Slack's backend is read-only, so no
    // draft can be written here: relogin_flows shows a draft goes too).
    let words = newest_words(&m);
    run.type_bytes(b"\r");
    run.wait_for("A's conversation", |t| t.contains(&format!("Message #{a}")) && t.contains(&words));
    // B's answer is kept in the cache.
    std::thread::sleep(Duration::from_millis(500));
    m.fakes[0].revoke(TOKEN, true);
    run.wait_for("the mark", |t| t.contains("signed out, :login"));
    // The new sign-in is someone else's (Slack's check names another user).
    let ws = &m.world.snapshot().workspaces[0];
    let other = serde_json::json!({
        "ok": true,
        "self": {"id": "UOTHER", "name": "someone else", "team_id": ws.id.as_str()},
        "team": {"id": ws.id.as_str(), "name": m.name(0), "domain": "fake"},
    });
    m.fakes[0].fail_next("client.userBoot", Fault::Answer(other));
    run.type_bytes(b":login\r");
    run.wait_for("the paste screen", |t| t.contains("Waiting for the paste"));
    run.type_bytes(format!("\x1b[200~{}\x1b[201~", new_sign_in()).as_bytes());
    run.wait_for("signed in to A", |t| t.contains(&format!("Signed in to {}", m.name(0))));
    wait_until("A booted again", || boots(&m, 0) == 3);
    std::thread::sleep(Duration::from_millis(500));
    // Nothing of the user before stays on screen: their conversation and its messages are gone.
    let shown = run.output();
    assert!(!shown.contains(&words), "{shown}");
    assert!(!shown.contains(&format!("Message #{a}")), "{shown}");
    run.quit();
    // A is kept as the other user's; B's line is as it was.
    let file = m.file();
    assert!(file.contains("user = \"UOTHER\""), "{file}");
    assert!(file.contains(&m.entry(1)), "{file}");
    // B's part of the cache is still there: its list comes back with the network off.
    let Some(mut run) = m.start(2, (100, 30), &[("SLAKIO_NETWORK", "off")]) else { return };
    run.wait_for("A from the cache", |t| t.contains(&a) && t.contains("cached"));
    run.type_bytes(b" Wj\r");
    run.wait_for("B from the cache", |t| t.contains(&b) && t.contains("cached"));
    run.quit();
}

#[test]
fn the_error_log_keeps_no_secret_and_no_remote_text_and_only_the_user_reads_it() {
    let m = Machine::new("log-secrets", &[0, 1]);
    let words = newest_words(&m);
    // B's Slack puts secrets and someone's words where its error code goes: B is refused.
    let remote = format!("{TOKEN} d={COOKIE} https://{}/api/x?token={TOKEN} {words}", HOSTS[1]);
    m.fakes[1].fail_next("client.userBoot", Fault::Api(remote));
    let Some(mut run) = m.start(1, (100, 30), &[]) else { return };
    let a = m.channel(0);
    run.wait_for("A's channels", |t| t.contains(&a));
    run.type_bytes(b"\r");
    run.wait_for("A's conversation", |t| t.contains(&words));
    // Slack signs A out; reading back is refused for the sign-in.
    m.fakes[0].revoke(TOKEN, false);
    run.type_bytes(b"gg");
    run.wait_for("the mark", |t| t.contains("signed out, :login"));
    // A sign-in pasted with its token, cookies and an address with a query, that Slack refuses.
    m.fakes[0].revoke(NEW_TOKEN, false);
    let paste = format!(
        "curl 'https://{}/api/client.counts?_x_id=abc-123&slack_route=T1' -H 'cookie: b=1; d={COOKIE}; d-s=99' \
         -H 'authorization: Bearer {NEW_TOKEN}' --data-raw 'token={NEW_TOKEN}&text={words}'",
        HOSTS[0]
    );
    run.type_bytes(b":login\r");
    run.wait_for("the paste screen", |t| t.contains("Waiting for the paste"));
    let checks = boots(&m, 0);
    run.type_bytes(format!("\x1b[200~{paste}\x1b[201~").as_bytes());
    wait_until("the paste checked", || boots(&m, 0) > checks);
    std::thread::sleep(Duration::from_millis(500));
    run.quit();
    let path = m.dir.join("state").join("slakio").join("errors.log");
    let log = std::fs::read_to_string(&path).unwrap();
    assert!(log.lines().count() >= 3, "B's refusal, A's sign-out and the refused sign-in: {log}");
    assert!(log.contains("invalid_auth") && log.contains("not_a_slack_code"), "{log}");
    for leak in [TOKEN, COOKIE, NEW_TOKEN, "xoxc", "xoxd", "_x_id", "slack_route", "?token", "Bearer", &words] {
        assert!(!log.contains(leak), "{leak:?} in the error log: {log}");
    }
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
}
