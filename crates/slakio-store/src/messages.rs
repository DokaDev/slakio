//! The newest messages of each conversation opened: every page the backend answers is kept, and
//! a start draws a conversation's newest ones from here before its own page comes.
//!
//! A page is the truth for the span of time it covers: from its oldest message (or the start of
//! the conversation, when it is complete) to the time it was asked before (or now, for the
//! newest). What the cache held in that span and the page no longer has (deleted since) goes;
//! an edited message is replaced, and its old text leaves the disk ([`crate::changed`]). A
//! conversation's time of last use (`seen`) is what ages it out
//! ([`crate::prune`]).
//!
//! A reaction added or removed live changes the kept rows of its message in place
//! ([`Store::put_reaction`]), as it changes the screen's copy.
//!
//! A thread is kept the same way, as a place of its own named `<conversation>:<thread>` (its
//! own message's time, as Slack spells it; a Slack id has no `:`, so no conversation is named
//! so): its pages, its time of last use and the caps are its own.

use crate::changed::ITS_ROWS;
use crate::codec::{count, int, pack, uint, unpack};
use crate::db::Store;
use crate::snapshot::{put_user, user};
use rusqlite::{Row, Transaction, params};
use slakio_core::backend::Page;
use slakio_core::emoji_name::EmojiName;
use slakio_core::model::{
    ClientMsgId, File, FileId, Message, Reaction, System, Target, ThreadSummary, Ts, UserId, react,
};
use slakio_core::sanitize::Remote;

pub(crate) fn reactions(rs: &[Reaction]) -> String {
    let parts: Vec<String> = rs
        .iter()
        .flat_map(|r| [r.name.unsanitized().to_string(), r.count.to_string(), u8::from(r.mine).to_string()])
        .collect();
    pack(&parts)
}

fn unreactions(text: &str) -> rusqlite::Result<Vec<Reaction>> {
    let damaged = || rusqlite::Error::InvalidColumnName("damaged reactions".to_string());
    let parts = unpack(text).ok_or_else(damaged)?;
    if parts.len() % 3 != 0 {
        return Err(damaged());
    }
    parts
        .chunks(3)
        .map(|c| {
            let n: u32 = c[1].parse().map_err(|_| damaged())?;
            let mine = match c[2].as_str() {
                "0" => false,
                "1" => true,
                _ => return Err(damaged()),
            };
            Ok(Reaction { name: Remote::new(c[0].clone()), count: n, mine, users: Vec::new() })
        })
        .collect()
}

/// Who reacted: one part per reaction, its people's ids joined by ' ' ('' when none names anyone).
fn reaction_users(rs: &[Reaction]) -> String {
    if rs.iter().all(|r| r.users.is_empty()) {
        return String::new();
    }
    pack(&rs.iter().map(|r| r.users.iter().map(UserId::as_str).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>())
}

/// Give `rs` the people of `text` ([`reaction_users`]). Kept before they were (''), unreadable or
/// not one part per reaction: who reacted stays unknown, as it is optional (never damage).
fn with_users(rs: &mut [Reaction], text: &str) {
    let Some(parts) = unpack(text).filter(|p| p.len() == rs.len()) else { return };
    for (r, part) in rs.iter_mut().zip(parts) {
        r.users = UserId::reactors(part.split(' '));
    }
}

/// The files of a message: five parts each (id, name, kind, size or empty, address or empty).
pub(crate) fn files(fs: &[File]) -> String {
    let parts: Vec<String> = fs
        .iter()
        .flat_map(|f| {
            [
                f.id.as_str().to_string(),
                f.name.unsanitized().to_string(),
                f.kind.unsanitized().to_string(),
                f.size.map(|n| n.to_string()).unwrap_or_default(),
                f.download.clone().unwrap_or_default(),
            ]
        })
        .collect();
    pack(&parts)
}

/// The thumbnails of a message's files: one part each, in their order (empty for none).
pub(crate) fn thumbs(fs: &[File]) -> String {
    if fs.iter().all(|f| f.thumb.is_none()) {
        return String::new();
    }
    pack(&fs.iter().map(|f| f.thumb.clone().unwrap_or_default()).collect::<Vec<_>>())
}

/// The files of `text` with the thumbnails of `thumbs` (empty: none, as kept before they were).
fn unfiles(text: &str, thumbs: &str) -> rusqlite::Result<Vec<File>> {
    let damaged = || rusqlite::Error::InvalidColumnName("damaged files".to_string());
    let parts = unpack(text).ok_or_else(damaged)?;
    if parts.len() % 5 != 0 {
        return Err(damaged());
    }
    let thumbs = if thumbs.is_empty() { Vec::new() } else { unpack(thumbs).ok_or_else(damaged)? };
    if !thumbs.is_empty() && thumbs.len() != parts.len() / 5 {
        return Err(damaged());
    }
    parts
        .chunks(5)
        .enumerate()
        .map(|(i, c)| {
            let size = if c[3].is_empty() { None } else { Some(c[3].parse().map_err(|_| damaged())?) };
            Ok(File {
                id: FileId::new(c[0].clone()),
                name: Remote::new(c[1].clone()),
                kind: Remote::new(c[2].clone()),
                size,
                download: Some(c[4].clone()).filter(|d| !d.is_empty()),
                // Kept as it came; checked again, as a backend's would be.
                thumb: thumbs.get(i).and_then(|t| slakio_core::images::thumb_address(t)),
            })
        })
        .collect()
}

/// What a message tells as Slack's notice: its kind's code, then the texts it carries; empty
/// for a message someone wrote.
pub(crate) fn system(s: Option<&System>) -> String {
    let parts: Vec<&str> = match s {
        None => return String::new(),
        Some(System::Joined) => vec!["join"],
        Some(System::Left) => vec!["leave"],
        Some(System::Topic(t)) => vec!["topic", t.unsanitized()],
        Some(System::Purpose(t)) => vec!["purpose", t.unsanitized()],
        Some(System::Renamed { old, new }) => vec!["name", old.unsanitized(), new.unsanitized()],
        Some(System::Archived) => vec!["archive"],
        Some(System::Unarchived) => vec!["unarchive"],
        Some(System::Pinned) => vec!["pin"],
        Some(System::Unpinned) => vec!["unpin"],
        Some(System::AppAdded) => vec!["app_add"],
        Some(System::AppRemoved) => vec!["app_remove"],
        Some(System::MadePrivate) => vec!["private"],
        Some(System::MadePublic) => vec!["public"],
        Some(System::Deleted) => vec!["deleted"],
    };
    pack(&parts)
}

/// The notice `text` keeps ([`system`]); one whose kind a newer version wrote, or that cannot be
/// read, is none: the message shows as written, as before notices were kept.
fn unsystem(text: &str) -> Option<System> {
    let parts = unpack(text)?;
    let text = |i: usize| Remote::new(parts.get(i).cloned().unwrap_or_default());
    Some(match (parts.first()?.as_str(), parts.len()) {
        ("join", 1) => System::Joined,
        ("leave", 1) => System::Left,
        ("topic", 2) => System::Topic(text(1)),
        ("purpose", 2) => System::Purpose(text(1)),
        ("name", 3) => System::Renamed { old: text(1), new: text(2) },
        ("archive", 1) => System::Archived,
        ("unarchive", 1) => System::Unarchived,
        ("pin", 1) => System::Pinned,
        ("unpin", 1) => System::Unpinned,
        ("app_add", 1) => System::AppAdded,
        ("app_remove", 1) => System::AppRemoved,
        ("private", 1) => System::MadePrivate,
        ("public", 1) => System::MadePublic,
        ("deleted", 1) => System::Deleted,
        _ => return None,
    })
}

fn message(r: &Row<'_>) -> rusqlite::Result<Message> {
    let thread = match (r.get::<_, Option<i64>>("replies")?, r.get::<_, Option<i64>>("last_reply")?) {
        (Some(n), Some(last)) => Some(ThreadSummary { replies: count(n)?, last_reply: Ts(uint(last)?) }),
        _ => None,
    };
    let mut reactions = unreactions(&r.get::<_, String>("reactions")?)?;
    with_users(&mut reactions, &r.get::<_, String>("reaction_users")?);
    Ok(Message {
        ts: Ts(uint(r.get("ts")?)?),
        user: UserId::new(r.get::<_, String>("user")?),
        text: Remote::new(r.get::<_, String>("text")?),
        thread,
        reactions,
        edited: r.get("edited")?,
        emoji_pictures: Vec::new(),
        system: unsystem(&r.get::<_, String>("system")?).map(Box::new),
        // Kept before ids were (NULL), or not one: none.
        client_msg_id: r.get::<_, Option<String>>("client_msg_id")?.as_deref().and_then(ClientMsgId::parse),
        // Kept before threads were (NULL): none.
        parent: r.get::<_, Option<i64>>("parent")?.map(uint).transpose()?.map(Ts),
        files: unfiles(&r.get::<_, String>("files")?, &r.get::<_, String>("thumbs")?)?,
    })
}

/// Where the messages of `target` are kept: its workspace, and its conversation or the place
/// of its thread.
pub(crate) fn place(target: &Target) -> (&str, String) {
    match target {
        Target::Conversation { workspace, conversation } => (workspace.as_str(), conversation.as_str().to_string()),
        Target::Thread { workspace, conversation, thread } => (workspace.as_str(), format!("{conversation}:{thread}")),
    }
}

/// Keep `m` in `place` (a conversation, or a thread) of workspace `ws`, over the copy there.
pub(crate) fn put_row(tx: &Transaction<'_>, (ws, place): (&str, &str), m: &Message) -> rusqlite::Result<usize> {
    tx.execute(
        "INSERT OR REPLACE INTO messages (workspace, conversation, ts, user, text, replies, last_reply, reactions, edited,
             files, thumbs, system, reaction_users, client_msg_id, parent)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            ws,
            place,
            int(m.ts.0)?,
            m.user.as_str(),
            m.text.unsanitized(),
            m.thread.map(|t| t.replies),
            m.thread.map(|t| int(t.last_reply.0)).transpose()?,
            reactions(&m.reactions),
            m.edited,
            files(&m.files),
            thumbs(&m.files),
            system(m.system.as_deref()),
            reaction_users(&m.reactions),
            m.client_msg_id.as_ref().map(ClientMsgId::as_str),
            m.parent.map(|t| int(t.0)).transpose()?
        ],
    )
}

impl Store {
    /// Keep `page`, the answer to a request for the messages of its target older than `before`
    /// (the newest: `None`), seen at `now` (seconds since the Unix epoch). `true` when a text that
    /// was kept is no longer: a message the page lacks, or has another text for. The writer only.
    pub fn put_page(&mut self, page: &Page, before: Option<Ts>, now: u64) -> rusqlite::Result<bool> {
        let (ws, conv) = place(&page.target);
        if self.read_only() {
            return Ok(false);
        }
        let tx = self.conn.transaction()?;
        let mut went: Vec<(String, String)> = Vec::new();
        let from = if page.complete { Some(0) } else { page.messages.iter().map(|m| m.ts.0).min() };
        if let Some(from) = from {
            let span = params![ws, conv, int(from)?, before.map_or(Ok(i64::MAX), |b| int(b.0))?];
            const SPAN: &str = "FROM messages WHERE workspace = ?1 AND conversation = ?2 AND ts >= ?3 AND ts < ?4";
            let mut st = tx.prepare(&format!("SELECT ts, user, text {SPAN}"))?;
            let mut rows = st.query(span)?;
            while let Some(r) = rows.next()? {
                let (ts, text) = (Ts(uint(r.get(0)?)?), r.get_ref(2)?.as_str()?);
                if !page.messages.iter().any(|m| m.ts == ts && m.text.unsanitized() == text) {
                    went.push((r.get(1)?, text.to_string()));
                }
            }
            drop(rows);
            tx.execute(&format!("DELETE {SPAN}"), span)?;
        }
        for m in &page.messages {
            put_row(&tx, (ws, &conv), m)?;
        }
        // Only the target's workspace's people: a page never writes another workspace's part.
        for u in page.users.iter().filter(|u| u.workspace.as_str() == ws) {
            put_user(&tx, u, None, now)?;
        }
        tx.execute(
            "INSERT INTO seen (workspace, conversation, at) VALUES (?1, ?2, ?3)
             ON CONFLICT (workspace, conversation) DO UPDATE SET at = MAX(at, ?3)",
            params![ws, conv, int(now)?],
        )?;
        tx.commit()?;
        for (user, text) in &went {
            self.went.add(user, text);
        }
        Ok(!went.is_empty())
    }

    /// `user` (the user themself when `me`) added (`added`) or removed reaction `name` on the
    /// message at `ts` of `conversation` in workspace `ws`: each row kept of it (in the
    /// conversation, and in any thread of it) changes as the screen's copy does
    /// ([`slakio_core::model::react`]); a message not kept is left. The writer only.
    pub fn put_reaction(
        &mut self,
        (ws, conversation): (&str, &str),
        ts: Ts,
        name: &EmojiName,
        (user, me): (&UserId, bool),
        added: bool,
    ) -> rusqlite::Result<()> {
        if self.read_only() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        let rows: Vec<(String, String, String)> = tx
            .prepare(&format!("SELECT conversation, reactions, reaction_users FROM messages WHERE {ITS_ROWS}"))?
            .query_map(params![ws, conversation, int(ts.0)?], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        for (place, kept, users) in rows {
            let mut rs = unreactions(&kept)?;
            with_users(&mut rs, &users);
            let new = |count, mine, users| Reaction { name: Remote::new(name.as_str()), count, mine, users };
            if react(&mut rs, name, (user, me), added, new) {
                tx.execute(
                    "UPDATE messages SET reactions = ?4, reaction_users = ?5
                     WHERE workspace = ?1 AND conversation = ?2 AND ts = ?3",
                    params![ws, place, int(ts.0)?, reactions(&rs), reaction_users(&rs)],
                )?;
            }
        }
        tx.commit()
    }

    /// The newest `limit` messages kept for `target` (oldest first), with the people they name
    /// whom the cache knows; `None` when it keeps none. Never `complete`: the backend's own page
    /// says whether older ones exist.
    pub fn newest_page(&self, target: &Target, limit: u32) -> rusqlite::Result<Option<Page>> {
        let (ws, conv) = place(target);
        // One read transaction: the messages and their people as one commit left them.
        let tx = self.conn.unchecked_transaction()?;
        let mut messages: Vec<Message> = tx
            .prepare("SELECT * FROM messages WHERE workspace = ?1 AND conversation = ?2 ORDER BY ts DESC LIMIT ?3")?
            .query_map(params![ws, conv, limit], message)?
            .collect::<Result<_, _>>()?;
        if messages.is_empty() {
            return Ok(None);
        }
        messages.reverse();
        let mut users = tx
            .prepare(
                "SELECT * FROM users WHERE workspace = ?1 AND id IN
                     (SELECT DISTINCT user FROM messages WHERE workspace = ?1 AND conversation = ?2) ORDER BY id",
            )?
            .query_map(params![ws, conv], user)?
            .collect::<Result<Vec<_>, _>>()?;
        tx.commit()?;
        users.retain(|u| messages.iter().any(|m| m.user == u.id));
        Ok(Some(Page { target: target.clone(), messages, complete: false, users, cut: false, cached_before: None }))
    }
}

#[cfg(test)]
mod tests;
