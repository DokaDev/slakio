use super::*;
use slakio_core::model::WorkspaceId;

/// A scratch state directory of its own, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("slakio-first-send-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A workspaces file in `s` naming `teams`, each signed in to as `U1`; its path.
fn signed_in(s: &Scratch, teams: &[&str]) -> PathBuf {
    let accounts: Vec<(&str, &str)> = teams.iter().map(|t| (*t, "U1")).collect();
    signed_in_as(s, &accounts)
}

/// A workspaces file in `s` naming each team signed in to as its user; its path.
fn signed_in_as(s: &Scratch, accounts: &[(&str, &str)]) -> PathBuf {
    let path = s.0.join("workspaces.toml");
    let accounts: Vec<account::Account> = (accounts.iter())
        .map(|(t, u)| account::Account {
            team: (*t).to_string(),
            name: (*t).to_string(),
            host: format!("{t}.slack.com"),
            user: (*u).to_string(),
        })
        .collect();
    account::save(&path, &accounts).unwrap();
    path
}

fn ws(team: &str) -> WorkspaceId {
    WorkspaceId::new(team)
}

fn u(user: &str) -> UserId {
    UserId::new(user)
}

/// `first`, `user` signed in to `team` and answered yes there.
fn accept(first: &mut FirstSend, team: &str, user: &str) {
    first.want(&ws(team), &u(user));
    first.accept(&ws(team));
}

/// What a later run reads of `user`'s flag in team `team`: accepted or not.
fn later_run(files: &Files, team: &str, user: &str) -> bool {
    let mut first = FirstSend::default();
    first.want(&ws(team), &u(user));
    files.keep(&mut first).unwrap();
    first.accepted(&ws(team))
}

#[test]
fn the_first_send_flag_holds_no_text_and_logout_removes_it() {
    let s = Scratch::new("flag");
    let files = Files::new(Some(&s.0), false, Some(&signed_in(&s, &["T1", "T2"])));
    let dir = s.0.join(DIR);
    let mut first = FirstSend::default();
    first.want(&ws("T1"), &u("U1"));
    files.keep(&mut first).unwrap();
    assert!(!first.accepted(&ws("T1")) && !dir.exists(), "no flag: asks, nothing written");
    first.accept(&ws("T1"));
    accept(&mut first, "T2", "U1");
    files.keep(&mut first).unwrap();
    let path = dir.join("T1.U1");
    assert_eq!(files.path("T1", "U1"), Some(path.clone()));
    assert_eq!(std::fs::read(&path).unwrap(), b"accepted\n", "the word and nothing else");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&path), mode(&dir)), (0o600, 0o700));
    }
    assert!(later_run(&files, "T1", "U1"), "a later run reads it and does not ask");
    // Anything but the mark is no flag.
    std::fs::write(&path, b"accepted\nmore").unwrap();
    assert!(!later_run(&files, "T1", "U1"), "not the mark");
    std::fs::write(&path, b"accepted\n").unwrap();
    // `slakio logout <T1>`, then `--all`.
    forget_team(&s.0, "T1").unwrap();
    assert!(!path.exists() && dir.join("T2.U1").exists());
    forget_team(&s.0, "T1").unwrap();
    assert!(!later_run(&files, "T1", "U1"), "asked again after logout");
    forget_all(&s.0).unwrap();
    assert!(!dir.exists());
    forget_all(&s.0).unwrap();
    forget_team(&s.0, "T1").unwrap();
}

#[test]
fn a_team_or_user_id_that_may_name_no_file_gives_no_flag() {
    let s = Scratch::new("bad-ids");
    let files = Files::new(Some(&s.0), false, Some(&signed_in(&s, &["T1"])));
    let long = "T".repeat(33);
    for bad in ["../T1", "T1/x", "", "T 1", ".T1", "T1.U1", "T1\0", long.as_str()] {
        assert_eq!(files.path(bad, "U1"), None, "team {bad:?}");
        assert_eq!(files.path("T1", bad), None, "user {bad:?}");
    }
    // A yes for a user whose id names no file is held in memory alone: nothing on disk.
    let mut first = FirstSend::default();
    for bad in ["", "../U1", "U1/x", ".U1", "U 1"] {
        accept(&mut first, "T1", bad);
        files.keep(&mut first).unwrap();
        assert!(first.accepted(&ws("T1")), "{bad:?}");
    }
    assert!(!s.0.join(DIR).exists(), "nothing written");
    // An account without a user (as a logout that salvaged it writes) never matches: a flag is
    // written for no one.
    let files = Files::new(Some(&s.0), false, Some(&signed_in_as(&s, &[("T1", "")])));
    for user in ["", "U1"] {
        accept(&mut first, "T1", user);
        files.keep(&mut first).unwrap();
    }
    assert!(!s.0.join(DIR).exists(), "written for an account without a user");
    // Logout of a team id that may name no file removes nothing.
    accept(&mut first, "T1", "U1");
    Files::new(Some(&s.0), false, Some(&signed_in(&s, &["T1"]))).keep(&mut first).unwrap();
    for bad in ["", "..", ".", "T1/..", "*"] {
        forget_team(&s.0, bad).unwrap();
    }
    assert!(s.0.join(DIR).join("T1.U1").exists());
}

#[test]
fn another_user_on_the_same_team_is_asked_once_and_their_yes_is_kept() {
    let s = Scratch::new("other-user");
    let dir = s.0.join(DIR);
    // U1 said yes in T1.
    let files = Files::new(Some(&s.0), false, Some(&signed_in_as(&s, &[("T1", "U1")])));
    let mut first = FirstSend::default();
    accept(&mut first, "T1", "U1");
    files.keep(&mut first).unwrap();
    assert!(dir.join("T1.U1").exists());
    // U2 signs in to T1: asked, even with U1's flag there.
    let files = Files::new(Some(&s.0), false, Some(&signed_in_as(&s, &[("T1", "U2")])));
    assert!(!later_run(&files, "T1", "U2"), "another user is asked");
    let mut first = FirstSend::default();
    accept(&mut first, "T1", "U2");
    files.keep(&mut first).unwrap();
    assert!(dir.join("T1.U2").exists(), "their own flag");
    assert!(later_run(&files, "T1", "U2"), "asked once: a later run does not ask");
    // U1's flag is as it was, and counts for U1 alone.
    assert_eq!(std::fs::read(dir.join("T1.U1")).unwrap(), MARK);
    assert!(later_run(&files, "T1", "U1"));
    // A yes is written only while the workspaces file names the team with that very user.
    let mut first = FirstSend::default();
    accept(&mut first, "T1", "U3");
    files.keep(&mut first).unwrap();
    assert!(!dir.join("T1.U3").exists(), "written for a user the file does not name");
}

#[test]
fn a_flag_from_before_users_were_named_is_not_read_as_a_yes() {
    let s = Scratch::new("legacy");
    let files = Files::new(Some(&s.0), false, Some(&signed_in(&s, &["T1"])));
    let dir = s.0.join(DIR);
    // The flag an earlier slakio wrote, named by the team alone: who said yes is not known.
    assert!(own_private_dir(&dir).unwrap());
    std::fs::write(dir.join("T1"), MARK).unwrap();
    assert!(!later_run(&files, "T1", "U1"), "asked once more");
    // Then the user's own flag is written, and counts.
    let mut first = FirstSend::default();
    accept(&mut first, "T1", "U1");
    files.keep(&mut first).unwrap();
    assert!(later_run(&files, "T1", "U1"));
    assert_eq!(std::fs::read(dir.join("T1")).unwrap(), MARK, "the old one is left to logout");
}

#[test]
fn logout_removes_every_users_flag_of_the_team_and_no_other_teams() {
    let s = Scratch::new("logout-all-users");
    let dir = s.0.join(DIR);
    assert!(own_private_dir(&dir).unwrap());
    let ours = ["T1", "T1.U1", "T1.U2", "T1.UABC123"];
    let mut others = vec!["T10", "T10.U1", "T2.U1", "XT1.U1", "T1x.U1", "T1..U1", "T1.U1.x", ".T1.U1.tmp-1-0"];
    // Windows drops a trailing dot from a file name (`T1.` is the file `T1` there), so only
    // elsewhere is it a name of its own.
    if !cfg!(windows) {
        others.push("T1.");
    }
    for name in ours.iter().chain(&others) {
        std::fs::write(dir.join(name), MARK).unwrap();
    }
    forget_team(&s.0, "T1").unwrap();
    for name in ours {
        assert!(!dir.join(name).exists(), "{name} left");
    }
    for name in others {
        assert!(dir.join(name).exists(), "{name} removed");
    }
    // `slakio logout --all`: the folder goes.
    forget_all(&s.0).unwrap();
    assert!(!dir.exists());
}

#[test]
fn the_first_send_flag_is_not_written_again_after_logout() {
    let s = Scratch::new("logout");
    let accounts = signed_in(&s, &["T1", "T2"]);
    let files = Files::new(Some(&s.0), false, Some(&accounts));
    let dir = s.0.join(DIR);
    let mut first = FirstSend::default();
    // Accepted in a slakio running while `slakio logout <T1>` took T1 off the workspaces file
    // (and removed its flags): the flag is not written again.
    accept(&mut first, "T1", "U1");
    accept(&mut first, "T2", "U1");
    signed_in(&s, &["T2"]);
    forget_team(&s.0, "T1").unwrap();
    files.keep(&mut first).unwrap();
    assert!(!dir.join("T1.U1").exists(), "T1's flag written after its logout");
    assert!(dir.join("T2.U1").exists(), "T2's is");
    // `slakio logout --all`: the workspaces file gone; nothing comes back.
    std::fs::remove_file(&accounts).unwrap();
    forget_all(&s.0).unwrap();
    first.accept(&ws("T2"));
    files.keep(&mut first).unwrap();
    assert!(!dir.exists(), "a flag written after logout --all");
    // Without a workspaces file at all: never written.
    let none = Files::new(Some(&s.0), false, None);
    first.accept(&ws("T2"));
    none.keep(&mut first).unwrap();
    assert!(!dir.exists());
}

#[cfg(unix)]
#[test]
fn a_first_send_flag_in_a_folder_not_our_own_is_absent_and_asks() {
    use std::os::unix::fs::PermissionsExt;
    let s = Scratch::new("not-own");
    let files = Files::new(Some(&s.0), false, Some(&signed_in(&s, &["T1"])));
    let elsewhere = s.0.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(elsewhere.join("T1.U1"), MARK).unwrap();
    // A link in the folder's place: not followed.
    std::os::unix::fs::symlink(&elsewhere, s.0.join(DIR)).unwrap();
    assert!(!later_run(&files, "T1", "U1"), "read through a link");
    // A folder others may write in.
    std::fs::remove_file(s.0.join(DIR)).unwrap();
    std::fs::rename(&elsewhere, s.0.join(DIR)).unwrap();
    for mode in [0o770, 0o777] {
        std::fs::set_permissions(s.0.join(DIR), std::fs::Permissions::from_mode(mode)).unwrap();
        assert!(!later_run(&files, "T1", "U1"), "read from a folder others may write in ({mode:o})");
    }
    // Its own, private again: the flag counts.
    std::fs::set_permissions(s.0.join(DIR), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(later_run(&files, "T1", "U1"));
    // A link at the flag's name: no flag, and what it points to is never read.
    let target = s.0.join("planted");
    std::fs::write(&target, MARK).unwrap();
    std::fs::remove_file(s.0.join(DIR).join("T1.U1")).unwrap();
    std::os::unix::fs::symlink(&target, s.0.join(DIR).join("T1.U1")).unwrap();
    assert!(!later_run(&files, "T1", "U1"), "a link at the flag's name");
}

#[test]
fn the_first_send_flag_is_never_written_in_the_demo() {
    let s = Scratch::new("demo");
    let files = Files::new(Some(&s.0), true, Some(&signed_in(&s, &["T1"])));
    assert_eq!(files.path("T1", "U1"), None);
    let mut first = FirstSend::default();
    accept(&mut first, "T1", "U1");
    files.keep(&mut first).unwrap();
    assert!(!s.0.join(DIR).exists());
    assert!(first.accepted(&ws("T1")), "held in memory all the same");
}
