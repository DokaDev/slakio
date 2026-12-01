//! A post (`chat.postMessage`): its typed call ([`PostCall`]) and its one request
//! ([`prepare_post`]). The fields sent are exactly `channel`, `text`, `parse=none`, the
//! `thread_ts` and `reply_broadcast=true` of a reply when asked for, and `client_msg_id`: never
//! `link_names`, `blocks`, `attachments`, `unfurl_*`, `as_user`, `username`, `icon_*`, `mrkdwn`
//! or `metadata`, which have no field here to be sent from. `parse=none` keeps Slack from turning
//! bare `@channel`, `@here`, `@everyone` or a group's handle into a notification: only the
//! sequences [`OutgoingText`] writes for a confirmed broadcast notify anyone.

use super::{At, Ids, Prepared, Wire};
use crate::error::SlackError;
use crate::method::WriteMethod;
use serde_json::Map;
use slakio_core::model::{ClientMsgId, ConversationId, Ts};
use slakio_core::outgoing::OutgoingText;

/// One message to post: to a conversation, or as a reply in one of its threads (also sent to
/// the conversation when `broadcast`). Built by [`PostCall::new`] alone. Its `Debug` print says
/// whether it is a reply or a broadcast and the text's length, never the text, the conversation
/// or the ids.
#[derive(Clone, PartialEq, Eq)]
pub struct PostCall {
    channel: ConversationId,
    text: OutgoingText,
    thread: Option<Ts>,
    broadcast: bool,
    client: ClientMsgId,
}

impl PostCall {
    /// Post `text` to `channel`, as a reply in the thread of the message at `thread` (its own
    /// message's ts, never a reply's) when given, also to the conversation when `broadcast`.
    /// `broadcast` without a thread is refused: there is nothing to also send it to.
    pub fn new(
        channel: &ConversationId,
        text: &OutgoingText,
        thread: Option<Ts>,
        broadcast: bool,
        client: ClientMsgId,
    ) -> Result<Self, SlackError> {
        if broadcast && thread.is_none() {
            return Err(SlackError::NotAllowed { method: "reply_broadcast without a thread".to_string() });
        }
        Ok(Self { channel: channel.clone(), text: text.clone(), thread, broadcast, client })
    }

    /// The conversation it goes to.
    pub fn channel(&self) -> &ConversationId {
        &self.channel
    }

    /// The id the post is sent with.
    pub fn client(&self) -> ClientMsgId {
        self.client
    }
}

impl std::fmt::Debug for PostCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PostCall")
            .field("method", &WriteMethod::ChatPostMessage.name())
            .field("reply", &self.thread.is_some())
            .field("broadcast", &self.broadcast)
            .field("text_chars", &self.text.chars())
            .finish_non_exhaustive()
    }
}

/// Build post `call`: on the workspace's own API host only, and only once signed in to a team.
pub(crate) fn prepare_post(call: &PostCall, at: &At<'_>, ids: &mut dyn Ids) -> Result<Prepared, SlackError> {
    let thread = call.thread.map(|t| t.to_string());
    let mut form: Vec<(&str, &str)> =
        vec![("channel", call.channel.as_str()), ("text", call.text.wire()), ("parse", "none")];
    if let Some(thread) = &thread {
        form.push(("thread_ts", thread.as_str()));
        if call.broadcast {
            form.push(("reply_broadcast", "true"));
        }
    }
    form.push(("client_msg_id", call.client.as_str()));
    Prepared::new(Wire::Write(WriteMethod::ChatPostMessage), &form, &Map::new(), at, ids)
}
