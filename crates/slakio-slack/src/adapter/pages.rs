//! Pages of a conversation read by `conversations.history` request by request: the messages
//! around one ([`around`]), and those older than one ([`older`]), passing over pages of deleted
//! messages.

use super::{PAGE_MAX, Session, history, named};
use crate::client::Client;
use crate::error::SlackError;
use crate::governor::Priority;
use crate::messages::{Bots, read};
use crate::method::Method;
use crate::request::Call;
use crate::wire;
use slakio_core::backend::Page;
use slakio_core::model::{Message, Target, Ts, UserId};
use std::sync::PoisonError;

/// The messages of `target` around the one at `at`, oldest first, in the user's share of the
/// request budget: a conversation's by two `conversations.history` requests, the message and
/// those before it (`latest`, `inclusive`), then those after it (`oldest`). Slack lists the
/// newest first, so the newer ones join only when Slack says none is left past them: then the
/// page reaches the newest; else they are left out and the page says its newest messages are
/// not read ([`Page::cut`]), so no gap is ever hidden; so too when the second request fails. A
/// thread is read as when it opens.
pub(super) async fn around(
    client: &Client,
    ctx: &Session,
    target: Target,
    at: Ts,
    limit: u32,
) -> Result<Page, SlackError> {
    let Target::Conversation { conversation, .. } = &target else {
        return history(client, ctx, target, None, limit).await;
    };
    let me = ctx.me.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let (channel, count, at_text) = (conversation.as_str(), limit.clamp(1, PAGE_MAX).to_string(), at.to_string());
    let older = [
        ("channel", channel),
        ("latest", at_text.as_str()),
        ("inclusive", "true"),
        ("limit", count.as_str()),
        ("ignore_replies", "true"),
    ];
    let older: wire::History = client.call(&Call::form(Method::ConversationsHistory, &older), Priority::User).await?;
    let newer =
        [("channel", channel), ("oldest", at_text.as_str()), ("limit", count.as_str()), ("ignore_replies", "true")];
    // The newer ones not read (but for the sign-in, which every request would fail with): the
    // message and those before it are shown all the same, as a page whose newest are not read.
    let newer =
        match client.call::<wire::History>(&Call::form(Method::ConversationsHistory, &newer), Priority::User).await {
            Err(e @ SlackError::Auth { .. }) => return Err(e),
            newer => newer.ok(),
        };
    // Unknown is not complete: only Slack's own "no more" says the start (or the newest) is in.
    let complete = older.has_more == Some(false);
    let reaches = newer.as_ref().is_some_and(|n| n.has_more == Some(false));
    let mut raw = older.messages.unwrap_or_default();
    if reaches {
        raw.extend(newer.and_then(|n| n.messages).unwrap_or_default());
    }
    let (mut messages, bots) = read(raw, me.as_ref());
    // `read` puts them in order, each once.
    messages.retain(|m| m.ts <= at || reaches);
    let page = Page { target, messages, complete, users: Vec::new(), cut: !reaches, cached_before: None };
    Ok(named(client, ctx, page, None, bots, me.as_ref(), Priority::User).await)
}

/// Pages of deleted messages only read past at most, in one older page.
pub const SKIPPED_MAX: usize = 4;

/// Up to `limit` messages of `channel` older than `before`, oldest first; whether its start is
/// among them; the bots that posted. A page whose messages are all deleted is passed over (up to
/// [`SKIPPED_MAX`] of them): the next older one is read, from the oldest of them on.
pub(super) async fn older(
    client: &Client,
    me: Option<&UserId>,
    channel: &str,
    before: Ts,
    limit: u32,
    priority: Priority,
) -> Result<(Vec<Message>, bool, Bots), SlackError> {
    let count = limit.to_string();
    let mut latest = before;
    for skipped in 0..=SKIPPED_MAX {
        let at = latest.to_string();
        let params =
            [("channel", channel), ("latest", at.as_str()), ("limit", count.as_str()), ("ignore_replies", "true")];
        let history: wire::History = client.call(&Call::form(Method::ConversationsHistory, &params), priority).await?;
        let has_more = history.has_more;
        let raw = history.messages.unwrap_or_default();
        let oldest = raw.iter().filter_map(|m| wire::ts(&m.ts)).map(Ts).filter(|t| *t < latest).min();
        let (mut messages, bots) = read(raw, me);
        messages.retain(|m| m.ts < before);
        match oldest {
            Some(o) if messages.is_empty() && has_more == Some(true) && skipped < SKIPPED_MAX => latest = o,
            // Unknown is not complete: only Slack's own "no more" says the start is in this
            // page; but an older page with nothing in it has nothing older to give either
            // (asking again would ask for the same).
            _ => {
                let complete = has_more == Some(false) || messages.is_empty();
                return Ok((messages, complete, bots));
            }
        }
    }
    Ok((Vec::new(), true, Bots::new()))
}
