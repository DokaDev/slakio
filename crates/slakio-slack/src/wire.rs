//! The parts of Slack's answers the client reads, decoded tolerantly: unknown fields are
//! ignored, every field but an id is optional and stays `None` when missing (unknown, not
//! zero), and an entry of a list that cannot be read (no id, a wrong type) is left out instead
//! of failing the whole answer.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

/// A list whose unreadable entries are left out; `None` when the field is missing or not a list.
pub(crate) fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Option<Vec<T>>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(d)?;
    Ok(match value {
        Some(serde_json::Value::Array(items)) => {
            Some(items.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
        }
        _ => None,
    })
}

/// A value that cannot be read is `None`, not a failure of the whole answer.
pub(crate) fn loose<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Option<T>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(d)?;
    Ok(value.and_then(|v| serde_json::from_value(v).ok()))
}

/// `client.userBoot`.
#[derive(Debug, Default, Deserialize)]
pub struct UserBoot {
    #[serde(rename = "self")]
    pub me: Option<Me>,
    pub team: Option<Team>,
    #[serde(default, deserialize_with = "lenient")]
    pub channels: Option<Vec<Channel>>,
    #[serde(default, deserialize_with = "lenient")]
    pub ims: Option<Vec<Im>>,
    #[serde(default, deserialize_with = "loose")]
    pub prefs: Option<Prefs>,
    /// The user's own do-not-disturb times.
    #[serde(default, deserialize_with = "loose")]
    pub dnd: Option<Dnd>,
    /// The ids of the conversations the user starred.
    #[serde(default, deserialize_with = "lenient")]
    pub starred: Option<Vec<String>>,
    /// The ids of the DMs and group DMs open in the sidebar.
    #[serde(default, deserialize_with = "lenient")]
    pub is_open: Option<Vec<String>>,
}

/// The user's preferences, of which the client reads the conversations muted.
#[derive(Debug, Default, Deserialize)]
pub struct Prefs {
    /// Notification preferences as JSON in a string: `{"channels": {"C1": {"muted": true}}}`.
    pub all_notifications_prefs: Option<String>,
    /// The older spelling: ids, comma-separated.
    pub muted_channels: Option<String>,
}

impl Prefs {
    /// The ids of the conversations muted, by either spelling; unreadable parts are left out.
    pub fn muted(&self) -> std::collections::HashSet<String> {
        let mut out: std::collections::HashSet<String> = self
            .muted_channels
            .as_deref()
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .collect();
        let all: Option<serde_json::Value> =
            self.all_notifications_prefs.as_deref().and_then(|s| serde_json::from_str(s).ok());
        if let Some(channels) = all.as_ref().and_then(|v| v.get("channels")).and_then(serde_json::Value::as_object) {
            for (id, prefs) in channels {
                match prefs.get("muted").and_then(serde_json::Value::as_bool) {
                    Some(true) => {
                        out.insert(id.clone());
                    }
                    // The newer spelling says it is not muted: it is not.
                    Some(false) => {
                        out.remove(id);
                    }
                    None => {}
                }
            }
        }
        out
    }
}

/// Someone's do-not-disturb times (seconds since the Unix epoch).
#[derive(Debug, Default, Deserialize)]
pub struct Dnd {
    pub dnd_enabled: Option<bool>,
    pub next_dnd_start_ts: Option<u64>,
    pub next_dnd_end_ts: Option<u64>,
    pub snooze_enabled: Option<bool>,
    pub snooze_endtime: Option<u64>,
}

impl Dnd {
    /// In do not disturb at `now` (seconds); `None` when Slack said too little to tell.
    pub fn active(&self, now: u64) -> Option<bool> {
        if self.snooze_enabled == Some(true) && self.snooze_endtime.is_some_and(|end| now < end) {
            return Some(true);
        }
        match (self.dnd_enabled?, self.next_dnd_start_ts, self.next_dnd_end_ts) {
            (false, _, _) => Some(false),
            (true, Some(start), Some(end)) => Some(start <= now && now < end),
            (true, _, _) => None,
        }
    }
}

/// `dnd.teamInfo`: people's do-not-disturb times by id.
#[derive(Debug, Default, Deserialize)]
pub struct DndTeam {
    #[serde(default, deserialize_with = "loose")]
    pub users: Option<std::collections::HashMap<String, serde_json::Value>>,
}

#[derive(Debug, Deserialize)]
pub struct Me {
    pub id: String,
    pub name: Option<String>,
    /// The user's own profile, when the start bundle carries it (one that cannot be read is
    /// none).
    #[serde(default, deserialize_with = "loose")]
    pub profile: Option<Profile>,
}

#[derive(Debug, Deserialize)]
pub struct Team {
    pub id: String,
    pub name: Option<String>,
    /// The organization (Enterprise Grid) the workspace belongs to, when one.
    #[serde(default, deserialize_with = "loose")]
    pub enterprise_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Channel {
    pub id: String,
    pub name: Option<String>,
    pub is_private: Option<bool>,
    pub is_mpim: Option<bool>,
    /// Shared with another organization (Slack Connect); a value that is not a bool is unknown,
    /// so not shared, and leaves the channel listed.
    #[serde(default, deserialize_with = "loose")]
    pub is_ext_shared: Option<bool>,
    pub is_archived: Option<bool>,
    /// Shared with another workspace of the same organization (not Slack Connect).
    pub is_org_shared: Option<bool>,
    #[serde(default, deserialize_with = "loose")]
    pub is_starred: Option<bool>,
    /// A group DM's people, the user among them.
    #[serde(default, deserialize_with = "lenient")]
    pub members: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct Im {
    pub id: String,
    pub user: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub is_starred: Option<bool>,
    /// With a person of another organization (Slack Connect).
    #[serde(default, deserialize_with = "loose")]
    pub is_ext_shared: Option<bool>,
    #[serde(default, deserialize_with = "lenient")]
    pub connected_team_ids: Option<Vec<String>>,
    #[serde(default, deserialize_with = "loose")]
    pub is_open: Option<bool>,
    /// When it last changed: milliseconds since the Unix epoch, as Slack gives it.
    #[serde(default, deserialize_with = "loose")]
    pub updated: Option<serde_json::Value>,
}

/// `client.counts`.
#[derive(Debug, Default, Deserialize)]
pub struct Counts {
    #[serde(default, deserialize_with = "lenient")]
    pub channels: Option<Vec<Count>>,
    #[serde(default, deserialize_with = "lenient")]
    pub mpims: Option<Vec<Count>>,
    #[serde(default, deserialize_with = "lenient")]
    pub ims: Option<Vec<Count>>,
}

#[derive(Debug, Deserialize)]
pub struct Count {
    pub id: String,
    pub has_unreads: Option<bool>,
    pub mention_count: Option<u32>,
    /// Its newest message's timestamp, when Slack gives it.
    #[serde(default, deserialize_with = "loose")]
    pub latest: Option<String>,
}

/// `conversations.view`: the conversation's newest messages under `history`, and (some of)
/// their authors.
#[derive(Debug, Default, Deserialize)]
pub struct View {
    pub history: Option<History>,
    #[serde(default, deserialize_with = "lenient")]
    pub users: Option<Vec<Person>>,
}

/// A person, as a view and the edge cache's `users/info` describe one.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Person {
    pub id: String,
    pub team_id: Option<String>,
    pub name: Option<String>,
    pub real_name: Option<String>,
    pub is_bot: Option<bool>,
    /// One that cannot be read is none: the person is kept, by name.
    #[serde(default, deserialize_with = "loose")]
    pub profile: Option<Profile>,
}

/// How a photo field's address is taken ([`Profile::candidates`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// As given, on an avatar host ([`slakio_core::images::avatar_address`]).
    AsGiven,
    /// As its 72-pixel copy on the avatar host ([`slakio_core::images::avatar_sized`]).
    Sized,
}

/// A person's profile: each field that cannot be read is none, not the whole profile.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Profile {
    #[serde(default, deserialize_with = "loose")]
    pub display_name: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub real_name: Option<String>,
    /// The profile photo in its sizes (pixels square) and as uploaded (`image_original`, the only
    /// one the edge cache and the start bundle carry).
    #[serde(default, deserialize_with = "loose")]
    pub image_72: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub image_48: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub image_192: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub image_512: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub image_original: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub image_1024: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub image_32: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub image_24: Option<String>,
    /// `false`: the person has no photo of their own (only Slack's default): none is fetched.
    #[serde(default, deserialize_with = "loose")]
    pub is_custom_image: Option<bool>,
    /// The status emoji (`:tada:`); empty when the person has no status.
    #[serde(default, deserialize_with = "loose")]
    pub status_emoji: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub status_text: Option<String>,
    /// When the status ends (seconds since the epoch); `0` when it has no end.
    #[serde(default, deserialize_with = "loose")]
    pub status_expiration: Option<u64>,
}

impl Profile {
    /// The photo fields, best first, each with how its address is taken: 72 and 48 pixels, the
    /// larger ones, the original (only as its 72-pixel copy, [`slakio_core::images::avatar_sized`]:
    /// as uploaded it may be larger than slakio fetches), the largest, the smaller ones.
    pub fn candidates(&self) -> [(&'static str, Option<&str>, Taken); 8] {
        [
            ("image_72", self.image_72.as_deref(), Taken::AsGiven),
            ("image_48", self.image_48.as_deref(), Taken::AsGiven),
            ("image_192", self.image_192.as_deref(), Taken::AsGiven),
            ("image_512", self.image_512.as_deref(), Taken::AsGiven),
            ("image_original", self.image_original.as_deref(), Taken::Sized),
            ("image_1024", self.image_1024.as_deref(), Taken::AsGiven),
            ("image_32", self.image_32.as_deref(), Taken::AsGiven),
            ("image_24", self.image_24.as_deref(), Taken::AsGiven),
        ]
    }

    /// The first photo field Slack gave, and its address as given.
    pub fn given(&self) -> Option<(&'static str, &str)> {
        self.candidates().into_iter().find_map(|(f, u, _)| u.map(|u| (f, u)))
    }

    /// The profile photo and the field it came from: the first of [`Profile::candidates`] on an
    /// avatar host ([`slakio_core::images::avatar_address`]); none when the person has no photo
    /// of their own (`is_custom_image` false).
    pub fn photo(&self) -> Option<(&'static str, String)> {
        if self.not_custom() {
            return None;
        }
        self.candidates().into_iter().find_map(|(field, url, taken)| {
            let url = url?;
            let kept = match taken {
                Taken::AsGiven => slakio_core::images::avatar_address(url),
                Taken::Sized => slakio_core::images::avatar_sized(url),
            };
            kept.map(|k| (field, k))
        })
    }

    /// The profile photo ([`Profile::photo`]).
    pub fn avatar(&self) -> Option<String> {
        self.photo().map(|(_, a)| a)
    }

    /// Slack says the person has no photo of their own (`is_custom_image` false): a photo known
    /// of them before is gone. Not said (no such field) is not the same.
    pub fn not_custom(&self) -> bool {
        self.is_custom_image == Some(false)
    }

    /// The status the profile tells: `Some(None)` when it says the person has none (an empty
    /// `status_emoji`), `None` when it does not say (no `status_emoji`, or one that cannot be
    /// read: unknown, not none). A text that cannot be read is empty; an end that cannot be read,
    /// or `0`, is none.
    pub fn status(&self) -> Option<Option<slakio_core::model::Status>> {
        let emoji = self.status_emoji.as_deref()?.trim().trim_matches(':');
        Some((!emoji.is_empty()).then(|| slakio_core::model::Status {
            emoji: slakio_core::sanitize::Remote::new(emoji),
            text: slakio_core::sanitize::Remote::new(self.status_text.clone().unwrap_or_default()),
            expires: self.status_expiration.filter(|&end| end > 0),
        }))
    }
}

impl Person {
    /// The name people see: the display name, else the real name, else the handle; `None`
    /// when Slack gave none (an empty one is none).
    pub fn shown_name(&self) -> Option<&str> {
        let p = self.profile.as_ref();
        [
            p.and_then(|p| p.display_name.as_deref()),
            p.and_then(|p| p.real_name.as_deref()),
            self.real_name.as_deref(),
            self.name.as_deref(),
        ]
        .into_iter()
        .flatten()
        .find(|n| !n.trim().is_empty())
    }
}

/// The edge cache's `users/info`.
#[derive(Debug, Default, Deserialize)]
pub struct EdgeUsers {
    #[serde(default, deserialize_with = "lenient")]
    pub results: Option<Vec<Person>>,
    /// The ids it does not know.
    #[serde(default, deserialize_with = "lenient")]
    pub failed_ids: Option<Vec<String>>,
    /// The ids it has no answer for yet (asked again later).
    #[serde(default, deserialize_with = "lenient")]
    pub pending_ids: Option<Vec<String>>,
}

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

/// `search.messages`: one page of the messages a query found.
#[derive(Debug, Default, Deserialize)]
pub struct Search {
    #[serde(default, deserialize_with = "loose")]
    pub messages: Option<SearchMessages>,
}

#[derive(Debug, Default, Deserialize)]
pub struct SearchMessages {
    #[serde(default, deserialize_with = "lenient")]
    pub matches: Option<Vec<SearchMatch>>,
    pub total: Option<u32>,
    #[serde(default, deserialize_with = "loose")]
    pub paging: Option<Paging>,
}

/// Which page this is, of how many.
#[derive(Debug, Default, Deserialize)]
pub struct Paging {
    pub page: Option<u32>,
    pub pages: Option<u32>,
    pub total: Option<u32>,
}

/// A message found: where, by whom, its text (the words matched marked), its web link.
#[derive(Debug, Deserialize)]
pub struct SearchMatch {
    pub ts: String,
    #[serde(default, deserialize_with = "loose")]
    pub channel: Option<SearchChannel>,
    pub user: Option<String>,
    pub username: Option<String>,
    pub text: Option<String>,
    pub permalink: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SearchChannel {
    pub id: String,
    pub name: Option<String>,
}

/// `activity.feed`: one page of the user's notices, each naming what it is about by id.
#[derive(Debug, Default, Deserialize)]
pub struct Activity {
    #[serde(default, deserialize_with = "lenient")]
    pub items: Option<Vec<ActivityItem>>,
    #[serde(default, deserialize_with = "loose")]
    pub response_metadata: Option<Metadata>,
}

#[derive(Debug, Deserialize)]
pub struct ActivityItem {
    pub key: String,
    pub is_unread: Option<bool>,
    pub feed_ts: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub item: Option<ActivityInner>,
}

/// What a notice is about; its shape depends on its `type`.
#[derive(Debug, Default, Deserialize)]
pub struct ActivityInner {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub message: Option<ActivityMessage>,
    #[serde(default, deserialize_with = "loose")]
    pub reaction: Option<ActivityReaction>,
    #[serde(default, deserialize_with = "loose")]
    pub bundle_info: Option<ActivityBundle>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ActivityMessage {
    pub ts: Option<String>,
    pub channel: Option<String>,
    pub author_user_id: Option<String>,
    pub thread_ts: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ActivityReaction {
    pub user: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ActivityBundle {
    #[serde(default, deserialize_with = "loose")]
    pub payload: Option<ActivityPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ActivityPayload {
    #[serde(default, deserialize_with = "loose")]
    pub thread_entry: Option<ThreadEntry>,
    #[serde(default, deserialize_with = "loose")]
    pub dm_entry: Option<LatestEntry>,
    #[serde(default, deserialize_with = "loose")]
    pub message: Option<ActivityMessage>,
}

/// A thread with new replies: its conversation, its own message, its newest reply.
#[derive(Debug, Default, Deserialize)]
pub struct ThreadEntry {
    pub channel_id: Option<String>,
    pub thread_ts: Option<String>,
    pub latest_ts: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct LatestEntry {
    #[serde(default, deserialize_with = "loose")]
    pub latest_message: Option<ActivityMessage>,
}

/// `messages.list`: the messages asked for by id, by conversation (each read on its own, so
/// one that cannot be read leaves the others).
#[derive(Debug, Default, Deserialize)]
pub struct MessagesList {
    #[serde(default, deserialize_with = "loose")]
    pub messages_data: Option<serde_json::Map<String, serde_json::Value>>,
}

mod icons;
mod stamps;
pub use icons::{BotProfile, Icons};
pub use stamps::{ts, updated};

#[cfg(test)]
mod tests;
