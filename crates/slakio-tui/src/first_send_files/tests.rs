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

/// A workspaces file in `s` naming `teams`; its path.
fn signed_in(s: &Scratch, teams: &[&str]) -> PathBuf {
    let path = s.0.join("workspaces.toml");
    let accounts: Vec<account::Account> = (teams.iter())
        .map(|t| account::Account {
            team: (*t).to_string(),
            name: (*t).to_string(),
            host: format!("{t}.slack.com"),
            user: "U1".to_string(),
        })
        .collect();
    account::save(&path, &accounts).unwrap();
    path
}

fn ws(team: &str) -> WorkspaceId {
    WorkspaceId::new(team)
}

/// What a later run reads of team `team`'s flag: accepted or not.
fn later_run(files: &Files, team: &str) -> bool {
    let mut first = FirstSend::default();
    first.want(&ws(team));
    files.keep(&mut first).unwrap();
    first.accepted(&ws(team))
}

#[test]
fn the_first_send_flag_holds_no_text_and_logout_removes_it() {
    let s = Scratch::new("flag");
    let files = Files::new(Some(&s.0), false, Some(&signed_in(&s, &["T1", "T2"])));
    let dir = s.0.join(DIR);
    let mut first = FirstSend::default();
    first.want(&ws("T1"));
    files.keep(&mut first).unwrap();
    assert!(!first.accepted(&ws("T1")) && !dir.exists(), "no flag: asks, nothing written");
    first.accept(&ws("T1"));
    first.accept(&ws("T2"));
    files.keep(&mut first).unwrap();
    let path = dir.join("T1");
    assert_eq!(files.path("T1"), Some(path.clone()));
    assert_eq!(std::fs::read(&path).unwrap(), b"accepted\n", "the word and nothing else");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&path), mode(&dir)), (0o600, 0o700));
    }
    assert!(later_run(&files, "T1"), "a later run reads it and does not ask");
    // A team id that may name no file: nothing on disk.
    for bad in ["../T1", "T1/x", "", "T 1", ".T1"] {
        assert_eq!(files.path(bad), None, "{bad:?}");
    }
    // Anything but the mark is no flag.
    std::fs::write(&path, b"accepted\nmore").unwrap();
    assert!(!later_run(&files, "T1"), "not the mark");
    std::fs::write(&path, b"accepted\n").unwrap();
    // `slakio logout <T1>`, then `--all`.
    forget_team(&s.0, "T1").unwrap();
    assert!(!path.exists() && dir.join("T2").exists());
    forget_team(&s.0, "T1").unwrap();
    assert!(!later_run(&files, "T1"), "asked again after logout");
    forget_all(&s.0).unwrap();
    assert!(!dir.exists());
    forget_all(&s.0).unwrap();
}

#[test]
fn the_first_send_flag_is_not_written_again_after_logout() {
    let s = Scratch::new("logout");
    let accounts = signed_in(&s, &["T1", "T2"]);
    let files = Files::new(Some(&s.0), false, Some(&accounts));
    let dir = s.0.join(DIR);
    let mut first = FirstSend::default();
    // Accepted in a slakio running while `slakio logout <T1>` took T1 off the workspaces file
    // (and removed its flag): the flag is not written again.
    first.accept(&ws("T1"));
    first.accept(&ws("T2"));
    signed_in(&s, &["T2"]);
    forget_team(&s.0, "T1").unwrap();
    files.keep(&mut first).unwrap();
    assert!(!dir.join("T1").exists(), "T1's flag written after its logout");
    assert!(dir.join("T2").exists(), "T2's is");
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
    std::fs::write(elsewhere.join("T1"), MARK).unwrap();
    // A link in the folder's place: not followed.
    std::os::unix::fs::symlink(&elsewhere, s.0.join(DIR)).unwrap();
    assert!(!later_run(&files, "T1"), "read through a link");
    // A folder others may write in.
    std::fs::remove_file(s.0.join(DIR)).unwrap();
    std::fs::rename(&elsewhere, s.0.join(DIR)).unwrap();
    for mode in [0o770, 0o777] {
        std::fs::set_permissions(s.0.join(DIR), std::fs::Permissions::from_mode(mode)).unwrap();
        assert!(!later_run(&files, "T1"), "read from a folder others may write in ({mode:o})");
    }
    // Its own, private again: the flag counts.
    std::fs::set_permissions(s.0.join(DIR), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(later_run(&files, "T1"));
    // A link at the flag's name: no flag, and what it points to is never read.
    let target = s.0.join("planted");
    std::fs::write(&target, MARK).unwrap();
    std::fs::remove_file(s.0.join(DIR).join("T1")).unwrap();
    std::os::unix::fs::symlink(&target, s.0.join(DIR).join("T1")).unwrap();
    assert!(!later_run(&files, "T1"), "a link at the flag's name");
}

#[test]
fn the_first_send_flag_is_never_written_in_the_demo() {
    let s = Scratch::new("demo");
    let files = Files::new(Some(&s.0), true, Some(&signed_in(&s, &["T1"])));
    assert_eq!(files.path("T1"), None);
    let mut first = FirstSend::default();
    first.accept(&ws("T1"));
    files.keep(&mut first).unwrap();
    assert!(!s.0.join(DIR).exists());
    assert!(first.accepted(&ws("T1")), "held in memory all the same");
}
