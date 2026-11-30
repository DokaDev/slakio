//! A reaction written ([`Command::React`], only when the backend may react): sent once through
//! the client's write, on a task of its own, and answered with [`Event::Reacted`], never
//! `Failed`, so nothing that asks again after a failure ever sees it. Slack's two answers that
//! say the message is as asked already (`already_reacted` to an add, `no_reaction` to a remove)
//! are read as applied here, and only here.
//!
//! [`Command::React`]: slakio_core::backend::Command::React

use crate::client::{Client, WriteOutcome as Sent};
use crate::error::SlackError;
use crate::request::WriteCall;
use slakio_core::backend::{Envelope, Event, Generation, Reacted, WriteOutcome};
use slakio_core::emoji_name::EmojiName;
use slakio_core::model::{ConversationId, Ts};
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::task::JoinSet;

/// What a reaction asks: the message (its conversation and time), the name, add or remove.
pub(super) type Asked = (ConversationId, Ts, EmojiName, bool);

/// Write reaction `asked` (request `id`) on a task of its own, answered once.
pub(super) fn spawn(
    tasks: &mut JoinSet<()>,
    client: Arc<Client>,
    tx: mpsc::Sender<Envelope>,
    id: Generation,
    (conversation, ts, name, add): Asked,
) {
    tasks.spawn(async move {
        let call =
            if add { WriteCall::react(&conversation, ts, &name) } else { WriteCall::unreact(&conversation, ts, &name) };
        let outcome = outcome(add, client.write(&call).await);
        let event = Event::Reacted(Box::new(Reacted { request: id, conversation, ts, name, add, outcome }));
        // A closed channel: the UI is gone, nobody waits.
        let _ = tx.send(Envelope { generation: id, event }).await;
    });
}

/// The backend's words for how write `sent` ended (an add when `add`).
fn outcome(add: bool, sent: Sent) -> WriteOutcome {
    match sent {
        Sent::Applied => WriteOutcome::Applied,
        Sent::Refused(SlackError::Api { code }) if code == if add { "already_reacted" } else { "no_reaction" } => {
            WriteOutcome::Applied
        }
        Sent::Refused(e) => WriteOutcome::Refused { kind: e.kind(), detail: e.detail() },
        Sent::Unknown(e) => WriteOutcome::Unknown { kind: e.kind(), detail: e.detail() },
    }
}

#[cfg(test)]
mod tests;
