//! What the live updates' socket says, read tolerantly: the frames the client acts on — `hello`,
//! `goodbye`, a message posted, changed or deleted, a conversation read elsewhere, a person's
//! profile changed (`user_change`, `user_profile_changed`: the record they carry, nothing asked)
//! — and that the sidebar's sections changed (`channel_section_*`, `channel_sections_channels_*`:
//! only the event's type), that the workspace's own emoji changed (`emoji_changed`, [`emoji`]),
//! and that someone added or removed a reaction on a message (`reaction_added`,
//! `reaction_removed`, [`reaction`]) — and nothing else (presence, typing and the rest are left
//! unread for now). A frame that cannot be read, or that lacks what it needs (a channel, a
//! timestamp, the counts), is left out: unknown is not zero.
//!
//! Derived from gammons/slk (MIT, Copyright (c) 2026 Grant Ammons): the event names, which
//! message subtypes are a new message, an edit or a deletion, the `*_marked` fields, and the
//! sidebar sections' event names.

use crate::messages::{Bots, read};
use crate::wire;
use serde_json::Value;
use slakio_core::emoji_name::EmojiName;
use slakio_core::images::emoji::{CHANGED_MAX, Change, SHORTCODE_BYTES, compose_hangul, shortcode};
use slakio_core::images::{ADDRESS_MAX, emoji_address};
use slakio_core::model::{ConversationId, Message, Ts, UserId};

/// One frame of the socket, as the client acts on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Frame {
    /// The socket is ready: live updates arrive from now on.
    Hello,
    /// Slack ends the socket soon (and the client connects again).
    Goodbye,
    /// A message posted (or, `changed`, a new copy of one) in `conversation`.
    Message {
        conversation: String,
        thread: Option<Ts>,
        broadcast: bool,
        changed: bool,
        mention: bool,
        message: Message,
        bots: Bots,
    },
    Deleted {
        conversation: String,
        thread: Option<Ts>,
        ts: Ts,
    },
    Marked {
        conversation: String,
        unread: u32,
        mentions: u32,
    },
    /// A person's record, as it is after their profile changed.
    Person(wire::Person),
    /// The user's sidebar sections changed (one added, changed or removed, or conversations
    /// moved between them): what changed is not read, the sections are read again.
    Sections,
    /// The workspace's own emoji changed.
    Emoji(Change),
    /// `user` added (`added`) or removed reaction `name` on the message at `ts` in
    /// `conversation`.
    Reaction {
        conversation: String,
        ts: Ts,
        name: EmojiName,
        user: UserId,
        added: bool,
    },
    /// Anything else.
    Other,
}

/// The frame `text` says, for the user `me`.
pub(crate) fn frame(text: &str, me: Option<&UserId>) -> Frame {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return Frame::Other };
    let s = |key: &str| v.get(key).and_then(Value::as_str);
    match s("type") {
        Some("hello") => Frame::Hello,
        Some("goodbye") => Frame::Goodbye,
        Some("message") => message(&v, me).unwrap_or(Frame::Other),
        Some("channel_marked" | "im_marked" | "group_marked" | "mpim_marked") => marked(&v).unwrap_or(Frame::Other),
        Some("user_change" | "user_profile_changed") => person(&v).unwrap_or(Frame::Other),
        Some(
            "channel_section_upserted"
            | "channel_section_deleted"
            | "channel_sections_channels_upserted"
            | "channel_sections_channels_removed",
        ) => Frame::Sections,
        Some("emoji_changed") => emoji(&v),
        Some(kind @ ("reaction_added" | "reaction_removed")) => {
            reaction(&v, kind == "reaction_added").unwrap_or(Frame::Other)
        }
        _ => Frame::Other,
    }
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn ts_of(v: &Value, key: &str) -> Option<Ts> {
    str_of(v, key).and_then(wire::ts).map(Ts)
}

fn message(v: &Value, me: Option<&UserId>) -> Option<Frame> {
    let conversation = str_of(v, "channel").filter(|c| !c.is_empty())?.to_string();
    // A message only one person sees for a moment (an app's answer to them): not shown.
    if v.get("is_ephemeral").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let subtype = str_of(v, "subtype");
    if subtype == Some("message_deleted") {
        let ts = ts_of(v, "deleted_ts")?;
        let thread = v.get("previous_message").and_then(|p| ts_of(p, "thread_ts")).filter(|t| *t != ts);
        return Some(Frame::Deleted { conversation, thread, ts });
    }
    let changed = matches!(subtype, Some("message_changed" | "message_replied"));
    let inner = if changed { v.get("message")? } else { v };
    if inner.get("is_ephemeral").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let raw: wire::Message = serde_json::from_value(inner.clone()).ok()?;
    // Changed into what a deletion leaves behind, with nothing to stand in its place.
    if changed && crate::messages::deleted(&raw) {
        let ts = ts_of(inner, "ts")?;
        let thread = ts_of(inner, "thread_ts").filter(|t| *t != ts);
        return Some(Frame::Deleted { conversation, thread, ts });
    }
    let mention = mentions(raw.text.as_deref().unwrap_or_default(), me);
    let (mut messages, bots) = read(vec![raw], me);
    let message = messages.pop()?;
    // Its thread, as the message read names it (a thread's own message is no reply).
    let thread = message.parent;
    let broadcast = inner.get("subtype").and_then(Value::as_str) == Some("thread_broadcast");
    Some(Frame::Message { conversation, thread, broadcast, changed, mention, message, bots })
}

/// `text` (Slack's markup) mentions `me`, or everyone there (`@here`, `@channel`, `@everyone`).
fn mentions(text: &str, me: Option<&UserId>) -> bool {
    let personal = me.is_some_and(|me| {
        let at = format!("<@{}", me.as_str());
        text.match_indices(&at).any(|(i, _)| matches!(text.as_bytes().get(i + at.len()), Some(b'>' | b'|')))
    });
    personal || ["<!here", "<!channel", "<!everyone"].iter().any(|w| text.contains(w))
}

/// The person a profile change carries (`user`, with its `profile`); one without an id is none.
fn person(v: &Value) -> Option<Frame> {
    let p: wire::Person = serde_json::from_value(v.get("user")?.clone()).ok()?;
    (!p.id.is_empty()).then_some(Frame::Person(p))
}

/// An `emoji_changed` frame (`subtype` `add` with `name` and `value`, `remove` with `names`,
/// `rename` with `old_name`, `new_name` and `value`), read as [`Change`]. A name is kept only
/// when a shortcode may have it (read as the list's are, decomposed Hangul as syllables); a
/// value only when it is at most [`ADDRESS_MAX`] bytes and an address on the emoji host or
/// `alias:<shortcode>`: an added or renamed emoji whose value is neither is removed instead,
/// never trusted. A subtype not known, a field missing, or more than [`CHANGED_MAX`] names is
/// [`Change::Unread`]: the list is read again.
fn emoji(v: &Value) -> Frame {
    // Decomposed Hangul is at most three times its syllables' bytes.
    let name = |key: &str| {
        let raw = str_of(v, key).filter(|n| n.len() <= 3 * SHORTCODE_BYTES);
        raw.map(|n| compose_hangul(n).into_owned()).filter(|n| shortcode(n))
    };
    let alias = |t: &str| shortcode(&compose_hangul(t));
    let value = str_of(v, "value")
        .filter(|x| x.len() <= ADDRESS_MAX && x.strip_prefix("alias:").map_or(emoji_address(x).is_some(), alias))
        .map(str::to_string);
    let has = |key: &str| str_of(v, key).is_some();
    let change = match str_of(v, "subtype") {
        Some("add") if has("name") && has("value") => match (name("name"), value) {
            (Some(name), Some(value)) => Change::Added { name, value },
            (name, _) => Change::Removed { names: name.into_iter().collect() },
        },
        Some("remove") => match v.get("names").and_then(Value::as_array).filter(|n| n.len() <= CHANGED_MAX) {
            Some(names) => {
                let names = names.iter().filter_map(Value::as_str).filter(|n| n.len() <= 3 * SHORTCODE_BYTES);
                Change::Removed {
                    names: names.map(|n| compose_hangul(n).into_owned()).filter(|n| shortcode(n)).collect(),
                }
            }
            None => Change::Unread,
        },
        Some("rename") if has("old_name") && has("new_name") && has("value") => {
            match (name("old_name"), name("new_name"), value) {
                (Some(from), Some(to), Some(value)) => Change::Renamed { from, to, value },
                (from, to, _) => Change::Removed { names: from.into_iter().chain(to).collect() },
            }
        }
        _ => Change::Unread,
    };
    Frame::Emoji(change)
}

/// A reaction added or removed (`user`, `reaction`, and the `item` it is on): only one on a
/// message (`item.type` `message`, with its `channel`, a plausible id, and `ts`) whose name is an [`EmojiName`]
/// (read as its canonical name) by someone whose id is plausible. A file's or a file comment's
/// is none. Who wrote the message (`item_user`) and when the event happened (`event_ts`) are not
/// read.
fn reaction(v: &Value, added: bool) -> Option<Frame> {
    let item = v.get("item")?;
    if str_of(item, "type") != Some("message") {
        return None;
    }
    let conversation = str_of(item, "channel").filter(|c| ConversationId::plausible(c))?.to_string();
    let ts = ts_of(item, "ts")?;
    let user = str_of(v, "user").filter(|u| UserId::plausible(u))?;
    let name = EmojiName::parse(str_of(v, "reaction")?)?;
    Some(Frame::Reaction { conversation, ts, name, user: UserId::new(user), added })
}

fn marked(v: &Value) -> Option<Frame> {
    let conversation = str_of(v, "channel").filter(|c| !c.is_empty())?.to_string();
    let count = |key: &str| v.get(key).and_then(Value::as_u64).map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    let unread = count("unread_count_display")?;
    let mentions = count("mention_count")?;
    Some(Frame::Marked { conversation, unread: unread.max(mentions), mentions })
}

#[cfg(test)]
mod tests;
