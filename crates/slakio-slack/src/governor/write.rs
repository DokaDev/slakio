//! Writes' own rails, beside the reads' and in front of them:
//!
//! * the **write lock** — [`super::WRITES_ENV`] `off`, or the run's write ceiling reached, locks
//!   writes for the rest of the run ([`Governor::for_run`], [`Governor::lock_writes`]); nothing unlocks them. It is
//!   looked at when a write is let through and again just before it is sent
//!   ([`Governor::writes_open`]);
//! * the **reactions switch** — the `reactions` setting, apart from the lock and undone by it
//!   being switched on again ([`Governor::set_reactions`]): off, no write is let through, and
//!   one let through earlier is refused at the last look before it is sent, but one already
//!   sending finishes. The lock wins: switched on, writes stay locked once locked;
//! * a **small budget for the whole process**, every workspace together: [`super::Limits::write_per_minute`],
//!   [`super::Limits::write_per_hour`] and a run ceiling ([`super::Limits::write_per_process`]). A write is
//!   counted when it is let through, whatever happens to it after, so a loop is bounded; it
//!   counts in the shared totals too, as something the user asked for;
//! * **one pause for every write** when Slack asks a write to slow down
//!   ([`Governor::pause_writes`]), looked at when a write is let through and again just before
//!   it is sent: reads are not paused by it, and a read's pause does not pause writes;
//! * one write of a lane at a time ([`super::Limits::lane_write_in_flight`]), at least
//!   [`super::Limits::write_spacing`] apart.
//!
//! [`Governor::admit_write`] is the only way a write is let through: it takes a
//! [`WriteMethod`], never a read's [`crate::method::Method`].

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

/// Why a write is refused while reactions are switched off ([`Governor::set_reactions`]): its
/// `detail()` tells it apart from every other refusal.
pub const WRITES_OFF: SlackError = SlackError::Offline { why: "reactions are switched off" };

/// Why a write is refused when the run's write ceiling is reached (writes are locked from then).
pub const WRITE_RUN_REACHED: &str = "the write cap of this run is reached";

/// The writes let through, for the whole process.
#[derive(Debug, Default)]
pub(super) struct WriteCounts {
    /// When each write of the last hour was let through, oldest first.
    window: VecDeque<Duration>,
    /// Writes let through in the run.
    total: u32,
    /// Slack asked a write to slow down: none is let through before this.
    paused_until: Duration,
    /// Reactions are switched off ([`Governor::set_reactions`]).
    off: bool,
}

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

    /// Switch reactions on or off (the `reactions` setting), at once and as often as asked. Off,
    /// no write is let through ([`WRITES_OFF`]), nor sent if it was let through and has not
    /// been sent yet ([`Governor::writes_open`]); a write already sending is left to finish
    /// (stopping it would only leave it unknown). On, writes go as before, unless they were
    /// locked for the run meanwhile ([`Governor::lock_writes`]): the lock always wins.
    pub fn set_reactions(&self, on: bool) {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner).writes.off = !on;
    }

    /// Reactions are switched on ([`Governor::set_reactions`]; on unless switched off). Writes
    /// may be locked all the same ([`Governor::writes_locked`]).
    pub fn reactions_on(&self) -> bool {
        !self.counts.lock().unwrap_or_else(PoisonError::into_inner).writes.off
    }

    /// The look at the lock, the reactions switch and the pause just before a write is sent:
    /// `Err` once writes are locked, while reactions are switched off, or while Slack has writes
    /// paused (another write may have been told to slow down while this one waited for its turn).
    pub fn writes_open(&self) -> Result<(), SlackError> {
        if self.writes_locked() {
            return Err(WRITES_LOCKED);
        }
        let now = self.clock.now();
        let c = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        if c.writes.off {
            return Err(WRITES_OFF);
        }
        if c.writes.paused_until > now {
            return Err(SlackError::RateLimited { retry_after: Some(c.writes.paused_until - now) });
        }
        Ok(())
    }

    /// Writes let through in the run.
    pub fn writes_sent(&self) -> u32 {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner).writes.total
    }

    /// Slack asked a write (either method) to slow down: no write is let through for
    /// `retry_after` ([`DEFAULT_PAUSE`] when Slack did not say), at most [`WRITE_PAUSE_MAX`].
    /// Reads go on.
    pub fn pause_writes(&self, retry_after: Option<Duration>) {
        let until = self.clock.now() + retry_after.unwrap_or(DEFAULT_PAUSE).min(WRITE_PAUSE_MAX);
        let mut c = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        c.writes.paused_until = c.writes.paused_until.max(until);
    }

    /// Let write `_method` of `lane` through: the network is on, writes are not locked, switched
    /// off or paused, the process's write budget and run ceiling have room, and so do the shared caps
    /// (it counts there as the user's). Counted then, even if it fails later. Then it waits for
    /// the lane's write slot, its spacing, and one of the process's slots. Both methods share
    /// one budget and one pause.
    pub async fn admit_write(&self, lane: &Lane, _method: WriteMethod) -> Result<Admitted, SlackError> {
        let off = || SlackError::Offline { why: "the network is switched off" };
        if !self.is_on() {
            return Err(off());
        }
        self.count_write(lane)?;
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
        if !self.is_on() {
            return Err(off());
        }
        Ok(admitted)
    }

    /// The checks of [`Governor::admit_write`] before any slot, in order, and the write counted
    /// when they pass.
    fn count_write(&self, lane: &Lane) -> Result<(), SlackError> {
        let now = self.clock.now();
        let mut c = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        if self.writes_locked() {
            return Err(WRITES_LOCKED);
        }
        if c.writes.off {
            return Err(WRITES_OFF);
        }
        if c.writes.paused_until > now {
            return Err(SlackError::RateLimited { retry_after: Some(c.writes.paused_until - now) });
        }
        let w = &mut c.writes;
        while w.window.front().is_some_and(|at| now.saturating_sub(*at) >= HOUR) {
            w.window.pop_front();
        }
        let minute = w.window.iter().rev().take_while(|at| now.saturating_sub(**at) < WINDOW).count();
        if u32::try_from(minute).unwrap_or(u32::MAX) >= self.limits.write_per_minute {
            return Err(SlackError::CapReached { why: "the per-minute write cap is reached" });
        }
        if u32::try_from(w.window.len()).unwrap_or(u32::MAX) >= self.limits.write_per_hour {
            return Err(SlackError::CapReached { why: "the hourly write budget is reached" });
        }
        if w.total >= self.limits.write_per_process {
            self.lock_writes();
            return Err(SlackError::CapReached { why: WRITE_RUN_REACHED });
        }
        self.count_in(&mut c, Priority::User, Some(lane), None)?;
        c.writes.window.push_back(now);
        c.writes.total += 1;
        if c.writes.total >= self.limits.write_per_process {
            self.lock_writes();
        }
        Ok(())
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
