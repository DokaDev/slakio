//! A message of the user's own deleted ([`Command::Change`], answered with [`Changed`], never
//! [`Event::Failed`]), and the read of one message as Slack has it now ([`Command::Original`],
//! answered with [`Original`]): what the user is asked about, what is looked at again right before
//! the write, and what settles a write whose end is not known.
//!
//! None of them prints a message, where it is, or whose it is: their `Debug` gives states only.
//!
//! [`Command::Change`]: super::Command::Change
//! [`Command::Original`]: super::Command::Original
//! [`Event::Failed`]: super::Event::Failed

use super::{Generation, Live, WriteOutcome};
use crate::model::{Message, Target, Ts};
use std::fmt;

/// What a message was when it was read: a hash of its author, its text and blocks, its files and
/// its last edit. Equal for two reads of a message nobody changed between them (reactions and
/// replies are no change). Its `Debug` print says nothing of it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Basis(u64);

impl Basis {
    pub fn new(hash: u64) -> Self {
        Self(hash)
    }
}

impl fmt::Debug for Basis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Basis(..)")
    }
}

/// Which message: where the user sees it, when it was written, and the thread it is a reply in.
/// Made from all three, since a conversation does not list its threads' replies: looked for there,
/// one would seem gone. Its `Debug` print says only whether it is a reply.
#[derive(Clone, PartialEq, Eq)]
pub struct MessageAt {
    seen: Target,
    ts: Ts,
    parent: Option<Ts>,
}

impl MessageAt {
    /// The message at exactly `ts`, seen in `seen`; `parent` is what the message itself says it
    /// replies to ([`Message::parent`]).
    pub fn new(seen: Target, ts: Ts, parent: Option<Ts>) -> Self {
        Self { seen, ts, parent: parent.filter(|p| *p != ts) }
    }

    /// Where the user sees it.
    pub fn seen(&self) -> &Target {
        &self.seen
    }

    pub fn ts(&self) -> Ts {
        self.ts
    }

    /// The thread to look for it in: the one it replies in, wherever it is seen, or the one it is
    /// seen in; none for a message of the conversation itself.
    pub fn thread(&self) -> Option<Ts> {
        self.parent.or(match &self.seen {
            Target::Thread { thread, .. } => Some(*thread),
            Target::Conversation { .. } => None,
        })
    }
}

impl fmt::Debug for MessageAt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MessageAt").field("reply", &self.thread().is_some()).finish_non_exhaustive()
    }
}

/// What to do to a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Delete,
}

/// One change to a message of the user's own, and what it was when the user decided (`basis`,
/// [`Current::basis`]): one that reads otherwise by now is left alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageChange {
    pub at: MessageAt,
    pub basis: Basis,
    pub what: What,
}

/// Why a change was refused by the look at the message right before it: nothing was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotChanged {
    /// The message could not be read, or was read too long before its turn to be sent came.
    NotChecked,
    /// It is not there any more (or its placeholder is).
    Gone,
    /// Someone else wrote it.
    NotYours,
    /// It is not a message a person wrote (a notice of Slack's, a bot's).
    NotThisKind,
    /// It is not as it was when the user decided.
    ChangedMeanwhile,
}

/// How the [`Command::Change`](super::Command::Change) `request` ended: what it asked, its
/// outcome, and `why` when the look at the message refused it ([`WriteOutcome::Refused`] then).
#[derive(Clone, PartialEq, Eq)]
pub struct Changed {
    pub request: Generation,
    pub at: MessageAt,
    pub what: What,
    pub outcome: WriteOutcome,
    pub why: Option<NotChanged>,
}

impl fmt::Debug for Changed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut d = f.debug_struct("Changed");
        d.field("what", &self.what).field("outcome", &self.outcome);
        if let Some(why) = &self.why {
            d.field("why", why);
        }
        d.finish_non_exhaustive()
    }
}

/// The message `at` as Slack has it now: the answer to a
/// [`Command::Original`](super::Command::Original).
#[derive(Clone, PartialEq, Eq)]
pub struct Original {
    pub at: MessageAt,
    pub is: Is,
}

/// What stands at a message's place.
#[derive(Clone, PartialEq, Eq)]
pub enum Is {
    /// The message.
    Found(Box<Current>),
    /// What is left of a deleted message that has replies.
    Placeholder(Box<Message>),
    /// Nothing: Slack listed the place, and the message is not there.
    Gone,
}

impl Original {
    /// A delete of the message whose end was not known did take effect: nothing is there any
    /// more, or only a placeholder.
    pub fn deleted(&self) -> bool {
        !matches!(self.is, Is::Found(_))
    }

    /// The update that tells every place that keeps messages what became of a message found
    /// gone, as Slack's own word of a deletion does; none when it is there.
    pub fn told(&self) -> Option<Live> {
        let seen = self.at.seen();
        let (workspace, conversation) = (seen.workspace().clone(), seen.conversation().clone());
        match &self.is {
            Is::Found(_) => None,
            Is::Gone => {
                let thread = self.at.thread().filter(|t| *t != self.at.ts());
                Some(Live::Deleted { workspace, conversation, thread, ts: self.at.ts() })
            }
            Is::Placeholder(message) => Some(Live::Message {
                workspace,
                conversation,
                thread: message.parent,
                broadcast: false,
                changed: true,
                mention: false,
                message: (**message).clone(),
                users: Vec::new(),
            }),
        }
    }
}

impl fmt::Debug for Original {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let is = match self.is {
            Is::Found(_) => "found",
            Is::Placeholder(_) => "placeholder",
            Is::Gone => "gone",
        };
        f.debug_struct("Original").field("is", &is).finish_non_exhaustive()
    }
}

/// A message as it was just read.
#[derive(Clone, PartialEq, Eq)]
pub struct Current {
    pub message: Message,
    /// The signed-in user wrote it, by user id.
    pub own: bool,
    pub kind: Kind,
    pub basis: Basis,
}

/// What kind of message it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    /// Written with `/me`.
    Me,
    /// A reply also sent to its conversation.
    Broadcast,
    /// Any other: a notice, a bot's, one this version does not know.
    Other,
}

impl Current {
    /// Whether the user may delete it: their own, and written by a person.
    pub fn deletable(&self) -> Result<(), NotChanged> {
        if !self.own {
            return Err(NotChanged::NotYours);
        }
        match self.kind {
            Kind::Plain | Kind::Me | Kind::Broadcast => Ok(()),
            Kind::Other => Err(NotChanged::NotThisKind),
        }
    }

    /// Whether `what`, decided when the message was `basis`, may be done to it now.
    pub fn allows(&self, what: What, basis: Basis) -> Result<(), NotChanged> {
        match what {
            What::Delete => self.deletable()?,
        }
        if self.basis == basis { Ok(()) } else { Err(NotChanged::ChangedMeanwhile) }
    }
}

impl fmt::Debug for Current {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Current").field("own", &self.own).field("kind", &self.kind).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
