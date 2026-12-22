//! What a backend may carry out ([`Capabilities::allows`], a list of every command, nothing
//! allowed by default), and how a write ends ([`WriteOutcome`], answered as [`Event::Reacted`]
//! for a reaction and [`Event::Posted`] for a post, never as [`Event::Failed`]).

use super::{Capabilities, Command, Envelope, Event, FailKind, Generation, Posted, Request};
use crate::emoji_name::EmojiName;
use crate::model::{ConversationId, Ts};

/// How the [`Command::React`] `request` ended: what it asked, and its outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reacted {
    pub request: Generation,
    pub conversation: ConversationId,
    pub ts: Ts,
    pub name: EmojiName,
    pub add: bool,
    pub outcome: WriteOutcome,
}

/// The `detail` of a write refused before it left because the backend has not read its
/// conversation this session (a sign-in again starts a new one): once read, it may go there.
pub const UNREAD_CONVERSATION: &str = "a conversation not read this session";

/// The `detail` of a reply refused before it left because the backend has not read its thread
/// this session: once read, it may go there.
pub const UNREAD_THREAD: &str = "a thread not read this session";

/// How a write ended, as far as the backend can tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteOutcome {
    /// Slack applied it (or it was so already).
    Applied,
    /// Definite: nothing was applied (`kind` says why; `detail` is for the error log only).
    Refused { kind: FailKind, detail: String },
    /// It may have been applied, or not: the request may have left and no answer says.
    Unknown { kind: FailKind, detail: String },
}

impl Capabilities {
    /// Whether the backend carries out `command`. Every command is named, so a new one is
    /// decided when it is added: a read is allowed, a change only with the capability for it
    /// (a save never on a read-only backend, a reaction only with [`Capabilities::reactions`], a
    /// post only with [`Capabilities::messages`]).
    pub fn allows(&self, command: &Command) -> bool {
        match command {
            Command::Boot
            | Command::History { .. }
            | Command::Catchup { .. }
            | Command::Around { .. }
            | Command::Dated { .. }
            | Command::Search { .. }
            | Command::Activity { .. }
            | Command::Download { .. }
            | Command::Cancel { .. }
            | Command::Image { .. }
            | Command::Emoji
            | Command::Groups
            | Command::Names { .. }
            | Command::Reread { .. }
            | Command::Recheck { .. } => true,
            Command::Save { .. } => !self.read_only,
            Command::React { .. } => self.reactions,
            Command::Post(_) => self.messages,
        }
    }
}

/// The answer to `request` when it is not carried out, for `kind` (`detail` for the error log):
/// a reaction's is [`Event::Reacted`] and a post's [`Event::Posted`], refused; any other
/// request's is `Failed`.
pub fn refused(request: &Request, kind: FailKind, detail: &str) -> Envelope {
    match &request.command {
        Command::React { conversation, ts, name, add } => Envelope {
            generation: request.id,
            event: Event::Reacted(Box::new(Reacted {
                request: request.id,
                conversation: conversation.clone(),
                ts: *ts,
                name: name.clone(),
                add: *add,
                outcome: WriteOutcome::Refused { kind, detail: detail.to_string() },
            })),
        },
        Command::Post(post) => Envelope {
            generation: request.id,
            event: Event::Posted(Box::new(Posted {
                request: request.id,
                target: post.target.clone(),
                client: post.client,
                outcome: WriteOutcome::Refused { kind, detail: detail.to_string() },
                ts: None,
            })),
        },
        _ => Envelope::failed(request.id, kind, detail),
    }
}
