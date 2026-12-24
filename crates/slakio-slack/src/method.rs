//! The methods slakio may call, and nothing else. A read is built from a [`Method`], so a method
//! that is not listed here cannot be asked for; a name that comes in as text ([`Method::parse`])
//! is refused before anything is sent, counted or opened. The few methods that change something
//! ([`WriteMethod`]) are a type of their own: none of them can be named as text, and one is sent
//! only through the client's write, built from typed ids.
//!
//! None of these changes anything in Slack, and none lists a whole directory (`users.list`,
//! `conversations.list`): what the client knows is looked up by id, in batches. The one search
//! (`search.messages`) lists only messages the user can read already, a page at a time, when
//! the user asks; so does Activity (`activity.feed`, the user's own notices), whose messages'
//! texts are looked up by id (`messages.list`, only those the page names).

use crate::error::SlackError;

/// A read-only method of Slack's web API, or of its edge cache (`edgeapi`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Method {
    ClientUserBoot,
    ClientCounts,
    ClientShouldReload,
    ConversationsView,
    ConversationsHistory,
    ConversationsReplies,
    ConversationsInfo,
    UsersInfo,
    UsersPrefsGet,
    UsersChannelSectionsList,
    EmojiList,
    StarsList,
    UsergroupsList,
    DndInfo,
    DndTeamInfo,
    /// The edge cache's channel lookup by id and version.
    EdgeChannelsInfo,
    /// The edge cache's people lookup by id and version.
    EdgeUsersInfo,
    /// Messages a query finds (read only: it lists what the user can already read).
    SearchMessages,
    /// A page of the user's Activity: what each notice is about, by id (read only: nothing is
    /// marked read).
    ActivityFeed,
    /// The messages named by id, conversation by conversation (Activity's texts).
    MessagesList,
}

impl Method {
    /// Every allowed method.
    pub const ALL: &[Method] = &[
        Method::ClientUserBoot,
        Method::ClientCounts,
        Method::ClientShouldReload,
        Method::ConversationsView,
        Method::ConversationsHistory,
        Method::ConversationsReplies,
        Method::ConversationsInfo,
        Method::UsersInfo,
        Method::UsersPrefsGet,
        Method::UsersChannelSectionsList,
        Method::EmojiList,
        Method::StarsList,
        Method::UsergroupsList,
        Method::DndInfo,
        Method::DndTeamInfo,
        Method::EdgeChannelsInfo,
        Method::EdgeUsersInfo,
        Method::SearchMessages,
        Method::ActivityFeed,
        Method::MessagesList,
    ];

    /// The method's name: the last part of its URL (`client.userBoot`, `channels/info`).
    pub fn name(self) -> &'static str {
        match self {
            Method::ClientUserBoot => "client.userBoot",
            Method::ClientCounts => "client.counts",
            Method::ClientShouldReload => "client.shouldReload",
            Method::ConversationsView => "conversations.view",
            Method::ConversationsHistory => "conversations.history",
            Method::ConversationsReplies => "conversations.replies",
            Method::ConversationsInfo => "conversations.info",
            Method::UsersInfo => "users.info",
            Method::UsersPrefsGet => "users.prefs.get",
            Method::UsersChannelSectionsList => "users.channelSections.list",
            Method::EmojiList => "emoji.list",
            Method::StarsList => "stars.list",
            Method::UsergroupsList => "usergroups.list",
            Method::DndInfo => "dnd.info",
            Method::DndTeamInfo => "dnd.teamInfo",
            Method::EdgeChannelsInfo => "channels/info",
            Method::EdgeUsersInfo => "users/info",
            Method::SearchMessages => "search.messages",
            Method::ActivityFeed => "activity.feed",
            Method::MessagesList => "messages.list",
        }
    }

    /// The method is on the edge cache, not the workspace API.
    pub fn edge(self) -> bool {
        matches!(self, Method::EdgeChannelsInfo | Method::EdgeUsersInfo)
    }

    /// The allowed method named `name`; any other name is refused, before any I/O.
    pub fn parse(name: &str) -> Result<Method, SlackError> {
        Method::ALL
            .iter()
            .copied()
            .find(|m| m.name() == name)
            .ok_or_else(|| SlackError::NotAllowed { method: name.chars().take(64).collect() })
    }

    /// The `_x_reason` the web client sends with this method; `None` for the methods it sends
    /// none with.
    pub(crate) fn reason(self) -> Option<&'static str> {
        Some(match self {
            Method::ConversationsView | Method::EdgeChannelsInfo | Method::EdgeUsersInfo => return None,
            Method::ClientUserBoot => "initial-data",
            Method::ClientShouldReload => "boot",
            Method::ClientCounts => "fetchClientCountsOnConnect",
            Method::ConversationsHistory => "message-pane/requestHistory",
            Method::UsersPrefsGet => "fetch-frecency-prefs",
            Method::DndInfo => "fetchAndUpsertDndForUsers-getDndTimesFor:self",
            _ => "conditional-fetch-manager",
        })
    }

    /// The web client sends `_x_mode=online` with this method. Only a method that has an
    /// `_x_reason` has one.
    pub(crate) fn sends_mode(self) -> bool {
        self.reason().is_some() && !matches!(self, Method::ClientUserBoot | Method::ClientShouldReload)
    }
}

/// A method that changes something in Slack: only these may ever be sent, and only through the
/// client's write ([`crate::request::WriteCall`]). There is no way from text to one of them: no
/// keymap, command, link or setting names a write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WriteMethod {
    /// Add the user's own reaction to a message.
    ReactionsAdd,
    /// Remove the user's own reaction from a message.
    ReactionsRemove,
    /// Post a message as the user (a new message or a thread reply).
    ChatPostMessage,
    /// Delete a message (the user's own: Slack lets an admin's session delete anyone's, so the
    /// backend looks at who wrote it first).
    ChatDelete,
}

impl WriteMethod {
    /// Every write that may be sent.
    pub const ALL: &[WriteMethod] = &[
        WriteMethod::ReactionsAdd,
        WriteMethod::ReactionsRemove,
        WriteMethod::ChatPostMessage,
        WriteMethod::ChatDelete,
    ];

    /// The method's name: the last part of its URL.
    pub fn name(self) -> &'static str {
        match self {
            WriteMethod::ReactionsAdd => "reactions.add",
            WriteMethod::ReactionsRemove => "reactions.remove",
            WriteMethod::ChatPostMessage => "chat.postMessage",
            WriteMethod::ChatDelete => "chat.delete",
        }
    }
}

#[cfg(test)]
mod tests;
