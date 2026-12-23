//! The messages sent from here, from the `Enter` that sent each until Slack's own copy of it is
//! read: one echo per send, named by the id it was sent with ([`ClientMsgId`]), kept in send
//! order. Each keeps what the composer held apart from what went on the wire (bringing it back
//! to the composer gives the typed text, never the escaped one), the request that last sent it,
//! and what is known of it:
//!
//! | State | Known |
//! |---|---|
//! | [`EchoState::Sending`] | asked; no answer yet |
//! | [`EchoState::Sent`] | Slack applied it, at a `ts` |
//! | [`EchoState::SentUnplaced`] | Slack applied it without saying where |
//! | [`EchoState::Unknown`] | it may have been sent, or not |
//! | [`EchoState::Absent`] | a read that covers its time does not hold it |
//! | [`EchoState::Failed`] | nothing was sent (Slack refused it, or it never left) |
//!
//! An echo leaves the table once Slack's copy of its message is read ([`Echoes::settle`]), told
//! by [`Sent::settled_by`] only: the user's own message, in the same place, with the same id or
//! `ts`; never by its text. Nothing in the table is written anywhere, and its `Debug` print holds
//! no text, id or time.

use slakio_core::backend::Generation;
use slakio_core::i18n::Msg;
use slakio_core::model::{ClientMsgId, ConversationId, Message, Target, Ts, UserId, WorkspaceId};
use slakio_core::outgoing::{OutgoingText, Sent, Typed};
use std::fmt;
use std::time::Instant;

/// One message sent from here, until Slack's copy of it is read.
pub struct Echo {
    /// The id it was sent with: the same for each send of it.
    pub client: ClientMsgId,
    /// Where it was sent: its conversation, or its thread.
    pub target: Target,
    /// What the composer held when it was sent.
    pub typed: Typed,
    /// What was sent.
    pub text: OutgoingText,
    /// The last request that sent it.
    pub request: Generation,
    pub state: EchoState,
    /// The newest message's time held when it was sent: a read from a minute before it covers
    /// the time it was sent at (none: no read can tell it is not there).
    pub anchor: Option<Ts>,
    /// When it was last sent, by the clock here: where its row stands among the messages until
    /// Slack gives its own time (only for that: never sent, never read against Slack's).
    pub at: Ts,
    /// When its state last changed.
    pub changed: Instant,
    /// When the last request that sent it ended.
    pub ended: Option<Instant>,
    /// A thread's reply sent to its conversation too: so it is sent again.
    pub also_channel: bool,
}

/// What is known of a message sent.
#[derive(Clone, PartialEq, Eq)]
pub enum EchoState {
    /// Asked; no answer yet.
    Sending,
    /// Slack applied it at `ts`; `answered`: the newest request asked when the answer came (a
    /// page asked before it may not hold the message yet).
    Sent { ts: Ts, answered: Generation },
    /// Slack applied it without saying where: one read places it. Never [`EchoState::Absent`]:
    /// Slack said it took it.
    SentUnplaced { check: Check },
    /// It may have been sent, or not: a read tells.
    Unknown { check: Check },
    /// A read covering the time it was sent at does not hold it.
    Absent,
    /// Nothing was sent: `why`.
    Failed { why: Msg },
}

impl EchoState {
    /// The state's name, as `Debug` prints it.
    fn name(&self) -> &'static str {
        match self {
            Self::Sending => "Sending",
            Self::Sent { .. } => "Sent",
            Self::SentUnplaced { .. } => "SentUnplaced",
            Self::Unknown { .. } => "Unknown",
            Self::Absent => "Absent",
            Self::Failed { .. } => "Failed",
        }
    }

    /// The text may not be in Slack: on its way, not known, or not there.
    pub fn unsent(&self) -> bool {
        matches!(self, Self::Sending | Self::Unknown { .. } | Self::Absent | Self::Failed { .. })
    }

    /// The read that tells about it, for one not known or not placed.
    pub fn check(&self) -> Option<Check> {
        match self {
            Self::SentUnplaced { check } | Self::Unknown { check } => Some(*check),
            _ => None,
        }
    }

    /// The read that tells about it is now `to` (for one not known or not placed; else nothing).
    pub fn set_check(&mut self, to: Check) {
        if let Self::SentUnplaced { check } | Self::Unknown { check } = self {
            *check = to;
        }
    }
}

impl fmt::Debug for EchoState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// When the read that tells where a message is (or whether it is there) is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// Asked at this time.
    Due(Instant),
    /// Asked: this request.
    Asked(Generation),
    /// Not asked: only when the user asks again.
    Idle,
}

impl Echo {
    /// It as a message sent, for [`Sent::settled_by`].
    pub(crate) fn sent(&self) -> Sent<'_> {
        let ts = match self.state {
            EchoState::Sent { ts, .. } => Some(ts),
            _ => None,
        };
        Sent { target: &self.target, client: self.client, ts }
    }

    /// `m`, read in `at` by request `asked` (`None`: a live frame), is this message's own copy:
    /// never for one that failed; for one sent, only from a live frame or a read asked after its
    /// answer came.
    fn settled_by(&self, me: &UserId, at: &Target, m: &Message, asked: Option<Generation>) -> bool {
        let read_late = match (&self.state, asked) {
            (EchoState::Failed { .. }, _) => return false,
            (EchoState::Sent { answered, .. }, Some(asked)) => asked > *answered,
            _ => true,
        };
        read_late && self.sent().settled_by(me, at, m)
    }
}

impl fmt::Debug for Echo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Echo")
            .field("state", &self.state)
            .field("reply", &matches!(self.target, Target::Thread { .. }))
            .field("chars", &self.text.chars())
            .finish_non_exhaustive()
    }
}

/// The messages sent from here not settled yet, in send order.
#[derive(Default)]
pub struct Echoes {
    list: Vec<Echo>,
}

impl Echoes {
    /// Every echo, in send order.
    pub fn iter(&self) -> impl Iterator<Item = &Echo> {
        self.list.iter()
    }

    /// The echoes of messages sent to `target`, in send order.
    pub fn of<'a>(&'a self, target: &'a Target) -> impl Iterator<Item = &'a Echo> + 'a {
        self.list.iter().filter(move |e| &e.target == target)
    }

    /// The echo of the message sent with `client`.
    pub fn get(&self, client: ClientMsgId) -> Option<&Echo> {
        self.list.iter().find(|e| e.client == client)
    }

    pub fn get_mut(&mut self, client: ClientMsgId) -> Option<&mut Echo> {
        self.list.iter_mut().find(|e| e.client == client)
    }

    /// A message may be sent with `client` now: no echo has it, or its echo is known not to be
    /// in Slack (refused, or not there). Never one on its way, sent, or not known.
    pub fn may_post(&self, client: ClientMsgId) -> bool {
        self.get(client).is_none_or(|e| matches!(e.state, EchoState::Absent | EchoState::Failed { .. }))
    }

    /// Add `echo` as the newest; one sent again leaves its old place.
    pub fn put(&mut self, echo: Echo) {
        self.list.retain(|e| e.client != echo.client);
        self.list.push(echo);
    }

    /// Take the echo of `client` out of the table.
    pub fn remove(&mut self, client: ClientMsgId) -> Option<Echo> {
        let i = self.list.iter().position(|e| e.client == client)?;
        Some(self.list.remove(i))
    }

    /// Some text sent may not be in Slack ([`EchoState::unsent`]).
    pub fn unsent(&self) -> bool {
        self.list.iter().any(|e| e.state.unsent())
    }

    /// When the first read that tells about a message is due.
    pub fn due(&self) -> Option<Instant> {
        (self.list.iter())
            .filter_map(|e| match e.state.check() {
                Some(Check::Due(at)) => Some(at),
                _ => None,
            })
            .min()
    }

    /// The echo whose read is request `id`.
    pub fn asked(&self, id: Generation) -> Option<&Echo> {
        self.list.iter().find(|e| e.state.check() == Some(Check::Asked(id)))
    }

    /// `m`, read in `at` by request `asked` (`None`: a live frame), settles the echo whose
    /// message it is ([`Sent::settled_by`]): it leaves the table, its message being read. A
    /// failed one never settles; a sent one only from a live frame or a read asked after its
    /// answer came. `true` when one did.
    pub fn settle(&mut self, me: &UserId, at: &Target, m: &Message, asked: Option<Generation>) -> bool {
        let before = self.list.len();
        self.list.retain(|e| !e.settled_by(me, at, m, asked));
        self.list.len() != before
    }

    /// The message at `ts` of `conversation` in `ws` was deleted: the row of one sent from here
    /// goes with it. `true` when there was one.
    pub fn deleted(&mut self, ws: &WorkspaceId, conversation: &ConversationId, ts: Ts) -> bool {
        let before = self.list.len();
        self.list.retain(|e| {
            let there = e.target.workspace() == ws && e.target.conversation() == conversation;
            !(there && matches!(e.state, EchoState::Sent { ts: at, .. } if at == ts))
        });
        self.list.len() != before
    }

    /// Workspace `ws` is signed in to as someone else: nothing sent by the user before stays.
    pub fn forget_workspace(&mut self, ws: &WorkspaceId) {
        self.list.retain(|e| e.target.workspace() != ws);
    }
}

impl fmt::Debug for Echoes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(&self.list).finish()
    }
}

#[cfg(test)]
mod tests;
