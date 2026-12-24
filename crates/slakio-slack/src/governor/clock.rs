//! The clocks the governor counts time by: the real ones, and ones the tests move.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// The clocks, so the tests can move time.
pub trait Clock: Send + Sync {
    /// Time since an arbitrary start. It never goes back, but may stand still while the machine
    /// sleeps.
    fn now(&self) -> Duration;

    /// The time of day, since the Unix epoch: it goes on while the machine sleeps, and may be set.
    fn wall(&self) -> Duration;
}

/// The real clocks.
#[derive(Debug)]
pub struct SystemClock(Instant);

impl Default for SystemClock {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }

    fn wall(&self) -> Duration {
        SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default()
    }
}

/// Clocks that move only when told to (tests).
#[derive(Clone, Debug, Default)]
pub struct FakeClock {
    now: Arc<AtomicU64>,
    /// How far the time of day is ahead of `now`, starting well after the epoch.
    ahead: Arc<AtomicU64>,
}

impl FakeClock {
    /// Where the time of day starts, in milliseconds.
    const WALL: u64 = 1_900_000_000_000;

    pub fn advance(&self, by: Duration) {
        self.now.fetch_add(millis(by), Ordering::SeqCst);
    }

    /// The machine sleeps for `by`: only the time of day goes on.
    pub fn sleep(&self, by: Duration) {
        self.ahead.fetch_add(millis(by), Ordering::SeqCst);
    }

    /// The time of day is set back by `by`.
    pub fn set_back(&self, by: Duration) {
        self.ahead.fetch_sub(millis(by), Ordering::SeqCst);
    }
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        Duration::from_millis(self.now.load(Ordering::SeqCst))
    }

    fn wall(&self) -> Duration {
        let ahead = Self::WALL.wrapping_add(self.ahead.load(Ordering::SeqCst));
        Duration::from_millis(ahead.wrapping_add(self.now.load(Ordering::SeqCst)))
    }
}

/// A moment by both clocks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moment {
    now: Duration,
    wall: Duration,
}

impl Moment {
    pub(crate) fn of(clock: &dyn Clock) -> Self {
        Self { now: clock.now(), wall: clock.wall() }
    }

    /// How long ago `earlier` was, time asleep included: by whichever clock says longer. `None`
    /// when the time of day was set back since, so how long is not known.
    pub(crate) fn since(self, earlier: Moment) -> Option<Duration> {
        Some(self.wall.checked_sub(earlier.wall)?.max(self.now.saturating_sub(earlier.now)))
    }
}
