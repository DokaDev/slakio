//! Messages deleted or changed since they were kept, and their text off the disk.
//!
//! A message deleted live loses every row kept of it (in its conversation, and in any thread of
//! it) and the text of the items saved of it; one changed live has its new text there. A page
//! kept later that lacks a message, or has another text for it, does the same for its span
//! ([`crate::messages`]).
//!
//! A row deleted is not a text gone: SQLite leaves the bytes in the file until something else is
//! written over them. So the writer has `secure_delete` on, which writes zeros over what is
//! deleted; and since the write-ahead log still holds the pages as they were, it is put into the
//! database and cut to nothing once a text went ([`Store::settle`]). A copy that a page left behind
//! as rows moved is looked for then ([`crate::residue`]), and the cache is written anew when there
//! is one. So it is once for a cache an earlier version wrote without `secure_delete`
//! ([`Store::scrub`]).

use crate::codec::int;
use crate::db::Store;
use crate::messages::{files, put_row, reactions, system, thumbs};
use crate::residue::Went;
use rusqlite::{Transaction, params};
use slakio_core::change::{Change, Placed};
use slakio_core::fault::Fault;
use slakio_core::model::{Message, System};
use std::time::Duration;

/// The rows of the message at `?3` of conversation `?2` in workspace `?1`: in the conversation,
/// and in any thread of it (`<conversation>:<thread>`, which sorts before `<conversation>;`), so
/// the key narrows the search to those places.
pub(crate) const ITS_ROWS: &str = "workspace = ?1 AND conversation >= ?2 AND conversation < ?2 || ';' AND ts = ?3
     AND (conversation = ?2 OR substr(conversation, 1, length(?2) + 1) = ?2 || ':')";

/// The key under which the cache keeps that nothing deleted before `secure_delete` was on is left
/// in it.
const SCRUBBED: &str = "scrubbed";

impl Store {
    /// `change` came for a message of `conversation` in workspace `ws`: the rows kept of it go, or
    /// have its new copy's words and files (its replies' count, its thread and its reactions stay
    /// as they are), and so do the items saved of it. The placeholder of a deleted message stays, and
    /// comes back where the message was when the deletion was told first ([`put_back`]).
    /// `true` when a text that was kept is no longer. The writer only.
    pub fn put_change(&mut self, (ws, conversation): (&str, &str), change: &Change<Message>) -> rusqlite::Result<bool> {
        if self.read_only() {
            return Ok(false);
        }
        let ts = int(change.ts().0)?;
        let placeholder = system(Some(&System::Deleted));
        let tx = self.conn.transaction()?;
        let old: Vec<(String, String)> = tx
            .prepare_cached(&format!("SELECT user, text FROM messages WHERE {ITS_ROWS}"))?
            .query_map(params![ws, conversation, ts], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut went = 0;
        let mut text = "";
        match change {
            Change::Gone(_) => {
                let sql = format!("DELETE FROM messages WHERE {ITS_ROWS} AND system <> ?4");
                went += tx.execute(&sql, params![ws, conversation, ts, placeholder])?;
            }
            Change::Copy(m) => {
                let sql = format!(
                    "UPDATE messages SET user = ?4, text = ?5, edited = ?6, files = ?7, thumbs = ?8, system = ?9
                     WHERE {ITS_ROWS} AND (system <> ?10 OR ?9 = ?10)
                         AND (text <> ?5 OR edited <> ?6 OR files <> ?7 OR thumbs <> ?8 OR system <> ?9)"
                );
                let new = m.text.unsanitized();
                let (kept, small, notice) = (files(&m.files), thumbs(&m.files), system(m.system.as_deref()));
                went += tx.execute(
                    &sql,
                    params![ws, conversation, ts, m.user.as_str(), new, m.edited, kept, small, notice, placeholder],
                )?;
                if m.placeholder() {
                    let sql = format!("UPDATE messages SET reactions = ?4, reaction_users = '' WHERE {ITS_ROWS}");
                    if tx.execute(&sql, params![ws, conversation, ts, reactions(&[])])? == 0 {
                        put_back(&tx, (ws, conversation), m)?;
                    }
                } else {
                    text = new;
                }
            }
        }
        went += tx.execute(
            "UPDATE saved SET text = ?4 WHERE workspace = ?1 AND conversation = ?2 AND ts = ?3 AND text <> ?4",
            params![ws, conversation, ts, text],
        )?;
        tx.commit()?;
        for (user, was) in old.iter().filter(|(_, was)| went > 0 && was != text) {
            self.went.add(user, was);
        }
        Ok(went > 0)
    }

    /// The texts that went leave the disk: the write-ahead log is put into the database and cut to
    /// nothing, and the cache written anew when a page has a copy of one left. `false` when
    /// another slakio was reading the cache just then: it is not waited for, and this is to be
    /// asked again. The writer only.
    pub fn settle(&mut self) -> rusqlite::Result<bool> {
        if self.read_only() {
            return Ok(true);
        }
        if !self.empty_log()? {
            return Ok(false);
        }
        let went = std::mem::take(&mut self.went);
        // One that cannot be looked through is taken to have a copy left.
        let left = |file| went.left_in(file).unwrap_or(true);
        if went.is_empty() || !self.file.as_ref().is_some_and(left) {
            return Ok(true);
        }
        if let Err(e) = self.conn.execute_batch("VACUUM") {
            // Looked for again the next time.
            self.went = went;
            return Err(e);
        }
        self.empty_log()
    }

    /// Put the write-ahead log into the database and cut it to nothing. `false`: someone reads.
    fn empty_log(&self) -> rusqlite::Result<bool> {
        self.conn.busy_timeout(Duration::ZERO)?;
        let busy = self.conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get::<_, i64>(0));
        self.conn.busy_timeout(crate::db::BUSY_WAIT)?;
        Ok(busy? == 0)
    }

    /// Write the cache anew, once in its life: what versions before `secure_delete` deleted may
    /// still be in the free space between its rows. `true` when it was done now. One that fails
    /// (a full disk) or is cut short leaves the cache as it was, to be tried in the next run. The
    /// writer only.
    pub fn scrub(&mut self) -> Result<bool, Fault> {
        if self.read_only() || self.meta(SCRUBBED)?.is_some() {
            return Ok(false);
        }
        self.conn.execute_batch("VACUUM").map_err(|e| crate::db::fault(&e))?;
        // Asked for before the cache was ever written anew, a copy left would have it done twice.
        self.went = Went::default();
        self.set_meta(SCRUBBED, "1")?;
        Ok(true)
    }
}

/// Keep placeholder `m`, of which no row is left, where its message was: in its conversation when an
/// older message is kept there, and in its own thread when all its replies are; never over a part
/// not kept, nor as the only message of a place.
fn put_back(tx: &Transaction<'_>, (ws, conversation): (&str, &str), m: &Message) -> rusqlite::Result<()> {
    let count = |place: &str, before: i64| -> rusqlite::Result<i64> {
        tx.query_row(
            "SELECT COUNT(*) FROM messages WHERE workspace = ?1 AND conversation = ?2 AND ts < ?3",
            params![ws, place, before],
            |r| r.get(0),
        )
    };
    if count(conversation, int(m.ts.0)?)? > 0 {
        put_row(tx, (ws, conversation), m)?;
    }
    let thread = format!("{conversation}:{}", m.ts);
    let kept = count(&thread, i64::MAX)?;
    if kept > 0 && m.thread.is_none_or(|t| kept >= i64::from(t.replies)) {
        put_row(tx, (ws, &thread), m)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
