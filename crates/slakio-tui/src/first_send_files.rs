//! The flags that the user said yes to `Enter` sending to Slack as them ([`FirstSend`]): one per
//! workspace, `<state>/first-send/<team>`, holding the word `accepted` and nothing else (no text,
//! no name), named by the team id only when [`valid_team`] accepts it (otherwise the answer stays
//! in memory and the next run asks again). The folder is made private and must be the user's own
//! (not a link, no one else may write in it) to be read or written: a flag elsewhere, a link, or
//! a file that is not exactly the mark is no flag, and the first send asks. A flag is written
//! through a new 0600 temporary file that follows no link (`O_EXCL`), then renamed over its name,
//! and only while the workspaces file still names its workspace, so a slakio still running after
//! a logout never writes the removed flag again. The demo has none. `slakio logout` removes them
//! ([`forget_team`], [`forget_all`]).

use slakio_auth::account::{self, valid_team};
use slakio_core::fsutil::{atomic_replace_private_nofollow, is_own_dir, own_private_dir, read_plain};
use slakio_tui::first_send::FirstSend;
use std::io;
use std::path::{Path, PathBuf};

/// The folder of the flags, in the state directory.
pub const DIR: &str = "first-send";
/// What a flag holds.
pub const MARK: &[u8] = b"accepted\n";
/// The most bytes a flag is read with.
pub const MAX_BYTES: u64 = 64;

/// Where the binary keeps the flags: none in the demo or without a state directory.
#[derive(Debug, Default)]
pub struct Files {
    dir: Option<PathBuf>,
    /// The workspaces file: a flag is written only while it names the flag's workspace.
    accounts: Option<PathBuf>,
}

impl Files {
    /// The flags in `<state>/first-send` of the workspaces the file at `accounts` names; `demo`:
    /// none.
    pub fn new(state: Option<&Path>, demo: bool, accounts: Option<&Path>) -> Self {
        Self { dir: state.filter(|_| !demo).map(|s| s.join(DIR)), accounts: accounts.map(Path::to_path_buf) }
    }

    /// The flag of team `team`, when its id may name one.
    pub fn path(&self, team: &str) -> Option<PathBuf> {
        self.dir.as_ref().filter(|_| valid_team(team)).map(|d| d.join(team))
    }

    /// Read the flags the app now wants and write those accepted since. The first failure is
    /// handed back; the others are tried all the same.
    pub fn keep(&self, first: &mut FirstSend) -> io::Result<()> {
        // Read only from a folder that is the user's own, as for writing.
        let own = self.dir.as_deref().is_some_and(is_own_dir);
        for ws in first.unread() {
            let flag = self.path(ws.as_str()).filter(|_| own).and_then(|p| read_plain(&p, MAX_BYTES).ok());
            first.read(&ws, flag.as_deref() == Some(MARK));
        }
        let accepted = first.take_accepted();
        if accepted.is_empty() {
            return Ok(());
        }
        // Read at each write: `slakio logout` (of one workspace or all, while this one runs)
        // takes the workspace off the file and removes its flag, which is then never written again.
        let signed_in = self.accounts.as_deref().and_then(|p| account::load(p).ok()).unwrap_or_default();
        let mut result = Ok(());
        for ws in accepted {
            if let Some(path) = self.path(ws.as_str()).filter(|_| signed_in.iter().any(|a| a.team == ws.as_str())) {
                let wrote = self.dir_ready().and_then(|()| atomic_replace_private_nofollow(&path, MARK));
                result = result.and(wrote);
            }
        }
        result
    }

    /// The folder, made private; only the user's own may be written in.
    fn dir_ready(&self) -> io::Result<()> {
        let Some(dir) = &self.dir else { return Ok(()) };
        if own_private_dir(dir)? {
            Ok(())
        } else {
            Err(io::Error::other("the first-send folder is not the user's own"))
        }
    }
}

/// Remove team `team`'s flag from state directory `state` (`slakio logout <workspace>`). None
/// there is no failure.
pub fn forget_team(state: &Path, team: &str) -> io::Result<()> {
    match Files::new(Some(state), false, None).path(team).map(std::fs::remove_file) {
        Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Remove every flag from state directory `state` (`slakio logout --all`). None there is no
/// failure.
pub fn forget_all(state: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(state.join(DIR)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
