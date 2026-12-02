//! Messages sent from the composer, as far as they got: each one is in the [`echo`] table from
//! the moment it is sent until Slack's own copy of it is read. Text that may not be in Slack (on
//! its way, not known, not there, refused) counts as not sent: quitting asks first.

pub mod echo;

use super::App;
use super::dialog::Question;
use slakio_core::model::{ClientMsgId, Target};
use slakio_core::outgoing::{Broadcast, BroadcastWord, Typed};
use std::fmt;

/// The messages sent and not settled yet, and the one a question asks about.
#[derive(Debug, Default)]
pub struct Sending {
    pub(crate) echoes: echo::Echoes,
    /// The message a send question asks about, while one is asked.
    pub(crate) asking: Option<Ask>,
}

/// A message asked about before it is sent, and the questions still to ask about it, in order.
#[derive(Debug)]
pub struct Ask {
    pub pending: Pending,
    pub next: Vec<Question>,
}

/// A message on its way to being sent, as `Enter` left it.
pub struct Pending {
    /// Where it goes: the conversation or thread of the composer it was written in.
    pub target: Target,
    /// What the composer held at the `Enter`: sent only while the composer still holds it.
    pub typed: Typed,
    /// The broadcast word in it that notifies the most, if any.
    pub widest: Option<BroadcastWord>,
    /// The user confirmed that its broadcast words notify.
    pub confirmed: Broadcast,
    /// Sent again: the id of the message it is (the same text, from its echo).
    pub again: Option<ClientMsgId>,
    /// The composer's text came from a message not known to have arrived.
    pub from_unknown: bool,
}

impl fmt::Debug for Pending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending")
            .field("reply", &matches!(self.target, Target::Thread { .. }))
            .field("typed", &self.typed)
            .field("broadcast", &self.widest.is_some())
            .field("confirmed", &self.confirmed)
            .field("again", &self.again.is_some())
            .field("from_unknown", &self.from_unknown)
            .finish()
    }
}

impl App {
    /// Text the user wrote may not be in Slack: a draft, or a message sent that is on its way,
    /// not known to have arrived, not there, or refused.
    pub fn unsent(&self) -> bool {
        self.work.unsent() || self.sending.echoes.unsent()
    }
}

#[cfg(test)]
mod tests;
