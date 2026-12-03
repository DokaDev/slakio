//! A conversation or thread read back to settle a post whose end is not known
//! ([`Command::Recheck`]): always asked of Slack (never what was kept of a thread), in the
//! background share, and never superseding nor superseded.
//!
//! [`Command::Recheck`]: slakio_core::backend::Command::Recheck

use super::{Session, spawn_once};
use crate::client::Client;
use crate::error::SlackError;
use crate::governor::Priority;
use crate::messages::read;
use crate::method::Method;
use crate::request::Call;
use crate::wire;
use slakio_core::backend::{Envelope, Event, Generation, RECHECK_LIMIT, RECHECK_PAGES, Rechecked};
use slakio_core::model::{Target, Ts};
use std::sync::{Arc, PoisonError};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

/// Read `target` from `oldest` (request `id`) on a task of its own, answered once.
pub(super) fn spawn(
    tasks: &mut JoinSet<()>,
    (client, ctx): (Arc<Client>, Arc<Session>),
    tx: mpsc::Sender<Envelope>,
    id: Generation,
    (target, oldest): (Target, Option<Ts>),
) {
    spawn_once(tasks, tx, id, None, recheck(client, ctx, target, oldest));
}

/// What `target` holds from `oldest` on: a conversation's by `conversations.history`, a
/// thread's by `conversations.replies` of its root (its root left out), from `oldest`
/// (`inclusive`), [`RECHECK_LIMIT`] a page, page after page by Slack's cursor while it says more
/// are left, at most [`RECHECK_PAGES`] pages (one without `oldest`: there is nothing to reach).
/// It covers `oldest` once Slack says nothing more is left, or a conversation's page (newest
/// first) holds a message at or before it; a thread's replies come oldest first, so for a thread
/// only Slack's word counts. A cursor missing while Slack says more are left ends the read
/// without covering.
pub(super) async fn recheck(
    client: Arc<Client>,
    ctx: Arc<Session>,
    target: Target,
    oldest: Option<Ts>,
) -> Result<Event, SlackError> {
    let me = ctx.me.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let channel = target.conversation().as_str().to_string();
    let (root, method) = match &target {
        Target::Thread { thread, .. } => (Some(*thread), Method::ConversationsReplies),
        Target::Conversation { .. } => (None, Method::ConversationsHistory),
    };
    let (ts, from, limit) = (root.map(|t| t.to_string()), oldest.map(|t| t.to_string()), RECHECK_LIMIT.to_string());
    let (mut raw, mut cursor, mut covers) = (Vec::new(), None::<String>, false);
    for _ in 0..if oldest.is_some() { RECHECK_PAGES } else { 1 } {
        let mut params = vec![("channel", channel.as_str())];
        params.extend(ts.as_deref().map(|t| ("ts", t)));
        params.extend(from.as_deref().map(|o| ("oldest", o)));
        params.extend([("inclusive", "true"), ("limit", limit.as_str())]);
        params.extend(cursor.as_deref().map(|c| ("cursor", c)));
        let page: wire::History = client.call(&Call::form(method, &params), Priority::Background).await?;
        let reached = root.is_none()
            && oldest.is_some_and(|o| {
                let mut times = page.messages.iter().flatten().filter_map(|m| wire::ts(&m.ts).map(Ts));
                times.any(|t| t <= o)
            });
        let more = page.has_more == Some(true);
        cursor = page.next_cursor().map(str::to_string);
        if page.has_more == Some(false) || reached {
            covers = oldest.is_some();
        }
        raw.extend(page.messages.unwrap_or_default());
        if covers || !more || cursor.is_none() {
            break;
        }
    }
    let (mut messages, _) = read(raw, me.as_ref());
    messages.retain(|m| Some(m.ts) != root);
    Ok(Event::Rechecked(Box::new(Rechecked { target, messages, covers })))
}
