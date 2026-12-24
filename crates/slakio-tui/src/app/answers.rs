//! The backend as the app sees it: connecting asks for the workspaces, the requests queued are
//! taken by the binary's loop, and each answer goes to whoever asked ([`App::on_backend`]). A
//! failed request ends what waited for it — the list's "Loading", a page asked for, a change to
//! a saved item — and the status line says why; nothing waits for an answer that never comes.

use super::model::{Model, SignedIn};
use super::status::Level;
use super::{App, Effect};
use slakio_core::backend::{Capabilities, Command, Envelope, Event, FailKind, Generation, Request, Snapshot};
use slakio_core::fault::Fault;
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::WorkspaceId;
use std::time::Instant;

/// A boot asked for: of one workspace, or of every workspace the backend has (`None`).
#[derive(Clone, Debug)]
pub(crate) struct Boot {
    pub workspace: Option<WorkspaceId>,
    /// The last request (an answer to an older one is dropped).
    pub id: Generation,
    /// Why it failed, when it did.
    pub failed: Option<FailKind>,
    /// Nothing can be changed in the workspace.
    pub read_only: bool,
    /// Slack no longer accepts the workspace's sign-in, which it did before in this run.
    pub signed_out: bool,
    /// Signed in again: once it has booted, its open panes catch up.
    pub again: bool,
    /// The first request of the backend that serves the workspace now: an answer to one asked
    /// before was the backend's it replaced (signed in again).
    pub since: Generation,
}

impl App {
    /// Use a backend that can do `caps`: asks it for every workspace at once.
    pub fn connect(&mut self, caps: Capabilities) {
        self.backend = Some(caps);
        let id = self.work.requests.ask(None, Command::Boot);
        let read_only = caps.read_only;
        let since = Generation::default();
        self.boots =
            vec![Boot { workspace: None, id, failed: None, read_only, signed_out: false, again: false, since }];
    }

    /// Use a backend of the workspaces `signed` (signed in to, in the switcher's order), each
    /// asked for on its own: one that fails or never answers holds none of the others back.
    pub fn connect_workspaces(&mut self, caps: Capabilities, signed: &[SignedIn]) {
        self.backend = Some(caps);
        self.model.sign_ins(signed);
        self.set_hosts(signed);
        self.shell.clamp(&self.model, self.list_height());
        self.work.clamp(&self.model);
        self.boots = signed
            .iter()
            .map(|s| Boot {
                workspace: Some(s.id.clone()),
                id: self.work.requests.ask(Some(s.id.clone()), Command::Boot),
                failed: None,
                read_only: caps.read_only || s.read_only,
                signed_out: false,
                again: false,
                since: Generation::default(),
            })
            .collect();
    }

    /// The requests for the backend queued since the last call.
    pub fn take_commands(&mut self, now: Instant) -> Vec<Request> {
        self.work.send_older(now);
        self.work.take_requests()
    }

    /// The boot of the workspace shown (or of every workspace).
    pub(super) fn boot_here(&self) -> Option<&Boot> {
        let ws = self.shell.current_id(&self.model);
        let own = self.boots.iter().find(|b| b.workspace.is_some() && b.workspace == ws);
        own.or_else(|| self.boots.iter().find(|b| b.workspace.is_none()))
    }

    /// What is shown came from the local cache and the backend has not answered with its own:
    /// the list of the workspace shown, or the active pane's messages.
    pub fn showing_cached(&self) -> bool {
        self.shell.current(&self.model).is_some_and(|w| self.model.is_cached_in(&w.id)) || self.work.active_cached()
    }

    /// Why the last request for the workspace shown failed, if it did.
    pub fn boot_failed(&self) -> Option<&FailKind> {
        self.boot_here()?.failed.as_ref()
    }

    /// The workspace shown boots on its own (not with every workspace at once).
    pub fn boots_alone(&self) -> bool {
        self.boot_here().is_some_and(|b| b.workspace.is_some())
    }

    /// Why nothing of the workspace shown could be loaded, in words, when asking again cannot
    /// help and it is one of several (with one, the sign-in screen says it): its list says why,
    /// and what to do, for as long as it shows, once the notice is gone.
    pub fn failed_why(&self) -> Option<Label> {
        let ws = self.shell.current_id(&self.model)?;
        let kind = self.boot_failed()?;
        let shown = self.model.is_loaded_in(&ws);
        (self.boots.len() > 1 && self.boots_alone() && !shown && !kind.retryable()).then(|| failure(kind))
    }

    /// Why the last request for workspace `ws` failed, if it did.
    pub fn boot_failed_in(&self, ws: &WorkspaceId) -> Option<&FailKind> {
        let own = self.boots.iter().find(|b| b.workspace.as_ref() == Some(ws));
        own.or_else(|| self.boots.iter().find(|b| b.workspace.is_none()))?.failed.as_ref()
    }

    /// What could not be loaded where retrying would ask again — the workspace shown, else the
    /// active pane's messages — and why; `None` when nothing failed there.
    pub fn failed_here(&self) -> Option<&FailKind> {
        self.boot_failed().or_else(|| self.work.active_failed())
    }

    /// `r` asks again here now: the workspace shown failed for a reason that may pass, else the
    /// active pane's page may be asked for again (not while Slack's pause runs: it is asked for
    /// again by itself then).
    pub fn can_retry(&self) -> bool {
        self.boot_failed().map_or_else(|| self.work.active_retryable(), FailKind::retryable)
    }

    /// `r` (`:retry`): ask again for what could not be loaded for a reason that may pass — the
    /// workspace shown (also one still loading, or shown from the cache while Slack has not
    /// answered: its backend may hang or be gone), else the active pane's messages. Only when
    /// asked: nothing retries on its own.
    pub(super) fn retry(&mut self, now: Instant) {
        if self.shell.view == super::shell::View::Activity && self.retry_activity() {
            return;
        }
        let here = self.boot_here().map(|b| (b.workspace.clone(), b.failed.clone()));
        let loading = matches!(&here, Some((Some(ws), None)) if !self.model.is_fresh(ws));
        match here {
            Some((ws, Some(kind))) if kind.retryable() => self.boot_again(ws),
            // Asking again cannot help: say why once more.
            Some((ws, Some(kind))) => self.say_failed(ws.or_else(|| self.shell.current_id(&self.model)), &kind, now),
            // An answer to the older ask, should it still come, is dropped.
            Some((ws, None)) if loading => self.boot_again(ws),
            _ if self.work.retry() => {}
            // The page cannot be asked for again (now): say why once more.
            _ => match self.work.active_failed().cloned() {
                Some(kind) => {
                    let pane = self.work.active().and_then(|id| self.work.pane(id));
                    self.say_failed(pane.map(|p| p.target.workspace().clone()), &kind, now);
                }
                None => self.info(Msg::Label(Label::StatusNothingToRetry), now),
            },
        }
    }

    /// Why asking again cannot help, said once more: for a workspace Slack signed out while the
    /// app ran, that `:login` signs in again (the words for a refusal at the start stay).
    fn say_failed(&mut self, ws: Option<WorkspaceId>, kind: &FailKind, now: Instant) {
        match ws.filter(|ws| *kind == FailKind::Auth && self.signed_out_in(ws)) {
            Some(ws) => self.say_signed_out(&ws, now),
            None => self.warn(Msg::Label(failure(kind)), now),
        }
    }

    /// Ask again for every boot that failed for a reason that may pass (the network is on again).
    pub(super) fn boot_failed_again(&mut self) {
        let failed: Vec<Option<WorkspaceId>> = self
            .boots
            .iter()
            .filter(|b| b.failed.as_ref().is_some_and(FailKind::retryable))
            .map(|b| b.workspace.clone())
            .collect();
        for ws in failed {
            self.boot_again(ws);
        }
    }

    /// Ask again for the boot of `ws`: the answer to the one asked before is dropped.
    fn boot_again(&mut self, ws: Option<WorkspaceId>) {
        let id = self.work.requests.ask(ws.clone(), Command::Boot);
        if let Some(b) = self.boots.iter_mut().find(|b| b.workspace == ws) {
            (b.id, b.failed) = (id, None);
        }
    }

    /// An event of the backend, which arrived at `now`. `true` when the screen changed; an
    /// answer to an older request is dropped.
    pub fn on_backend(&mut self, envelope: Envelope, now: Instant) -> bool {
        let id = envelope.generation;
        // The user's reactions confirmed a while ago are no longer applied over a read.
        for (_, tl) in self.work.timelines.iter_mut() {
            tl.forget_written(now);
        }
        let boot = self.boots.iter().position(|b| b.id == id);
        let changed = match envelope.event {
            Event::Booted(snapshot) => boot.is_some_and(|b| self.on_boot(b, &snapshot, false, now)),
            Event::CachedBoot(snapshot) => boot.is_some_and(|b| self.on_boot(b, &snapshot, true, now)),
            Event::CachedHistory(page) => {
                self.model.add_users(page.target.workspace(), &page.users);
                self.work.on_cached_page(id, &page, &self.model)
            }
            Event::History(page) => {
                // Its authors' names first: a page's messages are drawn with them as it arrives.
                self.model.add_users(page.target.workspace(), &page.users);
                self.learn_own_reactions(&page);
                if let Some(changed) = self.reread_answered(id, &page) {
                    changed
                } else {
                    self.jump_answered(id, None);
                    let took = self.work.on_page(id, &page, &self.model);
                    // A message sent from here that a page taken holds is settled (its echo
                    // goes); one no timeline took shows nothing, so it settles nothing.
                    let settled = took && self.settle_page(id, &page);
                    if took {
                        self.deletion_page(&page);
                    }
                    took | self.settled_by_read(id, &page, took) | settled
                }
            }
            Event::Found(found) => self.on_found(id, *found),
            Event::Activity(feed) => self.on_activity(id, *feed, now),
            Event::Saved { items, taken } => self.on_saved(id, items, taken, now),
            Event::Failed { request, kind, detail } => self.on_failed(request, kind, &detail, now),
            Event::Live(live) => self.on_live(*live, now),
            Event::Progress { file, got, total } => self.on_progress(id, &file, got, total),
            Event::Downloaded { path, unmarked, .. } => self.on_downloaded(id, path, unmarked, now),
            // A download stopped answers for itself.
            Event::Cancelled { .. } => false,
            Event::Reacted(r) => self.on_reacted(&r, now),
            Event::Posted(p) => self.on_posted(&p, now),
            Event::Rechecked(r) => self.on_rechecked(id, &r, now),
            Event::Original(read) => self.on_original(id, &read, now),
            Event::Changed(c) => self.on_changed(&c, now),
            // A workspace's own emoji: its text is drawn again with them.
            Event::Emoji { emoji, truncated } => {
                let came = self.images.customs.answered(id, emoji, truncated);
                if came {
                    self.emoji_came(now);
                }
                came
            }
            // A workspace's user groups: its text is drawn again with their handles.
            Event::Groups { groups } => self.model.groups.answered(id, groups),
            Event::Names { users } => self.mention_names_answered(id, &users),
            Event::Image { bytes } => {
                if let Some(job) = self.images.answered(id, bytes) {
                    self.effects.push(Effect::Decode(job));
                }
                false
            }
        };
        // A photo no one shows any more leaves the terminal (no picture of it stays held).
        for gone in self.model.take_gone_photos() {
            self.images.forget_photo(&gone);
        }
        // A reactions popup whose message or pane went goes too.
        self.forget_unseen_reactions();
        // A link's message, selected as its page came, is marked from now.
        self.landed(now);
        // A workspace booted while Activity shows is read.
        self.watch_activity(now, false);
        // The tabs of the last run open once every pane's conversation is known.
        let changed = changed | self.try_restore(now);
        // A pane the answer closed may have ended a zoom.
        self.forget_zoomed(now);
        changed
    }

    /// The answer of boot `b` (the cache's, when `cached`: drawn only while the backend's own
    /// has not come). The list's cursor stays on the row it was on.
    fn on_boot(&mut self, b: usize, snapshot: &Snapshot, cached: bool, now: Instant) -> bool {
        let (anchor, net) = (self.shell.anchor(&self.model), self.model.net);
        let notices = std::mem::take(&mut self.model.notices);
        match self.boots[b].workspace.clone() {
            None if !cached => self.model = self.model.renewed(snapshot.clone()),
            None if !self.model.is_loaded() || self.model.is_cached() => self.model = Model::cached(snapshot.clone()),
            Some(ws) if !cached || !self.model.is_fresh(&ws) => self.model.merge(&ws, snapshot, cached),
            _ => {
                self.model.notices = notices;
                return false;
            }
        }
        (self.model.net, self.model.notices) = (net, notices);
        if !cached {
            self.boots[b].failed = None;
            // Whether the user signed in to each accepted the first send there, an earlier run's
            // answer (the demo sends nothing to Slack and never asks).
            if !self.backend.is_some_and(|c| c.demo) {
                snapshot.workspaces.iter().for_each(|w| self.first_send.want(&w.id, &w.me));
            }
            if let Some(ws) = self.boots[b].workspace.clone().filter(|_| std::mem::take(&mut self.boots[b].again)) {
                self.work.catch_up(&ws, true);
                // Its own emoji and its user groups are read again when next shown.
                self.images.customs.forget(&ws);
                self.model.groups.again(&ws);
            }
            // Unknown is not zero: the counts kept are shown, and the status line says so (with
            // several workspaces, whose, short; its stripe found by id, two may have one name).
            // With none kept, the views say the counts are unknown until a later start reads them.
            let ids: Vec<WorkspaceId> = snapshot.workspaces.iter().map(|w| w.id.clone()).collect();
            let mut kept = false;
            for ws in ids {
                let none = (self.model.conversations().iter())
                    .filter(|c| c.workspace == ws)
                    .all(|c| c.unread == 0 && c.mentions == 0);
                kept |= snapshot.counts_failed && !none;
                if snapshot.counts_failed && none {
                    self.model.counts_unknown.insert(ws);
                } else {
                    self.model.counts_unknown.remove(&ws);
                }
            }
            if snapshot.counts_failed {
                let whose = self.boots[b].workspace.clone().filter(|_| self.boots.len() > 1);
                let label = if kept && whose.is_none() { Label::FailCounts } else { Label::FailCountsNone };
                match whose.and_then(|ws| self.model.workspace(&ws).cloned()) {
                    Some(w) => {
                        let why = self.i18n.label(label).to_string();
                        let msg = Msg::FailWorkspace { workspace: w.name.line().into_string(), why };
                        self.status.queue_about(msg, Level::Warning, Some(w.id.clone()), now);
                    }
                    None => self.status.queue(Msg::Label(label), Level::Warning, now),
                }
            }
        }
        let h = self.list_height();
        self.shell.clamp(&self.model, h);
        self.shell.restore(anchor, &self.model, h);
        self.work.clamp(&self.model);
        true
    }

    /// Request `id` failed: whatever waited for it stops waiting, the status line says why and
    /// the error log gets the backend's detail.
    fn on_failed(&mut self, id: Generation, mut kind: FailKind, detail: &str, now: Instant) -> bool {
        // A read asked to settle a message sent, a reaction or a deletion, or before one: what it
        // was to settle stays so (drawn again, no longer checking); refused for the sign-in, its workspace
        // is signed out as for any other request.
        let read = self.recheck_failed(id, now).or_else(|| self.reread_failed(id));
        if let Some((ws, changed)) = read.or_else(|| self.original_failed(id, &kind, now)) {
            if kind == FailKind::Auth && self.model.is_fresh(&ws) {
                let fault = Fault::other(format!("{kind:?}: {}", log_safe(detail)));
                self.effects.push(Effect::Record { context: "backend", fault });
                self.signed_out(ws, now);
                return true;
            }
            return changed;
        }
        self.jump_answered(id, Some(&kind));
        // A picture that failed says so on its card (never in the status line or the log).
        if self.images.failed(id, &kind, now) {
            return true;
        }
        // A workspace's own emoji not read: its shortcodes stay text (never said).
        if self.images.customs.failed(id, &kind, now) {
            return false;
        }
        // A workspace's user groups not read: they show their ids (never said).
        if self.model.groups.failed(id, &kind, now) {
            return false;
        }
        if self.download_failed(id, &kind, now) {
            let fault = Fault::other(format!("{kind:?}: {}", log_safe(detail)));
            self.effects.push(Effect::Record { context: "download", fault });
            return true;
        }
        // A search's failure is said in its popup, Activity's at its end (and kept in the error
        // log); refused for the sign-in, its workspace is signed out as for any other request.
        if let Some(ws) = self.search_failed(id, &kind, now).or_else(|| self.activity_failed(id, &kind)) {
            let fault = Fault::other(format!("{kind:?}: {}", log_safe(detail)));
            self.effects.push(Effect::Record { context: "backend", fault });
            if kind == FailKind::Auth && self.model.is_fresh(&ws) {
                self.signed_out(ws, now);
            }
            return true;
        }
        let (mut whose, mut page, mut stale) = (None, None, None);
        let waited = if let Some(b) = self.boots.iter_mut().find(|b| b.id == id) {
            b.failed = Some(kind.clone());
            whose = b.workspace.clone();
            true
        } else {
            let pane = self.work.on_failed(id, kind.clone(), now);
            stale = pane.as_ref().map(|ws| self.replaced_since(ws, id));
            page = pane.or_else(|| self.on_save_failed(id));
            page.is_some()
        };
        // Asked of the backend a sign-in replaced since, whatever it said: a page is asked again
        // of the new one; a change is said to have failed for the network (it may have been made).
        match (stale, &page) {
            (Some(true), Some(ws)) => {
                self.work.retry_signed_in(&ws.clone());
                return true;
            }
            (None, Some(ws)) if self.replaced_since(ws, id) => kind = FailKind::Network,
            _ => {}
        }
        // Refused for the sign-in in a workspace whose backend answered in this run: signed out
        // while running (one shown only from the cache was refused at the start).
        let gone = whose.clone().or(page).filter(|ws| kind == FailKind::Auth && self.model.is_fresh(ws));
        if let Some(ws) = gone.filter(|_| waited) {
            self.signed_out(ws, now);
            let fault = Fault::other(format!("{kind:?}: {}", log_safe(detail)));
            self.effects.push(Effect::Record { context: "backend", fault });
        } else if waited {
            // With several workspaces, the words say whose start failed.
            let name = whose.filter(|_| self.boots.len() > 1).and_then(|ws| self.model.workspace(&ws).cloned());
            // A notice about a workspace names it by id, so its stripe is its own whatever its name.
            let about = |w: &slakio_core::model::Workspace| Some(w.id.clone());
            match name {
                // A refused sign-in has words of its own, short enough to keep the name.
                Some(w) if kind == FailKind::Auth => {
                    let msg = Msg::FailWorkspaceAuth { workspace: w.name.line().into_string() };
                    self.status.show_about(msg, Level::Warning, about(&w), now);
                }
                Some(w) => {
                    let why = self.i18n.label(failure(&kind)).to_string();
                    let msg = Msg::FailWorkspace { workspace: w.name.line().into_string(), why };
                    self.status.show_about(msg, Level::Warning, about(&w), now);
                }
                None => self.warn(Msg::Label(failure(&kind)), now),
            }
            let fault = Fault::other(format!("{kind:?}: {}", log_safe(detail)));
            self.effects.push(Effect::Record { context: "backend", fault });
        }
        waited
    }
}

impl App {
    /// Request `id` of workspace `ws` was asked of a backend that a sign-in replaced since.
    fn replaced_since(&self, ws: &WorkspaceId, id: Generation) -> bool {
        self.boots.iter().any(|b| b.workspace.as_ref() == Some(ws) && id < b.since)
    }
}

mod live;

/// The status line's words for a failure of `kind`.
pub(crate) fn failure(kind: &FailKind) -> Label {
    match kind {
        FailKind::ReadOnly => Label::FailReadOnly,
        FailKind::Network => Label::FailNetwork,
        FailKind::Auth => Label::FailAuth,
        FailKind::RateLimited { .. } => Label::FailRateLimited,
        FailKind::CapReached | FailKind::RunLimit => Label::FailCapReached,
        FailKind::Offline => Label::FailOffline,
        FailKind::Busy => Label::FailBusy,
        FailKind::Api { .. } => Label::FailApi,
        FailKind::TooLarge => Label::FailTooLarge,
        FailKind::Unsaved => Label::FailUnsaved,
        FailKind::Cancelled => Label::FailCancelled,
        FailKind::Stalled => Label::FailStalled,
    }
}

/// The most of a backend's detail the error log keeps.
const DETAIL_MAX: usize = 200;

/// `detail` as one line of the error log: control characters (a terminal escape among them)
/// become spaces, and it is cut to [`DETAIL_MAX`] characters. An adapter puts no message text,
/// token or cookie in a detail; this only keeps a stray one from growing the log.
pub(in crate::app) fn log_safe(detail: &str) -> String {
    detail.chars().map(|c| if c.is_control() { ' ' } else { c }).take(DETAIL_MAX).collect()
}
