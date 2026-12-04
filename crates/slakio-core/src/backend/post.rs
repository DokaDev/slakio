//! A message or thread reply sent ([`Command::Post`]) and how it ended ([`Posted`], never
//! [`Event::Failed`]), and the read that settles one whose end is not known
//! ([`Command::Recheck`], answered with [`Rechecked`]).
//!
//! None of them prints what was written, where, or by which ids: their `Debug` gives lengths,
//! states and counts only, so a message never reaches a log or a panic message through them.
//!
//! [`Command::Post`]: super::Command::Post
//! [`Command::Recheck`]: super::Command::Recheck
//! [`Event::Failed`]: super::Event::Failed

use super::{FailKind, Generation, WriteOutcome};
use crate::model::{ClientMsgId, Message, Target, Ts};
use crate::outgoing::OutgoingText;
use std::fmt;

/// The most messages one page of a [`Command::Recheck`](super::Command::Recheck) asks for.
pub const RECHECK_LIMIT: u32 = 100;

/// The most pages one [`Command::Recheck`](super::Command::Recheck) reads.
pub const RECHECK_PAGES: usize = 5;

/// One message to send: where (a conversation, or a thread for a reply), its wire text, and the
/// id it goes with (the same for every send of the same message).
#[derive(Clone, PartialEq, Eq)]
pub struct Post {
    pub target: Target,
    pub text: OutgoingText,
    pub client: ClientMsgId,
    /// A reply that is also shown in its conversation (Slack's "Also send to #channel"). Only
    /// for a thread: a backend refuses it unsent on a conversation.
    pub also_channel: bool,
}

impl fmt::Debug for Post {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Post")
            .field("reply", &matches!(self.target, Target::Thread { .. }))
            .field("chars", &self.text.chars())
            .field("also_channel", &self.also_channel)
            .finish()
    }
}

/// How the [`Command::Post`](super::Command::Post) `request` ended: what it asked, its outcome,
/// and the message's `ts` when Slack applied it and said where it is.
#[derive(Clone, PartialEq, Eq)]
pub struct Posted {
    pub request: Generation,
    pub target: Target,
    pub client: ClientMsgId,
    pub outcome: WriteOutcome,
    /// Only with [`WriteOutcome::Applied`], and only when Slack's answer gave a usable one.
    pub ts: Option<Ts>,
}

impl fmt::Debug for Posted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (outcome, kind): (&str, Option<&FailKind>) = match &self.outcome {
            WriteOutcome::Applied => ("applied", None),
            WriteOutcome::Refused { kind, .. } => ("refused", Some(kind)),
            WriteOutcome::Unknown { kind, .. } => ("unknown", Some(kind)),
        };
        let mut d = f.debug_struct("Posted");
        d.field("reply", &matches!(self.target, Target::Thread { .. })).field("outcome", &outcome);
        if let Some(kind) = kind {
            d.field("kind", kind);
        }
        d.field("placed", &self.ts.is_some()).finish()
    }
}

/// What a [`Command::Recheck`](super::Command::Recheck) of `target` read.
#[derive(Clone, PartialEq, Eq)]
pub struct Rechecked {
    pub target: Target,
    /// Oldest first; a thread's own message (its root) left out.
    pub messages: Vec<Message>,
    /// The read reached the time it was asked from: Slack said nothing older is left within it
    /// (in the pages a recheck reads at most), or a page held a message at or before that time.
    /// Never without that time.
    pub covers: bool,
}

impl fmt::Debug for Rechecked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rechecked")
            .field("reply", &matches!(self.target, Target::Thread { .. }))
            .field("messages", &self.messages.len())
            .field("covers", &self.covers)
            .finish()
    }
}
