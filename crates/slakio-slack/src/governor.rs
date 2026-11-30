//! The rails every request passes, for the whole process (every workspace together):
//!
//! * the **kill switch** — with the network off nothing is sent, and switching it off stops
//!   the requests in flight too ([`Governor::stop`], `SLAKIO_NETWORK=off`, `network = "off"`);
//!   the app's `:net` switches it off and on again ([`Governor::switch`]), never on when it was
//!   off from the start or the run's cap was reached;
//! * at most [`Limits::in_flight`] requests in flight, and at most [`Limits::waiting`] waiting
//!   for a slot (more are refused as busy);
//! * a **request cap** per minute, with a share that background work cannot use, so what the
//!   user asked for goes first; a budget per hour, with such a share too; and a ceiling for the
//!   life of the process that, once reached, stops all network until the program is started
//!   again;
//! * **fair between workspaces** — each workspace's client has a [`Lane`] of its own: one of
//!   the slots is kept for it alone (for as many lanes as there are slots), and it holds at most
//!   [`Limits::lane_in_flight`] of the slots and [`Limits::lane_waiting`] of the waiting places,
//!   so busy workspaces, however many, never leave another without a slot; the caps and
//!   budgets are shared, but one workspace's background work (its socket's openings, catching
//!   up, lookups) takes at most [`Limits::lane_background_per_minute`] and
//!   [`Limits::lane_background_per_hour`] of them, so one that keeps reconnecting leaves the
//!   others room;
//! * a **share for pictures** inside the background shares: the file previews (smaller copies
//!   on the file host, asked with the session's cookie) read for the screen take at most [`Limits::lane_picture_per_minute`] and
//!   [`Limits::lane_picture_per_hour`] of a workspace's part, and [`Limits::picture_per_minute`]
//!   and [`Limits::picture_per_hour`] of the process's, so a screen full of pictures never leaves
//!   the socket's opening, its catching up or a lookup without room; the list's photos take at
//!   most two thirds of each ([`Governor::list_picture_if`]), the rest is the timeline's;
//!   profile photos and emoji, asked of the picture hosts with nothing of the session, keep to a
//!   budget of their own instead ([`cdn`], [`Governor::cdn`]) and never count here;
//! * a **pause per method** when Slack asks to slow down (HTTP 429 or `ratelimited`): that
//!   method is not sent again until its `Retry-After` has passed ([`DEFAULT_PAUSE`] without
//!   one); the others go on;
//! * a **least time between two requests** of a method Slack allows only a few of a minute
//!   ([`spacing`]: `search.messages`): one asked sooner waits for its turn;
//! * **writes' own rails** ([`write`]): a small budget of their own for the whole process, a run
//!   ceiling, one pause for every write, and a lock no setting lifts ([`WRITES_ENV`]).
//!
//! The defaults are far above what the client needs (its start is three requests, opening a
//! conversation one): they are ceilings that stop a bug from flooding Slack, not a pace.

mod cdn;
mod clock;
mod env;
mod write;

pub use cdn::{CDN_RUN_REACHED, CdnLimits, CdnSlot, HOST_PAUSE, HOST_PAUSE_MAX};
pub use clock::{Clock, FakeClock, SystemClock};
pub use env::{NETWORK_ENV, WRITES_ENV, network_on, switches, writes_on};
pub use write::{WRITE_PAUSE_MAX, WRITE_RUN_REACHED, WRITES_LOCKED, WRITES_OFF};

use crate::error::SlackError;
use crate::method::Method;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

/// The window of the per-minute cap.
pub const WINDOW: Duration = Duration::from_secs(60);

/// The window of the hourly budget.
pub const HOUR: Duration = Duration::from_secs(3600);

/// How long a method waits after Slack asked to slow down without saying for how long.
pub const DEFAULT_PAUSE: Duration = Duration::from_secs(30);

/// The least time between two requests of `method`, for the methods Slack allows only a few
/// of a minute (its "Tier 2", about 20) that the user can ask for again and again.
pub fn spacing(method: Method) -> Option<Duration> {
    match method {
        Method::SearchMessages | Method::ActivityFeed => Some(Duration::from_secs(1)),
        _ => None,
    }
}

/// How much may be sent, and how much at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Requests in any [`WINDOW`], all priorities together.
    pub per_minute: u32,
    /// Of those, the most background work may use: the rest is kept for the user.
    pub background_per_minute: u32,
    /// Requests in any [`HOUR`], all priorities together.
    pub per_hour: u32,
    /// Of those, the most background work may use: the rest of the hour is kept for the user.
    pub background_per_hour: u32,
    /// Of the background share of a minute, the most one workspace's lane uses.
    pub lane_background_per_minute: u32,
    /// Of the background share of an hour, the most one workspace's lane uses.
    pub lane_background_per_hour: u32,
    /// Of the background share of a minute, the most pictures use, every workspace together.
    pub picture_per_minute: u32,
    /// Of the background share of an hour, the most pictures use, every workspace together.
    pub picture_per_hour: u32,
    /// Of a lane's background share of a minute, the most its pictures use: the rest stays for
    /// its socket's openings, catching up and lookups.
    pub lane_picture_per_minute: u32,
    /// Of a lane's background share of an hour, the most its pictures use.
    pub lane_picture_per_hour: u32,
    /// Requests for the life of the process: a safety ceiling far above any real use;
    /// reaching it stops all network until the program starts again.
    pub per_process: u32,
    /// Requests in flight at once.
    pub in_flight: usize,
    /// Requests waiting for a slot; more are refused as busy.
    pub waiting: usize,
    /// Of the slots, the most one workspace's lane holds at once.
    pub lane_in_flight: usize,
    /// Of the waiting places, the most one workspace's lane takes.
    pub lane_waiting: usize,
    /// Writes in any [`WINDOW`], every workspace together.
    pub write_per_minute: u32,
    /// Writes in any [`HOUR`], every workspace together.
    pub write_per_hour: u32,
    /// Writes for the life of the process: reaching it locks writes until the program starts
    /// again (reads go on).
    pub write_per_process: u32,
    /// Writes of one workspace's lane in flight at once.
    pub lane_write_in_flight: usize,
    /// The least time between two writes of a lane.
    pub write_spacing: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            per_minute: 120,
            background_per_minute: 90,
            per_hour: 1500,
            background_per_hour: 1000,
            lane_background_per_minute: 60,
            lane_background_per_hour: 700,
            picture_per_minute: 45,
            picture_per_hour: 500,
            lane_picture_per_minute: 30,
            lane_picture_per_hour: 350,
            per_process: 10_000,
            in_flight: 8,
            waiting: 64,
            lane_in_flight: 6,
            lane_waiting: 48,
            write_per_minute: 12,
            write_per_hour: 120,
            write_per_process: 500,
            lane_write_in_flight: 1,
            write_spacing: Duration::from_millis(250),
        }
    }
}

/// Who a request is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    /// Something the user is waiting for (the start, the conversation they opened).
    User,
    /// Work nobody waits for (counts, lookups): it yields when the window is near full.
    Background,
}

#[derive(Debug, Default)]
struct Counts {
    /// When each request of the last hour was let through, oldest first.
    window: VecDeque<Duration>,
    /// When each picture of the last hour was let through, oldest first (in `window` too).
    pictures: VecDeque<(Duration, Pic)>,
    /// Methods Slack asked to slow down, and until when.
    paused: HashMap<Method, Duration>,
    /// Methods with a [`spacing`], and when the next of each may go.
    turns: HashMap<Method, Duration>,
    total: u32,
    /// The per-process cap was reached: nothing more is sent.
    tripped: bool,
    /// What the picture hosts were asked ([`cdn`]).
    cdn: cdn::CdnCounts,
    /// The writes let through ([`write`]).
    writes: write::WriteCounts,
}

/// The process's rails. One is shared by every workspace's transport.
pub struct Governor {
    limits: Limits,
    clock: Box<dyn Clock>,
    counts: Mutex<Counts>,
    network: watch::Sender<bool>,
    /// The network was off from the start (`SLAKIO_NETWORK=off`, `--offline`, the config): it
    /// stays off for the run, whatever the app asks ([`Governor::switch`]).
    locked: bool,
    slots: Arc<Semaphore>,
    waiting: AtomicUsize,
    /// Each workspace's lane while a client uses it, and its background work of the last hour
    /// for as long as the process runs ([`Governor::lane_of`]).
    lanes: Mutex<HashMap<String, (std::sync::Weak<Lane>, Background)>>,
    /// The picture hosts' budget and their asks' places ([`cdn`]).
    cdn_limits: CdnLimits,
    cdn_slots: Arc<Semaphore>,
    /// Writes are locked for the run ([`Governor::lock_writes`]): nothing turns them on again.
    writes_locked: std::sync::atomic::AtomicBool,
}

/// When each background request of a lane in the last hour was let through, oldest first, and
/// whether it was a picture ([`Pic`]).
type Background = Arc<Mutex<VecDeque<(Duration, Pic)>>>;

/// Not a picture (`None`), or one for the list (`Some(true)`) or for the timeline.
type Pic = Option<bool>;

impl std::fmt::Debug for Governor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Governor").field("limits", &self.limits).field("network", &self.is_on()).finish_non_exhaustive()
    }
}

/// A request let through: it holds a slot (and its lane's, when it came through one) until
/// dropped.
#[derive(Debug)]
pub struct Admitted {
    _slot: Option<OwnedSemaphorePermit>,
    _kept: Option<Kept>,
    _lane: Option<OwnedSemaphorePermit>,
}

/// One workspace's share of the rails ([`Governor::lane`]).
#[derive(Debug)]
pub struct Lane {
    slots: Arc<Semaphore>,
    waiting: AtomicUsize,
    limit: usize,
    /// The process's slot kept for this lane, while no request of it uses it (none when the
    /// lane was made with every slot taken).
    kept: Arc<Mutex<Option<OwnedSemaphorePermit>>>,
    /// When each of its background requests of the last hour was let through, oldest first.
    background: Background,
    /// Its writes in flight ([`Limits::lane_write_in_flight`]).
    write_slots: Arc<Semaphore>,
    /// When its next write may go ([`Limits::write_spacing`]).
    write_next: Mutex<Duration>,
}

/// A lane's kept slot in use: it goes back to the lane when dropped.
#[derive(Debug)]
struct Kept {
    slot: Option<OwnedSemaphorePermit>,
    home: Arc<Mutex<Option<OwnedSemaphorePermit>>>,
}

impl Drop for Kept {
    fn drop(&mut self) {
        *self.home.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = self.slot.take();
    }
}

/// A waiting place taken: it is given back when dropped, also when the waiting request is
/// given up (its future dropped).
struct Waiting<'a>(&'a AtomicUsize);

impl<'a> Waiting<'a> {
    /// A place of `count`'s `limit`, or none when they are all taken.
    fn take(count: &'a AtomicUsize, limit: usize) -> Option<Self> {
        let place = Self(count);
        (count.fetch_add(1, Ordering::SeqCst) < limit).then_some(place)
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Governor {
    /// `network`: whether the network may be used at all.
    pub fn new(limits: Limits, clock: Box<dyn Clock>, network: bool) -> Arc<Self> {
        Self::with_cdn(limits, CdnLimits::default(), clock, network)
    }

    /// The kill switch: nothing more is sent, and what is in flight stops ([`Governor::stopped`]).
    /// Only [`Governor::switch`] turns it on again.
    pub fn stop(&self) {
        self.network.send_replace(false);
    }

    pub fn is_on(&self) -> bool {
        *self.network.borrow()
    }

    /// The app's switch (`:net off`, `:net on`): off is [`Governor::stop`]; on lets requests
    /// through again, unless the network was off from the start or the cap of the run was
    /// reached (then it stays off). Whether the network is now as asked.
    pub fn switch(&self, on: bool) -> bool {
        if !on {
            self.stop();
            return true;
        }
        // Switched on under the counts lock: a trip of the cap cannot land between the check
        // and the switch (and leave the network on after it).
        let counts = self.counts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.locked || counts.tripped {
            return false;
        }
        self.network.send_replace(true);
        true
    }

    /// Done when the network is on (at once when it is).
    pub async fn started(&self) {
        let mut rx = self.network.subscribe();
        let _ = rx.wait_for(|on| *on).await;
    }

    /// Done when the network is switched off (at once when it is off).
    pub async fn stopped(&self) {
        let mut rx = self.network.subscribe();
        // The sender lives as long as `self`, so the wait ends only when the switch is off.
        let _ = rx.wait_for(|on| !on).await;
    }

    /// Slack asked to slow down on `method`: it is not sent again for `retry_after`
    /// ([`DEFAULT_PAUSE`] when Slack did not say).
    pub fn pause(&self, method: Method, retry_after: Option<Duration>) {
        let until = self.clock.now() + retry_after.unwrap_or(DEFAULT_PAUSE);
        let mut c = self.counts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let at = c.paused.entry(method).or_default();
        *at = (*at).max(until);
    }

    /// How long `method` is still paused, if it is.
    fn paused(&self, method: Method) -> Option<Duration> {
        let now = self.clock.now();
        let c = self.counts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        c.paused.get(&method).filter(|until| **until > now).map(|until| *until - now)
    }

    /// Wait for `method`'s turn when it has a [`spacing`]: the turn is taken at once (so two
    /// asked together go one spacing apart), then waited for; the network switched off ends the
    /// wait.
    async fn turn(&self, method: Method) -> Result<(), SlackError> {
        let Some(gap) = spacing(method) else { return Ok(()) };
        let now = self.clock.now();
        let wait = {
            let mut c = self.counts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let next = c.turns.entry(method).or_default();
            let at = (*next).max(now);
            *next = at + gap;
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

    /// A lane of its own for one workspace's requests.
    pub fn lane(&self) -> Lane {
        self.new_lane(Background::default())
    }

    fn new_lane(&self, background: Background) -> Lane {
        Lane {
            slots: Arc::new(Semaphore::new(self.limits.lane_in_flight.clamp(1, self.limits.in_flight.max(1)))),
            waiting: AtomicUsize::new(0),
            limit: self.limits.lane_waiting,
            kept: Arc::new(Mutex::new(Arc::clone(&self.slots).try_acquire_owned().ok())),
            background,
            write_slots: Arc::new(Semaphore::new(self.limits.lane_write_in_flight.max(1))),
            write_next: Mutex::default(),
        }
    }

    /// The lane of workspace `team`: the one its client uses already, while one does (signed in
    /// again, the new client shares it, its kept slot with it), else a new one. Either way its
    /// background work of the last hour still counts: signing in again starts no new share.
    pub fn lane_of(&self, team: &str) -> Arc<Lane> {
        let mut lanes = self.lanes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (lane, background) = lanes.entry(team.to_owned()).or_default();
        if let Some(lane) = lane.upgrade() {
            return lane;
        }
        let made = Arc::new(self.new_lane(Arc::clone(background)));
        *lane = Arc::downgrade(&made);
        made
    }

    /// [`Governor::admit`] for a request of `lane`: it first waits for one of its lane's slots
    /// (refused as busy when its lane's waiting places are taken), then takes the lane's kept
    /// slot when it is free, else waits for one of the process's.
    pub async fn admit_in(&self, lane: &Lane, method: Method, priority: Priority) -> Result<Admitted, SlackError> {
        let off = || SlackError::Offline { why: "the network is switched off" };
        if !self.is_on() {
            return Err(off());
        }
        let Some(place) = Waiting::take(&lane.waiting, lane.limit) else { return Err(SlackError::Busy) };
        self.turn(method).await?;
        let own = tokio::select! {
            slot = Arc::clone(&lane.slots).acquire_owned() => slot.ok(),
            () = self.stopped() => None,
        };
        drop(place);
        let Some(own) = own else { return Err(off()) };
        let slot = lane.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        let mut admitted = match slot {
            Some(slot) => {
                let kept = Kept { slot: Some(slot), home: Arc::clone(&lane.kept) };
                if let Some(left) = self.paused(method) {
                    return Err(SlackError::RateLimited { retry_after: Some(left) });
                }
                if !self.is_on() {
                    return Err(off());
                }
                self.count(priority, Some(lane), None)?;
                Admitted { _slot: None, _kept: Some(kept), _lane: None }
            }
            None => self.admit_for(method, priority, Some(lane)).await?,
        };
        admitted._lane = Some(own);
        Ok(admitted)
    }

    /// Let a request for `method` of `priority` through, waiting for a slot when all are
    /// taken: nothing may be sent without it.
    pub async fn admit(&self, method: Method, priority: Priority) -> Result<Admitted, SlackError> {
        self.turn(method).await?;
        self.admit_for(method, priority, None).await
    }

    /// [`Governor::admit`], counted on `lane`'s share as well when it came through one.
    async fn admit_for(&self, method: Method, priority: Priority, lane: Option<&Lane>) -> Result<Admitted, SlackError> {
        let off = || SlackError::Offline { why: "the network is switched off" };
        if !self.is_on() {
            return Err(off());
        }
        if let Some(left) = self.paused(method) {
            return Err(SlackError::RateLimited { retry_after: Some(left) });
        }
        let Some(place) = Waiting::take(&self.waiting, self.limits.waiting) else { return Err(SlackError::Busy) };
        let slot = tokio::select! {
            slot = Arc::clone(&self.slots).acquire_owned() => slot,
            () = self.stopped() => return Err(off()),
        };
        drop(place);
        let Ok(slot) = slot else { return Err(off()) };
        if !self.is_on() {
            return Err(off());
        }
        self.count(priority, lane, None)?;
        Ok(Admitted { _slot: Some(slot), _kept: None, _lane: None })
    }

    /// Count a request (of `lane`, when it came through one; a `picture`, when it is one) against
    /// the caps, or refuse it.
    fn count(&self, priority: Priority, lane: Option<&Lane>, picture: Pic) -> Result<(), SlackError> {
        let mut c = self.counts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.count_in(&mut c, priority, lane, picture)
    }

    /// [`Governor::count`], with the counts held.
    fn count_in(
        &self,
        c: &mut Counts,
        priority: Priority,
        lane: Option<&Lane>,
        picture: Pic,
    ) -> Result<(), SlackError> {
        let now = self.clock.now();
        if c.tripped {
            return Err(SlackError::CapReached { why: "the request cap of this run is reached" });
        }
        while c.window.front().is_some_and(|at| now.saturating_sub(*at) >= HOUR) {
            c.window.pop_front();
        }
        let hour = u32::try_from(c.window.len()).unwrap_or(u32::MAX);
        if hour >= self.limits.per_hour {
            return Err(SlackError::CapReached { why: "the hourly request budget is reached" });
        }
        if priority == Priority::Background && hour >= self.limits.background_per_hour {
            return Err(SlackError::CapReached { why: "the hourly background share is reached" });
        }
        // Background work stops once the minute holds its share, whoever sent those: the rest
        // of the minute stays free for the user.
        let used = c.window.iter().rev().take_while(|at| now.saturating_sub(**at) < WINDOW).count();
        let used = u32::try_from(used).unwrap_or(u32::MAX);
        let over = match priority {
            Priority::User => used >= self.limits.per_minute,
            Priority::Background => used >= self.limits.background_per_minute.min(self.limits.per_minute),
        };
        if over {
            return Err(SlackError::CapReached { why: "the per-minute request cap is reached" });
        }
        while c.pictures.front().is_some_and(|(at, _)| now.saturating_sub(*at) >= HOUR) {
            c.pictures.pop_front();
        }
        let (minute, hour) = (self.limits.picture_per_minute, self.limits.picture_per_hour);
        if picture.is_some() && over_share(c.pictures.iter().map(|p| p.0), now, minute, hour) {
            return Err(SlackError::CapReached { why: "the pictures' share is reached" });
        }
        let list = c.pictures.iter().filter(|p| p.1 == Some(true)).map(|p| p.0);
        if picture == Some(true) && over_share(list, now, list_part(minute), list_part(hour)) {
            return Err(SlackError::CapReached { why: "the list's part of the pictures' share is reached" });
        }
        if c.total >= self.limits.per_process {
            c.tripped = true;
            self.stop();
            return Err(SlackError::CapReached { why: "the request cap of this run is reached" });
        }
        // A workspace's background work keeps within its part of the shares.
        if let Some(lane) = lane.filter(|_| priority == Priority::Background) {
            let mut own = lane.background.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            while own.front().is_some_and(|(at, _)| now.saturating_sub(*at) >= HOUR) {
                own.pop_front();
            }
            let all = own.iter().map(|(at, _)| *at);
            if over_share(all, now, self.limits.lane_background_per_minute, self.limits.lane_background_per_hour) {
                return Err(SlackError::CapReached { why: "this workspace's background share is reached" });
            }
            let (minute, hour) = (self.limits.lane_picture_per_minute, self.limits.lane_picture_per_hour);
            let pictures = own.iter().filter(|(_, p)| p.is_some()).map(|(at, _)| *at);
            if picture.is_some() && over_share(pictures, now, minute, hour) {
                return Err(SlackError::CapReached { why: "this workspace's picture share is reached" });
            }
            let list = own.iter().filter(|(_, p)| *p == Some(true)).map(|(at, _)| *at);
            if picture == Some(true) && over_share(list, now, list_part(minute), list_part(hour)) {
                return Err(SlackError::CapReached { why: "this workspace's list photos' share is reached" });
            }
            own.push_back((now, picture));
        }
        if picture.is_some() {
            c.pictures.push_back((now, picture));
        }
        c.total += 1;
        c.window.push_back(now);
        Ok(())
    }

    /// The live updates' socket may open now: the network is on and the caps have room. An
    /// opening counts as one background request; what comes over the socket afterwards is not a
    /// request and is not counted.
    /// It counts on `lane`'s background share too.
    pub fn dial(&self, lane: &Lane) -> Result<(), SlackError> {
        if !self.is_on() {
            return Err(SlackError::Offline { why: "the network is switched off" });
        }
        self.count(Priority::Background, Some(lane), None)
    }

    /// A file may be downloaded now (or a download follow a redirect): the network is on and
    /// the caps have room. It counts as one request the user waits for; the bytes that come
    /// afterwards are not counted.
    pub fn fetch(&self) -> Result<(), SlackError> {
        if !self.is_on() {
            return Err(SlackError::Offline { why: "the network is switched off" });
        }
        self.count(Priority::User, None, None)
    }

    /// A file's smaller copy (a preview) may be fetched now: the network is
    /// on and the caps have room. It counts as one background request of `lane` (pictures are
    /// read for the screen, not asked for): the user's own requests keep their share. Pictures
    /// keep to their own part of the background shares ([`Limits::lane_picture_per_minute`] and
    /// the others), so the socket's openings, catching up and lookups always have the rest.
    pub fn picture(&self, lane: &Lane) -> Result<(), SlackError> {
        self.list_picture_if(lane, false)
    }

    /// [`Governor::picture`], for the list (a DM row's photo, or one asked ahead) when `list`:
    /// then within two thirds of each picture share, so the timeline's always have the rest.
    pub fn list_picture_if(&self, lane: &Lane, list: bool) -> Result<(), SlackError> {
        if !self.is_on() {
            return Err(SlackError::Offline { why: "the network is switched off" });
        }
        self.count(Priority::Background, Some(lane), Some(list))
    }

    /// Requests let through so far.
    pub fn sent(&self) -> u32 {
        self.counts.lock().unwrap_or_else(std::sync::PoisonError::into_inner).total
    }
}

/// Of a share of `n`, the part the list's pictures may use: about two thirds, one left.
fn list_part(n: u32) -> u32 {
    (n - n / 3).min(n.saturating_sub(1))
}

/// Whether `times` (when each was let through in the last hour, oldest first) hold `minute` in
/// the last [`WINDOW`] or `hour` in all.
fn over_share(times: impl DoubleEndedIterator<Item = Duration> + Clone, now: Duration, minute: u32, hour: u32) -> bool {
    let last = times.clone().rev().take_while(|at| now.saturating_sub(*at) < WINDOW).count();
    u32::try_from(last).unwrap_or(u32::MAX) >= minute || u32::try_from(times.count()).unwrap_or(u32::MAX) >= hour
}

#[cfg(test)]
mod tests;
