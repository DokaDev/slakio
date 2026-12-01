//! The emoji the user reacts with most, per workspace ("Frequently used"): kept on this machine
//! only, in one small file per workspace in the state directory, `emoji-use/<team>.tsv`.
//!
//! * **Learning**: each reaction the user adds from slakio adds [`SENT`] once Slack applied it
//!   (one it refused adds nothing); each reaction of the user's own seen on a message read this
//!   run adds [`SEEN`], at most once per message and emoji (the last [`SEEN_MAX`] are remembered). Scores halve every [`HALF_LIFE`] seconds, counted when they are read. Removing a
//!   reaction lowers nothing.
//! * **Order** ([`EmojiUse::top`]): by decayed score, ties by the latest use; a name the caller
//!   rejects (a custom emoji the workspace no longer has) is skipped. Fewer than asked are
//!   topped up from [`DEFAULTS`].
//! * **File**: at most [`MAX`] names (the lowest decayed score goes first), and nothing else: no
//!   message or conversation. One line per name, `name<TAB>score<TAB>unix seconds of last use`.
//!   The binary reads and writes the files (its `emoji_files` module): named by the team id
//!   only when `slakio_auth::account::valid_team` accepts it (otherwise the list stays in
//!   memory), in a folder made private, written through a new 0600 temporary file that follows
//!   no link, then renamed over it; never in the demo. A file that cannot be read is an empty
//!   list, written again at the next change.
//!
//! The app holds an [`EmojiUse`] and does no I/O; the binary's loop reads a workspace's file
//! the first time the app touches that workspace and writes what changed.

use slakio_core::emoji_name::EmojiName;
use slakio_core::model::{Ts, WorkspaceId};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// The most names kept per workspace.
pub const MAX: usize = 50;
/// What a reaction sent from slakio adds.
pub const SENT: f32 = 1.0;
/// What a reaction of the user's own, seen on a message read, adds.
pub const SEEN: f32 = 0.25;
/// Seconds in which a score halves (14 days).
pub const HALF_LIFE: u64 = 14 * 24 * 60 * 60;
/// The names a short list is topped up from, in this order.
pub const DEFAULTS: [&str; 8] = ["eyes", "white_check_mark", "pray", "+1", "joy", "tada", "heart", "raised_hands"];
/// The most reactions remembered as counted already ([`EmojiUse::seen_mine`]): past it the
/// oldest is forgotten (seen again, it counts once more).
pub const SEEN_MAX: usize = 10_000;
/// The first line of a file.
const HEADER: &str = "# slakio emoji use: name, score, last use (unix seconds)";

/// One name's score as of its last use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub score: f32,
    /// Unix seconds.
    pub last: u64,
}

impl Entry {
    /// The score at `now` (unix seconds): halved every [`HALF_LIFE`].
    pub fn decayed(self, now: u64) -> f32 {
        let age = now.saturating_sub(self.last) as f64;
        (f64::from(self.score) * 0.5f64.powf(age / HALF_LIFE as f64)) as f32
    }
}

/// One workspace's list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frecency {
    entries: BTreeMap<String, Entry>,
}

impl Frecency {
    /// `weight` more for `name` at `now`; the lowest scores go past [`MAX`].
    pub fn add(&mut self, name: &str, weight: f32, now: u64) {
        let e = self.entries.entry(name.to_string()).or_insert(Entry { score: 0.0, last: now });
        let at = now.max(e.last);
        *e = Entry { score: e.decayed(at) + weight, last: at };
        self.cap(now);
    }

    /// The names in order at `now` (decayed score, then the latest use), best first.
    pub fn ranked(&self, now: u64) -> Vec<&str> {
        let mut all: Vec<(&String, f32, u64)> = self.entries.iter().map(|(n, e)| (n, e.decayed(now), e.last)).collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.2.cmp(&a.2)).then(a.0.cmp(b.0)));
        all.into_iter().map(|(n, _, _)| n.as_str()).collect()
    }

    pub fn get(&self, name: &str) -> Option<Entry> {
        self.entries.get(name).copied()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Keep the [`MAX`] best at `now`.
    fn cap(&mut self, now: u64) {
        if self.entries.len() <= MAX {
            return;
        }
        let gone: Vec<String> = self.ranked(now)[MAX..].iter().map(|n| (*n).to_string()).collect();
        for n in gone {
            self.entries.remove(&n);
        }
    }

    /// `other` added in (what was learnt before the file was read, and the file).
    fn merge(&mut self, other: &Frecency) {
        for (name, e) in &other.entries {
            match self.entries.get_mut(name) {
                Some(mine) => {
                    let at = mine.last.max(e.last);
                    *mine = Entry { score: mine.decayed(at) + e.decayed(at), last: at };
                }
                None => {
                    self.entries.insert(name.clone(), *e);
                }
            }
        }
        let latest = self.entries.values().map(|e| e.last).max().unwrap_or(0);
        self.cap(latest);
    }

    /// The file's text.
    pub fn render(&self) -> String {
        let mut out = format!("{HEADER}\n");
        for (name, e) in &self.entries {
            out.push_str(&format!("{name}\t{}\t{}\n", e.score, e.last));
        }
        out
    }

    /// A file's text: a line that is not a checked name, a finite score at least 0 and a time
    /// is skipped; at most [`MAX`] kept.
    pub fn parse(text: &str) -> Self {
        let mut f = Frecency::default();
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let mut parts = line.split('\t');
            let (Some(name), Some(score), Some(last), None) = (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let Some(name) = EmojiName::parse(name).filter(|n| n.as_str() == name) else { continue };
            let (Ok(score), Ok(last)) = (score.parse::<f32>(), last.parse::<u64>()) else { continue };
            if score.is_finite() && score >= 0.0 {
                f.entries.insert(name.as_str().to_string(), Entry { score, last });
            }
        }
        let latest = f.entries.values().map(|e| e.last).max().unwrap_or(0);
        f.cap(latest);
        f
    }
}

/// A workspace's list as the app holds it.
#[derive(Debug, Default)]
struct Held {
    list: Frecency,
    /// Its file was read (or there is none to read).
    read: bool,
    /// Changed since it was last written.
    changed: bool,
}

/// Every workspace's list, and the reactions already counted as seen this run.
#[derive(Debug, Default)]
pub struct EmojiUse {
    held: HashMap<WorkspaceId, Held>,
    /// At most [`SEEN_MAX`], and in the order counted, oldest first.
    seen: HashSet<(WorkspaceId, Ts, String)>,
    seen_order: VecDeque<(WorkspaceId, Ts, String)>,
}

impl EmojiUse {
    /// The user sent the reaction `name` in workspace `ws` at `now` (unix seconds).
    pub fn sent(&mut self, ws: &WorkspaceId, name: &EmojiName, now: u64) {
        self.add(ws, name.as_str(), SENT, now);
    }

    /// The user's own reaction `name` is on the message at `ts` of workspace `ws`, read at `now`:
    /// counted once per message and emoji this run (of the last [`SEEN_MAX`] counted).
    pub fn seen_mine(&mut self, ws: &WorkspaceId, ts: Ts, name: &EmojiName, now: u64) {
        let key = (ws.clone(), ts, name.as_str().to_string());
        if !self.seen.insert(key.clone()) {
            return;
        }
        self.seen_order.push_back(key);
        if self.seen_order.len() > SEEN_MAX
            && let Some(oldest) = self.seen_order.pop_front()
        {
            self.seen.remove(&oldest);
        }
        self.add(ws, name.as_str(), SEEN, now);
    }

    fn add(&mut self, ws: &WorkspaceId, name: &str, weight: f32, now: u64) {
        let held = self.held.entry(ws.clone()).or_default();
        held.list.add(name, weight, now);
        held.changed = true;
    }

    /// Workspace `ws`'s list will be needed: its file is read at the loop's next turn.
    pub fn want(&mut self, ws: &WorkspaceId) {
        self.held.entry(ws.clone()).or_default();
    }

    /// The `n` names to offer for workspace `ws` at `now`: its best ones that `keep` accepts,
    /// then [`DEFAULTS`], each once.
    pub fn top(&self, ws: &WorkspaceId, n: usize, now: u64, keep: impl Fn(&str) -> bool) -> Vec<String> {
        let ranked = self.held.get(ws).map(|h| h.list.ranked(now)).unwrap_or_default();
        let mut out: Vec<String> = Vec::with_capacity(n);
        for name in ranked.into_iter().filter(|n| keep(n)).chain(DEFAULTS) {
            if out.len() == n {
                break;
            }
            if !out.iter().any(|o| o == name) {
                out.push(name.to_string());
            }
        }
        out
    }

    /// Workspace `ws`'s list, if anything was learnt or read for it.
    pub fn list(&self, ws: &WorkspaceId) -> Option<&Frecency> {
        self.held.get(ws).map(|h| &h.list)
    }

    /// The workspaces whose file is still to be read.
    pub fn unread(&self) -> Vec<WorkspaceId> {
        self.held.iter().filter(|(_, h)| !h.read).map(|(ws, _)| ws.clone()).collect()
    }

    /// Workspace `ws`'s file holds `file` (empty: none, or one that could not be read): added to
    /// what was learnt before, a last use after `now` (unix seconds) read as `now`, so it decays.
    /// It changed when either had anything.
    pub fn read(&mut self, ws: &WorkspaceId, file: &Frecency, now: u64) {
        let held = self.held.entry(ws.clone()).or_default();
        held.read = true;
        if !file.is_empty() {
            let mut file = file.clone();
            for e in file.entries.values_mut() {
                e.last = e.last.min(now);
            }
            held.list.merge(&file);
        }
    }

    /// The text of each read list that changed since it was written, marked written.
    pub fn take_changed(&mut self) -> Vec<(WorkspaceId, String)> {
        let mut out = Vec::new();
        for (ws, held) in &mut self.held {
            if held.read && held.changed {
                held.changed = false;
                out.push((ws.clone(), held.list.render()));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
