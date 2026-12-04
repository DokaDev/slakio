//! Whether the user said yes, in each workspace, to `Enter` sending to Slack as them: the first
//! message a user sends in a workspace asks first, once; the answer is kept only once it is yes,
//! and only for that user there (another account signed in to the same workspace is asked once
//! too). The app holds what it knows and who is signed in to each workspace; the binary reads
//! the flag of each workspace and user when the app wants it ([`FirstSend::unread`]) and writes
//! those accepted since ([`FirstSend::take_accepted`]). A flag not read yet, or that could not
//! be read, counts as not accepted: the question is asked. The demo asks nothing (nothing
//! reaches Slack), so it never wants a flag.

use slakio_core::model::{UserId, WorkspaceId};
use std::collections::HashMap;

#[derive(Default)]
pub struct FirstSend {
    /// Who is signed in to each workspace, as its boot (or a sign-in again) said.
    users: HashMap<WorkspaceId, UserId>,
    /// What is known of each user in each workspace: `true` once accepted (their flag read, or
    /// the question answered yes).
    known: HashMap<(WorkspaceId, UserId), bool>,
    /// The workspaces and users whose flag is to be read.
    unread: Vec<(WorkspaceId, UserId)>,
    /// The workspaces and users accepted since the flags were last written.
    accepted: Vec<(WorkspaceId, UserId)>,
}

impl std::fmt::Debug for FirstSend {
    /// Counts only: workspace and user ids stay out of any debug print.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FirstSend")
            .field("users", &self.users.len())
            .field("known", &self.known.len())
            .field("unread", &self.unread.len())
            .field("accepted", &self.accepted.len())
            .finish()
    }
}

impl FirstSend {
    /// `user` is signed in to workspace `ws` (it booted, or was signed in to again): from now
    /// its first send asks as theirs, and their flag is to be read unless what it says is known
    /// already. Another user's yes there no longer counts (it stays theirs).
    pub fn want(&mut self, ws: &WorkspaceId, user: &UserId) {
        self.users.insert(ws.clone(), user.clone());
        let key = (ws.clone(), user.clone());
        if !self.known.contains_key(&key) && !self.unread.contains(&key) {
            self.unread.push(key);
        }
    }

    /// The workspaces and users whose flag is to be read.
    pub fn unread(&self) -> Vec<(WorkspaceId, UserId)> {
        self.unread.clone()
    }

    /// The flag of `user` in `ws` was read: `accepted` when it says so. A yes given meanwhile
    /// stays.
    pub fn read(&mut self, ws: &WorkspaceId, user: &UserId, accepted: bool) {
        let key = (ws.clone(), user.clone());
        self.unread.retain(|k| *k != key);
        *self.known.entry(key).or_default() |= accepted;
    }

    /// The user signed in to `ws` said yes there, now or in an earlier run: its first send asks
    /// no more.
    pub fn accepted(&self, ws: &WorkspaceId) -> bool {
        self.known.get(&self.signed_in(ws)).copied().unwrap_or_default()
    }

    /// The user signed in to `ws` said yes: known from now, and their flag to be written.
    pub fn accept(&mut self, ws: &WorkspaceId) {
        let key = self.signed_in(ws);
        self.unread.retain(|k| *k != key);
        self.known.insert(key.clone(), true);
        if !self.accepted.contains(&key) {
            self.accepted.push(key);
        }
    }

    /// The workspaces and users accepted since the last call, for their flags to be written.
    pub fn take_accepted(&mut self) -> Vec<(WorkspaceId, UserId)> {
        std::mem::take(&mut self.accepted)
    }

    /// `ws` and the user signed in to it. Before a boot said who that is, an empty id: a yes
    /// given then is held in memory alone (an empty id names no flag), and counts no more once
    /// the user is known.
    fn signed_in(&self, ws: &WorkspaceId) -> (WorkspaceId, UserId) {
        (ws.clone(), self.users.get(ws).cloned().unwrap_or_else(|| UserId::new("")))
    }
}

#[cfg(test)]
mod tests;
