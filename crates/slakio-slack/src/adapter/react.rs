//! A reaction written ([`Command::React`], only when the backend may react): sent once through
//! the client's write, on a task of its own, and answered with [`Event::Reacted`], never
//! `Failed`, so nothing that asks again after a failure ever sees it. Slack's two answers that
//! say the message is as asked already (`already_reacted` to an add, `no_reaction` to a remove)
//! are read as applied here, and only here.
//!
//! Before it is sent the adapter checks it is this backend's to send ([`unsendable`]): for the
//! workspace its client is signed in to, on a conversation read this session (its page, a
//! thread of it, a catch-up or a jump), so a reaction only ever lands where the user saw the
//! message, and under a name of the allowed letters only. Refused otherwise, and nothing is sent.
//!
//! [`Command::React`]: slakio_core::backend::Command::React

use super::Session;
use crate::client::{Client, WriteOutcome as Sent};
use crate::error::SlackError;
use crate::request::WriteCall;
use slakio_core::backend::{
    Capabilities, Command, Envelope, Event, Generation, Reacted, Request, UNREAD_CONVERSATION, WriteOutcome,
};
use slakio_core::emoji_name::EmojiName;
use slakio_core::model::{ConversationId, Ts};
use std::sync::{Arc, PoisonError};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

/// What a reaction asks: the message (its conversation and time), the name, add or remove.
pub(super) type Asked = (ConversationId, Ts, EmojiName, bool);

/// Why `request` must not be carried out by this backend (for the error log), if it must not:
/// `caps` do not allow it; or it is a reaction whose name fails the script rule
/// ([`EmojiName::write_safe`]), for another workspace than the client's (or for
/// none, or the client is not signed in yet), or on a conversation not read this session.
pub(super) fn unsendable(
    caps: Capabilities,
    client: &Client,
    session: &Session,
    request: &Request,
) -> Option<&'static str> {
    if !caps.allows(&request.command) {
        return Some("");
    }
    let Command::React { conversation, name, .. } = &request.command else { return None };
    // The workspace's own list is the UI's to check; the script rule is checked here again.
    if !name.write_safe() {
        return Some("a name of letters a write may not carry");
    }
    let team = client.team();
    if team.is_none() || request.workspace.as_ref().map(|w| w.as_str()) != team.as_deref() {
        return Some("not this backend's workspace");
    }
    if !session.opened.lock().unwrap_or_else(PoisonError::into_inner).contains(conversation) {
        return Some(UNREAD_CONVERSATION);
    }
    None
}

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
