//! A message as Slack's answers hold it (`conversations.history`, `conversations.replies`), with
//! its files and reactions, read as tolerantly as the rest of the wire ([`super`]).

use super::{BotProfile, Icons, lenient, loose};
use serde::Deserialize;

/// `conversations.history` and `conversations.replies` (and `history` of a view).
#[derive(Debug, Default, Deserialize)]
pub struct History {
    #[serde(default, deserialize_with = "lenient")]
    pub messages: Option<Vec<Message>>,
    pub has_more: Option<bool>,
    #[serde(default, deserialize_with = "loose")]
    pub response_metadata: Option<Metadata>,
}

/// Where the next page starts (`conversations.replies` pages forward by cursor).
#[derive(Debug, Default, Deserialize)]
pub struct Metadata {
    pub next_cursor: Option<String>,
}

impl History {
    /// The cursor of the next page, when Slack gave one (an empty one is none).
    pub fn next_cursor(&self) -> Option<&str> {
        self.response_metadata.as_ref()?.next_cursor.as_deref().filter(|c| !c.is_empty())
    }
}

#[derive(Debug, Deserialize)]
pub struct Message {
    pub ts: String,
    pub user: Option<String>,
    pub text: Option<String>,
    pub reply_count: Option<u32>,
    pub latest_reply: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub reactions: Option<Vec<Reaction>>,
    /// Present (whatever it holds) when the message was edited.
    pub edited: Option<serde_json::Value>,
    /// `message_deleted`, `tombstone`, `bot_message`, `channel_join`, …
    pub subtype: Option<String>,
    /// Slack keeps it from the message list (a deleted message's leftover).
    pub hidden: Option<bool>,
    /// Block Kit: what bots post, and the rich text people write.
    pub blocks: Option<serde_json::Value>,
    /// Legacy attachments (bots, unfurls).
    pub attachments: Option<serde_json::Value>,
    #[serde(default, deserialize_with = "lenient")]
    pub files: Option<Vec<File>>,
    /// A bot's message: the bot's id and the name it posts as.
    pub bot_id: Option<String>,
    pub username: Option<String>,
    /// The team of the one who posted (in a channel shared with another organization, maybe
    /// another than the workspace's).
    pub team: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub bot_profile: Option<BotProfile>,
    /// The picture a bot's message is posted with, when it is given for the message itself.
    #[serde(default, deserialize_with = "loose")]
    pub icons: Option<Icons>,
    /// What a notice of a conversation's change carries: the topic or description set, the
    /// name it was given and the one it had.
    #[serde(default, deserialize_with = "loose")]
    pub topic: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub purpose: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub old_name: Option<String>,
    /// The id the client that sent it gave it (Slack's own clients give one); any value is
    /// read, a valid one kept ([`slakio_core::model::ClientMsgId::parse`]).
    #[serde(default, deserialize_with = "loose")]
    pub client_msg_id: Option<String>,
    /// Its thread's own message's ts: another's for a reply, its own for that message itself.
    #[serde(default, deserialize_with = "loose")]
    pub thread_ts: Option<String>,
}

/// A file shared with a message: what its card shows, and where it is downloaded from.
#[derive(Debug, Deserialize)]
pub struct File {
    pub id: Option<String>,
    pub name: Option<String>,
    pub title: Option<String>,
    /// Its kind in words (`PDF`), else its short kind (`pdf`).
    pub pretty_type: Option<String>,
    pub filetype: Option<String>,
    /// A number of bytes (anything else is left unsaid).
    pub size: Option<serde_json::Value>,
    pub url_private_download: Option<String>,
    /// `hosted`, `snippet`, `external`, `tombstone` (deleted), `hidden_by_limit`, …
    pub mode: Option<String>,
    pub is_external: Option<bool>,
    /// Smaller copies of a picture, on the file host (`thumb_480` is 480 pixels on its longer
    /// side, at most).
    pub thumb_160: Option<String>,
    pub thumb_360: Option<String>,
    pub thumb_480: Option<String>,
    pub thumb_720: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Reaction {
    pub name: String,
    pub count: Option<u32>,
    #[serde(default, deserialize_with = "lenient")]
    pub users: Option<Vec<String>>,
    #[serde(default, deserialize_with = "loose")]
    pub url: Option<String>,
}
