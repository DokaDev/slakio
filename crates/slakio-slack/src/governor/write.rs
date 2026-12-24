//! Writes' own rails, beside the reads' and in front of them. A write is a reaction (added or
//! removed), a message posted ([`WriteMethod::ChatPostMessage`]) or one deleted
//! ([`WriteMethod::ChatDelete`]):
//!
//! * the **write lock** — [`super::WRITES_ENV`] `off`, or the run's write ceiling reached, locks
//!   every write for the rest of the run ([`Governor::for_run`], [`Governor::lock_writes`]);
//!   nothing unlocks them. Each kind has a run lock of its own besides, for its own ceiling:
//!   reaching the posts' locks posting only ([`Governor::lock_posts`]), reaching the reactions'
//!   locks reactions only, reaching the deletions' locks deleting only. The locks are looked at when a write is let through and again just
//!   before it is sent ([`Governor::writes_open`]);
//! * **two switches**, apart from the locks and undone by being switched on again: the
//!   `reactions` setting ([`Governor::set_reactions`]) for reactions only, and one for messages
//!   ([`Governor::set_messages`]) for posts and deletions. Off, no write of that kind is let through, and
//!   one let through earlier is refused at the last look before it is sent, but one already
//!   sending finishes. The locks win: switched on, writes stay locked once locked;
//! * **small budgets for the whole process**, every workspace together, counted when a write is
//!   let through, whatever happens to it after, so a loop is bounded: each kind's own minute,
//!   hour and run windows ([`super::Limits::reaction_per_minute`],
//!   [`super::Limits::post_per_minute`], [`super::Limits::delete_per_minute`] and the others), so raising the shared ones never
//!   raises a kind's; the shared windows every write counts in too
//!   ([`super::Limits::write_per_minute`], [`super::Limits::write_per_hour`], the run ceiling
//!   [`super::Limits::write_per_process`]); and the shared totals, as something the user asked
//!   for. A write refused by any of them is counted in none;
//! * **posts spaced per conversation**: two posts to one conversation of one workspace
//!   ([`PostPlace`]) go at least [`super::Limits::post_conversation_spacing`] apart, the first
//!   of the run included; a post asked sooner waits for its turn, and when
//!   [`super::Limits::post_conversation_queue`] already wait for it one more is refused before
//!   it is counted. After its wait a post is looked at again (the network, the locks, the
//!   messages switch, the pause) and refused if any of them now says no;
//! * **one pause for every write** when Slack asks a write to slow down
//!   ([`Governor::pause_writes`]), looked at when a write is let through and again just before
//!   it is sent: reads are not paused by it, and a read's pause does not pause writes;
//! * one write of a lane at a time ([`super::Limits::lane_write_in_flight`]), at least
//!   [`super::Limits::write_spacing`] apart.
//!
//! [`Governor::admit_write`] is the only way a write is let through: it takes a
//! [`WriteMethod`], never a read's [`crate::method::Method`].

mod posts;

pub use posts::PostPlace;

use super::{Admitted, Clock, DEFAULT_PAUSE, Governor, HOUR, Kept, Lane, Limits, Priority, WINDOW};
use crate::error::SlackError;
use crate::method::WriteMethod;
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

/// The longest a write is paused for, whatever Slack's `Retry-After` says.
pub const WRITE_PAUSE_MAX: Duration = Duration::from_secs(10 * 60);

/// Why a write is refused once writes are locked for the run.
pub const WRITES_LOCKED: SlackError = SlackError::Offline { why: "writes are switched off for this run" };

/// Why a reaction is refused while reactions are switched off ([`Governor::set_reactions`]): its
/// `detail()` tells it apart from every other refusal.
pub const WRITES_OFF: SlackError = SlackError::Offline { why: "reactions are switched off" };

/// Why a post or a deletion is refused while sending messages is switched off
/// ([`Governor::set_messages`]).
pub const MESSAGES_OFF: SlackError = SlackError::Offline { why: "sending messages is switched off" };

/// Why a write is refused when the run's write ceiling is reached (writes are locked from then).
pub const WRITE_RUN_REACHED: &str = "the write cap of this run is reached";

/// Why a post is refused when the run's message ceiling is reached (posts are locked from then).
pub const POST_RUN_REACHED: &str = "the message cap of this run is reached";

/// Why a deletion is refused when the run's deletion ceiling is reached (deleting is locked from
/// then).
pub const DELETE_RUN_REACHED: &str = "the deletion cap of this run is reached";

/// Why a reaction is refused when the run's reaction ceiling is reached (reactions are locked
/// from then).
pub const REACTION_RUN_REACHED: &str = "the reaction cap of this run is reached";

/// The writes let through, for the whole process.
#[derive(Debug, Default)]
pub(super) struct WriteCounts {
    /// Every write.
    all: Tally,
    /// Those of each kind ([`Kind`]).
    kinds: PerKind<Tally>,
    /// Slack asked a write to slow down: none is let through before this.
    paused_until: Duration,
    /// Reactions are switched off ([`Governor::set_reactions`]).
    off: bool,
    /// Sending messages is switched off ([`Governor::set_messages`]).
    messages_off: bool,
    /// The kinds locked for the run: each once its run ceiling was reached, posts by
    /// [`Governor::lock_posts`] too.
    locked: PerKind<bool>,
    /// Each conversation's next post's turn, and the posts waiting for it.
    places: posts::Places,
}

/// One of `T` for each kind of write.
#[derive(Debug, Default)]
struct PerKind<T> {
    reaction: T,
    post: T,
    delete: T,
}

impl<T> PerKind<T> {
    fn of(&self, kind: Kind) -> &T {
        match kind {
            Kind::Reaction => &self.reaction,
            Kind::Post => &self.post,
            Kind::Delete => &self.delete,
        }
    }

    fn of_mut(&mut self, kind: Kind) -> &mut T {
        match kind {
            Kind::Reaction => &mut self.reaction,
            Kind::Post => &mut self.post,
            Kind::Delete => &mut self.delete,
        }
    }
}

/// The kinds of write, each with its own windows and run lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Reaction,
    Post,
    Delete,
}

impl Kind {
    /// Every method is named, so a new write is counted as its own kind or does not compile.
    fn of(method: WriteMethod) -> Self {
        match method {
            WriteMethod::ReactionsAdd | WriteMethod::ReactionsRemove => Kind::Reaction,
            WriteMethod::ChatPostMessage => Kind::Post,
            WriteMethod::ChatDelete => Kind::Delete,
        }
    }

    /// Its minute, hour and run windows, and its refusals.
    fn windows(self, l: &Limits) -> ((u32, u32, u32), Whys) {
        match self {
            Kind::Reaction => ((l.reaction_per_minute, l.reaction_per_hour, l.reaction_per_process), REACTION_WHYS),
            Kind::Post => ((l.post_per_minute, l.post_per_hour, l.post_per_process), POST_WHYS),
            Kind::Delete => ((l.delete_per_minute, l.delete_per_hour, l.delete_per_process), DELETE_WHYS),
        }
    }

    /// Why it is refused once locked for the run.
    fn run_reached(self) -> &'static str {
        match self {
            Kind::Reaction => REACTION_RUN_REACHED,
            Kind::Post => POST_RUN_REACHED,
            Kind::Delete => DELETE_RUN_REACHED,
        }
    }
}

/// When each write of a kind (or of all) in the last hour was let through, and how many in the
/// run.
#[derive(Debug, Default)]
struct Tally {
    /// Oldest first.
    window: VecDeque<Duration>,
    total: u32,
}

impl Tally {
    /// Why one more does not fit in `(minute, hour, run)` at `now` (`whys` in that order, and
    /// whether it was the run's), if it does not.
    fn full(
        &mut self,
        now: Duration,
        (minute, hour, run): (u32, u32, u32),
        whys: Whys,
    ) -> Option<(&'static str, bool)> {
        while self.window.front().is_some_and(|at| now.saturating_sub(*at) >= HOUR) {
            self.window.pop_front();
        }
        let last = self.window.iter().rev().take_while(|at| now.saturating_sub(**at) < WINDOW).count();
        if u32::try_from(last).unwrap_or(u32::MAX) >= minute {
            return Some((whys.0, false));
        }
        if u32::try_from(self.window.len()).unwrap_or(u32::MAX) >= hour {
            return Some((whys.1, false));
        }
        (self.total >= run).then_some((whys.2, true))
    }

    /// Count one let through at `now`; whether that reached `run`.
    fn push(&mut self, now: Duration, run: u32) -> bool {
        self.window.push_back(now);
        self.total += 1;
        self.total >= run
    }
}

/// The refusals of a minute, an hour and a run.
type Whys = (&'static str, &'static str, &'static str);

const ALL_WHYS: Whys = ("the per-minute write cap is reached", "the hourly write budget is reached", WRITE_RUN_REACHED);
const REACTION_WHYS: Whys =
    ("the per-minute reaction cap is reached", "the hourly reaction budget is reached", REACTION_RUN_REACHED);
const POST_WHYS: Whys =
    ("the per-minute message cap is reached", "the hourly message budget is reached", POST_RUN_REACHED);

const DELETE_WHYS: Whys =
    ("the per-minute deletion cap is reached", "the hourly deletion budget is reached", DELETE_RUN_REACHED);

impl Governor {
    /// The governor of a run ([`Governor::new`]) as its switches say ([`super::switches`]):
    /// `network`, and `writes` off locks writes from the start.
    pub fn for_run(limits: Limits, clock: Box<dyn Clock>, (network, writes): (bool, bool)) -> Arc<Self> {
        let governor = Self::new(limits, clock, network);
        if !writes {
            governor.lock_writes();
        }
        governor
    }

    /// Lock writes for the rest of the run: none is let through or sent from now on. Nothing
    /// unlocks them (not the network switched on again, no setting).
    pub fn lock_writes(&self) {
        self.writes_locked.store(true, Ordering::SeqCst);
    }

    /// Writes are locked for the run.
    pub fn writes_locked(&self) -> bool {
        self.writes_locked.load(Ordering::SeqCst)
    }

    /// Lock posting for the rest of the run ([`POST_RUN_REACHED`]); reactions go on. Nothing
    /// unlocks it.
    pub fn lock_posts(&self) {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner).writes.locked.post = true;
    }

    /// Posting is locked for the run ([`Governor::lock_posts`]).
    pub fn posts_locked(&self) -> bool {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner).writes.locked.post
    }

    /// Switch reactions on or off (the `reactions` setting), at once and as often as asked. Off,
    /// no reaction is let through ([`WRITES_OFF`]), nor sent if it was let through and has not
    /// been sent yet ([`Governor::writes_open`]); one already sending is left to finish
    /// (stopping it would only leave it unknown). Posts are not touched. On, reactions go as
    /// before, unless they were locked for the run meanwhile: the lock always wins.
    pub fn set_reactions(&self, on: bool) {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner).writes.off = !on;
    }

    /// Reactions are switched on ([`Governor::set_reactions`]; on unless switched off). Writes
    /// may be locked all the same ([`Governor::writes_locked`]).
    pub fn reactions_on(&self) -> bool {
        !self.counts.lock().unwrap_or_else(PoisonError::into_inner).writes.off
    }

    /// Switch sending messages on or off, as [`Governor::set_reactions`] does reactions: off, no
    /// post or deletion is let through ([`MESSAGES_OFF`]), nor sent if it waits; one already let through
    /// and sending finishes. Reactions are not touched.
    pub fn set_messages(&self, on: bool) {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner).writes.messages_off = !on;
    }

    /// Sending messages is switched on ([`Governor::set_messages`]; on unless switched off).
    pub fn messages_on(&self) -> bool {
        !self.counts.lock().unwrap_or_else(PoisonError::into_inner).writes.messages_off
    }

    /// The last look before a write of `method` is sent: `Err` once writes are locked (all of
    /// them, or its kind), while its kind is switched off, or while Slack has writes paused
    /// (another write may have been told to slow down while this one waited for its turn).
    pub fn writes_open(&self, method: WriteMethod) -> Result<(), SlackError> {
        let c = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        self.closed(&c.writes, method)
    }

    /// Why a write of `method` may not go now, with the counts held, if it may not.
    fn closed(&self, w: &WriteCounts, method: WriteMethod) -> Result<(), SlackError> {
        if self.writes_locked() {
            return Err(WRITES_LOCKED);
        }
        let kind = Kind::of(method);
        if *w.locked.of(kind) {
            return Err(SlackError::CapReached { why: kind.run_reached() });
        }
        match kind {
            Kind::Post | Kind::Delete if w.messages_off => return Err(MESSAGES_OFF),
            Kind::Reaction if w.off => return Err(WRITES_OFF),
            _ => {}
        }
        let now = self.clock.now();
        if w.paused_until > now {
            return Err(SlackError::RateLimited { retry_after: Some(w.paused_until - now) });
        }
        Ok(())
    }

    /// The time the governor counts by, to tell how old a look at a message is by.
    pub(crate) fn now(&self) -> Duration {
        self.clock.now()
    }

    /// Writes let through in the run.
    pub fn writes_sent(&self) -> u32 {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner).writes.all.total
    }

    /// Slack asked a write (any method) to slow down: no write is let through for
    /// `retry_after` ([`DEFAULT_PAUSE`] when Slack did not say), at most [`WRITE_PAUSE_MAX`].
    /// Reads go on.
    pub fn pause_writes(&self, retry_after: Option<Duration>) {
        let until = self.clock.now() + retry_after.unwrap_or(DEFAULT_PAUSE).min(WRITE_PAUSE_MAX);
        let mut c = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        c.writes.paused_until = c.writes.paused_until.max(until);
    }

    /// Let write `method` of `lane` through (a post to `place`; a post without one is refused,
    /// another write's is not looked at): the network is on, writes are not locked, switched off
    /// or paused, a post's conversation has room in its queue, its kind's windows, the shared
    /// windows and the shared caps have room (it counts there as the user's). Counted then, even
    /// if it fails later. A post then waits for its conversation's turn and is looked at again.
    /// Then it waits for the lane's write slot, its spacing, and one of the process's slots.
    pub async fn admit_write(
        &self,
        lane: &Lane,
        method: WriteMethod,
        place: Option<PostPlace<'_>>,
    ) -> Result<Admitted, SlackError> {
        let off = || SlackError::Offline { why: "the network is switched off" };
        if !self.is_on() {
            return Err(off());
        }
        let post = Kind::of(method) == Kind::Post;
        let place = match place {
            None if post => return Err(SlackError::NotAllowed { method: method.name().to_string() }),
            place => place.filter(|_| post),
        };
        let queued = self.count_write(lane, method, place)?;
        let write = tokio::select! {
            slot = Arc::clone(&lane.write_slots).acquire_owned() => slot.ok(),
            () = self.stopped() => None,
        };
        let write = write.ok_or_else(off)?;
        self.write_turn(lane).await?;
        let kept = lane.kept.lock().unwrap_or_else(PoisonError::into_inner).take();
        let admitted = match kept {
            Some(slot) => Admitted {
                _slot: None,
                _kept: Some(Kept { slot: Some(slot), home: Arc::clone(&lane.kept) }),
                _lane: Some(write),
            },
            None => {
                let slot = tokio::select! {
                    slot = Arc::clone(&self.slots).acquire_owned() => slot.ok(),
                    () = self.stopped() => None,
                };
                Admitted { _slot: Some(slot.ok_or_else(off)?), _kept: None, _lane: Some(write) }
            }
        };
        // A post takes its conversation's turn last, holding every slot it needs, so the turn is
        // when it is sent: the one before it to the same place was sent (and answered) by now,
        // since the lane sends one write at a time.
        if let (Some(place), Some(queued)) = (place, queued) {
            let wait = {
                let mut c = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
                posts::take_turn(&mut c.writes.places, place, self.clock.now(), self.limits.post_conversation_spacing)
            };
            if !wait.is_zero() {
                tokio::select! {
                    () = tokio::time::sleep(wait) => {}
                    () = self.stopped() => return Err(off()),
                }
                drop(queued);
                // What may have changed while it waited (the client looks again before sending).
                self.writes_open(method)?;
            }
        }
        if !self.is_on() {
            return Err(off());
        }
        Ok(admitted)
    }

    /// The checks of [`Governor::admit_write`] before any slot, in order, and the write counted
    /// when they pass; for a post to `place`, its turn taken: how long it waits for it, holding
    /// a place in its conversation's queue, when it has to.
    fn count_write(
        &self,
        lane: &Lane,
        method: WriteMethod,
        place: Option<PostPlace<'_>>,
    ) -> Result<Option<posts::Queued<'_>>, SlackError> {
        let now = self.clock.now();
        let mut c = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        self.closed(&c.writes, method)?;
        if let Some(place) = place {
            posts::room(&mut c.writes.places, place, now, &self.limits)?;
        }
        let (l, kind) = (&self.limits, Kind::of(method));
        let (windows, whys) = kind.windows(l);
        if let Some((why, reached)) = c.writes.kinds.of_mut(kind).full(now, windows, whys) {
            *c.writes.locked.of_mut(kind) |= reached;
            return Err(SlackError::CapReached { why });
        }
        let shared = (l.write_per_minute, l.write_per_hour, l.write_per_process);
        if let Some((why, reached)) = c.writes.all.full(now, shared, ALL_WHYS) {
            if reached {
                self.lock_writes();
            }
            return Err(SlackError::CapReached { why });
        }
        self.count_in(&mut c, Priority::User, Some(lane), None)?;
        let reached = c.writes.kinds.of_mut(kind).push(now, windows.2);
        *c.writes.locked.of_mut(kind) |= reached;
        if c.writes.all.push(now, l.write_per_process) {
            self.lock_writes();
        }
        Ok(place.map(|place| posts::enqueue(self, &mut c.writes.places, place)))
    }

    /// Wait for `lane`'s next write's turn ([`super::Limits::write_spacing`]); the network
    /// switched off ends the wait.
    async fn write_turn(&self, lane: &Lane) -> Result<(), SlackError> {
        let now = self.clock.now();
        let wait = {
            let mut next = lane.write_next.lock().unwrap_or_else(PoisonError::into_inner);
            let at = (*next).max(now);
            *next = at + self.limits.write_spacing;
            at - now
        };
        if wait.is_zero() {
            return Ok(());
        }
        tokio::select! {
            () = tokio::time::sleep(wait) => Ok(()),
            () = self.stopped() => Err(SlackError::Offline { why: "the network is switched off" }),
        }
    }
}

#[cfg(test)]
mod tests;
