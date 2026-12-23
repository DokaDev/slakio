//! The protocol between the UI and a backend (the demo world now, Slack later): the UI sends
//! [`Request`]s and receives [`Event`]s, each tagged with the id ([`Generation`]) of the request
//! it answers so an answer that arrives after a newer request is dropped instead of drawn.
//!
//! The UI state never calls a backend: it queues requests, and the binary's loop delivers them
//! through a [`BackendHandle`] and hands the events back whenever they arrive (an answer may come
//! late, or never). Only one wiring file of the UI names a concrete backend.

use crate::model::{
    Conversation, ConversationId, File, FileId, Message, SavedId, SavedItem, Section, SectionId, Target, Ts, User,
    UserId, Workspace, WorkspaceId,
};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc;

mod activity;
mod change;
mod post;
mod sections;
mod write;
pub use activity::{ACTIVITY_PAGE, CURSOR_MAX, Feed, Notice, NoticeKind};
pub use change::{Basis, Changed, Current, Is, Kind, MessageChange, NotChanged, Original, What};
pub use post::{Post, Posted, RECHECK_LIMIT, RECHECK_PAGES, Rechecked};
pub use write::{Reacted, UNREAD_CONVERSATION, UNREAD_THREAD, Write, WriteOutcome, refused};

/// Which request an event answers. The UI bumps it for every new request of the same kind and
/// drops events of an older one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Generation(pub u64);

impl Generation {
    /// What an event no request asked for carries ([`Event::Live`]): no request has it.
    pub const PUSHED: Generation = Generation(0);

    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// What a backend can do, so the UI offers only that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    /// The data is invented (the demo): the status line says so, and nothing reaches Slack.
    pub demo: bool,
    /// Nothing can be changed: a [`Command::Save`] is answered with [`FailKind::ReadOnly`], and
    /// the UI offers no change.
    pub read_only: bool,
    /// Reactions can be added and removed ([`Command::React`]); without it, one is refused
    /// before anything is sent. Apart from [`Capabilities::read_only`]: a backend that changes
    /// nothing else may still react.
    pub reactions: bool,
    /// Messages and thread replies can be sent ([`Command::Post`]) and the user's own deleted
    /// ([`Command::Change`]); without it, either is refused before anything is sent. Apart from [`Capabilities::read_only`]: a backend that saves
    /// nothing may still post.
    pub messages: bool,
}

/// A command, with the id its answers carry and the workspace it is about (`None`: every one).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub id: Generation,
    pub workspace: Option<WorkspaceId>,
    pub command: Command,
}

/// A request to the backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Load the workspaces, people, sidebar sections and conversations: of the request's
    /// workspace when it names one (answered with that workspace's part only), else of every
    /// workspace the backend has.
    Boot,
    /// Up to `limit` messages of `target` older than `before` (the newest when `None`). Answered
    /// with [`Event::History`].
    History { target: Target, before: Option<Ts>, limit: u32 },
    /// Change saved item `item` (Slack's `saved.update` / `saved.delete`). Answered with
    /// [`Event::Saved`], every saved item after the change.
    Save { item: SavedId, change: SavedChange },
    /// The newest `limit` messages of the conversation `target` again, after live updates were
    /// lost a while (they replay nothing): answered with [`Event::History`], read in the
    /// background. Unlike an open, it never waits for or supersedes one.
    Catchup { target: Target, limit: u32 },
    /// The messages of the conversation `target` around the message at `at` (a link opened):
    /// up to `limit` from it back, and the newer ones after it when they reach the newest. Answered
    /// with [`Event::History`]; a page whose newest messages are not among those read says so
    /// ([`Page::cut`]).
    Around { target: Target, at: Ts, limit: u32 },
    /// The messages of the conversation `target` around the first one written at `at` or after
    /// (a date asked for, `at` its start): up to `limit` of them, that one among them when it can
    /// be found in a few requests, else the oldest found after `at`. Answered with
    /// [`Event::History`]; like [`Command::Around`], a page whose newest messages are not among
    /// those read says so.
    Dated { target: Target, at: Ts, limit: u32 },
    /// Page `page` (from 1) of the messages of the request's workspace that `query` finds, in
    /// Slack's search words (`in:#channel`, `from:@name`, quotes), passed on as typed. Answered
    /// with [`Event::Found`].
    Search { query: String, page: u32 },
    /// A page of the request's workspace's Activity: the newest when `cursor` is `None`, else
    /// the one after the page whose [`Feed::next`] it is. Answered with [`Event::Activity`].
    Activity { cursor: Option<String> },
    /// Download `file` of the request's workspace into the folder `dir` (at most `max` bytes),
    /// saved as [`crate::download`] says. While it comes, [`Event::Progress`] says how much has;
    /// answered with [`Event::Downloaded`]. Nothing is opened.
    Download { file: File, dir: PathBuf, max: u64 },
    /// Stop download `request` (a [`Command::Download`] of the same workspace) while its bytes
    /// still come: nothing of it is kept, and it is answered `Failed` with
    /// [`FailKind::Cancelled`]. One already being put in place is saved all the same (its
    /// answer says so). Answered with [`Event::Cancelled`].
    Cancel { request: Generation },
    /// The picture at `source` (a thumbnail or a profile photo of the request's workspace), at
    /// most `max` bytes of it, as it came: answered with [`Event::Image`]. Read in the
    /// background; nothing is saved. One for the `list` (a DM row's photo, or one asked ahead)
    /// keeps to its part of the pictures' share, so the timeline's always have the rest.
    Image { source: crate::images::Source, max: u64, list: bool },
    /// The request's workspace's own emoji (Slack's `emoji.list`), read in the background:
    /// answered with [`Event::Emoji`].
    Emoji,
    /// The request's workspace's user groups (Slack's `usergroups.list`, without their members),
    /// read in the background: answered with [`Event::Groups`].
    Groups,
    /// Who the people `who` of the request's workspace are, by id: those a conversation's loaded
    /// messages mention, or who reacted to them, whom no one named yet. One request at most (the
    /// first [`NAMES_MAX`]), in the background: answered with [`Event::Names`].
    Names { who: Vec<crate::outgoing::Mentionable> },
    /// Add (`add`) or remove the user's own reaction `name` on the message at `ts` of
    /// `conversation` (a reply by its own `ts`) in the request's workspace, once: answered with
    /// [`Event::Reacted`], never `Failed`, and never sent again by the backend.
    React { conversation: ConversationId, ts: Ts, name: crate::emoji_name::EmojiName, add: bool },
    /// The message at `at` of `target` read again (a reply in its thread, `target` the thread),
    /// to settle a reaction whose outcome is unknown: answered with [`Event::History`], read in
    /// the background. Like a catch-up, it never waits for or supersedes a page of the target.
    Reread { target: Target, at: Ts },
    /// Send `post` once, as the user of the request's workspace (`Request::workspace` must name
    /// the post's): answered with [`Event::Posted`], never `Failed`, and never sent again by
    /// the backend.
    Post(Box<Post>),
    /// What `target` holds from `oldest` on (its newest when `None`), read again to settle a post
    /// whose end is not known: answered with [`Event::Rechecked`], or `Failed`. Always asks
    /// Slack (never what was kept of a thread), in the background; it never supersedes nor is
    /// superseded, and nothing keeps its answer.
    Recheck { target: Target, oldest: Option<Ts> },
    /// The message at exactly `ts` of `target` as Slack has it now (a reply in its thread,
    /// `target` the thread: a conversation does not list one, so it would look gone there): answered
    /// with [`Event::Original`], or `Failed`. Always asks Slack, as something the user waits for.
    Original { target: Target, ts: Ts },
    /// Change a message of the user's own, once, after a look at it ([`MessageChange`]):
    /// answered with [`Event::Changed`], never `Failed`, and never sent again by the backend.
    Change(Box<MessageChange>),
}

/// The most people one [`Command::Names`] asks for.
pub const NAMES_MAX: usize = 80;

/// A change to a saved item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedChange {
    /// A to-do in progress is completed.
    Complete,
    /// A completed to-do is in progress again.
    Reopen,
    /// Out of To-dos into Saved; its reminder goes.
    MoveToSaved,
    /// Out of Saved into To-dos, in progress.
    MoveToTodos,
    /// Gone from To-dos and Saved.
    Clear,
}

/// A page of messages: the answer to [`Command::History`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub target: Target,
    /// Oldest first. A thread's first page (the oldest) starts with the thread's own message.
    pub messages: Vec<Message>,
    /// Nothing older exists: the start of the conversation or thread is in this page.
    pub complete: bool,
    /// People the messages name whom the backend learned of with this page (their names, for
    /// authors not in the snapshot); none when it has nothing new.
    pub users: Vec<User>,
    /// A thread read only in part (longer than is read at once, or Slack gave no way on), or a
    /// conversation read around a message ([`Command::Around`]) whose newer messages did not reach
    /// the newest: its newest messages are not among those read, and the page is no word on what
    /// is newer.
    pub cut: bool,
    /// Served from a copy the backend kept from an earlier read, not read for this page: its
    /// messages older than this one (all of them: [`Page::ALL_KEPT`]); `None` when every one was
    /// read for it. A kept copy is no word on what changed since, so it never settles what a
    /// read asked later is to settle (a reaction whose end is unknown, one confirmed lately).
    pub cached_before: Option<Ts>,
}

impl Page {
    /// [`Page::cached_before`] for a page served whole from a kept copy.
    pub const ALL_KEPT: Option<Ts> = Some(Ts(u64::MAX));

    /// The message at `ts` on this page was read for it (not served from a kept copy).
    pub fn read_now(&self, ts: Ts) -> bool {
        self.cached_before.is_none_or(|c| ts >= c)
    }
}

/// The marks around a word a search matched in a [`Hit`]'s text (Slack's own: two characters of
/// the Private Use Area), never shown themselves.
pub const MATCH_START: char = '\u{E000}';
pub const MATCH_END: char = '\u{E001}';

/// Messages on one page of what a search found.
pub const SEARCH_PAGE: u32 = 20;

/// A page of what a search found: the answer to [`Command::Search`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub workspace: WorkspaceId,
    pub query: String,
    /// This page (from 1), and how many there are (`0` when nothing was found).
    pub page: u32,
    pub pages: u32,
    /// Messages found in all.
    pub total: u32,
    /// Newest first.
    pub hits: Vec<Hit>,
    /// People the hits name whom the backend learned of with this page.
    pub users: Vec<User>,
}

/// A message a search found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub conversation: ConversationId,
    /// The conversation's name as the search gave it (shown when the UI does not know it).
    pub name: crate::sanitize::Remote,
    pub ts: Ts,
    /// The message it is a reply under, when it is a reply.
    pub thread: Option<Ts>,
    pub user: crate::model::UserId,
    /// The author's name as the search gave it (shown when the UI does not know them).
    pub author: crate::sanitize::Remote,
    /// The message's text, the words matched between [`MATCH_START`] and [`MATCH_END`].
    pub text: crate::sanitize::Remote,
    /// Slack's web link to the message (offered for the browser when it cannot be read here).
    pub permalink: String,
}

/// Everything the UI lists right after start: the answer to [`Command::Boot`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// In the view switcher's order.
    pub workspaces: Vec<Workspace>,
    pub users: Vec<User>,
    /// Per workspace, in sidebar order.
    pub sections: Vec<Section>,
    /// Per section, in sidebar order.
    pub conversations: Vec<Conversation>,
    /// The to-dos and saved messages of every workspace; `None` when the backend cannot tell
    /// (unknown is not empty).
    pub saved: Option<Vec<SavedItem>>,
    /// When the backend took this snapshot: reminders due before it are overdue.
    pub taken: Ts,
    /// The unread counts could not be read: every conversation's `unread` and `mentions` here
    /// are unknown, not zero (the UI keeps those it had, and says so).
    pub counts_failed: bool,
    /// Slack's sidebar sections are not known (yet): `sections` are the default ones and each
    /// conversation is in its default section. The sections known before stay, and so does
    /// where each conversation known before was; [`Live::Sections`] may follow.
    pub sections_unknown: bool,
}

impl Snapshot {
    /// What of this snapshot belongs to workspace `ws` (its own boot answer, when every
    /// workspace boots on its own); the clock is kept.
    pub fn only(&self, ws: &WorkspaceId) -> Snapshot {
        Snapshot {
            workspaces: self.workspaces.iter().filter(|w| &w.id == ws).cloned().collect(),
            users: self.users.iter().filter(|u| &u.workspace == ws).cloned().collect(),
            sections: self.sections.iter().filter(|s| &s.workspace == ws).cloned().collect(),
            conversations: self.conversations.iter().filter(|c| &c.workspace == ws).cloned().collect(),
            saved: self.saved.as_ref().map(|items| items.iter().filter(|s| &s.workspace == ws).cloned().collect()),
            taken: self.taken,
            counts_failed: self.counts_failed,
            sections_unknown: self.sections_unknown,
        }
    }
}

/// Something the backend tells the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Booted(Box<Snapshot>),
    History(Box<Page>),
    /// The answer to a [`Command::Boot`] as the local cache kept it from an earlier run, given
    /// before the request's own answer so a start draws at once: shown until that answer (its
    /// `Booted`) replaces it. Never the request's answer: that one still comes, or its `Failed`.
    CachedBoot(Box<Snapshot>),
    /// The newest page of a conversation as the local cache kept it, given before the request's
    /// own answer (its `History`, or `Failed`), which replaces it. Like [`Event::CachedBoot`], it
    /// ends nothing.
    CachedHistory(Box<Page>),
    /// Every saved item after a [`Command::Save`], and the backend's clock then (reminders due
    /// before it are overdue).
    Saved {
        items: Vec<SavedItem>,
        taken: Ts,
    },
    /// A page of what a [`Command::Search`] found.
    Found(Box<Found>),
    /// A page of Activity a [`Command::Activity`] asked for.
    Activity(Box<Feed>),
    /// Request `request` failed: nothing changed. `detail` is raw text for the error log only.
    Failed {
        request: Generation,
        kind: FailKind,
        detail: String,
    },
    /// Something that happened in a workspace, as it happened (no request asked for it; its
    /// envelope carries [`Generation::PUSHED`]).
    Live(Box<Live>),
    /// How much of the file a [`Command::Download`] asked for has come: `got` bytes of `total`
    /// (when said). It ends nothing: [`Event::Downloaded`] or `Failed` still comes.
    Progress {
        file: FileId,
        got: u64,
        total: Option<u64>,
    },
    /// The file a [`Command::Download`] asked for is saved, as `path` (`bytes` long).
    /// `unmarked`: the system's mark of a file from the internet could not be set on it (it is
    /// kept; it should not be opened from here).
    Downloaded {
        file: FileId,
        path: PathBuf,
        bytes: u64,
        unmarked: bool,
    },
    /// The answer to a [`Command::Cancel`] of download `request`: `stopping` when it was still
    /// on its way (its own answer, most likely `Failed` with [`FailKind::Cancelled`], follows).
    Cancelled {
        request: Generation,
        stopping: bool,
    },
    /// The bytes of the picture a [`Command::Image`] asked for, as they came (not decoded).
    Image {
        bytes: Vec<u8>,
    },
    /// What each of the workspace's own emoji a [`Command::Emoji`] asked for draws, by name
    /// (aliases followed, [`crate::images::emoji::resolve`]); one that draws nothing is left out.
    /// `truncated`: the list had more names than [`crate::images::emoji::NAMES_MAX`], so a name
    /// it lacks may still be one of the workspace's own.
    Emoji {
        emoji: Vec<(String, crate::images::emoji::Custom)>,
        truncated: bool,
    },
    /// Each user group's id and handle (without its `@`) a [`Command::Groups`] asked for.
    Groups {
        groups: Vec<(String, crate::sanitize::Remote)>,
    },
    /// The people a [`Command::Names`] asked for, as far as Slack named them (none when it could
    /// not be asked).
    Names {
        users: Vec<User>,
    },
    /// How a [`Command::React`] ended ([`Reacted`]). A write's only answer: it is never
    /// [`Event::Failed`], so nothing that asks again after a failure ever sees it.
    Reacted(Box<Reacted>),
    /// How a [`Command::Post`] ended ([`Posted`]). Like a reaction's, a post's only answer:
    /// never [`Event::Failed`].
    Posted(Box<Posted>),
    /// What a [`Command::Recheck`] read ([`Rechecked`]).
    Rechecked(Box<Rechecked>),
    /// What a [`Command::Original`] read ([`Original`]).
    Original(Box<Original>),
    /// How a [`Command::Change`] ended ([`Changed`]). Like a reaction's, its only answer: never
    /// [`Event::Failed`].
    Changed(Box<Changed>),
}

/// What a backend's live updates tell of a workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Live {
    /// A message posted in `conversation` — a reply under message `thread`, also shown in the
    /// conversation when `broadcast` — or, when `changed`, a new copy of one (edited, or its
    /// replies changed): it replaces the copy loaded and is never added. `mention`: it mentions
    /// the user. `users`: its author when the UI may not know them.
    Message {
        workspace: WorkspaceId,
        conversation: ConversationId,
        thread: Option<Ts>,
        broadcast: bool,
        changed: bool,
        mention: bool,
        message: Message,
        users: Vec<User>,
    },
    /// The message at `ts` was deleted (a reply under `thread`, when Slack said).
    Deleted { workspace: WorkspaceId, conversation: ConversationId, thread: Option<Ts>, ts: Ts },
    /// `user` added (`added`) or removed reaction `name` on the message at `ts` (a reply too:
    /// the frame does not say which thread), applied where the message is loaded
    /// ([`crate::model::react`]). `workspace` is the socket's, never one the frame names.
    Reaction {
        workspace: WorkspaceId,
        conversation: ConversationId,
        ts: Ts,
        name: crate::emoji_name::EmojiName,
        user: UserId,
        added: bool,
    },
    /// The conversation was read elsewhere (another client): its counts now.
    Marked { workspace: WorkspaceId, conversation: ConversationId, unread: u32, mentions: u32 },
    /// The live updates of `workspace` started, or stopped.
    Connection { workspace: WorkspaceId, state: Connection },
    /// Slack's unread counts of `workspace`, read again after its live updates came back (what
    /// came meanwhile in conversations not open is counted there): (conversation, unread,
    /// mentions) of each conversation Slack listed; one it did not list has none, as at a boot.
    Counts { workspace: WorkspaceId, counts: Vec<(ConversationId, u32, u32)> },
    /// Slack's sidebar sections of `workspace`, read after its boot answered: they replace the
    /// workspace's sections, and each conversation `places` names goes to its section (one it
    /// does not name stays where it is).
    Sections { workspace: WorkspaceId, sections: Vec<Section>, places: Vec<(ConversationId, SectionId)> },
    /// People of `workspace` whose profile changed (a new photo, none of their own any more, a
    /// new name): each replaces what the UI knows of them; one it does not know is left out.
    People { workspace: WorkspaceId, users: Vec<User> },
    /// People of `workspace` who reacted to messages the UI was given, named after those came
    /// (a page never waits for them): added to what the UI knows, like a page's people.
    Named { workspace: WorkspaceId, users: Vec<User> },
    /// People of `workspace` the local cache kept from earlier runs whom its boot does not list,
    /// the one Slack named last first (never the backend's: the cache hands them on once a run,
    /// after the boot and the first messages answered). Their names may be old: what this run learns of one goes before it.
    Kept { workspace: WorkspaceId, users: Vec<User> },
    /// The own emoji of `workspace` changed (one added, removed or renamed): its list, when the
    /// UI has it, is patched in place ([`crate::images::emoji::apply`]), nothing asked.
    Emoji { workspace: WorkspaceId, change: crate::images::emoji::Change },
}

/// Whether a workspace's live updates arrive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    /// They arrive; `catch_up`: they were lost a while, and what was missed meanwhile should be
    /// read again ([`Command::Catchup`]).
    Connected { catch_up: bool },
    /// They stopped; the backend connects again by itself.
    Lost,
    /// They stopped and cannot connect for now: the workspace's share of the request budget is
    /// used up. The backend tries again by itself once there is room.
    Held,
    /// Slack no longer accepts the workspace's sign-in: nothing more is sent for it, and the
    /// backend never connects again (a new sign-in starts a new backend).
    SignedOut,
}

impl FailKind {
    /// Asking again may work (when the user asks: nothing retries on its own).
    pub fn retryable(&self) -> bool {
        match self {
            FailKind::Network
            | FailKind::Stalled
            | FailKind::Offline
            | FailKind::RateLimited { .. }
            | FailKind::Busy => true,
            FailKind::ReadOnly
            | FailKind::Auth
            | FailKind::CapReached
            | FailKind::RunLimit
            | FailKind::Api { .. }
            | FailKind::TooLarge
            | FailKind::Unsaved
            | FailKind::Cancelled => false,
        }
    }
}

/// Why a request failed, as far as the UI tells it apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FailKind {
    /// The backend changes nothing ([`Capabilities::read_only`]).
    ReadOnly,
    Network,
    /// A download's bytes stopped coming for too long: nothing of it was kept.
    Stalled,
    /// Signed out, or the sign-in is no longer accepted.
    Auth,
    /// Slack asked to slow down, for `retry_after` when it said how long.
    RateLimited {
        retry_after: Option<Duration>,
    },
    /// The backend's own limit of requests is reached.
    CapReached,
    /// The run's own limit of a kind of request is reached (the picture hosts' run alarm):
    /// nothing of that kind is asked again this run.
    RunLimit,
    /// No connection, or the backend is gone.
    Offline,
    /// The backend has more requests waiting than it takes: nothing was sent; try again.
    Busy,
    /// A file is larger than the most a download takes: nothing more of it was kept.
    TooLarge,
    /// A file could not be saved here (the folder cannot be written, the disk is full).
    Unsaved,
    /// The user stopped it ([`Command::Cancel`]): nothing of it was kept.
    Cancelled,
    /// Slack answered with an error of its own (`code`, such as `channel_not_found`).
    Api {
        code: String,
    },
}

/// An event with the generation of the request it answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Envelope {
    pub generation: Generation,
    pub event: Event,
}

impl Envelope {
    /// Request `request` failed.
    pub fn failed(request: Generation, kind: FailKind, detail: impl Into<String>) -> Self {
        Self { generation: request, event: Event::Failed { request, kind, detail: detail.into() } }
    }
}

/// What a read-only backend answers instead of carrying out `request`: a change is refused before
/// anything is sent anywhere ([`refused`]). `None` for a request that changes nothing.
pub fn refuse_change(request: &Request) -> Option<Envelope> {
    request.command.changes().then(|| refused(request, FailKind::ReadOnly, ""))
}

/// A source of workspace data that answers in turn (the demo, tests): the binary runs it behind
/// a [`BackendHandle`].
pub trait Backend {
    fn capabilities(&self) -> Capabilities;

    /// Start `request`; its events carry its id.
    fn send(&mut self, request: Request);

    /// The next event that is ready, if any (never blocks).
    fn poll(&mut self) -> Option<Envelope>;
}

/// The UI's end of a backend running on its own: requests go out and events come back over
/// bounded channels, so an event can arrive at any time and wake the loop.
#[derive(Debug)]
pub struct BackendHandle {
    pub capabilities: Capabilities,
    pub tx: mpsc::Sender<Request>,
    pub rx: mpsc::Receiver<Envelope>,
}

/// The backend's end of a [`BackendHandle`].
#[derive(Debug)]
pub struct BackendEnd {
    pub rx: mpsc::Receiver<Request>,
    pub tx: mpsc::Sender<Envelope>,
}

impl BackendHandle {
    /// A handle and the backend's end of it, each channel holding up to `bound` items.
    pub fn pair(capabilities: Capabilities, bound: usize) -> (Self, BackendEnd) {
        let (req_tx, req_rx) = mpsc::channel(bound);
        let (ev_tx, ev_rx) = mpsc::channel(bound);
        (Self { capabilities, tx: req_tx, rx: ev_rx }, BackendEnd { rx: req_rx, tx: ev_tx })
    }

    /// Hand `request` to the backend without waiting. A command the backend does not allow
    /// ([`Capabilities::allows`]) never reaches it, and a backend that is gone or has no room
    /// answers here and now: the request was refused ([`refused`]), it is never lost.
    pub fn send(&self, request: Request) -> Result<(), Envelope> {
        if !self.capabilities.allows(&request.command) {
            return Err(refused(&request, FailKind::ReadOnly, ""));
        }
        self.tx.try_send(request).map_err(|e| match e {
            mpsc::error::TrySendError::Full(r) => refused(&r, FailKind::Busy, "backend queue full"),
            mpsc::error::TrySendError::Closed(r) => refused(&r, FailKind::Offline, "backend gone"),
        })
    }
}

#[cfg(test)]
mod tests;
