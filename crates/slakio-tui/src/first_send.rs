//! Whether the user said yes, in each workspace, to `Enter` sending to Slack as them: the first
//! message sent in a workspace asks first, once; the answer is kept only once it is yes. The app
//! holds what it knows; the binary reads each workspace's flag when the app wants it
//! ([`FirstSend::unread`]) and writes those accepted since ([`FirstSend::take_accepted`]). A flag
//! not read yet, or that could not be read, counts as not accepted: the question is asked. The
//! demo asks nothing (nothing reaches Slack), so it never wants a flag.

use slakio_core::model::WorkspaceId;
use std::collections::HashMap;

#[derive(Debug, Default)]
pub struct FirstSend {
    /// What is known of each workspace: `true` once accepted (its flag read, or the question
    /// answered yes).
    known: HashMap<WorkspaceId, bool>,
    /// The workspaces whose flag is to be read.
    unread: Vec<WorkspaceId>,
    /// The workspaces accepted since the flags were last written.
    accepted: Vec<WorkspaceId>,
}

impl FirstSend {
    /// Workspace `ws` booted: its flag is to be read, unless what it says is known already.
    pub fn want(&mut self, ws: &WorkspaceId) {
        if !self.known.contains_key(ws) && !self.unread.contains(ws) {
            self.unread.push(ws.clone());
        }
    }

    /// The workspaces whose flag is to be read.
    pub fn unread(&self) -> Vec<WorkspaceId> {
        self.unread.clone()
    }

    /// The flag of `ws` was read: `accepted` when it says so. A yes given meanwhile stays.
    pub fn read(&mut self, ws: &WorkspaceId, accepted: bool) {
        self.unread.retain(|w| w != ws);
        *self.known.entry(ws.clone()).or_default() |= accepted;
    }

    /// The user said yes in `ws`, now or in an earlier run: its first send asks no more.
    pub fn accepted(&self, ws: &WorkspaceId) -> bool {
        self.known.get(ws).copied().unwrap_or_default()
    }

    /// The user said yes in `ws`: known from now, and its flag to be written.
    pub fn accept(&mut self, ws: &WorkspaceId) {
        self.unread.retain(|w| w != ws);
        self.known.insert(ws.clone(), true);
        if !self.accepted.contains(ws) {
            self.accepted.push(ws.clone());
        }
    }

    /// The workspaces accepted since the last call, for their flags to be written.
    pub fn take_accepted(&mut self) -> Vec<WorkspaceId> {
        std::mem::take(&mut self.accepted)
    }

    /// Workspace `ws` is signed in to as someone else: whatever its flag says, the first send
    /// asks again (and a yes not written yet is not).
    pub fn forget(&mut self, ws: &WorkspaceId) {
        self.unread.retain(|w| w != ws);
        self.accepted.retain(|w| w != ws);
        self.known.insert(ws.clone(), false);
    }
}

#[cfg(test)]
mod tests;
