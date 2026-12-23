//! The cache in front of a backend: a task between the UI's handle and the backend's, so the
//! UI and the backend each see the protocol they know.
//!
//! - A boot is answered first from the cache (`CachedBoot`, the last boot of this workspace)
//!   when it has one, then handed to the backend: the cache's answer is queued for the UI
//!   before the request is handed on, so a start draws from it without waiting for Slack. The
//!   cache is waited for [`BOOT_WAIT`] at most (a page [`READ_WAIT`]): a cache that is busy or
//!   slow never holds a request back, which then goes on without a cached answer, and the error
//!   log says so. The backend's `Booted` is kept and handed to the UI.
//! - The newest page of a conversation or a thread of this workspace likewise
//!   (`CachedHistory`); every page the backend answers for one is kept.
//! - A conversation read again after live updates were lost (`Catchup`): its answer is kept like a
//!   newest page, and nothing of the cache's comes first.
//! - Slack's sidebar sections that follow a boot answer (`Live::Sections`) are kept in its
//!   snapshot; a boot answer that does not know them keeps the sections kept before.
//! - A reaction added or removed live (`Live::Reaction`) is kept in its message's rows, and
//!   applied again to a page of its conversation that was asked before it came ([`kept`]).
//! - A message deleted or changed live (`Live::Deleted`, `Live::Message` with `changed`) is so in
//!   every row of it and in the items saved of it, in the boot answer kept for the sections too,
//!   and in a page of its conversation that was asked before it came.
//! - The people kept from earlier runs whom the boot answer does not list are handed on once a run
//!   (`Live::Kept`), when the backend has both booted and answered some messages, whichever came
//!   first (the tab the last run left open is often answered before the boot): they are for writing
//!   in a conversation, and reading them holds back no page of the cache's. Whom Slack names apart
//!   from a page (`Live::Named`, a live message's author, `Event::Names`) is kept with them.
//! - Everything else goes through untouched, both ways: the UI's request still gets exactly one
//!   answer of the backend's (a cached one is extra and ends nothing).
//!
//! Every conversation asked for during the run, by any workspace's front, is kept from pruning
//! (a pane may show it); one cache is shared by every workspace's front. The cache is pruned after
//! the first page the backend answers once it booted (not at the boot: the first conversation
//! opened is read from the cache first, never behind a prune), and after every [`PRUNE_EVERY`]
//! pages.

mod kept;

use crate::cache::{Cache, Changed};
use slakio_core::backend::{
    BackendEnd, BackendHandle, Command, Envelope, Event, Generation, Live, Page, Request, Snapshot,
};
use slakio_core::change::Change;
use slakio_core::fault::Fault;
use slakio_core::model::{Target, Ts, User, WorkspaceId};
use std::collections::HashMap;
use std::time::Duration;

/// How many requests, and how many events, wait in the handle's channels at most.
pub const BOUND: usize = 64;

/// The longest a boot waits for the cache's snapshot before it is handed on without one (a large
/// workspace's snapshot takes longer to read than a page).
pub const BOOT_WAIT: Duration = Duration::from_millis(500);

/// The longest a request for a newest page waits for the cache's answer.
pub const READ_WAIT: Duration = Duration::from_millis(100);

/// How long requests wait for the cache's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waits {
    pub boot: Duration,
    pub page: Duration,
}

impl Default for Waits {
    fn default() -> Self {
        Self { boot: BOOT_WAIT, page: READ_WAIT }
    }
}

/// Where a cache that did not answer in time is said (the error log).
pub type OnSlow = Box<dyn Fn(&Fault) + Send + Sync>;

/// The cache is pruned after this many pages kept.
pub const PRUNE_EVERY: u32 = 32;

/// The most answers waited for that are remembered (a backend may drop a superseded request
/// unanswered; older entries are forgotten).
const ASKED_MAX: u64 = 1024;

/// What a request handed on asked for, to keep its answer.
enum Asked {
    Boot,
    Page { target: Target, before: Option<Ts> },
}

/// Put `cache` in front of `inner`, the backend of `workspace`, waiting for it `waits` at most:
/// the handle the UI uses.
pub fn serve(
    inner: BackendHandle,
    cache: Cache,
    workspace: WorkspaceId,
    waits: Waits,
    on_slow: OnSlow,
) -> BackendHandle {
    let (handle, end) = BackendHandle::pair(inner.capabilities, BOUND);
    tokio::spawn(run(end, inner, Front { cache, workspace, waits, on_slow }));
    handle
}

/// The cache, and what it answers for.
struct Front {
    cache: Cache,
    workspace: WorkspaceId,
    waits: Waits,
    on_slow: OnSlow,
}

async fn run(mut end: BackendEnd, mut inner: BackendHandle, front: Front) {
    let cache = &front.cache;
    let mut asked: HashMap<Generation, Asked> = HashMap::new();
    // The first prune is due once the backend booted; it runs after the next page kept.
    let (mut pages, mut booted, mut due) = (0u32, false, false);
    // Some messages were answered; the people kept were handed on.
    let (mut read, mut handed) = (false, false);
    // The newest request handed on, and the live reactions and changes a page on its way may be
    // missing.
    let (mut latest, mut reactions) = (Generation::default(), kept::Kept::default());
    // The workspace's last boot answer as kept: Slack's sections that follow it are kept in it.
    let mut last: Option<Snapshot> = None;
    loop {
        tokio::select! {
            request = end.rx.recv() => {
                let Some(request) = request else { return };
                if let Some(cached) = ask(&request, &front, &mut asked).await
                    && end.tx.send(cached).await.is_err()
                {
                    return;
                }
                asked.retain(|g, _| g.0 + ASKED_MAX > request.id.0);
                latest = latest.max(request.id);
                if let Err(failed) = inner.send(request) {
                    asked.remove(&failed.generation);
                    if end.tx.send(failed).await.is_err() {
                        return;
                    }
                }
            }
            envelope = inner.rx.recv() => {
                let Some(envelope) = envelope else { return };
                let answered = asked.remove(&envelope.generation);
                let mut prune = false;
                match (answered, &envelope.event) {
                    (Some(Asked::Boot), Event::Booted(s)) => {
                        // Of this workspace only: an answer never writes another's part.
                        let mine = s.only(&front.workspace);
                        cache.put_snapshot(mine.clone());
                        last = Some(mine);
                        due |= !booted;
                        booted = true;
                    }
                    // A thread read only in part says nothing of what is newer: not kept.
                    (Some(Asked::Page { before, .. }), Event::History(p)) if !p.cut => {
                        let mut page = (**p).clone();
                        reactions.apply(envelope.generation, &mut page);
                        cache.put_page(page, before);
                        pages += 1;
                        prune = std::mem::take(&mut due) || pages % PRUNE_EVERY == 0;
                    }
                    (_, Event::Names { users }) => keep_named(&front, users),
                    (_, Event::Live(live)) => {
                        if let Some(r) = keep_live(&front, &mut last, live) {
                            reactions.keep(latest, r, &asked);
                        }
                        if let Some(c) = keep_change(&front, &mut last, live) {
                            reactions.keep_change(latest, (c.conversation, c.change), &asked);
                        }
                    }
                    _ => {}
                }
                reactions.forget(&asked);
                read |= matches!(envelope.event, Event::History(_));
                // Read once this boot is kept (it says whom it lists), and before the prune.
                let people = (booted && read && !handed).then(|| cache.people(front.workspace.clone()));
                handed |= people.is_some();
                if prune {
                    cache.prune();
                }
                if end.tx.send(envelope).await.is_err() {
                    return;
                }
                if let Some(people) = people {
                    tokio::spawn(hand_on(people, front.workspace.clone(), end.tx.clone()));
                }
            }
        }
    }
}

/// Keep what live update `live` tells of `front`'s workspace, in the boot answer `last` kept too: its
/// sections, its people, a reaction, which is given back for the pages on their way.
fn keep_live(front: &Front, last: &mut Option<Snapshot>, live: &Live) -> Option<crate::cache::Reacted> {
    let cache = &front.cache;
    match live {
        Live::Sections { workspace, sections, places } if *workspace == front.workspace => {
            let s = last.as_mut()?;
            s.resection(workspace, sections.clone(), places);
            s.sections_unknown = false;
            cache.put_snapshot(s.clone());
        }
        Live::People { workspace, users } if *workspace == front.workspace => {
            keep_people(cache, last.as_mut(), &front.workspace, users);
        }
        Live::Named { users, .. } | Live::Message { users, .. } => keep_named(front, users),
        r @ Live::Reaction { workspace, .. } if *workspace == front.workspace => {
            let r = reacted(last.as_ref(), r)?;
            cache.put_reaction(r.clone());
            return Some(r);
        }
        _ => {}
    }
    None
}

/// Keep what `live` tells became of a message of `front`'s workspace, in the boot answer `last` kept
/// too; given back for the pages on their way.
fn keep_change(front: &Front, last: &mut Option<Snapshot>, live: &Live) -> Option<Changed> {
    let (workspace, conversation, change) = match live {
        Live::Deleted { workspace, conversation, ts, .. } => (workspace, conversation, Change::Gone(*ts)),
        Live::Message { workspace, conversation, changed: true, message, .. } => {
            (workspace, conversation, Change::Copy(Box::new(message.clone())))
        }
        _ => return None,
    };
    if *workspace != front.workspace {
        return None;
    }
    if let Some(s) = last {
        s.changed(workspace, conversation, &change);
    }
    let changed = Changed { workspace: workspace.clone(), conversation: conversation.clone(), change };
    front.cache.put_change(changed.clone());
    Some(changed)
}

/// The people kept of `workspace`, once read, handed on to the UI when there are any.
async fn hand_on(
    people: impl Future<Output = Vec<User>>,
    workspace: WorkspaceId,
    tx: tokio::sync::mpsc::Sender<Envelope>,
) {
    let users = people.await;
    if !users.is_empty() {
        let event = Event::Live(Box::new(Live::Kept { workspace, users }));
        let _ = tx.send(Envelope { generation: Generation::PUSHED, event }).await;
    }
}

/// Keep those of `users`, whom Slack named apart from a page, who are of `front`'s workspace.
fn keep_named(front: &Front, users: &[User]) {
    let users: Vec<_> = users.iter().filter(|u| u.workspace == front.workspace).cloned().collect();
    if !users.is_empty() {
        front.cache.put_named(users);
    }
}

/// Keep a profile change of `users` as it says the people of `workspace` are now; the boot
/// answer `last` kept for the sections carries it too (their names and photo, and whether their
/// account is deactivated).
fn keep_people(cache: &Cache, last: Option<&mut Snapshot>, workspace: &WorkspaceId, users: &[User]) {
    let users: Vec<_> = users.iter().filter(|u| u.workspace == *workspace).cloned().collect();
    for u in last.into_iter().flat_map(|s| s.users.iter_mut()) {
        if let Some(new) = users.iter().find(|n| n.id == u.id) {
            (u.avatar, u.avatar_guessed) = new.changed_over(u.avatar.as_ref().map(|a| (a, u.avatar_guessed)));
            (u.name, u.display_name) = (new.name.clone(), new.display_name.clone());
            u.no_photo = new.no_photo;
            let mut said = new.clone();
            said.keep_unsaid(u);
            (u.real_name, u.deactivated) = (said.real_name, said.deactivated);
        }
    }
    cache.put_people(users);
}

/// Reaction update `live`, to keep in its message's rows; the user's own told by the boot answer
/// `last`'s account (none before one: left to the next read).
fn reacted(last: Option<&Snapshot>, live: &Live) -> Option<crate::cache::Reacted> {
    let Live::Reaction { workspace, conversation, ts, name, user, added } = live else {
        return None;
    };
    let me = last.iter().flat_map(|s| &s.workspaces).find(|w| w.id == *workspace).map(|w| &w.me)?;
    Some(crate::cache::Reacted {
        workspace: workspace.clone(),
        conversation: conversation.clone(),
        ts: *ts,
        name: name.clone(),
        user: user.clone(),
        me: me == user,
        added: *added,
    })
}

/// Note what `request` asks for, and the cache's answer to give first, if it has one.
async fn ask(request: &Request, front: &Front, asked: &mut HashMap<Generation, Asked>) -> Option<Envelope> {
    let id = request.id;
    match &request.command {
        Command::Boot => {
            asked.insert(id, Asked::Boot);
            let read = front.cache.snapshot(vec![front.workspace.clone()]);
            let s = within(front.waits.boot, read, "the boot snapshot", &front.on_slow).await?;
            Some(Envelope { generation: id, event: Event::CachedBoot(Box::new(s)) })
        }
        Command::History { target, before, limit } if *target.workspace() == front.workspace => {
            front.cache.protect(target.clone());
            asked.insert(id, Asked::Page { target: target.clone(), before: *before });
            if before.is_some() {
                return None;
            }
            let read = front.cache.newest(target.clone(), *limit);
            let page = within(front.waits.page, read, "a newest page", &front.on_slow).await?;
            let page = Page { cached_before: Page::ALL_KEPT, ..page };
            Some(Envelope { generation: id, event: Event::CachedHistory(Box::new(page)) })
        }
        // Read again after live updates were lost: kept like any newest page, with nothing of the
        // cache's given first (the UI shows the messages already).
        Command::Catchup { target, .. } if *target.workspace() == front.workspace => {
            front.cache.protect(target.clone());
            asked.insert(id, Asked::Page { target: target.clone(), before: None });
            None
        }
        _ => None,
    }
}

/// What `read` answers within `wait`; nothing when it takes longer, and `on_slow` is told.
async fn within<T>(wait: Duration, read: impl Future<Output = Option<T>>, what: &str, on_slow: &OnSlow) -> Option<T> {
    match tokio::time::timeout(wait, read).await {
        Ok(got) => got,
        Err(_) => {
            on_slow(&Fault::other(format!(
                "cache: {what} took longer than {} ms; went on without it",
                wait.as_millis()
            )));
            None
        }
    }
}
