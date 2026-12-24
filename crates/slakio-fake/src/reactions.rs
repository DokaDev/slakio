//! The two writes the fake answers, `reactions.add` and `reactions.remove`, as the public docs
//! describe them: the request's `channel`, `timestamp` and `name` checked, the change kept (the
//! reads after it show it), `{"ok": true}`, and the reaction's frame pushed to the open sockets
//! ([`Echo`]). Every error is one of the docs' codes. A message is one of the world's
//! conversations' own (a thread's replies are not reacted to here).

use crate::shapes::{field, ts_of};
use crate::{Logged, Shared, frames, socket};
use serde_json::{Value, json};
use slakio_core::emoji_name::{EmojiName, standard};
use slakio_core::model::{ConversationId, Ts};
use slakio_world::World;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// The most distinct emoji one message carries: one more is `too_many_emoji`.
pub const DISTINCT_MAX: usize = 23;

/// When a write's frame reaches the open sockets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Echo {
    /// Before the write is answered.
    First,
    /// This long after it is answered.
    After(Duration),
    /// Never (a frame lost).
    Never,
}

impl Default for Echo {
    fn default() -> Self {
        Echo::After(Duration::ZERO)
    }
}

/// One reaction of a message written to: its name as kept (the world's, or a write's canonical
/// one), the name checked (`None`: one no write can name), how many, and whether the user's.
#[derive(Clone, Debug)]
struct Kept {
    name: String,
    key: Option<EmojiName>,
    count: u32,
    mine: bool,
}

/// The reactions of each message written to, by conversation and time.
#[derive(Debug, Default)]
pub(crate) struct Written(HashMap<(String, Ts), Vec<Kept>>);

/// The answer to `request` when it is a reaction write (`None` for any other method): the change
/// applied to `shared`'s world and the frame pushed as its [`Echo`] says.
pub(crate) fn answer(world: &World, team: usize, request: &Logged, shared: &Arc<Mutex<Shared>>) -> Option<Value> {
    let add = match request.method() {
        "reactions.add" => true,
        "reactions.remove" => false,
        _ => return None,
    };
    let (answer, frames, echo) = {
        let mut s = shared.lock().unwrap_or_else(PoisonError::into_inner);
        match apply(world, team, request, add, &mut s.written) {
            Ok(frame) => (json!({"ok": true}), vec![frame], s.echo),
            Err(code) => (json!({"ok": false, "error": code}), Vec::new(), s.echo),
        }
    };
    push_as(shared, echo, frames);
    Some(answer)
}

/// Push a write's `frames` to the open sockets as `echo` says.
pub(crate) fn push_as(shared: &Arc<Mutex<Shared>>, echo: Echo, frames: Vec<Value>) {
    match echo {
        Echo::First => frames.iter().for_each(|f| push(shared, f)),
        Echo::After(delay) if !frames.is_empty() => {
            let shared = Arc::clone(shared);
            tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                frames.iter().for_each(|f| push(&shared, f));
            });
        }
        Echo::After(_) | Echo::Never => {}
    }
}

fn push(shared: &Mutex<Shared>, frame: &Value) {
    let mut s = shared.lock().unwrap_or_else(PoisonError::into_inner);
    s.sockets.retain(|t| t.send(socket::Push::Text(frame.to_string())).is_ok());
}

/// Check and apply one write: its frame, or the docs' error code.
fn apply(
    world: &World,
    team: usize,
    request: &Logged,
    add: bool,
    written: &mut Written,
) -> Result<Value, &'static str> {
    let ws = world.snapshot().workspaces.get(team).ok_or("invalid_auth")?;
    let channel = field(request, "channel").filter(|c| world.message_count(&ConversationId::new(c)) > 0);
    let channel = channel.ok_or("channel_not_found")?;
    let ts = field(request, "timestamp").as_deref().and_then(ts_of).ok_or("bad_timestamp")?;
    let conversation = ConversationId::new(channel.as_str());
    let index = world.index_of(&conversation, ts).ok_or("message_not_found")?;
    let name = field(request, "name").as_deref().and_then(EmojiName::parse).ok_or("invalid_name")?;
    let own = slakio_world::emoji::list(ws.id.as_str());
    if standard(name.base()).is_none() && !own.iter().any(|(n, _)| n == name.base()) {
        return Err("invalid_name");
    }
    let me = world.me(&ws.id).ok_or("invalid_auth")?;
    let kept = written.0.entry((channel.clone(), ts)).or_insert_with(|| {
        let m = world.message(&conversation, index).map(|m| m.reactions).unwrap_or_default();
        m.iter()
            .map(|r| {
                let name = r.name.unsanitized().to_string();
                Kept { key: EmojiName::parse(&name), name, count: r.count, mine: r.mine }
            })
            .collect()
    });
    let at = kept.iter().position(|k| k.key.as_ref() == Some(&name));
    match (add, at) {
        (true, Some(i)) if kept[i].mine => return Err("already_reacted"),
        (true, Some(i)) => (kept[i].count, kept[i].mine) = (kept[i].count + 1, true),
        (true, None) if kept.len() >= DISTINCT_MAX => return Err("too_many_emoji"),
        (true, None) => {
            kept.push(Kept { name: name.as_str().to_string(), key: Some(name.clone()), count: 1, mine: true })
        }
        (false, Some(i)) if kept[i].mine => {
            (kept[i].count, kept[i].mine) = (kept[i].count.saturating_sub(1), false);
            if kept[i].count == 0 {
                kept.remove(i);
            }
        }
        (false, _) => return Err("no_reaction"),
    }
    let ts = ts.to_string();
    Ok(if add {
        frames::reaction_added(me.as_str(), name.as_str(), &channel, &ts)
    } else {
        frames::reaction_removed(me.as_str(), name.as_str(), &channel, &ts)
    })
}

/// A read's `answer` to `request` shows what was written: the reactions of each message of it
/// that a write changed are the ones kept (the user among a reaction's people when it is theirs).
pub(crate) fn show(world: &World, team: usize, written: &Written, request: &Logged, answer: &mut Value) {
    let Some(channel) = field(request, "channel") else { return };
    let me = world.snapshot().workspaces.get(team).and_then(|ws| world.me(&ws.id)).map(|u| u.as_str().to_string());
    let list = match request.method() {
        "conversations.view" => answer.pointer_mut("/history/messages"),
        "conversations.history" | "conversations.replies" => answer.get_mut("messages"),
        _ => None,
    };
    for m in list.and_then(Value::as_array_mut).into_iter().flatten() {
        let Some(ts) = m.get("ts").and_then(Value::as_str).and_then(ts_of) else { continue };
        let Some(kept) = written.0.get(&(channel.clone(), ts)) else { continue };
        let Some(o) = m.as_object_mut() else { continue };
        if kept.is_empty() {
            o.remove("reactions");
            continue;
        }
        let shown: Vec<Value> = kept
            .iter()
            .map(|k| {
                let users: Vec<&str> = me.as_deref().filter(|_| k.mine).into_iter().collect();
                json!({"name": k.name, "count": k.count, "users": users})
            })
            .collect();
        o.insert("reactions".to_string(), Value::Array(shown));
    }
}
