//! What is being written to each conversation and thread: one composer per [`Target`], shared
//! by the panes that show it and kept when they close, so a draft is there again when its
//! target is opened again (for as long as the app runs). A draft with text is never dropped.
//!
//! A draft that took back the text of a message Slack may have already (one sent whose arrival
//! is not known, or one Slack did not show) is marked: it remembers which, and its own whole
//! text right after it took the last of them. Sending it asks first when it sends as that text,
//! trimmed as sent, decided at the `Enter` ([`DraftStore::taken`]): changed, it is a message of
//! its own; changed back (a letter typed and deleted), it asks again. One whose message turned
//! out sent since still asks (Slack has it then). The mark goes only with the text sent
//! ([`DraftStore::take`]) or with the draft; a later Edit of such a message marks it anew, with
//! what it holds then. Its `Debug` print says how many drafts there are, never what they hold or
//! where they go.

use super::composer::Composer;
use slakio_core::model::{ClientMsgId, Target};
use slakio_core::outgoing::Typed;
use std::collections::HashMap;
use std::fmt;

#[derive(Clone, Default)]
pub struct DraftStore {
    drafts: HashMap<Target, Composer>,
    /// The drafts that took back text Slack may have, and the text each held right after.
    marks: HashMap<Target, Mark>,
}

/// What a draft took back from messages sent before that Slack may have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Taken {
    /// The messages not known to have arrived whose text it took, by the id each was sent with.
    pub unknown: Vec<ClientMsgId>,
    /// It took the text of a message Slack did not show (its row is gone).
    pub absent: bool,
}

impl Taken {
    /// Nothing taken back.
    pub fn is_empty(&self) -> bool {
        self.unknown.is_empty() && !self.absent
    }
}

/// What a draft took back, and its whole text right after it did.
#[derive(Clone)]
struct Mark {
    taken: Taken,
    text: Typed,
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
        self.marks.remove(target);
        self.entry(target).take()
    }

    /// `target`'s draft took back text of messages sent before that Slack may have: `taken` (with
    /// what it took before, while that still held) is remembered with the draft's whole text now,
    /// in place of the mark before. Nothing taken: the mark before (if any) stays.
    pub fn took(&mut self, target: &Target, taken: Taken) {
        if taken.is_empty() {
            return;
        }
        let text = Typed::new(self.entry(target).text());
        self.marks.insert(target.clone(), Mark { taken, text });
    }

    /// What `target`'s draft took back from messages Slack may have, when it sends now as the text
    /// it held right after it took the last of them (again too, after a change undone); nothing
    /// while it does not.
    pub fn taken(&self, target: &Target) -> Taken {
        match (self.marks.get(target), self.drafts.get(target)) {
            (Some(m), Some(c)) if m.text.sends_as(c.text()) => m.taken.clone(),
            _ => Taken::default(),
        }
    }

    /// Keep only the drafts `keep` says yes to.
    pub fn retain(&mut self, mut keep: impl FnMut(&Target, &Composer) -> bool) {
        self.drafts.retain(|t, c| keep(t, c));
        self.marks.retain(|t, _| self.drafts.contains_key(t));
    }

    /// Any draft holds text that was not sent.
    pub fn unsent(&self) -> bool {
        self.drafts.values().any(|c| !c.text().trim().is_empty())
    }
}
