//! A pane: a view of one conversation or thread — the selection, a VISUAL range, Insert mode,
//! where the view is anchored, the rows drawn last, the thread panel it opened and what it showed
//! before and after (its back/forward [`History`]). The messages are not the pane's: they are the
//! target's [`Timeline`], shared by every pane that shows it, and what is being written is the
//! target's draft ([`super::drafts`]). A pane asks for one more page of older messages when a
//! gesture takes its selection near the top (moving up, `gg`), never by itself: a page that
//! arrives asks for nothing more. Drawing lays out only the rows on screen.
//!
//! The selection, the VISUAL range and the anchor name messages by their timestamp, so they stay
//! on their messages whatever arrives before or after them.
//!
//! The view is anchored at the bottom: `bottom` is the message on the last row, or the newest
//! while nothing is selected (so new messages stay in view). Drawing moves `bottom` to keep the
//! selection on screen; it is a `Cell` because only drawing knows the rows' heights. At the top
//! of a history longer than the screen (`gg`), the oldest message is on the first row and newer
//! ones below `bottom` fill what is left; a history that fits whole sits at the bottom.

use super::timelines::Timeline;
use crate::mrkdwn::Block;
use slakio_core::layout::PaneId;
use slakio_core::model::{ClientMsgId, Message, Target, ThreadSummary, Ts, UserId};
use slakio_core::sanitize::Safe;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;

/// Targets a pane's back history keeps.
pub const HISTORY: usize = 50;

/// What a pane showed before (`Ctrl+O`) and after (`Ctrl+I`) what it shows now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    pub back: Vec<Target>,
    pub forward: Vec<Target>,
}

impl History {
    /// `from` was left for something new: it is the last one back, and nothing is forward.
    pub fn left(&mut self, from: Target) {
        self.back.push(from);
        if self.back.len() > HISTORY {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    /// Back from `from`: the target to show, if any (`from` goes forward).
    pub fn back(&mut self, from: &Target) -> Option<Target> {
        let to = self.back.pop()?;
        self.forward.push(from.clone());
        Some(to)
    }

    /// Forward from `from`: the target to show, if any (`from` goes back).
    pub fn forward(&mut self, from: &Target) -> Option<Target> {
        let to = self.forward.pop()?;
        self.back.push(from.clone());
        Some(to)
    }

    /// Keep only the targets `keep` says still exist.
    pub fn retain(&mut self, keep: impl Fn(&Target) -> bool) {
        self.back.retain(&keep);
        self.forward.retain(&keep);
    }
}

/// Messages asked for at a time.
pub const PAGE: u32 = 200;
/// Older messages are asked for when the selection comes this close to the oldest loaded one.
pub const PREFETCH: usize = 30;

/// A reaction as drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownReaction {
    pub name: Safe,
    pub count: u32,
    pub mine: bool,
    /// Who reacted, in Slack's order (may name fewer than `count`).
    pub users: Vec<UserId>,
}

impl slakio_core::model::Tally for ShownReaction {
    fn name(&self) -> &str {
        self.name.as_str()
    }

    fn tally(&mut self) -> (&mut u32, &mut bool, &mut Vec<UserId>) {
        (&mut self.count, &mut self.mine, &mut self.users)
    }
}

/// A message as drawn: every remote text already sanitised.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub ts: Ts,
    pub user: UserId,
    pub author: Safe,
    /// Written by the user.
    pub own: bool,
    pub text: Safe,
    /// The text read as Slack's markup, once, when the message arrives.
    pub body: Vec<Block>,
    pub thread: Option<ThreadSummary>,
    /// For a reply, its thread's own message ([`Message::parent`]).
    pub parent: Option<Ts>,
    pub reactions: Vec<ShownReaction>,
    pub edited: bool,
    /// The files it shares (their names sanitised where drawn).
    pub files: Vec<slakio_core::model::File>,
    /// The emoji addresses it gives, by name ([`Message::emoji_pictures`]).
    pub emoji_pictures: Vec<(String, String)>,
    /// What it tells when it is Slack's notice about the conversation (its texts sanitised):
    /// drawn as one quiet line ([`crate::ui::timeline::system`]).
    pub system: Option<slakio_core::model::System<Safe>>,
}

impl Shown {
    /// `m` as drawn, by `author` (the sender's name, sanitised), `own` when the user wrote it.
    pub fn new(m: &Message, author: Safe, own: bool) -> Self {
        let text = m.text.block();
        Self {
            ts: m.ts,
            user: m.user.clone(),
            author,
            own,
            body: crate::mrkdwn::parse(text.as_str()),
            text,
            thread: m.thread,
            parent: m.parent,
            reactions: m
                .reactions
                .iter()
                .map(|r| ShownReaction { name: r.name.line(), count: r.count, mine: r.mine, users: r.users.clone() })
                .collect(),
            edited: m.edited,
            emoji_pictures: m.emoji_pictures.iter().map(|(n, a)| (n.line().as_str().to_string(), a.clone())).collect(),
            files: m.files.clone(),
            system: m.system.as_deref().map(|s| s.map(slakio_core::sanitize::Remote::line)),
        }
    }
}

/// A row of a pane as last drawn, for the mouse: the message on it, and whether it is the
/// message's "N replies" link, or its "Show more" (or "Show less") row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub y: u16,
    pub message: usize,
    pub link: bool,
    pub more: bool,
}

/// A link of a message as last drawn, for the mouse and for `o`: its row, its cells `[x0, x1)`,
/// its message and its number among that message's links; `first`: where the link starts (the
/// letters that pick it are drawn there); `url`: its address as drawn (a click opens it only
/// while the message still has it there).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkSpot {
    pub y: u16,
    pub x0: u16,
    pub x1: u16,
    pub ts: Ts,
    pub link: usize,
    pub first: bool,
    pub url: String,
}

/// What a tip is about ([`TipSpot`]): a reaction of a message (its number among the message's
/// reactions), a workspace's own emoji drawn as its picture in the message's text (its name), or
/// an item of the message's strip of actions ([`crate::app::actions`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tip {
    Reaction(usize),
    Emoji(String),
    Action(crate::action::Action),
}

/// Something of a message as last drawn that has a tip, for the mouse: its row, its cells
/// `[x0, x1)`, its message and what it is; a reaction chip's emoji name as drawn (empty for
/// anything else but a quick reaction of the strip), so a chip whose emoji changed in place has
/// moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TipSpot {
    pub y: u16,
    pub x0: u16,
    pub x1: u16,
    pub ts: Ts,
    pub tip: Tip,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct Pane {
    pub target: Target,
    /// The selected message, by its timestamp; `None` until the user moves.
    pub selected: Option<Ts>,
    /// The other end of the VISUAL range, while selecting one.
    pub visual: Option<Ts>,
    /// The message on the last row (`None`: the newest). Kept by drawing.
    pub bottom: Cell<Option<Ts>>,
    /// The selected message and the rows below it to the pane's last one, as drawn last.
    pub below: Cell<Option<(Ts, usize)>>,
    /// The selected message is held that many rows above the last one (messages came in between
    /// it and the bottom): drawing keeps it there while the selection stays on it.
    pub held: Cell<Option<(Ts, usize)>>,
    /// Messages newer than this one came live below the view (`↓ N new` at the bottom edge),
    /// until the view reaches the newest.
    pub fresh: Cell<Option<Ts>>,
    /// The messages below the selection when the view was held, oldest first: any other one
    /// below the view now came after (live, or spliced in by a catch-up) and counts as new.
    pub seen: RefCell<Vec<Ts>>,
    /// The wheel moved the view away from the selection: `bottom` stays the message on the last
    /// row, with this many of its rows cut off below, and drawing does not follow the selection
    /// until a key moves it ([`Pane::step`] and the other moves take it back).
    pub free: Cell<Option<usize>>,
    /// Rows the wheel moved the view by (down when positive) since it was last drawn: only
    /// drawing knows the rows' heights.
    pub wheel: Cell<isize>,
    /// The oldest message drawn last: with the view moved by the wheel, near the top it wants
    /// one more older page, as the selection does.
    pub top: Cell<Option<Ts>>,
    /// The last gesture moved up (or to the oldest): near the top, it wants one more older
    /// page. Asking for pages takes it back.
    pub older: bool,
    /// `gg` in a thread: its older pages are asked for one after another, and its own message
    /// is selected once loaded (they come from what the backend read of it, at once). Any other
    /// move takes it back.
    pub to_root: bool,
    /// Its composer is being written in (Insert mode); only the pane with the keyboard is.
    pub insert: bool,
    /// The auto thread panel this pane opened beside it, while open.
    pub thread: Option<PaneId>,
    /// A thread's pane: the message of its conversation it was opened from (a reply's copy, or
    /// the thread's own message), selected there again when it closes.
    pub opened_from: Option<Ts>,
    /// What it showed before and after.
    pub history: History,
    /// The rows drawn last, by drawing (only it knows the rows' heights).
    pub hits: RefCell<Vec<Hit>>,
    /// The long messages laid out last with a "Show more" (or "Show less") row, on screen or
    /// not, by drawing: the key that unfolds one does it only there.
    pub folds: RefCell<Vec<Ts>>,
    /// The long messages shown whole (their "Show more" taken), by their timestamp.
    pub expanded: HashSet<Ts>,
    /// The links drawn last, by drawing.
    pub links: RefCell<Vec<LinkSpot>>,
    /// The reactions and emoji pictures drawn last, by drawing.
    pub tips: RefCell<Vec<TipSpot>>,
    /// When its links were last drawn where they were not before (a message came, was edited,
    /// or the view moved), by drawing: a click on one just after only selects.
    pub links_moved: Cell<Option<std::time::Instant>>,
    /// When its reaction chips (or emoji pictures) were last drawn where they were not before,
    /// by drawing: a release on a chip just after only selects its message.
    pub chips_moved: Cell<Option<std::time::Instant>>,
    /// The message its strip of actions is drawn on, by drawing, and the quick reactions it
    /// shows there: kept while the strip stays on that message, so they never move under the
    /// pointer.
    pub strip: RefCell<Option<(Ts, Vec<String>)>>,
    /// The message the strip was drawn on last (`None`: no strip), by drawing.
    pub strip_on: Cell<Option<Ts>>,
    /// When the strip last came onto a message, and when its items were last drawn where they
    /// were not before, by drawing: a release on one just after only selects its message.
    pub strip_came: Cell<Option<std::time::Instant>>,
    pub strip_moved: Cell<Option<std::time::Instant>>,
    /// Where its composer's Send button was drawn last (`None`: not drawn), by drawing; when it
    /// last came, and when it was last drawn where it was not before (coming or going too): a
    /// release on it just after sends nothing.
    pub send_spot: Cell<Option<ratatui::layout::Rect>>,
    pub send_came: Cell<Option<std::time::Instant>>,
    pub send_moved: Cell<Option<std::time::Instant>>,
    /// When the keyboard last came to it, as a count of its moves (`0`: never): a move by place
    /// prefers the pane it came from.
    pub focused_at: u64,
    /// A link opened at this message: it is selected once its messages are loaded.
    pub jump: Option<Ts>,
    /// `jump` is the start of a day: the first message at it or after is selected and marked.
    pub by_date: bool,
    /// The message a link opened, marked for a moment; until when, once the app's clock said.
    pub flash: Option<(Ts, Option<std::time::Instant>)>,
    /// The row of a message sent from here (under the messages) selected instead of a message,
    /// by the id it was sent with; it counts only while no message is selected.
    pub echo: Option<ClientMsgId>,
    /// The input that selected that row: its keys act on nothing there.
    pub echo_burst: u64,
    /// The rows of messages sent from here as drawn last, by drawing: the row, and whose.
    pub echo_hits: RefCell<Vec<(u16, ClientMsgId)>>,
}

impl Pane {
    pub fn new(target: Target) -> Self {
        Self {
            target,
            selected: None,
            visual: None,
            bottom: Cell::new(None),
            below: Cell::new(None),
            held: Cell::new(None),
            fresh: Cell::new(None),
            seen: RefCell::new(Vec::new()),
            free: Cell::new(None),
            wheel: Cell::new(0),
            top: Cell::new(None),
            older: false,
            to_root: false,
            insert: false,
            thread: None,
            opened_from: None,
            history: History::default(),
            hits: RefCell::new(Vec::new()),
            folds: RefCell::new(Vec::new()),
            expanded: HashSet::new(),
            links: RefCell::new(Vec::new()),
            tips: RefCell::new(Vec::new()),
            links_moved: Cell::new(None),
            chips_moved: Cell::new(None),
            strip: RefCell::new(None),
            strip_on: Cell::new(None),
            strip_came: Cell::new(None),
            strip_moved: Cell::new(None),
            send_spot: Cell::new(None),
            send_came: Cell::new(None),
            send_moved: Cell::new(None),
            focused_at: 0,
            jump: None,
            by_date: false,
            flash: None,
            echo: None,
            echo_burst: 0,
            echo_hits: RefCell::new(Vec::new()),
        }
    }

    /// Show `target` instead, from scratch: no selection, the newest in view. Its history stays
    /// (the caller says where `target` came from).
    pub fn show(&mut self, target: Target) {
        let history = std::mem::take(&mut self.history);
        *self = Self { history, ..Self::new(target) };
    }

    /// Nothing of it is on screen: where drawing put its Send button, its chips and its strip of
    /// actions is forgotten, so the frame that draws them again counts them as just come (a
    /// click on one just after does nothing).
    pub fn forget_drawn(&self) {
        self.send_spot.set(None);
        self.forget_tips();
    }

    /// [`Pane::forget_drawn`] for its chips and its strip alone, which a list of emoji may cover;
    /// its Send button is never under one.
    pub fn forget_tips(&self) {
        self.tips.borrow_mut().clear();
        self.strip_on.set(None);
    }

    /// The thread under `ts` in this pane's conversation.
    pub fn thread_target(&self, ts: Ts) -> Target {
        Target::Thread {
            workspace: self.target.workspace().clone(),
            conversation: self.target.conversation().clone(),
            thread: ts,
        }
    }

    pub fn is_thread(&self) -> bool {
        matches!(self.target, Target::Thread { .. })
    }

    /// The page of `tl` (this pane's timeline) to ask for next, if one is wanted: the newest
    /// first, then an older one when the last gesture moved up near the top (also one that
    /// failed, when it may be asked for again), or `gg` in a thread wants its start.
    pub fn wants(&self, tl: &Timeline) -> Option<Option<Ts>> {
        let older = self.older || self.to_root;
        let again = older && tl.older_failed().is_some() && tl.retryable();
        if tl.pending.is_some() || tl.queued || tl.complete || (tl.failed.is_some() && !again) {
            return None;
        }
        if tl.cached {
            return Some(None);
        }
        let Some(first) = tl.items.first() else { return Some(None) };
        // With the view moved by the wheel, its top is what comes near the oldest; else the
        // selection.
        let near = match self.free.get() {
            Some(_) => self.top.get().and_then(|ts| tl.index_near(ts)),
            None => self.selected_index(tl),
        };
        let near_top = near.is_some_and(|s| s < PREFETCH);
        (self.to_root || self.seeking(tl) || (self.older && near_top)).then_some(Some(first.ts))
    }

    /// The selected message's index in `tl` (this pane's timeline).
    pub fn selected_index(&self, tl: &Timeline) -> Option<usize> {
        self.selected.and_then(|ts| tl.index_near(ts))
    }

    /// Select message `i` of `tl` (this pane's timeline).
    pub fn select_index(&mut self, i: usize, tl: &Timeline) {
        self.selected = tl.items.get(i).map(|m| m.ts);
    }

    /// Select the next (`1`) or previous (`-1`) message of `tl` (this pane's timeline); the
    /// first move selects the newest.
    pub fn step(&mut self, by: isize, tl: &Timeline) {
        self.older = by < 0;
        self.to_root = false;
        self.follow();
        let Some(last) = tl.items.len().checked_sub(1) else { return };
        let i = match self.selected_index(tl) {
            None => last,
            Some(s) => s.saturating_add_signed(by).min(last),
        };
        self.select_index(i, tl);
    }

    /// Select the newest message of `tl` (this pane's timeline).
    pub fn select_newest(&mut self, tl: &Timeline) {
        self.to_root = false;
        self.follow();
        self.selected = tl.items.last().map(|m| m.ts);
    }

    /// Show long message `ts` whole, or fold it again.
    pub fn fold(&mut self, ts: Ts) {
        if !self.expanded.remove(&ts) {
            self.expanded.insert(ts);
        }
    }

    /// The message this thread pane is the thread of, when loaded in `tl` (its timeline).
    pub fn root(&self, tl: &Timeline) -> Option<usize> {
        let Target::Thread { thread, .. } = &self.target else { return None };
        tl.position(*thread)
    }

    /// Select the message on screen row `y` as last drawn; `Some(link)` when there is one.
    pub fn hit(&self, y: u16) -> Option<Hit> {
        self.hits.borrow().iter().find(|h| h.y == y).copied()
    }

    /// Select the oldest message loaded in `tl` (its timeline); one more older page is wanted
    /// (in a thread, every one up to its own message).
    pub fn select_oldest(&mut self, tl: &Timeline) {
        if tl.items.is_empty() {
            return;
        }
        self.select_index(0, tl);
        self.follow();
        self.older = true;
        self.to_root = self.is_thread() && !tl.complete;
    }

    /// The selected messages of `tl` (this pane's timeline): the VISUAL range, or the selected
    /// one, as indices.
    pub fn range(&self, tl: &Timeline) -> Option<(usize, usize)> {
        let s = self.selected_index(tl)?;
        let v = self.visual.and_then(|ts| tl.index_near(ts)).unwrap_or(s);
        Some((s.min(v), s.max(v)))
    }

    /// The message a link opened selected in `tl` (this pane's timeline) and marked, once `tl`
    /// has its messages; then nothing more is waited for. A thread whose older replies are not
    /// all loaded keeps reading them back ([`Pane::wants`]) until the reply is among them. A
    /// message that is not there (deleted) is not marked: the nearest one is selected. A day
    /// read lands on its first message, or on the newest when nothing was written on or after
    /// it. `Some` once landed: how.
    pub fn land(&mut self, tl: &Timeline) -> Option<Landed> {
        let at = self.jump.filter(|at| (tl.pending.is_none() || tl.holds(*at)) && !tl.cached)?;
        if self.seeking(tl) {
            return None;
        }
        let i = tl.index_near(at)?;
        self.jump = None;
        (self.visual, self.older, self.to_root) = (None, false, false);
        self.held.set(None);
        self.follow();
        self.selected = Some(tl.items[i].ts);
        if std::mem::take(&mut self.by_date) {
            self.flash = Some((tl.items[i].ts, None));
            return Some(if tl.items[i].ts < at { Landed::Quiet(at) } else { Landed::Found });
        }
        let found = tl.position(at).is_some();
        self.flash = found.then_some((at, None));
        Some(if found { Landed::Found } else { Landed::Missing })
    }

    /// A thread pane waits for a link's reply older than the oldest loaded, and older ones are
    /// left to read back.
    fn seeking(&self, tl: &Timeline) -> bool {
        let first = tl.items.first().map(|m| m.ts);
        self.is_thread() && !tl.complete && self.jump.is_some_and(|at| first.is_some_and(|f| at < f))
    }

    /// The user's own message was added after the newest: back to the newest, so it is in
    /// view.
    pub fn echoed(&mut self) {
        self.selected = None;
        self.echo = None;
        self.visual = None;
        self.bottom.set(None);
        self.follow();
    }

    /// The view follows the selection again (a key moved it): one the wheel moved away comes
    /// back to it the least way, from where it is.
    pub fn follow(&self) {
        self.free.set(None);
        self.wheel.set(0);
    }

    /// The wheel moves the view `rows` rows (down when positive), not the selection; up near
    /// the top, it wants one more older page.
    pub fn scroll(&mut self, rows: isize) {
        if self.free.get().is_none() {
            self.free.set(Some(0));
        }
        self.wheel.set(self.wheel.get().saturating_add(rows));
        self.older = rows < 0;
    }
}

/// Where a pane waiting for a message landed ([`Pane::land`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landed {
    /// On the message (or the day's first).
    Found,
    /// The message is not there (deleted): on the nearest one.
    Missing,
    /// Nothing was written on or after the day starting at this time: on the newest.
    Quiet(Ts),
}

#[cfg(test)]
pub(crate) mod tests;
