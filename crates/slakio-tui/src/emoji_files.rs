//! The files of the "Frequently used" emoji lists ([`slakio_tui::emoji_use`]): one per
//! workspace, `<state>/emoji-use/<team>.tsv`, named by the team id only when
//! [`valid_team`] accepts it (otherwise the list stays in memory). The folder is made private
//! and must be the user's own (not a link) to be read or written; a file is written through a
//! new 0600 temporary file that follows no link (`O_EXCL`), then renamed over it, so a link
//! planted at its name is replaced, never followed. It is read as a plain file of at most [`MAX_BYTES`]; one that cannot be read is an
//! empty list. The demo has none. `slakio logout` removes them ([`forget_team`],
//! [`forget_all`]); a list is written only while the workspaces file still names its workspace,
//! so a slakio still running after a logout never writes the removed list again.

use slakio_auth::account::{self, valid_team};
use slakio_core::fsutil::{atomic_replace_private_nofollow, is_own_dir, own_private_dir, read_plain};
use slakio_tui::emoji_use::{EmojiUse, Frecency};
use std::io;
use std::path::{Path, PathBuf};

/// The folder of the files, in the state directory.
pub const DIR: &str = "emoji-use";
/// The most bytes a file is read with (50 lines of a name of at most 120 bytes and two
/// numbers, with room to spare).
pub const MAX_BYTES: u64 = 16 * 1024;

/// Where the binary keeps the lists: none in the demo or without a state directory.
#[derive(Debug, Default)]
pub struct Files {
    dir: Option<PathBuf>,
    /// The workspaces file: a list is written only while it names the list's workspace.
    accounts: Option<PathBuf>,
}

impl Files {
    /// The lists in `<state>/emoji-use` of the workspaces the file at `accounts` names; `demo`:
    /// none (kept in memory only).
    pub fn new(state: Option<&Path>, demo: bool, accounts: Option<&Path>) -> Self {
        Self { dir: state.filter(|_| !demo).map(|s| s.join(DIR)), accounts: accounts.map(Path::to_path_buf) }
    }

    /// The file of team `team`, when its id may name one.
    pub fn path(&self, team: &str) -> Option<PathBuf> {
        self.dir.as_ref().filter(|_| valid_team(team)).map(|d| d.join(format!("{team}.tsv")))
    }

    /// Read the files the app now needs and write what changed in its lists. A list without a
    /// file (the demo, a team id that may not name one) is kept in memory only. The first
    /// failure is handed back; the others are tried all the same. `now`: unix seconds.
    pub fn keep(&self, uses: &mut EmojiUse, now: u64) -> io::Result<()> {
        // Read only from a folder that is the user's own, as for writing (a link in its place is not followed).
        let own = self.dir.as_deref().is_some_and(is_own_dir);
        for ws in uses.unread() {
            let file = self.path(ws.as_str()).filter(|_| own).map_or_else(Frecency::default, |p| load(&p));
            uses.read(&ws, &file, now);
        }
        let changed = uses.take_changed();
        if changed.is_empty() {
            return Ok(());
        }
        // Read at each write: `slakio logout` (of one workspace or all, while this one runs)
        // takes the workspace off the file and removes its list, which is then never written again.
        let signed_in = self.accounts.as_deref().and_then(|p| account::load(p).ok()).unwrap_or_default();
        let mut result = Ok(());
        for (ws, text) in changed {
            if let Some(path) = self.path(ws.as_str()).filter(|_| signed_in.iter().any(|a| a.team == ws.as_str())) {
                let wrote = self.dir_ready().and_then(|()| atomic_replace_private_nofollow(&path, text.as_bytes()));
                result = result.and(wrote);
            }
        }
        result
    }

    /// The folder, made private, and only the user's own may be written in.
    fn dir_ready(&self) -> io::Result<()> {
        let Some(dir) = &self.dir else { return Ok(()) };
        if own_private_dir(dir)? { Ok(()) } else { Err(io::Error::other("the emoji-use folder is not the user's own")) }
    }
}

/// The list in the file at `path`; empty when there is none or it cannot be read.
pub fn load(path: &Path) -> Frecency {
    read_plain(path, MAX_BYTES)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .map_or_else(Frecency::default, |t| Frecency::parse(&t))
}

/// Remove team `team`'s file from state directory `state` (`slakio logout <workspace>`). None
/// there is no failure.
pub fn forget_team(state: &Path, team: &str) -> io::Result<()> {
    match Files::new(Some(state), false, None).path(team).map(std::fs::remove_file) {
        Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Remove every list from state directory `state` (`slakio logout --all`). None there is no
/// failure.
pub fn forget_all(state: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(state.join(DIR)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
