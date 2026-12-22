//! What is being written to each conversation and thread: one composer per [`Target`], shared
//! by the panes that show it and kept when they close, so a draft is there again when its
//! target is opened again (for as long as the app runs). A draft with text is never dropped.
//!
//! A draft that took back the text of a message Slack may have already (one sent whose arrival
//! is not known, or one Slack did not show) is marked: at each such Edit it remembers that text
//! and its own whole text right after, each with the messages it came from. Sending it asks
//! first when it sends as any of them, trimmed as sent, decided at the `Enter`
//! ([`DraftStore::taken`]): changed, it is a message of its own; changed back (a letter typed and
//! deleted, one of two texts taken back deleted), it asks again. One whose message turned out
//! sent since still asks (Slack has it then). The marks go only with the text sent
//! ([`DraftStore::take`]) or with the draft.
//!
//! A thread's draft may be marked to go to its conversation too ("Also send to #general",
//! [`DraftStore::also_channel`]): only a thread's, never a conversation's, and only until its text
//! is sent ([`DraftStore::take`]) or the draft goes. So is an `@` word of a draft that an `Enter`
//! was meant to pick someone for and did not ([`DraftStore::miss`]). Its `Debug` print says how many drafts there
//! are, never what they hold or where they go.

use super::composer::Composer;
use slakio_core::model::{ClientMsgId, Target};
use slakio_core::outgoing::{Typed, word_may_begin};
use std::collections::{HashMap, HashSet};
use std::fmt;

#[derive(Clone, Default)]
pub struct DraftStore {
    drafts: HashMap<Target, Composer>,
    /// The drafts that took back text Slack may have: each text taken and the whole draft right
    /// after each Edit, with what it came from.
    marks: HashMap<Target, Vec<Mark>>,
    /// The threads whose reply goes to their conversation too: thread targets only.
    also: HashSet<Target>,
    /// The `@` word of a draft an `Enter` was meant to pick someone for and did not
    /// ([`super::mention`]).
    missed: HashMap<Target, Missed>,
}

/// An `@` word an `Enter` was meant to pick someone for, and did not.
#[derive(Clone)]
struct Missed {
    word: String,
    /// The draft when the status line said that it mentions no one, if it did.
    said: Option<Typed>,
}

/// Where a thread's reply goes as well when its "Also send to" is on, as the row under its
/// composer, the status line and its row once sent name it ([`super::App::also_to`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AlsoTo {
    /// A channel, named as the composer's divider names it.
    Channel(String),
    /// A DM's or a group DM's conversation.
    Dm,
    /// A conversation not known.
    Conversation,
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

/// A text a draft may send that Slack may have already, and the messages it came from.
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

    /// The message `target`'s draft holds, empty if it has none.
    pub fn typed(&self, target: &Target) -> Typed {
        self.get(target).map_or_else(|| Typed::new(""), Composer::typed)
    }

    /// Take the text of `target`'s draft to send it: the draft is empty, and no longer holds the
    /// text of a message sent.
    pub fn take(&mut self, target: &Target) -> String {
        self.marks.remove(target);
        self.also.remove(target);
        self.missed.remove(target);
        self.entry(target).take()
    }

    /// An `Enter` or `Tab` was meant to pick someone for `word` (the `@` and what follows it) of
    /// `target`'s draft, and picked no one.
    pub fn miss(&mut self, target: &Target, word: String) {
        self.missed.insert(target.clone(), Missed { word, said: None });
    }

    /// [`DraftStore::miss`], and the status line says so of the draft as it is now: only once it
    /// is written on is that worth saying again.
    pub fn miss_said(&mut self, target: &Target, word: String) {
        let said = Some(self.typed(target));
        self.missed.insert(target.clone(), Missed { word, said });
    }

    /// `target`'s draft holds a word it was missed for ([`DraftStore::miss`]) still, no one
    /// picked for it, and this was not said of it as it is: told once, then forgotten.
    pub fn missed(&mut self, target: &Target) -> bool {
        let Some(Missed { word, said }) = self.missed.remove(target) else { return false };
        let now = self.typed(target);
        let text = now.blanked();
        said != Some(now) && text.match_indices(&word).any(|(at, _)| word_may_begin(&text[..at]))
    }

    /// The text of `target`'s draft is kept as it is typed, whatever it was missed for.
    pub fn forget_missed(&mut self, target: &Target) {
        self.missed.remove(target);
    }

    /// The reply written in `target` goes to its conversation too. Never for a conversation.
    pub fn also_channel(&self, target: &Target) -> bool {
        self.also.contains(target)
    }

    /// Turn [`DraftStore::also_channel`] on or off for thread `target`; a conversation's draft has
    /// none, so nothing changes there (`false`).
    pub fn toggle_also_channel(&mut self, target: &Target) -> bool {
        if !matches!(target, Target::Thread { .. }) {
            return false;
        }
        // Kept with its draft (an empty one too, while its pane shows it).
        self.entry(target);
        if !self.also.remove(target) {
            self.also.insert(target.clone());
        }
        true
    }

    /// `target`'s draft took back `message` from one sent before (`own`: its id while Slack may
    /// have it, or that Slack did not show it), and its whole text now holds `all` (`own` and what
    /// it took before and still holds as taken). Both are remembered beside the texts before; one
    /// with nothing taken is not.
    pub fn took(&mut self, target: &Target, message: Typed, own: Taken, all: Taken) {
        let whole = self.typed(target);
        for (text, taken) in [(message, own), (whole, all)] {
            if !taken.is_empty() {
                self.marks.entry(target.clone()).or_default().push(Mark { taken, text });
            }
        }
    }

    /// What `target`'s draft took back from messages Slack may have, for every text remembered
    /// that it sends as now (again too, after a change undone); nothing when it is none of them.
    pub fn taken(&self, target: &Target) -> Taken {
        let mut out = Taken::default();
        let Some(marks) = self.marks.get(target) else { return out };
        let now = self.typed(target);
        for m in marks.iter().filter(|m| m.text.sends_as(&now)) {
            for id in &m.taken.unknown {
                if !out.unknown.contains(id) {
                    out.unknown.push(*id);
                }
            }
            out.absent |= m.taken.absent;
        }
        out
    }

    /// Keep only the drafts `keep` says yes to.
    pub fn retain(&mut self, mut keep: impl FnMut(&Target, &Composer) -> bool) {
        self.drafts.retain(|t, c| keep(t, c));
        self.marks.retain(|t, _| self.drafts.contains_key(t));
        self.also.retain(|t| self.drafts.contains_key(t));
        self.missed.retain(|t, _| self.drafts.contains_key(t));
    }

    /// Any draft holds text that was not sent.
    pub fn unsent(&self) -> bool {
        self.drafts.values().any(|c| !c.text().trim().is_empty())
    }
}

#[cfg(test)]
mod tests;
