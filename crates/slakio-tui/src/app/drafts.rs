//! What is being written to each conversation and thread: one composer per [`Target`], shared
//! by the panes that show it and kept when they close, so a draft is there again when its
//! target is opened again (for as long as the app runs). A draft with text is never dropped.
//! A draft that took the text of a message sent whose arrival is not known remembers each one
//! it took (sending it asks first, also once one turned out sent: Slack has it then), and that
//! it took one Slack did not show (asked always: that is only what a read showed), until it is
//! sent. Its `Debug`
//! print says how many drafts there are, never what they hold or where they go.

use super::composer::Composer;
use slakio_core::model::{ClientMsgId, Target};
use std::collections::HashMap;
use std::fmt;

#[derive(Clone, Default)]
pub struct DraftStore {
    drafts: HashMap<Target, Composer>,
    /// What each draft took back from messages sent before.
    sources: HashMap<Target, Taken>,
}

/// What a draft took back from messages sent before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Taken {
    /// The messages not known to have arrived whose text it took, by the id each was sent with.
    pub unknown: Vec<ClientMsgId>,
    /// It took the text of a message Slack did not show (its row is gone).
    pub absent: bool,
}

impl fmt::Debug for DraftStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DraftStore").field("drafts", &self.drafts.len()).finish()
    }
}

impl DraftStore {
    pub fn get(&self, target: &Target) -> Option<&Composer> {
        self.drafts.get(target)
    }

    /// The draft of `target`, empty if it had none.
    pub fn entry(&mut self, target: &Target) -> &mut Composer {
        self.drafts.entry(target.clone()).or_default()
    }

    /// Take the text of `target`'s draft to send it: the draft is empty, and no longer holds the
    /// text of a message sent.
    pub fn take(&mut self, target: &Target) -> String {
        self.sources.remove(target);
        self.entry(target).take()
    }

    /// `target`'s draft took the text of message `client`, sent before and not known to have
    /// arrived (kept with any it took before).
    pub fn took_from(&mut self, target: &Target, client: ClientMsgId) {
        let taken = self.sources.entry(target.clone()).or_default();
        if !taken.unknown.contains(&client) {
            taken.unknown.push(client);
        }
    }

    /// `target`'s draft took the text of a message sent before that Slack did not show.
    pub fn took_absent(&mut self, target: &Target) {
        self.sources.entry(target.clone()).or_default().absent = true;
    }

    /// What `target`'s draft took back from messages sent before.
    pub fn taken(&self, target: &Target) -> Taken {
        self.sources.get(target).cloned().unwrap_or_default()
    }

    /// Keep only the drafts `keep` says yes to.
    pub fn retain(&mut self, mut keep: impl FnMut(&Target, &Composer) -> bool) {
        self.drafts.retain(|t, c| keep(t, c));
        self.sources.retain(|t, _| self.drafts.contains_key(t));
    }

    /// Any draft holds text that was not sent.
    pub fn unsent(&self) -> bool {
        self.drafts.values().any(|c| !c.text().trim().is_empty())
    }
}
