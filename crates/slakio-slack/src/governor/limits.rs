//! How much the governor lets through ([`Limits`]), and its defaults.

use std::time::Duration;

/// How much may be sent, and how much at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Requests in any [`super::WINDOW`], all priorities together.
    pub per_minute: u32,
    /// Of those, the most background work may use: the rest is kept for the user.
    pub background_per_minute: u32,
    /// Requests in any [`super::HOUR`], all priorities together.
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
    /// Writes in any [`super::WINDOW`], every workspace together, of every kind.
    pub write_per_minute: u32,
    /// Writes in any [`super::HOUR`], every workspace together, of every kind.
    pub write_per_hour: u32,
    /// Writes for the life of the process: reaching it locks writes until the program starts
    /// again (reads go on).
    pub write_per_process: u32,
    /// Reactions in any [`super::WINDOW`], every workspace together: their own window, so
    /// raising the shared ones never raises theirs.
    pub reaction_per_minute: u32,
    /// Reactions in any [`super::HOUR`], every workspace together.
    pub reaction_per_hour: u32,
    /// Reactions for the life of the process: reaching it locks reactions (only) until the
    /// program starts again.
    pub reaction_per_process: u32,
    /// Messages posted in any [`super::WINDOW`], every workspace together.
    pub post_per_minute: u32,
    /// Messages posted in any [`super::HOUR`], every workspace together.
    pub post_per_hour: u32,
    /// Messages posted for the life of the process: reaching it locks posting (only) until the
    /// program starts again; reactions go on.
    pub post_per_process: u32,
    /// Messages deleted in any [`super::WINDOW`], every workspace together: few, since a deletion
    /// cannot be undone.
    pub delete_per_minute: u32,
    /// Messages deleted in any [`super::HOUR`], every workspace together.
    pub delete_per_hour: u32,
    /// Messages deleted for the life of the process: reaching it locks deleting (only) until the
    /// program starts again; reactions and posts go on.
    pub delete_per_process: u32,
    /// The least time between two posts to one conversation of one workspace, the first of
    /// the run included: a post asked sooner waits for its turn.
    pub post_conversation_spacing: Duration,
    /// Posts waiting for one conversation's turn; one more that would have to wait is refused.
    pub post_conversation_queue: usize,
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
            write_per_minute: 20,
            write_per_hour: 250,
            write_per_process: 800,
            reaction_per_minute: 12,
            reaction_per_hour: 120,
            reaction_per_process: 500,
            post_per_minute: 10,
            post_per_hour: 150,
            post_per_process: 400,
            delete_per_minute: 5,
            delete_per_hour: 40,
            delete_per_process: 100,
            post_conversation_spacing: Duration::from_millis(1100),
            post_conversation_queue: 3,
            lane_write_in_flight: 1,
            write_spacing: Duration::from_millis(250),
        }
    }
}
