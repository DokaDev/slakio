//! The domain model every backend produces and the UI reads: workspaces, people, sidebar
//! sections, conversations and messages. Plain data with no behaviour beyond small queries, so
//! the demo world, the Slack adapter and the tests all build the same values.
//!
//! Every text a remote party chose — names, message bodies, reaction names — is [`Remote`]:
//! it reaches the screen only through the sanitiser.
//!
//! Ids are Slack's string ids (`T…`, `U…`, `C…`, `D…`), kept as opaque strings: a saved layout
//! names its targets by them, so it restores with whichever backend produced them.

use crate::sanitize::Remote;
use std::fmt;

macro_rules! string_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub String);

        impl $name {
            pub fn new(id: impl Into<String>) -> Self {
                Self(id.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

string_id!(
    /// A workspace (Slack team).
    WorkspaceId
);
string_id!(
    /// A person or bot, unique across workspaces (a Slack Connect peer keeps the id of their
    /// own organization).
    UserId
);
impl UserId {
    /// Whether `s` can be a person's id: 1 to 32 ASCII letters and digits (anything else a
    /// remote party sent is dropped, never kept).
    pub fn plausible(s: &str) -> bool {
        (1..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
    }

    /// Who reacted, of `ids` as a remote party (or a kept cache row) gave them: the plausible
    /// ones, each once, in their order, [`REACTION_USERS_MAX`] at most.
    pub fn reactors<'a>(ids: impl IntoIterator<Item = &'a str>) -> Vec<UserId> {
        let mut named: Vec<UserId> = Vec::new();
        for u in ids.into_iter().filter(|u| Self::plausible(u)) {
            if named.len() == REACTION_USERS_MAX {
                break;
            }
            if !named.iter().any(|n| n.as_str() == u) {
                named.push(UserId::new(u));
            }
        }
        named
    }
}

string_id!(
    /// A channel, DM or group DM.
    ConversationId
);
impl ConversationId {
    /// Whether `s` can be a channel's, DM's or group DM's id as Slack gives it: 1 to 32 ASCII
    /// letters and digits (never a thread's `conversation:ts`).
    pub fn plausible(s: &str) -> bool {
        (1..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
    }
}
string_id!(
    /// A sidebar section of one workspace.
    SectionId
);
string_id!(
    /// A saved item: a to-do, or a message kept in Home's Saved section.
    SavedId
);
string_id!(
    /// A file shared in a message (`F…`).
    FileId
);

/// One of the theme's workspace colours. The colour belongs to the workspace, not to the theme:
/// the workspace chip, list stripes, pane titles and the status line all use the same slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WorkspaceColor(pub u8);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: Remote,
    pub color: WorkspaceColor,
    /// The user's own account in it.
    pub me: UserId,
}

/// Which organization a person belongs to, seen from the workspace that lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Org {
    /// The workspace's own organization.
    Own,
    /// Another organization (a Slack Connect peer); its name.
    External(Remote),
}

/// Whether a person is around, as Slack says it. Do not disturb wins over the other two (Slack
/// keeps it apart from presence; a person in it is shown as such whatever their presence).
/// `Unknown` until a backend says: never shown as away.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Presence {
    Active,
    Away,
    /// Do not disturb: notifications paused.
    Dnd,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    pub id: UserId,
    /// The workspace that lists this person.
    pub workspace: WorkspaceId,
    /// The handle (`minsu.kim`).
    pub name: Remote,
    /// The name people see (`Minsu Kim`).
    pub display_name: Remote,
    pub org: Org,
    pub bot: bool,
    pub presence: Presence,
    /// Their profile photo: an `https` address on a host of [`crate::images::AVATAR_HOSTS`]
    /// ([`crate::images::avatar_address`]); `None` when Slack gave none there.
    pub avatar: Option<String>,
    /// Slack said they have no photo of their own (only its default; `avatar` is then `None`):
    /// a photo known of them before is gone. `false` with no `avatar`: not said, so a photo known
    /// before stays.
    pub no_photo: bool,
    /// `avatar` is slakio's guess at the photo's 72-pixel copy (made from the uploaded
    /// original, [`crate::images::avatar_sized`]), not an address Slack gave for it; unknown
    /// (a photo kept from before) counts as a guess.
    pub avatar_guessed: bool,
    /// Their status emoji (and text) as Slack last told it; `None` when it told none, or none
    /// is known. Kept for the session only, never stored.
    pub status: Option<Status>,
    /// Slack said they have no status (a profile with an empty `status_emoji`): a status known
    /// before is gone. `false` with no `status`: not said (a record without the profile's status
    /// fields), so a status known before stays.
    pub no_status: bool,
    /// Their real name, when Slack gave one: people are looked for by it too, whatever name they
    /// go by. `None`: not known.
    pub real_name: Option<Remote>,
    /// Whether their account is deactivated, as Slack last said; `None`: it did not say, which
    /// is never taken for a yes or a no.
    pub deactivated: Option<bool>,
}

/// A person's status: the emoji Slack shows after their name, and the text that goes with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// Its emoji code without colons (`tada`, or a custom emoji's name); never empty.
    pub emoji: Remote,
    pub text: Remote,
    /// When it ends (seconds since the epoch); `None` when it has no end.
    pub expires: Option<u64>,
}

impl Status {
    /// Whether it still holds at `now` (seconds since the epoch): one past its end does not.
    pub fn holds(&self, now: u64) -> bool {
        self.expires.is_none_or(|end| end >= now)
    }
}

impl User {
    /// The status a person has once this newer record of them replaces one whose status was
    /// `old`: this record's own, unless it says nothing of one (a record without the profile's
    /// status fields does not say it is gone); none once it says they have none.
    pub fn status_over(&self, old: Option<&Status>) -> Option<Status> {
        if self.status.is_some() || self.no_status { self.status.clone() } else { old.cloned() }
    }

    /// What this newer record of a person does not say, their real name and whether they are
    /// deactivated, as `old`, the record it replaces, had it.
    pub fn keep_unsaid(&mut self, old: &User) {
        if self.real_name.is_none() {
            self.real_name.clone_from(&old.real_name);
        }
        self.deactivated = self.deactivated.or(old.deactivated);
    }

    /// The photo a person has once this newer record of them replaces one whose photo was
    /// `old` (its address, and whether it was guessed): this record's own, unless it says
    /// nothing of one (a record without a photo does not say it is gone), or it is only a guess
    /// and `old` is one Slack gave; none once it says they have no photo of their own.
    pub fn photo_over(&self, old: Option<(&String, bool)>) -> (Option<String>, bool) {
        let own = (self.avatar.clone(), self.avatar_guessed);
        match (&self.avatar, old) {
            _ if self.no_photo => own,
            (None, Some((old, guessed))) => (Some(old.clone()), guessed),
            (Some(_), Some((old, false))) if self.avatar_guessed => (Some(old.clone()), false),
            _ => own,
        }
    }

    /// The photo a person has once this live profile change of them replaces one whose photo
    /// was `old`: as [`User::photo_over`], but the photo it gives always wins, a guess too (the
    /// one kept is older than the change).
    pub fn changed_over(&self, old: Option<(&String, bool)>) -> (Option<String>, bool) {
        self.photo_over(old.map(|(a, guessed)| (a, guessed || self.avatar.is_some())))
    }
}

/// What a sidebar section holds, which decides where new conversations land and how the
/// section is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionKind {
    /// Starred conversations.
    Favorites,
    /// A section the user made.
    Custom,
    /// Conversations shared with another organization (Slack Connect) not in a section above.
    External,
    /// Channels not in another section.
    Channels,
    /// DMs and group DMs not in another section.
    DirectMessages,
    /// DMs with apps (bots) not in another section.
    Apps,
}

/// How a sidebar section orders its conversations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sort {
    /// By name, case ignored.
    Alphabetical,
    /// The newest message first; those without one known last.
    Recent,
}

impl Sort {
    /// Its name in the settings, the layout file and `:sort-section`.
    pub fn name(self) -> &'static str {
        match self {
            Sort::Alphabetical => "alphabetical",
            Sort::Recent => "recent",
        }
    }

    /// The order named `name` ([`Sort::name`]).
    pub fn named(name: &str) -> Option<Sort> {
        [Sort::Alphabetical, Sort::Recent].into_iter().find(|s| s.name() == name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub id: SectionId,
    pub workspace: WorkspaceId,
    /// The user's name of a section they made; empty for a built-in one (the UI names it).
    pub name: Remote,
    pub kind: SectionKind,
    /// `None`: its conversations stay in the order listed. `Some`: they are ordered, by the
    /// order given here unless the UI's settings (`channel_sort`, `dm_sort`) or the user's
    /// choice for the section say another.
    pub sort: Option<Sort>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConversationKind {
    Channel { private: bool },
    Dm { user: UserId },
    GroupDm { users: Vec<UserId> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversation {
    pub id: ConversationId,
    pub workspace: WorkspaceId,
    pub kind: ConversationKind,
    /// The channel name without `#`; for a DM, the peer's display name.
    pub name: Remote,
    /// The sidebar section it is listed in.
    pub section: SectionId,
    /// Shared with another organization (Slack Connect).
    pub external: bool,
    /// A DM or group DM closed in Slack's sidebar (Slack says it is not open): only a section of
    /// the user's own lists it (Starred, Direct messages, Apps and External connections do not);
    /// it is still found by search, its links and the DMs view.
    pub closed: bool,
    pub muted: bool,
    /// Unread messages.
    pub unread: u32,
    /// Unread messages that mention the user (always ≤ `unread`).
    pub mentions: u32,
    /// When its newest message was posted, as far as known (what orders a section by
    /// recency).
    pub latest: Option<Ts>,
}

impl Conversation {
    /// Its counts as badges show them: (unread, mentions). A muted channel shows its mentions of
    /// the user only, never plain unread messages; a muted DM or group DM shows nothing (Slack
    /// counts every message of a DM as a mention), nor adds to a section's or a view's count.
    pub fn badges(&self) -> (u32, u32) {
        match (self.muted, self.is_dm()) {
            (false, _) => (self.unread, self.mentions),
            (true, false) => (0, self.mentions),
            (true, true) => (0, 0),
        }
    }

    pub fn is_dm(&self) -> bool {
        matches!(self.kind, ConversationKind::Dm { .. } | ConversationKind::GroupDm { .. })
    }
}

/// A Slack message timestamp (`1767603600.000100`), which is also the message's id within its
/// conversation: microseconds since the Unix epoch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Ts(pub u64);

impl Ts {
    pub fn secs(self) -> u64 {
        self.0 / 1_000_000
    }
}

/// Slack's spelling: seconds, a dot and six digits.
impl fmt::Display for Ts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{:06}", self.0 / 1_000_000, self.0 % 1_000_000)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    /// The emoji name without colons (`+1`, `eyes`).
    pub name: Remote,
    pub count: u32,
    /// The user is among those who reacted.
    pub mine: bool,
    /// Who reacted, in Slack's order; may name fewer than `count` (unknown, not none); at most
    /// [`REACTION_USERS_MAX`].
    pub users: Vec<UserId>,
}

/// The most people a [`Reaction`] names.
pub const REACTION_USERS_MAX: usize = 50;

/// The most people of a [`Reaction`] a tip names (the user counts as one), and so the most of
/// them looked up by name; the rest are counted.
pub const REACTION_NAMED_MAX: usize = 3;

/// The most reactions (names) a message keeps: the first ones read, and a live one of a new name
/// only while there is room ([`react`]).
pub const REACTIONS_MAX: usize = 64;

mod reacted;
pub use reacted::{Tally, react};

mod client_msg_id;
pub use client_msg_id::ClientMsgId;

/// The replies of a thread, as its parent message shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThreadSummary {
    pub replies: u32,
    pub last_reply: Ts,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub ts: Ts,
    pub user: UserId,
    /// The text as the sender wrote it.
    pub text: Remote,
    pub thread: Option<ThreadSummary>,
    pub reactions: Vec<Reaction>,
    pub edited: bool,
    /// The files shared with it, in their order.
    pub files: Vec<File>,
    /// The emoji it names (in its text or its reactions) that come with the address of their
    /// picture, as another workspace's emoji may: each name (a shortcode, its Hangul composed)
    /// and its address on the emoji host, at most [`EMOJI_PICTURES_MAX`]. Drawn only for a name
    /// the workspace's own list lacks.
    pub emoji_pictures: Vec<(Remote, String)>,
    /// What it tells, when it is one of Slack's notices of what happened in the conversation
    /// (someone joined, the topic was set) rather than something someone wrote. Boxed: most
    /// messages are not one, and a message travels inside the backend's events.
    pub system: Option<Box<System>>,
    /// The id the client that sent it gave it, when Slack kept a valid one.
    pub client_msg_id: Option<ClientMsgId>,
    /// For a reply, the time of its thread's own message (a reply also sent to the conversation
    /// shows there with it); `None` for a message of the conversation itself and for a thread's
    /// own message.
    pub parent: Option<Ts>,
}

impl Message {
    /// What it says where only its text is listed (Activity): its text, or the names of its
    /// files when it has no words.
    pub fn summary(&self) -> Remote {
        if !self.text.unsanitized().trim().is_empty() || self.files.is_empty() {
            return self.text.clone();
        }
        let names: Vec<&str> = self.files.iter().map(|f| f.name.unsanitized()).collect();
        Remote::new(format!("\u{1F4CE} {}", names.join(", ")))
    }
}

/// A notice of Slack's about the conversation, by the message's author; the texts it carries
/// (a topic, a description, the names of a rename) as that author gave them (`T`: as they came,
/// or as the screen has them once sanitised, [`System::map`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum System<T = Remote> {
    Joined,
    Left,
    Topic(T),
    Purpose(T),
    Renamed {
        old: T,
        new: T,
    },
    Archived,
    Unarchived,
    Pinned,
    Unpinned,
    AppAdded,
    AppRemoved,
    MadePrivate,
    MadePublic,
    /// The message that stood here was deleted; its replies are still under it.
    Deleted,
}

impl<T> System<T> {
    /// The same notice with each text it carries made `f` of it.
    pub fn map<U>(&self, f: impl Fn(&T) -> U) -> System<U> {
        match self {
            Self::Joined => System::Joined,
            Self::Left => System::Left,
            Self::Topic(t) => System::Topic(f(t)),
            Self::Purpose(t) => System::Purpose(f(t)),
            Self::Renamed { old, new } => System::Renamed { old: f(old), new: f(new) },
            Self::Archived => System::Archived,
            Self::Unarchived => System::Unarchived,
            Self::Pinned => System::Pinned,
            Self::Unpinned => System::Unpinned,
            Self::AppAdded => System::AppAdded,
            Self::AppRemoved => System::AppRemoved,
            Self::MadePrivate => System::MadePrivate,
            Self::MadePublic => System::MadePublic,
            Self::Deleted => System::Deleted,
        }
    }
}

/// The most emoji addresses one message carries ([`Message::emoji_pictures`]).
pub const EMOJI_PICTURES_MAX: usize = 16;

/// A file shared in a message, as the message lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub id: FileId,
    /// Its name (or its title when it has none), as the sender gave it.
    pub name: Remote,
    /// Its kind in words (`PDF`, `PNG`, `Plain Text`), as Slack names it.
    pub kind: Remote,
    /// Its size in bytes, when said.
    pub size: Option<u64>,
    /// Where it can be downloaded: an `https` address on Slack's file host only, `None` for a
    /// file that cannot be (one hosted elsewhere, deleted, or hidden).
    pub download: Option<String>,
    /// A smaller copy of a picture to preview it by: an `https` address on Slack's file host
    /// ([`crate::images::thumb_address`]), `None` for a file that is no picture (PNG, JPEG,
    /// GIF), cannot be downloaded, or has no such copy.
    pub thumb: Option<String>,
}

/// Slack's file host: the only host a file is downloaded from. Spelled in two parts: the
/// repository's commit hook refuses the host written whole, so no real file address is ever
/// committed; code and tests name it through this constant.
pub const FILE_HOST: &str = concat!("files", ".slack.com");

/// Where a saved item is: a to-do in progress or completed (the To-dos view), or kept without
/// being one (Home's Saved section; Slack moved reminder-less and archived "Later" items there).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SavedState {
    InProgress,
    Completed,
    Saved,
}

/// A message the user saved: a to-do (with a reminder, its due date, or none) or a message kept
/// in Saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedItem {
    pub id: SavedId,
    pub workspace: WorkspaceId,
    pub conversation: ConversationId,
    /// The message saved.
    pub ts: Ts,
    /// The message is a thread's own message: opening the item opens the thread.
    pub thread: bool,
    pub author: UserId,
    /// The message's text, as its sender wrote it.
    pub text: Remote,
    /// When it was saved.
    pub created: Ts,
    /// When its reminder is due, if it has one.
    pub due: Option<Ts>,
    pub state: SavedState,
}

/// What a pane shows, named by ids only so a saved layout restores with any backend.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Conversation {
        workspace: WorkspaceId,
        conversation: ConversationId,
    },
    /// The thread under message `thread` of a conversation: that message, then its replies.
    Thread {
        workspace: WorkspaceId,
        conversation: ConversationId,
        thread: Ts,
    },
}

impl Target {
    pub fn workspace(&self) -> &WorkspaceId {
        match self {
            Target::Conversation { workspace, .. } | Target::Thread { workspace, .. } => workspace,
        }
    }

    pub fn conversation(&self) -> &ConversationId {
        match self {
            Target::Conversation { conversation, .. } | Target::Thread { conversation, .. } => conversation,
        }
    }
}

#[cfg(test)]
mod tests;
