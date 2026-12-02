//! Messages sent from the composer, as far as they got: each one is in the [`echo`] table from
//! the moment it is sent until Slack's own copy of it is read. Text that may not be in Slack (on
//! its way, not known, not there, refused) counts as not sent: quitting asks first.

pub mod echo;

use super::App;

/// The messages sent and not settled yet.
#[derive(Debug, Default)]
pub struct Sending {
    pub(crate) echoes: echo::Echoes,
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
