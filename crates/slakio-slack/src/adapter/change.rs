//! A message of the user's own deleted ([`Command::Change`]): the only place that asks the client
//! to. Slack lets an admin's session delete nearly anyone's message, so what protects other
//! people's is the look taken here, right before the write: the message is read again, and it must
//! be the signed-in user's own (by user id), of a kind a person writes, and as it was when the user
//! decided. Then the deletion waits for its turn like any write, and just before its first byte
//! leaves that look must still hold: read at most [`CHECK_AGE_MAX`] ago and asked for at most
//! [`ASKED_AGE_MAX`] ago (time asleep counts), the same user signed in, to the same workspace. Otherwise nothing is sent, and nothing asks again by itself.
//!
//! The message is never read while the write holds a request slot: every slot could be held by a
//! write that waits for one.
//!
//! [`Command::Change`]: slakio_core::backend::Command::Change

use super::Session;
use super::original::{me, original, tell, tell_gone};
use crate::client::{Client, WriteOutcome as Sent};
use crate::error::SlackError;
use crate::governor::Moment;
use crate::method::WriteMethod;
use crate::request::DeleteCall;
use slakio_core::backend::{
    Changed, Envelope, Event, FailKind, Generation, Is, Live, MessageChange, NotChanged, What, WriteOutcome,
};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinSet;

/// The longest ago a message may have been read when the write on it leaves: since Slack's answer
/// came.
const CHECK_AGE_MAX: Duration = Duration::from_secs(2);

/// And since it was asked for: a slow answer may say how the message was before it came. Longer, so
/// that a slow connection still deletes.
const ASKED_AGE_MAX: Duration = Duration::from_secs(5);

/// Why a write is refused whose look at the message no longer holds.
const STALE: SlackError = SlackError::Offline { why: "the message was not looked at just before" };

/// Carry out `change` (request `id`) on a task of its own, answered once.
pub(super) fn spawn(
    tasks: &mut JoinSet<()>,
    (client, ctx): (Arc<Client>, Arc<Session>),
    tx: mpsc::Sender<Envelope>,
    id: Generation,
    change: MessageChange,
) {
    tasks.spawn(async move {
        let (outcome, why) = carry_out(&client, &ctx, &tx, &change).await;
        let MessageChange { at, what, .. } = change;
        let event = Event::Changed(Box::new(Changed { request: id, at, what, outcome, why }));
        // A closed channel: the UI is gone, nobody waits.
        let _ = tx.send(Envelope { generation: id, event }).await;
    });
}

/// How `change` ended, and why the look at the message refused it when it did.
async fn carry_out(
    client: &Client,
    ctx: &Session,
    tx: &mpsc::Sender<Envelope>,
    change: &MessageChange,
) -> (WriteOutcome, Option<NotChanged>) {
    let MessageChange { at, basis, what } = change;
    let (target, ts) = (at.seen(), at.ts());
    let refused = |e: &SlackError, why| (WriteOutcome::Refused { kind: e.kind(), detail: e.detail() }, why);
    let method = match what {
        What::Delete => WriteMethod::ChatDelete,
    };
    // Nothing is even read for a write that may not go.
    if let Err(e) = client.may_write(method) {
        return refused(&e, None);
    }
    let user = me(ctx);
    let asked = client.governor().moment();
    let read = match original(client, ctx, at).await {
        Ok(read) => read,
        Err(e) => return refused(&e, Some(NotChanged::NotChecked)),
    };
    let answered = client.governor().moment();
    tell_gone(ctx, tx, &read).await;
    let allowed = match &read.is {
        Is::Found(current) => current.allows(*what, *basis).map(|()| current),
        Is::Placeholder(_) | Is::Gone => Err(NotChanged::Gone),
    };
    let current = match allowed {
        Ok(current) => current,
        Err(why) => {
            let detail = "the message is not one to change".to_string();
            return (WriteOutcome::Refused { kind: FailKind::ReadOnly, detail }, Some(why));
        }
    };
    let holds = || {
        let same = me(ctx) == user && client.team().as_deref() == Some(target.workspace().as_str());
        let now = client.governor().moment();
        let within = |since: Moment, most: Duration| now.since(since).is_some_and(|age| age <= most);
        let fresh = within(answered, CHECK_AGE_MAX) && within(asked, ASKED_AGE_MAX);
        if same && fresh { Ok(()) } else { Err(STALE) }
    };
    let sent = match what {
        What::Delete => client.delete(&DeleteCall::new(target.conversation(), ts), &holds).await,
    };
    match sent {
        Sent::Applied => {
            let (workspace, conversation) = (target.workspace().clone(), target.conversation().clone());
            tell(ctx, tx, Live::Deleted { workspace, conversation, thread: current.message.parent, ts }).await;
            (WriteOutcome::Applied, None)
        }
        // Nothing was sent, and asking again may work: the network is not what stopped it.
        Sent::Refused(STALE) => {
            let outcome = WriteOutcome::Refused { kind: FailKind::Busy, detail: STALE.detail() };
            (outcome, Some(NotChanged::NotChecked))
        }
        Sent::Refused(e) => refused(&e, None),
        Sent::Unknown(e) => (WriteOutcome::Unknown { kind: e.kind(), detail: e.detail() }, None),
    }
}

#[cfg(test)]
pub(super) mod tests;
