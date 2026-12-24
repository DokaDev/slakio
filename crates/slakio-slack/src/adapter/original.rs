//! One message as Slack has it now ([`Command::Original`]): what the user is asked about before a
//! change, what is looked at right before one is sent ([`super::change`]), and what settles one
//! whose end is not known. Read strictly: a message is gone only when Slack lists its place without
//! it, and an answer that cannot be read whole is a failed read, never "gone".
//!
//! A message found gone, or only its placeholder, is told to the kept threads, the cache and the UI
//! ([`tell_gone`]) as Slack's own word of a deletion is.
//!
//! [`Command::Original`]: slakio_core::backend::Command::Original

use super::{Session, answer};
use crate::client::Client;
use crate::error::SlackError;
use crate::governor::Priority;
use crate::messages::{TOMBSTONE, read};
use crate::method::Method;
use crate::request::Call;
use crate::wire;
use serde_json::Value;
use slakio_core::backend::{Basis, Current, Envelope, Event, Generation, Is, Kind, Live, MessageAt, Original};
use slakio_core::change::Change;
use slakio_core::model::{Ts, UserId};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, PoisonError};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

/// Read the message `at` (request `id`) on a task of its own, answered once.
pub(super) fn spawn(
    tasks: &mut JoinSet<()>,
    (client, ctx): (Arc<Client>, Arc<Session>),
    tx: mpsc::Sender<Envelope>,
    id: Generation,
    at: MessageAt,
) {
    tasks.spawn(async move {
        let read = original(&client, &ctx, &at).await;
        if let Ok(read) = &read {
            tell_gone(&ctx, &tx, read).await;
        }
        answer(&tx, id, read.map(|read| Event::Original(Box::new(read)))).await;
    });
}

/// The user signed in, once booted.
pub(super) fn me(ctx: &Session) -> Option<UserId> {
    ctx.me.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// What stands at `at`, by one request that always asks Slack, as the user's: a message of the
/// conversation itself by `conversations.history` (which gives the next older one when it is gone); one
/// in a thread by `conversations.replies` from and to it (the thread's own message comes along). A
/// thread Slack does not find is gone with its own message, no word on a reply of it.
pub(super) async fn original(client: &Client, ctx: &Session, at: &MessageAt) -> Result<Original, SlackError> {
    let me = me(ctx).ok_or(SlackError::Offline { why: "who is signed in is not known yet" })?;
    let (channel, ts, root) = (at.seen().conversation().as_str(), at.ts(), at.thread());
    let time = ts.to_string();
    let answered = if let Some(root) = root {
        let root = root.to_string();
        let params = [
            ("channel", channel),
            ("ts", root.as_str()),
            ("oldest", time.as_str()),
            ("latest", time.as_str()),
            ("inclusive", "true"),
            ("limit", "2"),
        ];
        client.call(&Call::form(Method::ConversationsReplies, &params), Priority::User).await
    } else {
        let params = [
            ("channel", channel),
            ("latest", time.as_str()),
            ("inclusive", "true"),
            ("limit", "1"),
            ("ignore_replies", "true"),
        ];
        client.call(&Call::form(Method::ConversationsHistory, &params), Priority::User).await
    };
    let is = match answered {
        Ok(answer) => found(&answer, ts, root, &me)?,
        Err(SlackError::Api { code }) if code == "thread_not_found" && root == Some(ts) => Is::Gone,
        Err(e) => return Err(e),
    };
    Ok(Original { at: at.clone(), is })
}

fn unreadable(detail: &str) -> SlackError {
    SlackError::Network { detail: detail.to_string() }
}

/// What the `ok` answer `answer` says stands at `ts` (in the thread of `root`, when it was asked for).
/// It is gone only when the answer is whole: nothing more is left to list where it would stand, and
/// a thread's comes with its own message.
fn found(answer: &Value, ts: Ts, root: Option<Ts>, me: &UserId) -> Result<Is, SlackError> {
    let list = answer.get("messages").and_then(Value::as_array).ok_or_else(|| unreadable("no list of messages"))?;
    let (mut here, mut rooted) = (None, false);
    for raw in list {
        let at = raw.get("ts").and_then(Value::as_str).and_then(wire::ts);
        let at = at.ok_or_else(|| unreadable("a message without its time"))?;
        rooted |= root == Some(Ts(at));
        if Ts(at) == ts && here.replace(raw).is_some() {
            return Err(unreadable("a message listed twice"));
        }
    }
    let Some(raw) = here else {
        // A page of one is expected to say that older ones are left, unless it is empty.
        let whole = matches!(answer.get("has_more"), None | Some(Value::Null | Value::Bool(false)));
        let listed = if root.is_some() { rooted && whole } else { !list.is_empty() || whole };
        return if listed { Ok(Is::Gone) } else { Err(unreadable("not all of it was listed")) };
    };
    let mut m: wire::Message =
        serde_json::from_value(raw.clone()).map_err(|_| unreadable("a message that cannot be read"))?;
    let placeholder = m.subtype.as_deref() == Some(TOMBSTONE);
    if placeholder {
        // It stands for a deleted message whatever else Slack says of it.
        m.hidden = None;
    }
    let own = m.user.as_deref() == Some(me.as_str());
    let kind = match m.subtype.as_deref() {
        None => Kind::Plain,
        Some("me_message") => Kind::Me,
        Some("thread_broadcast") => Kind::Broadcast,
        Some(_) => Kind::Other,
    };
    let message = read(vec![m], Some(me)).0.pop().ok_or_else(|| unreadable("a message that is not shown"))?;
    Ok(if placeholder {
        Is::Placeholder(Box::new(message))
    } else {
        Is::Found(Box::new(Current { message, own, kind, basis: basis(raw) }))
    })
}

/// What message `raw` is, as its [`Basis`]: who wrote it, its text and blocks, its files, its last
/// edit. Its reactions, replies and attachments change by themselves and are left out, and so is
/// every `block_id`, which Slack may make anew for each read.
fn basis(raw: &Value) -> Basis {
    let mut h = DefaultHasher::new();
    for key in ["user", "text", "blocks"] {
        hash(raw.get(key), &mut h);
    }
    hash(raw.pointer("/edited/ts"), &mut h);
    for file in raw.get("files").and_then(Value::as_array).into_iter().flatten() {
        hash(file.get("id"), &mut h);
    }
    Basis::new(h.finish())
}

/// Hash `v`, an object's keys in one order whatever order they came in, `block_id` left out.
fn hash(v: Option<&Value>, h: &mut DefaultHasher) {
    match v {
        None => 0u8.hash(h),
        Some(Value::Array(list)) => {
            (1u8, list.len()).hash(h);
            list.iter().for_each(|v| hash(Some(v), h));
        }
        Some(Value::Object(map)) => {
            let mut keys: Vec<&String> = map.keys().filter(|k| *k != "block_id").collect();
            keys.sort_unstable();
            (2u8, keys.len()).hash(h);
            for k in keys {
                k.hash(h);
                hash(map.get(k), h);
            }
        }
        Some(other) => (3u8, other.to_string()).hash(h),
    }
}

/// When the message `read` asked for is gone, or only its placeholder is there, tell it wherever
/// messages are kept: the threads read ([`crate::threads`]), then the cache and the UI.
pub(super) async fn tell_gone(ctx: &Session, tx: &mpsc::Sender<Envelope>, read: &Original) {
    if let Some(live) = read.told() {
        tell(ctx, tx, live).await;
    }
}

/// Tell what became of a message as Slack's live updates would. Slack's own word of it may come
/// too, before or after: it changes nothing more.
pub(super) async fn tell(ctx: &Session, tx: &mpsc::Sender<Envelope>, live: Live) {
    match &live {
        Live::Deleted { conversation, ts, .. } => ctx.threads.changed(conversation.as_str(), Change::Gone(*ts)),
        Live::Message { conversation, changed: true, message, .. } => {
            ctx.threads.changed(conversation.as_str(), Change::Copy(Box::new(message.clone())));
        }
        _ => {}
    }
    // A closed channel: the UI is gone, nobody waits.
    let _ = crate::live::push(tx, live).await;
}

#[cfg(test)]
mod tests;
