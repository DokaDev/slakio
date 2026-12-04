//! A message or thread reply sent ([`Command::Post`], only when the backend may post): sent once
//! through the client's post, on a task of its own, and answered with [`Event::Posted`], never
//! `Failed`, so nothing that asks again after a failure ever sees it.
//!
//! Before it is sent the adapter checks it is this backend's to send ([`unsendable`]): for the
//! workspace its client is signed in to, into a conversation read this session, and a reply only
//! under a thread read this session, so a message only ever goes where the user read. Refused
//! otherwise, and nothing is sent.
//!
//! [`Command::Post`]: slakio_core::backend::Command::Post

use super::Session;
use crate::client::{Client, PostOutcome};
use crate::request::PostCall;
use slakio_core::backend::{
    Command, Envelope, Event, Generation, Post, Posted, Request, UNREAD_CONVERSATION, UNREAD_THREAD, WriteOutcome,
};
use slakio_core::model::{Target, Ts};
use std::sync::{Arc, PoisonError};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

/// Why post `request` must not be sent by this backend (for the error log), if it must not: the
/// client is not signed in to a workspace (yet), the request or the post's place is for another
/// workspace than the client's, the conversation was not read this session, or a reply's thread
/// was not. `None` for any other command.
pub(super) fn unsendable(client: &Client, session: &Session, request: &Request) -> Option<&'static str> {
    let Command::Post(post) = &request.command else { return None };
    let team = client.team();
    let asked = request.workspace.as_ref().map(|w| w.as_str());
    if team.is_none() || asked != team.as_deref() || Some(post.target.workspace().as_str()) != team.as_deref() {
        return Some("not this backend's workspace");
    }
    let conversation = post.target.conversation();
    if !session.opened.lock().unwrap_or_else(PoisonError::into_inner).contains(conversation) {
        return Some(UNREAD_CONVERSATION);
    }
    if let Target::Thread { thread, .. } = &post.target {
        let read = session.threads_opened.lock().unwrap_or_else(PoisonError::into_inner);
        if !read.contains(&(conversation.clone(), *thread)) {
            return Some(UNREAD_THREAD);
        }
    }
    None
}

/// Send `post` (request `id`) on a task of its own, answered once.
pub(super) fn spawn(
    tasks: &mut JoinSet<()>,
    client: Arc<Client>,
    tx: mpsc::Sender<Envelope>,
    id: Generation,
    post: Post,
) {
    tasks.spawn(async move {
        let Post { target, text, client: sent_as, also_channel } = post;
        let thread = match &target {
            Target::Thread { thread, .. } => Some(*thread),
            Target::Conversation { .. } => None,
        };
        // Also to the conversation only on a reply: `PostCall::new` refuses it without a thread.
        let sent = match PostCall::new(target.conversation(), &text, thread, also_channel, sent_as) {
            Ok(call) => client.post(&call).await,
            Err(e) => PostOutcome::Refused(e),
        };
        let (outcome, ts) = outcome(sent);
        let event = Event::Posted(Box::new(Posted { request: id, target, client: sent_as, outcome, ts }));
        // A closed channel: the UI is gone, nobody waits.
        let _ = tx.send(Envelope { generation: id, event }).await;
    });
}

/// The backend's words for how post `sent` ended, and the message's `ts` when Slack gave one.
fn outcome(sent: PostOutcome) -> (WriteOutcome, Option<Ts>) {
    match sent {
        PostOutcome::Applied { ts } => (WriteOutcome::Applied, ts),
        PostOutcome::Refused(e) => (WriteOutcome::Refused { kind: e.kind(), detail: e.detail() }, None),
        PostOutcome::Unknown(e) => (WriteOutcome::Unknown { kind: e.kind(), detail: e.detail() }, None),
    }
}

#[cfg(test)]
mod tests;
