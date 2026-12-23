//! What a backend may carry out ([`Capabilities::allows`], a list of every command, nothing
//! allowed by default), which commands write ([`Command::write`], the one place that says so) and
//! how a write ends ([`WriteOutcome`], answered as [`Event::Reacted`] for a reaction,
//! [`Event::Posted`] for a post and [`Event::Changed`] for a change to a message, never as
//! [`Event::Failed`]).

use super::{
    Capabilities, Changed, Command, Envelope, Event, FailKind, Generation, MessageChange, Post, Posted, Request,
};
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
    /// post or a change to a message only with [`Capabilities::messages`]).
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
            | Command::Recheck { .. }
            | Command::Original { .. } => true,
            Command::Save { .. } => !self.read_only,
            Command::React { .. } => self.reactions,
            Command::Post(_) | Command::Change(_) => self.messages,
        }
    }
}

/// A command that writes to Slack and is answered as its own kind of write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write<'a> {
    React { conversation: &'a ConversationId, ts: Ts, name: &'a EmojiName, add: bool },
    Post(&'a Post),
    Change(&'a MessageChange),
}

impl Command {
    /// The write this command is, if it is one. Whoever treats writes apart (whose request it
    /// is, how one cut off or refused is answered) asks here, and every command is named, so a new
    /// one does not compile until it is decided.
    pub fn write(&self) -> Option<Write<'_>> {
        match self {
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
            | Command::Recheck { .. }
            | Command::Original { .. }
            // Answered with the whole list ([`Event::Saved`]) or `Failed`; the Slack backend
            // never carries one out.
            | Command::Save { .. } => None,
            Command::React { conversation, ts, name, add } => {
                Some(Write::React { conversation, ts: *ts, name, add: *add })
            }
            Command::Post(post) => Some(Write::Post(post)),
            Command::Change(change) => Some(Write::Change(change)),
        }
    }

    /// The command writes to Slack ([`Command::write`]).
    pub fn is_write(&self) -> bool {
        self.write().is_some()
    }

    /// The command asks the backend to change something (a read-only backend refuses it).
    pub fn changes(&self) -> bool {
        self.is_write() || matches!(self, Command::Save { .. })
    }
}

impl Write<'_> {
    /// The write's own answer to `request`: it ended as `outcome`.
    pub fn ended(self, request: Generation, outcome: WriteOutcome) -> Envelope {
        let event = match self {
            Write::React { conversation, ts, name, add } => {
                let (conversation, name) = (conversation.clone(), name.clone());
                Event::Reacted(Box::new(Reacted { request, conversation, ts, name, add, outcome }))
            }
            Write::Post(Post { target, client, .. }) => {
                let (target, client) = (target.clone(), *client);
                Event::Posted(Box::new(Posted { request, target, client, outcome, ts: None }))
            }
            Write::Change(MessageChange { target, ts, what, .. }) => {
                let (target, ts, what) = (target.clone(), *ts, *what);
                Event::Changed(Box::new(Changed { request, target, ts, what, outcome, why: None }))
            }
        };
        Envelope { generation: request, event }
    }
}

/// The answer to `request` when it is not carried out, for `kind` (`detail` for the error log): a
/// write's own answer ([`Write::ended`]), refused; any other request's is `Failed`.
pub fn refused(request: &Request, kind: FailKind, detail: &str) -> Envelope {
    match request.command.write() {
        Some(write) => write.ended(request.id, WriteOutcome::Refused { kind, detail: detail.to_string() }),
        None => Envelope::failed(request.id, kind, detail),
    }
}
