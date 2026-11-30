//! Socket frames for [`crate::FakeSlack::push`], in the shapes of Slack's documented events (the
//! ids are what the test gives, synthetic): the web socket carries the event itself, with no
//! envelope around it.

use serde_json::{Value, json};

/// `user` added reaction `reaction` (no colons; `name::skin-tone-N` too) to the message at `ts`
/// in `channel`.
pub fn reaction_added(user: &str, reaction: &str, channel: &str, ts: &str) -> Value {
    reaction_frame("reaction_added", user, reaction, channel, ts)
}

/// `user` removed reaction `reaction` from the message at `ts` in `channel`.
pub fn reaction_removed(user: &str, reaction: &str, channel: &str, ts: &str) -> Value {
    reaction_frame("reaction_removed", user, reaction, channel, ts)
}

/// A reaction frame: who reacted, the name, the message it is on, and the fields the client does
/// not read (the message's author, when the event happened), as Slack sends them.
fn reaction_frame(kind: &str, user: &str, reaction: &str, channel: &str, ts: &str) -> Value {
    json!({
        "type": kind,
        "user": user,
        "reaction": reaction,
        "item_user": "U0FAKEAUTHOR",
        "item": {"type": "message", "channel": channel, "ts": ts},
        "event_ts": "1900000100.000200",
    })
}
