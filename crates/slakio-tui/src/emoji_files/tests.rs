use super::*;
use slakio_core::emoji_name::EmojiName;
use slakio_core::model::WorkspaceId;

const NOW: u64 = 1_800_000_000;

/// A scratch state directory of its own, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("slakio-emoji-use-{}-{tag}", std::process::id()));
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
    let accounts: Vec<slakio_auth::account::Account> = (teams.iter())
        .map(|t| slakio_auth::account::Account {
            team: (*t).to_string(),
            name: (*t).to_string(),
            host: format!("{t}.slack.com"),
            user: "U1".to_string(),
        })
        .collect();
    slakio_auth::account::save(&path, &accounts).unwrap();
    path
}

fn sent(uses: &mut EmojiUse, team: &str, name: &str) {
    uses.sent(&WorkspaceId::new(team), &EmojiName::parse(name).unwrap(), NOW);
}

#[test]
fn the_file_name_passes_valid_team_and_is_created_0600_exclusive_no_follow_then_renamed() {
    let s = Scratch::new("file");
    let files = Files::new(Some(&s.0), false, Some(&signed_in(&s, &["T1"])));
    let dir = s.0.join(DIR);
    // A team id that may not name a file: kept in memory, nothing on disk.
    for bad in ["../T1", "T1/x", "", "T 1", ".T1"] {
        assert_eq!(files.path(bad), None, "{bad:?}");
    }
    let mut uses = EmojiUse::default();
    sent(&mut uses, "../T1", "eyes");
    files.keep(&mut uses, NOW).unwrap();
    assert!(!dir.exists(), "nothing written for a bad team id");
    assert!(uses.list(&WorkspaceId::new("../T1")).is_some());

    sent(&mut uses, "T1", "eyes");
    files.keep(&mut uses, NOW).unwrap();
    let path = dir.join("T1.tsv");
    assert_eq!(files.path("T1"), Some(path.clone()));
    assert_eq!(load(&path), *uses.list(&WorkspaceId::new("T1")).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&dir), 0o700);
        // A link planted at the file's name is replaced by the file, never written through.
        let victim = s.0.join("victim");
        std::fs::write(&victim, "keep me").unwrap();
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&victim, &path).unwrap();
        assert_eq!(load(&path), Frecency::default(), "a link is not read");
        sent(&mut uses, "T1", "tada");
        files.keep(&mut uses, NOW).unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep me");
        let meta = std::fs::symlink_metadata(&path).unwrap();
        assert!(meta.file_type().is_file(), "the link was replaced");
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    }
    // Only the file is left: no temporary one.
    let names: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(names, ["T1.tsv"]);
}

#[test]
fn a_file_that_cannot_be_read_is_an_empty_list_written_again_at_the_next_change() {
    let s = Scratch::new("garbage");
    let files = Files::new(Some(&s.0), false, Some(&signed_in(&s, &["T1"])));
    std::fs::create_dir_all(s.0.join(DIR)).unwrap();
    let path = s.0.join(DIR).join("T1.tsv");
    std::fs::write(&path, vec![0xff; 64]).unwrap();
    let mut uses = EmojiUse::default();
    uses.want(&WorkspaceId::new("T1"));
    files.keep(&mut uses, NOW).unwrap();
    assert!(uses.list(&WorkspaceId::new("T1")).unwrap().is_empty());
    sent(&mut uses, "T1", "eyes");
    files.keep(&mut uses, NOW).unwrap();
    assert_eq!(load(&path).ranked(NOW), ["eyes"]);
    // Too big: not read.
    std::fs::write(&path, "eyes\t1\t5\n".repeat(4000)).unwrap();
    assert!(load(&path).is_empty());
}

#[test]
fn the_demo_writes_nothing() {
    let s = Scratch::new("demo");
    let files = Files::new(Some(&s.0), true, Some(&signed_in(&s, &["T1"])));
    assert_eq!(files.path("T1"), None);
    let mut uses = EmojiUse::default();
    sent(&mut uses, "T1", "eyes");
    files.keep(&mut uses, NOW).unwrap();
    assert!(!s.0.join(DIR).exists());
    // Kept in memory all the same.
    assert_eq!(uses.top(&WorkspaceId::new("T1"), 1, NOW, |_| true), ["eyes"]);
}

#[test]
fn logout_removes_the_workspaces_file_or_every_one() {
    let s = Scratch::new("logout");
    let files = Files::new(Some(&s.0), false, Some(&signed_in(&s, &["T1", "T2"])));
    let mut uses = EmojiUse::default();
    sent(&mut uses, "T1", "eyes");
    sent(&mut uses, "T2", "tada");
    files.keep(&mut uses, NOW).unwrap();
    let dir = s.0.join(DIR);
    forget_team(&s.0, "T1").unwrap();
    assert!(!dir.join("T1.tsv").exists() && dir.join("T2.tsv").exists());
    // None there, or a team id that names no file: nothing to do.
    forget_team(&s.0, "T1").unwrap();
    forget_team(&s.0, "../T2").unwrap();
    assert!(dir.join("T2.tsv").exists());
    forget_all(&s.0).unwrap();
    assert!(!dir.exists());
    forget_all(&s.0).unwrap();
}

#[cfg(unix)]
#[test]
fn a_folder_that_is_not_the_users_own_is_read_as_empty() {
    use std::os::unix::fs::PermissionsExt;
    let s = Scratch::new("not-own");
    let files = Files::new(Some(&s.0), false, Some(&signed_in(&s, &["T1"])));
    let elsewhere = s.0.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("T1.tsv"), "eyes\t9\t5\n").unwrap();
    // A link in the folder's place: not followed.
    std::os::unix::fs::symlink(&elsewhere, s.0.join(DIR)).unwrap();
    let mut uses = EmojiUse::default();
    uses.want(&WorkspaceId::new("T1"));
    files.keep(&mut uses, NOW).unwrap();
    assert!(uses.list(&WorkspaceId::new("T1")).unwrap().is_empty(), "read through a link");
    // A folder others may write in: not read.
    std::fs::remove_file(s.0.join(DIR)).unwrap();
    std::fs::rename(&elsewhere, s.0.join(DIR)).unwrap();
    std::fs::set_permissions(s.0.join(DIR), std::fs::Permissions::from_mode(0o777)).unwrap();
    let mut uses = EmojiUse::default();
    uses.want(&WorkspaceId::new("T1"));
    files.keep(&mut uses, NOW).unwrap();
    assert!(uses.list(&WorkspaceId::new("T1")).unwrap().is_empty(), "read from a folder others may write in");
}

#[test]
fn a_running_slakio_writes_no_list_once_signed_out() {
    let s = Scratch::new("signed-out");
    let accounts = signed_in(&s, &["T1", "T2"]);
    let files = Files::new(Some(&s.0), false, Some(&accounts));
    let dir = s.0.join(DIR);
    let mut uses = EmojiUse::default();
    sent(&mut uses, "T1", "eyes");
    sent(&mut uses, "T2", "eyes");
    files.keep(&mut uses, NOW).unwrap();
    assert!(dir.join("T1.tsv").exists() && dir.join("T2.tsv").exists());
    // `slakio logout <T1>` while this one ran (as a later run's would): T1 is no longer named.
    signed_in(&s, &["T2"]);
    forget_team(&s.0, "T1").unwrap();
    sent(&mut uses, "T1", "tada");
    sent(&mut uses, "T2", "tada");
    files.keep(&mut uses, NOW).unwrap();
    assert!(!dir.join("T1.tsv").exists(), "T1's list written again after its logout");
    assert_eq!(load(&dir.join("T2.tsv")).len(), 2, "T2's still is");
    // `slakio logout --all`: the workspaces file and every list gone; nothing comes back.
    std::fs::remove_file(&accounts).unwrap();
    forget_all(&s.0).unwrap();
    sent(&mut uses, "T2", "joy");
    files.keep(&mut uses, NOW).unwrap();
    assert!(!dir.exists(), "the lists written again after logout --all");
    // Without a workspaces file at all: never written.
    let none = Files::new(Some(&s.0), false, None);
    sent(&mut uses, "T2", "pray");
    none.keep(&mut uses, NOW).unwrap();
    assert!(!dir.exists());
}

#[test]
fn a_workspaces_file_is_read_once_a_run_however_many_pages_of_its_history_are_read() {
    let s = Scratch::new("once");
    let files = Files::new(Some(&s.0), false, Some(&signed_in(&s, &["T1"])));
    std::fs::create_dir_all(s.0.join(DIR)).unwrap();
    let path = s.0.join(DIR).join("T1.tsv");
    std::fs::write(&path, format!("sloth\t5\t{NOW}\n")).unwrap();
    let t1 = WorkspaceId::new("T1");
    let eyes = EmojiName::parse("eyes").unwrap();
    let mut uses = EmojiUse::default();
    // A page of history read, as the app does for each one (`learn_own_reactions`), then the
    // loop's turn: the file is read, and what was learnt written.
    let page = |uses: &mut EmojiUse, ts: u64| {
        uses.want(&t1);
        uses.seen_mine(&t1, slakio_core::model::Ts(ts), &eyes, NOW);
    };
    page(&mut uses, 1);
    files.keep(&mut uses, NOW).unwrap();
    assert_eq!(uses.list(&t1).unwrap().ranked(NOW), ["sloth", "eyes"]);
    assert_eq!(load(&path), *uses.list(&t1).unwrap(), "written as held");
    // Another page: the list is already held, so the file is not read again (a list put there
    // since is never merged in); only what changed is written.
    std::fs::write(&path, format!("joy\t50\t{NOW}\n")).unwrap();
    page(&mut uses, 2);
    files.keep(&mut uses, NOW).unwrap();
    assert!(uses.list(&t1).unwrap().get("joy").is_none(), "the file was read again");
    assert_eq!(load(&path), *uses.list(&t1).unwrap());
}
