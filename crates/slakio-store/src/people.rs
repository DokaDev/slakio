//! The people kept from earlier runs, beyond those of the last boot: the authors pages brought,
//! and those a lookup or a live message named, so that a message can mention them after a start
//! too. Each goes once Slack has not named them for [`Caps::max_days`]
//! ([`crate::prune`]), and with the rest of the workspace at a sign-out.

use crate::codec::int;
use crate::db::Store;
use crate::prune::Caps;
use crate::snapshot::{put_user, user};
use rusqlite::params;
use slakio_core::model::{User, WorkspaceId};

/// The most people read at once, those named last first.
pub const PEOPLE_MAX: u32 = 5_000;

impl Store {
    /// Keep `users`, named by Slack at `now` (seconds since the Unix epoch) apart from a page:
    /// those who reacted to a message or are mentioned in one, a live message's author. An author
    /// made of a bot's posting name (`<bot>~<hash>`) is no one to keep without their message (the
    /// writer only).
    pub fn put_named(&mut self, users: &[User], now: u64) -> rusqlite::Result<()> {
        if self.read_only() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        for u in users.iter().filter(|u| !u.id.as_str().contains('~')) {
            put_user(&tx, u, None, now)?;
        }
        tx.commit()
    }

    /// The people of workspace `ws` the last boot does not list, the one named last first, at most
    /// [`PEOPLE_MAX`]; no one whom Slack has not named for as long as `caps` keeps them at `now`,
    /// whether or not a prune has been. Those it lists whose account is known to be deactivated
    /// come too: a boot may not say so again. Their photos are left out.
    pub fn people(&self, ws: &WorkspaceId, caps: Caps, now: u64) -> rusqlite::Result<Vec<User>> {
        let mut st = self.conn.prepare(
            "SELECT * FROM users WHERE workspace = ?1 AND instr(id, '~') = 0
                 AND (ord IS NULL AND seen_at >= ?2 OR deactivated)
             ORDER BY seen_at DESC, id LIMIT ?3",
        )?;
        let people = st.query_map(params![ws.as_str(), caps.oldest(now)?, int(u64::from(PEOPLE_MAX))?], user)?;
        people.map(|u| Ok(User { avatar: None, avatar_guessed: false, ..u? })).collect()
    }
}

#[cfg(test)]
mod tests;
