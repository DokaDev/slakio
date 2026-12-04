//! The flags that the user said yes to `Enter` sending to Slack as them ([`FirstSend`]): one per
//! account in each workspace, `<state>/first-send/<team>.<user>`, holding the word `accepted` and
//! nothing else (no text, no name), named by the team and user ids only when [`valid_team`] and
//! [`UserId::plausible`] accept them (otherwise the answer stays in memory and the next run
//! asks again). The folder is made private and must be the user's own (not a link, no one else
//! may write in it) to be read or written: a flag elsewhere, a link, or a file that is not
//! exactly the mark is no flag, and the first send asks. A flag is written through a new 0600
//! temporary file that follows no link (`O_EXCL`), then renamed over its name, and only while
//! the workspaces file still names its workspace with that user, so a slakio still running after
//! a logout never writes the removed flag again. The demo has none. `slakio logout` removes them
//! ([`forget_team`], [`forget_all`]). A flag named by the team alone (`<team>`, before users
//! were named) is never read: who said yes is not known, so the first send asks once more.

use slakio_auth::account::{self, valid_team};
use slakio_core::fsutil::{atomic_replace_private_nofollow, is_own_dir, own_private_dir, read_plain};
use slakio_core::model::UserId;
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
    /// The workspaces file: a flag is written only while it names the flag's workspace and user.
    accounts: Option<PathBuf>,
}

impl Files {
    /// The flags in `<state>/first-send` of the workspaces the file at `accounts` names; `demo`:
    /// none.
    pub fn new(state: Option<&Path>, demo: bool, accounts: Option<&Path>) -> Self {
        Self { dir: state.filter(|_| !demo).map(|s| s.join(DIR)), accounts: accounts.map(Path::to_path_buf) }
    }

    /// The flag of user `user` in team `team`, when both ids may name one.
    pub fn path(&self, team: &str, user: &str) -> Option<PathBuf> {
        (self.dir.as_ref())
            .filter(|_| valid_team(team) && UserId::plausible(user))
            .map(|d| d.join(format!("{team}.{user}")))
    }

    /// Read the flags the app now wants and write those accepted since. The first failure is
    /// handed back; the others are tried all the same.
    pub fn keep(&self, first: &mut FirstSend) -> io::Result<()> {
        // Read only from a folder that is the user's own, as for writing.
        let own = self.dir.as_deref().is_some_and(is_own_dir);
        for (ws, user) in first.unread() {
            let path = self.path(ws.as_str(), user.as_str()).filter(|_| own);
            let flag = path.and_then(|p| read_plain(&p, MAX_BYTES).ok());
            first.read(&ws, &user, flag.as_deref() == Some(MARK));
        }
        let accepted = first.take_accepted();
        if accepted.is_empty() {
            return Ok(());
        }
        // Read at each write: `slakio logout` (of one workspace or all, while this one runs)
        // takes the workspace off the file and removes its flags, which are then never written
        // again; a sign-in as someone else names another user. An account without a user names
        // no flag, so it never matches one.
        let signed_in = self.accounts.as_deref().and_then(|p| account::load(p).ok()).unwrap_or_default();
        let mut result = Ok(());
        for (ws, user) in accepted {
            let listed = signed_in.iter().any(|a| a.team == ws.as_str() && a.user == user.as_str());
            if let Some(path) = self.path(ws.as_str(), user.as_str()).filter(|_| listed) {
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

/// Remove every flag of team `team` from state directory `state` (`slakio logout <workspace>`):
/// each user's (`<team>.<user>`) and the one named by the team alone, never another team's. None
/// there is no failure; the first failure is handed back, the others are tried all the same.
pub fn forget_team(state: &Path, team: &str) -> io::Result<()> {
    if !valid_team(team) {
        return Ok(());
    }
    let dir = state.join(DIR);
    let entries = match std::fs::read_dir(&dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    let mut result = Ok(());
    for entry in entries {
        let name = match entry {
            Ok(entry) => entry.file_name(),
            Err(e) => {
                result = result.and(Err(e));
                continue;
            }
        };
        let Some(name) = name.to_str() else { continue };
        // `T1.U1`, never `T10.U1`: the team's id ends at the dot.
        let user = name.strip_prefix(team).and_then(|rest| rest.strip_prefix('.'));
        if (name == team || user.is_some_and(UserId::plausible))
            && let Err(e) = std::fs::remove_file(dir.join(name))
            && e.kind() != io::ErrorKind::NotFound
        {
            result = result.and(Err(e));
        }
    }
    result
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
