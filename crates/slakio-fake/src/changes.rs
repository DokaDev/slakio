//! The deletion the fake answers, `chat.delete`, as the public docs describe it: the form's
//! fields checked (one outside [`ALLOWED`] is refused and kept,
//! [`crate::FakeSlack::delete_extra_fields`]), the message found, and who wrote it looked at, unless
//! the session is an admin's ([`crate::FakeSlack::set_admin`]), whom Slack lets delete anyone's. Every
//! read after it shows the message gone; a thread's own message with replies left leaves a
//! placeholder ([`Placeholder`]). Its frame is pushed to the open sockets
//! ([`crate::FakeSlack::set_change_echo`]).
//!
//! A test may also change or delete a message as another client would, unseen (no frame):
//! [`crate::FakeSlack::change_elsewhere`], [`crate::FakeSlack::delete_elsewhere`].

use crate::posts::Posted;
use crate::reactions::{Echo, push_as};
use crate::shapes::{field, ts_of};
use crate::{FakeSlack, Logged, Shared};
use serde_json::{Value, json};
use slakio_core::model::{ConversationId, Ts};
use slakio_world::World;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// The form fields a deletion may carry: the call's own and the client's trailing ones.
pub const ALLOWED: &[&str] = &["token", "channel", "ts", "_x_sonic", "_x_app_name"];

/// What a deleted message with replies leaves (the docs show no example of one): `hidden` or not,
/// of Slack's own user, or still the author's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placeholder {
    pub hidden: bool,
    pub authors: bool,
}

/// A message deleted, and the thread it replied in.
#[derive(Clone, Debug)]
struct Gone {
    conversation: String,
    ts: Ts,
    root: Option<Ts>,
    user: String,
}

/// What was changed or deleted, and the controls of how a deletion is answered.
#[derive(Debug, Default)]
pub(crate) struct Changes {
    gone: Vec<Gone>,
    /// The texts messages were changed to, by conversation and time.
    texts: HashMap<(String, Ts), String>,
    extra_fields: Vec<String>,
    admin: bool,
    forbidden: bool,
    placeholder: Placeholder,
    /// A deletion is made, and answered with this instead of its own answer.
    answer: Option<Value>,
    echo: Echo,
}

impl Changes {
    fn gone(&self, conversation: &str, ts: Ts) -> Option<&Gone> {
        self.gone.iter().find(|g| g.conversation == conversation && g.ts == ts)
    }

    /// How many replies under `root` were deleted.
    fn gone_under(&self, conversation: &str, root: Ts) -> u64 {
        self.gone.iter().filter(|g| g.conversation == conversation && g.root == Some(root)).count() as u64
    }
}

/// The message at `ts` of `channel` as first sent, and the thread it replies in.
fn stored(world: &World, posted: &Posted, channel: &str, ts: Ts) -> Option<(Value, Option<Ts>)> {
    if let Some(kept) = posted.message(channel, ts) {
        let root = kept.get("thread_ts").and_then(Value::as_str).and_then(ts_of).filter(|t| *t != ts);
        return Some((kept.clone(), root));
    }
    let c = ConversationId::new(channel);
    if let Some(m) = world.index_of(&c, ts).and_then(|i| world.message(&c, i)) {
        return Some((crate::shapes::message(&m, 0), None));
    }
    let mut roots = (0..world.message_count(&c)).filter_map(|i| world.message(&c, i)).filter(|m| m.thread.is_some());
    roots.find_map(|root| {
        let (replies, _) = world.thread(&c, root.ts, None, usize::MAX)?;
        let reply = replies.iter().find(|m| m.ts == ts)?;
        Some((crate::shapes::message(reply, 0), Some(root.ts)))
    })
}

/// The answer to `request` when it is a deletion (`None` for any other method): the message
/// deleted and its frame pushed as the changes' [`Echo`] says.
pub(crate) fn answer(world: &World, team: usize, request: &Logged, shared: &Arc<Mutex<Shared>>) -> Option<Value> {
    if request.method() != "chat.delete" {
        return None;
    }
    let (answer, frame, echo) = {
        let mut s = shared.lock().unwrap_or_else(PoisonError::into_inner);
        let echo = s.changes.echo;
        match apply(world, team, request, &mut s) {
            Ok((answer, frame)) => (answer, vec![frame], echo),
            Err(code) => (json!({"ok": false, "error": code}), Vec::new(), echo),
        }
    };
    push_as(shared, echo, frame);
    Some(answer)
}

/// Check and make one deletion: its answer and frame, or the docs' error code.
fn apply(world: &World, team: usize, request: &Logged, s: &mut Shared) -> Result<(Value, Value), &'static str> {
    let fields = request.fields();
    let extra: Vec<String> = fields.iter().map(|(k, _)| k.to_string()).filter(|k| !ALLOWED.contains(&&**k)).collect();
    if !extra.is_empty() {
        s.changes.extra_fields.extend(extra);
        return Err("invalid_arguments");
    }
    let ws = world.snapshot().workspaces.get(team).ok_or("invalid_auth")?;
    let me = world.me(&ws.id).ok_or("invalid_auth")?;
    let channel = field(request, "channel")
        .filter(|c| world.snapshot().conversations.iter().any(|x| x.workspace == ws.id && x.id.as_str() == c))
        .ok_or("channel_not_found")?;
    let ts = field(request, "ts").as_deref().and_then(ts_of).ok_or("message_not_found")?;
    if s.changes.gone(&channel, ts).is_some() {
        return Err("message_not_found");
    }
    let (message, _) = stored(world, &s.posted, &channel, ts).ok_or("message_not_found")?;
    if s.changes.forbidden || (message["user"] != me.as_str() && !s.changes.admin) {
        return Err("cant_delete_message");
    }
    let frame = delete(world, s, &channel, ts).ok_or("message_not_found")?;
    let own = json!({"ok": true, "channel": channel, "ts": ts.to_string()});
    Ok((s.changes.answer.clone().unwrap_or(own), frame))
}

/// Delete the message at `ts` of `channel`: the frame that tells it.
fn delete(world: &World, s: &mut Shared, channel: &str, ts: Ts) -> Option<Value> {
    let (message, root) = stored(world, &s.posted, channel, ts)?;
    let user = message["user"].as_str().unwrap_or_default().to_string();
    s.changes.gone.push(Gone { conversation: channel.to_string(), ts, root, user });
    let mut left = message.clone();
    crate::posts::counted(&s.posted, channel, &mut left);
    Some(match shown(&s.changes, channel, &left) {
        Some(placeholder) => json!({"type": "message", "subtype": "message_changed", "hidden": true,
            "channel": channel, "ts": "1900000200.000100", "message": placeholder}),
        None => {
            let mut previous = message;
            if let Some(root) = root {
                previous["thread_ts"] = json!(root.to_string());
            }
            json!({"type": "message", "subtype": "message_deleted", "hidden": true, "channel": channel,
                "ts": "1900000200.000100", "deleted_ts": ts.to_string(), "previous_message": previous})
        }
    })
}

/// Message `m` of `channel` as it is by now: changed, its deleted replies not counted; a
/// placeholder when it was deleted and has replies left, nothing when it has none.
fn shown(changes: &Changes, channel: &str, m: &Value) -> Option<Value> {
    let mut m = m.clone();
    let Some(ts) = m.get("ts").and_then(Value::as_str).and_then(ts_of) else { return Some(m) };
    if let Some(text) = changes.texts.get(&(channel.to_string(), ts)) {
        m["text"] = json!(text);
        m["edited"] = json!({"user": m["user"], "ts": "1900000150.000000"});
    }
    if let Some(replies) = m.get("reply_count").and_then(Value::as_u64) {
        let left = replies.saturating_sub(changes.gone_under(channel, ts));
        m["reply_count"] = json!(left);
        if left == 0
            && let Some(o) = m.as_object_mut()
        {
            o.retain(|k, _| !matches!(k.as_str(), "reply_count" | "latest_reply" | "thread_ts"));
        }
    }
    let Some(gone) = changes.gone(channel, ts) else { return Some(m) };
    m.get("reply_count")?;
    let user = if changes.placeholder.authors { gone.user.as_str() } else { "USLACKBOT" };
    let mut left = json!({"type": "message", "subtype": "tombstone", "user": user, "ts": m["ts"],
        "text": "This message was deleted.", "thread_ts": m["ts"], "reply_count": m["reply_count"],
        "latest_reply": m["latest_reply"]});
    if changes.placeholder.hidden {
        left["hidden"] = json!(true);
    }
    Some(left)
}

/// A read's `answer` to `request` shows what was changed and deleted. A history whose every
/// message went holds the next older ones, as Slack's does (`again`: the answer to another
/// request, before this); a thread that is all gone is not found. A page after the first is left
/// empty: it says nothing of the others.
pub(crate) fn show(changes: &Changes, request: &Logged, answer: &mut Value, again: &dyn Fn(&Logged) -> Value) {
    let Some(channel) = field(request, "channel") else { return };
    let method = request.method();
    let list = match method {
        "conversations.view" => answer.pointer_mut("/history/messages"),
        "conversations.history" | "conversations.replies" => answer.get_mut("messages"),
        _ => None,
    };
    let Some(list) = list.and_then(Value::as_array_mut) else { return };
    let last = list.last().and_then(|m| m["ts"].as_str()).map(str::to_string);
    *list = list.iter().filter_map(|m| shown(changes, &channel, m)).collect();
    if !list.is_empty() || field(request, "cursor").is_some_and(|c| !c.is_empty()) {
        return;
    }
    match (method, last) {
        ("conversations.replies", Some(_)) => *answer = json!({"ok": false, "error": "thread_not_found"}),
        ("conversations.history", Some(last)) => {
            let mut older = request.clone();
            let kept = older.body.split('&').filter(|kv| !kv.starts_with("latest=") && !kv.starts_with("inclusive="));
            older.body = format!("{}&latest={last}", kept.collect::<Vec<_>>().join("&"));
            *answer = again(&older);
            show(changes, &older, answer, again);
        }
        _ => {}
    }
}

impl FakeSlack {
    fn changes<T>(&self, f: impl FnOnce(&mut Changes) -> T) -> T {
        f(&mut self.shared.lock().unwrap_or_else(PoisonError::into_inner).changes)
    }

    /// The names of every field outside [`ALLOWED`] a deletion carried, in order (each deletion
    /// with one was refused `invalid_arguments`).
    pub fn delete_extra_fields(&self) -> Vec<String> {
        self.changes(|c| c.extra_fields.clone())
    }

    /// The messages deleted so far, by conversation and time, in order.
    pub fn deleted(&self) -> Vec<(String, String)> {
        self.changes(|c| c.gone.iter().map(|g| (g.conversation.clone(), g.ts.to_string())).collect())
    }

    /// The session is an admin's: it deletes anyone's messages.
    pub fn set_admin(&self, admin: bool) {
        self.changes(|c| c.admin = admin);
    }

    /// The workspace lets nobody delete: every deletion is refused `cant_delete_message`.
    pub fn set_delete_forbidden(&self, forbidden: bool) {
        self.changes(|c| c.forbidden = forbidden);
    }

    /// What a deleted message with replies leaves from now on.
    pub fn set_placeholder(&self, placeholder: Placeholder) {
        self.changes(|c| c.placeholder = placeholder);
    }

    /// Deletions are made from now on, but answered with `answer`.
    pub fn set_delete_answer(&self, answer: Value) {
        self.changes(|c| c.answer = Some(answer));
    }

    /// When a deletion's frame reaches the open sockets (right after it is answered, unless told
    /// otherwise).
    pub fn set_change_echo(&self, echo: Echo) {
        self.changes(|c| c.echo = echo);
    }

    /// The message at `ts` of `conversation` reads `text` from now on, changed by another client.
    pub fn change_elsewhere(&self, conversation: &str, ts: Ts, text: &str) {
        self.changes(|c| c.texts.insert((conversation.to_string(), ts), text.to_string()));
    }

    /// The message at `ts` of `conversation` is deleted by another client; `false` when there is
    /// none.
    pub fn delete_elsewhere(&self, conversation: &str, ts: Ts) -> bool {
        let mut s = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        s.changes.gone(conversation, ts).is_none() && delete(&self.world, &mut s, conversation, ts).is_some()
    }
}
