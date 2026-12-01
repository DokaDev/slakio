//! The Slack backend behind a [`BackendHandle`]: a task that owns the [`BackendEnd`], reads the
//! UI's requests and answers each one exactly once (its event, or `Failed`), never with
//! silence. A command its capabilities do not allow is refused before anything is sent: a save
//! always (the backend is read-only), a reaction unless it may react ([`react`]), and then
//! unless it is for this backend's own workspace and a conversation read this session. A newer
//! page of a target (`History`, `Around`, `Dated`) supersedes the one of the same target still on its
//! way: that one is cancelled — before it is sent, or by dropping its answer — and answered
//! `Failed(Busy)`; a catch-up, or a message read again to settle a reaction (`Reread`), never
//! cancels nor is cancelled. Pages of other targets never cancel each other: the panes of a layout opened
//! again ask for theirs at once, and each gets its own. They all go through the governor, which
//! paces them. A newer search supersedes the one on its way the same way, and so does a newer
//! page of Activity. When the UI is gone
//! the task ends, and what it had in flight with it.
//!
//! A file is downloaded on a task of its own ([`crate::download`]), at most
//! [`DOWNLOADS_MAX`] at once (one more is answered `Failed(Busy)`): it tells how much has come
//! as it comes, and is answered once, with the path it was saved as or why it was not. A
//! `Cancel` tells it to stop (its own answer then says it was cancelled). A picture
//! ([`crate::picture`]) is read on a task of its own too, at most [`PICTURES_MAX`] at once (of
//! them at most [`PREVIEWS_MAX`] previews), and
//! so is the workspace's own emoji list ([`crate::emoji`]).
//!
//! Opening a conversation (its newest page, `conversations.view`) waits [`OPEN_DEBOUNCE`]
//! first: opening it again meanwhile fetches it once.
//!
//! A thread is read from its start by `conversations.replies` (Slack pages it forward only) and
//! kept for the session ([`crate::threads`]): its newest page is the end of what was read, its
//! older pages come from what is kept, without a request.

use crate::boot::Me;
use crate::client::Client;
use crate::error::SlackError;
use crate::governor::Priority;
use crate::messages::{Bots, bot, read};
use crate::method::Method;
use crate::people::People;
use crate::request::Call;
use crate::threads::Threads;
use crate::wire;
use slakio_core::backend::{
    BackendEnd, BackendHandle, Capabilities, Command, Envelope, Event, FailKind, Generation, Page, Request, refused,
};
use slakio_core::model::{ConversationId, Message, Target, Ts, UserId};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError};
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinSet};

/// How many requests, and how many events, wait in the handle's channels at most.
pub const BOUND: usize = 64;

/// The most messages one page asks for: what the web client shows first.
pub const PAGE_MAX: u32 = 28;

/// How long an open waits before its conversation is fetched: opening it again meanwhile
/// fetches it once.
pub const OPEN_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(200);

/// The most files downloaded at once.
pub const DOWNLOADS_MAX: usize = 2;

/// The most pictures read at once by one workspace's backend (one more is answered
/// `Failed(Busy)`), of which at most [`PREVIEWS_MAX`] previews and at most
/// `PICTURES_MAX - PREVIEWS_MAX` photos and emoji (so those waiting for a place never leave the
/// previews none); the governor keeps the photos
/// and emoji to the picture hosts' places ([`crate::governor::CdnLimits::in_flight`]).
pub const PICTURES_MAX: usize = 16;

/// The most previews (asked with the session's cookie) read at once by one workspace's backend,
/// whatever the UI asks: one more is answered `Failed(Busy)`.
pub const PREVIEWS_MAX: usize = 4;

/// What the backend can do: read, never change, and never react.
pub const CAPABILITIES: Capabilities = Capabilities { demo: false, read_only: true, reactions: true };

mod files;
mod react;

/// Run the backend of `client` on a task of its own (inside a Tokio runtime), without live
/// updates: it answers requests only.
pub fn serve(client: Client) -> BackendHandle {
    serve_as(client, CAPABILITIES)
}

/// [`serve`], doing what `caps` allows.
fn serve_as(client: Client, caps: Capabilities) -> BackendHandle {
    let (handle, end) = BackendHandle::pair(caps, BOUND);
    tokio::spawn(run(Arc::new(client), end, Arc::default(), caps));
    handle
}

/// [`serve`], with the workspace's live updates pushed as well once it has booted
/// ([`crate::live`]), connecting as `realtime` says.
pub fn serve_live(client: Client, realtime: crate::live::Realtime) -> BackendHandle {
    let (handle, end) = BackendHandle::pair(CAPABILITIES, BOUND);
    let (client, session) = (Arc::new(client), Arc::<Session>::default());
    let live = tokio::spawn(crate::live::run(Arc::clone(&client), Arc::clone(&session), end.tx.clone(), realtime));
    // Once the UI drops the handle (or puts another sign-in's in its place), the socket goes too.
    tokio::spawn(async move {
        run(client, end, session, CAPABILITIES).await;
        live.abort();
    });
    handle
}

/// [`serve_live`] connecting as `realtime` says, or [`serve`] without it (live updates off).
pub fn serve_with(client: Client, realtime: Option<crate::live::Realtime>) -> BackendHandle {
    match realtime {
        Some(realtime) => serve_live(client, realtime),
        None => serve(client),
    }
}

/// What the backend learns in a session: the user's own id once booted (whose reactions are
/// "mine"), the people named so far, the threads read.
#[derive(Default)]
pub(crate) struct Session {
    pub(crate) me: Me,
    pub(crate) people: People,
    pub(crate) threads: Threads,
    /// Told each time a boot succeeded (the live updates wait for the first).
    pub(crate) booted: tokio::sync::Notify,
    /// The conversations the UI read this session: the live updates name new authors only there.
    pub(crate) opened: std::sync::Mutex<std::collections::HashSet<ConversationId>>,
    /// What places the conversations of the last boot in the sidebar's sections.
    pub(crate) placing: std::sync::Mutex<crate::sidebar::Placing>,
    /// Slack's code when it refused the user groups ([`crate::groups`]): never asked again.
    pub(crate) groups_refused: std::sync::Mutex<Option<String>>,
}

pub use crate::people::LOOKUP_BATCH;

/// A page on its way: its request, its task, and whether it was answered (by the task, or as
/// superseded): whichever comes first answers, the other never does.
struct InFlight {
    id: Generation,
    task: AbortHandle,
    answered: Arc<AtomicBool>,
}

/// The request on its way (a page of a target, a search), superseded by a newer one: cancelled
/// and answered `Failed(Busy)`, unless it was answered already. `false` when the UI is gone.
async fn supersede(older: Option<InFlight>, tx: &mpsc::Sender<Envelope>) -> bool {
    let Some(older) = older else { return true };
    if older.answered.swap(true, Ordering::SeqCst) {
        return true;
    }
    older.task.abort();
    let e = SlackError::Superseded;
    tx.send(Envelope::failed(older.id, e.kind(), e.detail())).await.is_ok()
}

/// Carry out request `id` (`work`) on a task of its own, answered once: by the task, or as
/// superseded ([`supersede`]), whichever comes first. With `named`, the people who reacted to a
/// page's messages are looked up once it is answered ([`reacted`]).
fn spawn_once<W>(
    tasks: &mut JoinSet<()>,
    tx: mpsc::Sender<Envelope>,
    id: Generation,
    named: Option<(Arc<Client>, Arc<Session>)>,
    work: W,
) -> InFlight
where
    W: std::future::Future<Output = Result<Event, SlackError>> + Send + 'static,
{
    let answered = Arc::new(AtomicBool::new(false));
    let once = Arc::clone(&answered);
    let task = tasks.spawn(async move {
        let result = work.await;
        if !once.swap(true, Ordering::SeqCst) {
            let who = match (&named, &result) {
                (Some((_, ctx)), Ok(Event::History(page))) => reactors(ctx, &page.messages),
                _ => Vec::new(),
            };
            answer(&tx, id, result).await;
            if let Some((client, ctx)) = named {
                reacted(&client, &ctx, &tx, &who).await;
            }
        }
    });
    InFlight { id, task, answered }
}

/// The first few who reacted to `messages` ([`crate::people::reactors`]), never the user.
pub(crate) fn reactors(ctx: &Session, messages: &[Message]) -> Vec<String> {
    let me = ctx.me.lock().unwrap_or_else(PoisonError::into_inner).clone();
    crate::people::reactors(messages, me.as_ref()).0
}

/// The people of `who` (who reacted, [`reactors`]) not known yet, looked up in the background
/// share after the page or message they reacted to was answered (which never waits for them),
/// and pushed to the UI as [`Live::Named`](slakio_core::backend::Live::Named).
pub(crate) async fn reacted(client: &Client, ctx: &Session, tx: &mpsc::Sender<Envelope>, who: &[String]) {
    let users = ctx.people.reactors(client, who).await;
    if let (false, Some(ws)) = (users.is_empty(), ctx.people.team()) {
        let workspace = slakio_core::model::WorkspaceId::new(ws);
        let _ = crate::live::push(tx, slakio_core::backend::Live::Named { workspace, users }).await;
    }
}

/// The conversation `command` reads, remembered as read this session.
fn opened(session: &Session, command: &Command) {
    if let Command::History { target, .. }
    | Command::Catchup { target, .. }
    | Command::Around { target, .. }
    | Command::Dated { target, .. }
    | Command::Reread { target, .. } = command
    {
        session.opened.lock().unwrap_or_else(PoisonError::into_inner).insert(target.conversation().clone());
    }
}

async fn run(client: Arc<Client>, mut end: BackendEnd, session: Arc<Session>, caps: Capabilities) {
    let mut tasks = JoinSet::new();
    let mut in_flight: HashMap<Target, InFlight> = HashMap::new();
    // The search on its way: a newer one (another query, another page) supersedes it.
    let mut searching: Option<InFlight> = None;
    // The page of Activity on its way: a newer one supersedes it.
    let mut noticing: Option<InFlight> = None;
    // The downloads and the pictures on their way.
    let (mut downloading, mut pictures): (Vec<files::Downloading>, Vec<(InFlight, bool)>) = (Vec::new(), Vec::new());
    while let Some(request) = end.rx.recv().await {
        while tasks.try_join_next().is_some() {}
        if let Some(why) = react::unsendable(caps, &client, &session, &request) {
            if end.tx.send(refused(&request, FailKind::ReadOnly, why)).await.is_err() {
                return;
            }
            continue;
        }
        let (client, tx, ctx) = (Arc::clone(&client), end.tx.clone(), Arc::clone(&session));
        let then = Some((Arc::clone(&client), Arc::clone(&ctx)));
        let Request { id, command, .. } = request;
        opened(&session, &command);
        let dated = matches!(command, Command::Dated { .. });
        match command {
            Command::Boot => crate::boot::spawn(&mut tasks, client, ctx, (tx, id)),
            Command::Catchup { target, limit } => paged(&mut tasks, tx, id, then, catch_up(client, ctx, target, limit)),
            Command::Reread { target, at } => paged(&mut tasks, tx, id, then, reread(client, ctx, target, at)),
            Command::History { target, before, limit } => {
                if !supersede(in_flight.remove(&target), &end.tx).await {
                    return;
                }
                let opening = before.is_none() && matches!(target, Target::Conversation { .. });
                let key = target.clone();
                let work = async move {
                    if opening {
                        tokio::time::sleep(OPEN_DEBOUNCE).await;
                    }
                    history(&client, &ctx, target, before, limit).await.map(|p| Event::History(Box::new(p)))
                };
                in_flight.insert(key, spawn_once(&mut tasks, tx, id, then, work));
            }
            // A link opened, or a date: a request the user waits for, like an open, but never
            // debounced.
            Command::Around { target, at, limit } | Command::Dated { target, at, limit } => {
                if !supersede(in_flight.remove(&target), &end.tx).await {
                    return;
                }
                let key = target.clone();
                let work = async move {
                    let page = if dated {
                        crate::dated::dated(&client, &ctx, target, at, limit).await
                    } else {
                        around(&client, &ctx, target, at, limit).await
                    };
                    page.map(|p| Event::History(Box::new(p)))
                };
                in_flight.insert(key, spawn_once(&mut tasks, tx, id, then, work));
            }
            // A page of a list the user reads: a newer one of the same list supersedes it.
            Command::Search { .. } | Command::Activity { .. } => {
                let slot = if matches!(command, Command::Search { .. }) { &mut searching } else { &mut noticing };
                if !supersede(slot.take(), &end.tx).await {
                    return;
                }
                *slot = Some(spawn_once(&mut tasks, tx, id, None, listed(client, ctx, command)));
            }
            command @ (Command::Download { .. } | Command::Cancel { .. } | Command::Image { .. } | Command::Emoji) => {
                if !files::downloads(&mut tasks, (&mut downloading, &mut pictures), (client, tx), id, command).await {
                    return;
                }
            }
            // The user groups ([`crate::groups`]), on a task of their own.
            Command::Groups => _ = spawn_once(&mut tasks, tx, id, None, crate::groups::groups(client, ctx)),
            Command::React { conversation, ts, name, add } => {
                react::spawn(&mut tasks, client, tx, id, (conversation, ts, name, add));
            }
            // Nothing here saves: refused before anything is sent, whatever the capabilities say.
            Command::Save { .. } => {
                if end.tx.send(Envelope::failed(id, FailKind::ReadOnly, "")).await.is_err() {
                    return;
                }
            }
        }
        in_flight.retain(|_, f| !f.task.is_finished());
        searching = searching.filter(|f| !f.task.is_finished());
        noticing = noticing.filter(|f| !f.task.is_finished());
    }
}

/// A page of a list the user reads: what a search found, or Activity.
async fn listed(client: Arc<Client>, ctx: Arc<Session>, command: Command) -> Result<Event, SlackError> {
    match command {
        Command::Search { query, page } => {
            crate::search::search(&client, &ctx, &query, page).await.map(|f| Event::Found(Box::new(f)))
        }
        Command::Activity { cursor } => {
            crate::activity::activity(&client, &ctx, cursor.as_deref()).await.map(|f| Event::Activity(Box::new(f)))
        }
        // The other commands have arms of their own in `run`: none comes here.
        _ => Err(SlackError::NotAllowed { method: String::new() }),
    }
}

/// Send the answer to request `id`.
pub(crate) async fn answer(tx: &mpsc::Sender<Envelope>, id: Generation, result: Result<Event, SlackError>) {
    let envelope = match result {
        Ok(event) => Envelope { generation: id, event },
        Err(e) => Envelope::failed(id, e.kind(), e.detail()),
    };
    // A closed channel: the UI is gone, nobody waits.
    let _ = tx.send(envelope).await;
}

/// A page of `target`: the newest through `conversations.view`, older ones through
/// `conversations.history`, a thread's from what [`Threads`] read of it (`conversations.replies`).
pub(crate) async fn history(
    client: &Client,
    ctx: &Session,
    target: Target,
    before: Option<Ts>,
    limit: u32,
) -> Result<Page, SlackError> {
    // An older page is reading back, which nobody waits for the way they wait for what they
    // opened: it takes the background share of the request budget (the user's stays free). A
    // thread's older page comes from what was kept, so it may be larger (no request).
    let priority = if before.is_some() { Priority::Background } else { Priority::User };
    let kept_thread = before.is_some() && matches!(target, Target::Thread { .. });
    let limit = limit.clamp(1, if kept_thread { crate::threads::BATCH } else { PAGE_MAX });
    let channel = target.conversation().as_str().to_string();
    let me = ctx.me.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let (messages, complete, bots, cut, cached_before) = match (&target, before) {
        (Target::Thread { thread, .. }, _) => {
            ctx.threads.page(client, me.as_ref(), (&channel, *thread), before, limit, Priority::User).await?
        }
        (Target::Conversation { .. }, None) => {
            let count = limit.to_string();
            let call = Call::form(
                Method::ConversationsView,
                &[
                    ("channel", channel.as_str()),
                    ("count", count.as_str()),
                    ("ignore_replies", "true"),
                    ("no_members", "true"),
                ],
            );
            let view: wire::View = client.call(&call, Priority::User).await?;
            ctx.people.learn(view.users.as_deref().unwrap_or_default());
            crate::shape::photos(client.diag(), view.users.as_deref().unwrap_or_default(), "view");
            crate::shape::own_seen(client.diag(), view.users.as_deref().unwrap_or_default(), me.as_ref());
            let history = view.history.unwrap_or_default();
            // Unknown is not complete: only Slack's own "no more" says the start is in this page.
            let complete = history.has_more == Some(false);
            let (messages, bots) = read(history.messages.unwrap_or_default(), me.as_ref());
            (messages, complete, bots, false, None)
        }
        (Target::Conversation { .. }, Some(before)) => {
            let (messages, complete, bots) = older(client, me.as_ref(), &channel, before, limit, priority).await?;
            (messages, complete, bots, false, None)
        }
    };
    // A thread's authors are all looked up when it is read, so its older pages, served from what
    // was kept, ask for nothing.
    let everyone: Option<Vec<String>> = match (&target, before) {
        (Target::Thread { thread, .. }, None) => Some(ctx.threads.authors(&channel, *thread)),
        _ => None,
    };
    let page = Page { target, messages, complete, users: Vec::new(), cut, cached_before };
    Ok(named(client, ctx, page, everyone, bots, me.as_ref(), priority).await)
}

/// `page` with its authors by name (`everyone`'s, when given, else its messages'): what the view
/// brought, else looked up (in batches); not the user, nor a bot (named by the name it posts as).
/// Of the first few who reacted to its messages ([`crate::people::reactors`]) only those known
/// already come along: the rest are looked up once the page is answered ([`reacted`]).
/// The user's own record comes along when a photo of them is known (a page told it; nothing is
/// asked), so a photo the start had not is shown once one is known.
pub(crate) async fn named(
    client: &Client,
    ctx: &Session,
    mut page: Page,
    everyone: Option<Vec<String>>,
    bots: Bots,
    me: Option<&UserId>,
    priority: Priority,
) -> Page {
    let everyone = everyone.unwrap_or_else(|| page.messages.iter().map(|m| m.user.as_str().to_string()).collect());
    let mine = me.filter(|me| everyone.iter().any(|u| u == me.as_str()));
    let (reactors, ids) = crate::people::reactors(&page.messages, me);
    ctx.people.probe_reactors(client.diag(), ids, &reactors);
    let authors: Vec<String> = everyone
        .into_iter()
        .filter(|u| !u.is_empty() && me.is_none_or(|me| me.as_str() != u) && !bots.contains_key(u))
        .collect();
    page.users = ctx.people.names(client, &authors, priority).await;
    let held: Vec<_> =
        ctx.people.held(&reactors).into_iter().filter(|r| !page.users.iter().any(|u| u.id == r.id)).collect();
    page.users.extend(held);
    if let Some(own) = mine.and_then(|me| ctx.people.pictured(me.as_str())) {
        if client.diag().first(slakio_core::diag::Kind::SelfPhoto, slakio_core::diag::Stage::Source, "after-boot") {
            crate::shape::own_source(client.diag(), "after-boot", own.avatar.as_deref());
        }
        page.users.push(own);
    }
    if let Some(ws) = ctx.people.team() {
        page.users.extend(bots.into_iter().map(|(id, b)| bot(&ws, id, b)));
    }
    page
}

/// The newest `limit` messages of `target` read again after live updates were lost, in the
/// background share of the request budget, so it never waits for, nor cancels, an open: a
/// conversation's by `conversations.history` with no bound; a thread's by reading what is new in
/// it ([`Threads`]: one request mostly, the whole thread again when it fits in one).
async fn catch_up(client: Arc<Client>, ctx: Arc<Session>, target: Target, limit: u32) -> Result<Page, SlackError> {
    let (client, ctx) = (client.as_ref(), ctx.as_ref());
    let me = ctx.me.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let conversation = match &target {
        Target::Conversation { conversation, .. } => conversation,
        Target::Thread { conversation, thread, .. } => {
            let (channel, limit) = (conversation.as_str(), limit.clamp(1, PAGE_MAX));
            let (messages, complete, bots, cut, cached_before) =
                ctx.threads.page(client, me.as_ref(), (channel, *thread), None, limit, Priority::Background).await?;
            let everyone = Some(ctx.threads.authors(channel, *thread));
            let page = Page { target: target.clone(), messages, complete, users: Vec::new(), cut, cached_before };
            return Ok(named(client, ctx, page, everyone, bots, me.as_ref(), Priority::Background).await);
        }
    };
    let count = limit.clamp(1, PAGE_MAX).to_string();
    let params = [("channel", conversation.as_str()), ("limit", count.as_str()), ("ignore_replies", "true")];
    let call = Call::form(Method::ConversationsHistory, &params);
    let history: wire::History = client.call(&call, Priority::Background).await?;
    // Unknown is not complete: only Slack's own "no more" says the start is in this page.
    let complete = history.has_more == Some(false);
    let (messages, bots) = read(history.messages.unwrap_or_default(), me.as_ref());
    let page = Page { target, messages, complete, users: Vec::new(), cut: false, cached_before: None };
    Ok(named(client, ctx, page, None, bots, me.as_ref(), Priority::Background).await)
}

/// Read page `work` (request `id`: a catch-up, or a message read again) on a task of its own,
/// in the background: it never supersedes a page of its target, nor is superseded. Answered once.
fn paged(
    tasks: &mut JoinSet<()>,
    tx: mpsc::Sender<Envelope>,
    id: Generation,
    named: Option<(Arc<Client>, Arc<Session>)>,
    work: impl std::future::Future<Output = Result<Page, SlackError>> + Send + 'static,
) {
    spawn_once(tasks, tx, id, named, async move { work.await.map(|p| Event::History(Box::new(p))) });
}

/// The message at `at` of `target` read again, in the background share, by one request for it
/// alone that always asks Slack (never what was kept of a thread): a conversation's by
/// `conversations.history`; a thread's ([`Target::Thread`], for a reply) by
/// `conversations.replies` from and to it (Slack puts the thread's own message first, so two at
/// most). The page is no word on what is newer.
async fn reread(client: Arc<Client>, ctx: Arc<Session>, target: Target, at: Ts) -> Result<Page, SlackError> {
    let (client, ctx) = (client.as_ref(), ctx.as_ref());
    let me = ctx.me.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let (channel, at) = (target.conversation().as_str().to_string(), at.to_string());
    let history: wire::History = match &target {
        Target::Thread { thread, .. } => {
            let thread = thread.to_string();
            let params = [
                ("channel", channel.as_str()),
                ("ts", &thread),
                ("oldest", &at),
                ("latest", &at),
                ("inclusive", "true"),
                ("limit", "2"),
            ];
            client.call(&Call::form(Method::ConversationsReplies, &params), Priority::Background).await?
        }
        Target::Conversation { .. } => {
            let params = [
                ("channel", channel.as_str()),
                ("latest", &at),
                ("inclusive", "true"),
                ("limit", "1"),
                ("ignore_replies", "true"),
            ];
            client.call(&Call::form(Method::ConversationsHistory, &params), Priority::Background).await?
        }
    };
    let (messages, bots) = read(history.messages.unwrap_or_default(), me.as_ref());
    let page = Page { target, messages, complete: false, users: Vec::new(), cut: true, cached_before: None };
    Ok(named(client, ctx, page, None, bots, me.as_ref(), Priority::Background).await)
}

/// The messages of `target` around the one at `at`, oldest first, in the user's share of the
/// request budget: a conversation's by two `conversations.history` requests, the message and
/// those before it (`latest`, `inclusive`), then those after it (`oldest`). Slack lists the
/// newest first, so the newer ones join only when Slack says none is left past them: then the
/// page reaches the newest; else they are left out and the page says its newest messages are
/// not read ([`Page::cut`]), so no gap is ever hidden; so too when the second request fails. A
/// thread is read as when it opens.
async fn around(client: &Client, ctx: &Session, target: Target, at: Ts, limit: u32) -> Result<Page, SlackError> {
    let Target::Conversation { conversation, .. } = &target else {
        return history(client, ctx, target, None, limit).await;
    };
    let me = ctx.me.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let (channel, count, at_text) = (conversation.as_str(), limit.clamp(1, PAGE_MAX).to_string(), at.to_string());
    let older = [
        ("channel", channel),
        ("latest", at_text.as_str()),
        ("inclusive", "true"),
        ("limit", count.as_str()),
        ("ignore_replies", "true"),
    ];
    let older: wire::History = client.call(&Call::form(Method::ConversationsHistory, &older), Priority::User).await?;
    let newer =
        [("channel", channel), ("oldest", at_text.as_str()), ("limit", count.as_str()), ("ignore_replies", "true")];
    // The newer ones not read (but for the sign-in, which every request would fail with): the
    // message and those before it are shown all the same, as a page whose newest are not read.
    let newer =
        match client.call::<wire::History>(&Call::form(Method::ConversationsHistory, &newer), Priority::User).await {
            Err(e @ SlackError::Auth { .. }) => return Err(e),
            newer => newer.ok(),
        };
    // Unknown is not complete: only Slack's own "no more" says the start (or the newest) is in.
    let complete = older.has_more == Some(false);
    let reaches = newer.as_ref().is_some_and(|n| n.has_more == Some(false));
    let mut raw = older.messages.unwrap_or_default();
    if reaches {
        raw.extend(newer.and_then(|n| n.messages).unwrap_or_default());
    }
    let (mut messages, bots) = read(raw, me.as_ref());
    // `read` puts them in order, each once.
    messages.retain(|m| m.ts <= at || reaches);
    let page = Page { target, messages, complete, users: Vec::new(), cut: !reaches, cached_before: None };
    Ok(named(client, ctx, page, None, bots, me.as_ref(), Priority::User).await)
}

/// Pages of deleted messages only read past at most, in one older page.
pub const SKIPPED_MAX: usize = 4;

/// Up to `limit` messages of `channel` older than `before`, oldest first; whether its start is
/// among them; the bots that posted. A page whose messages are all deleted is passed over (up to
/// [`SKIPPED_MAX`] of them): the next older one is read, from the oldest of them on.
async fn older(
    client: &Client,
    me: Option<&UserId>,
    channel: &str,
    before: Ts,
    limit: u32,
    priority: Priority,
) -> Result<(Vec<Message>, bool, Bots), SlackError> {
    let count = limit.to_string();
    let mut latest = before;
    for skipped in 0..=SKIPPED_MAX {
        let at = latest.to_string();
        let params =
            [("channel", channel), ("latest", at.as_str()), ("limit", count.as_str()), ("ignore_replies", "true")];
        let history: wire::History = client.call(&Call::form(Method::ConversationsHistory, &params), priority).await?;
        let has_more = history.has_more;
        let raw = history.messages.unwrap_or_default();
        let oldest = raw.iter().filter_map(|m| wire::ts(&m.ts)).map(Ts).filter(|t| *t < latest).min();
        let (mut messages, bots) = read(raw, me);
        messages.retain(|m| m.ts < before);
        match oldest {
            Some(o) if messages.is_empty() && has_more == Some(true) && skipped < SKIPPED_MAX => latest = o,
            // Unknown is not complete: only Slack's own "no more" says the start is in this
            // page; but an older page with nothing in it has nothing older to give either
            // (asking again would ask for the same).
            _ => {
                let complete = has_more == Some(false) || messages.is_empty();
                return Ok((messages, complete, bots));
            }
        }
    }
    Ok((Vec::new(), true, Bots::new()))
}
