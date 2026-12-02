//! Posts' spacing per conversation ([`super::super::Limits::post_conversation_spacing`]) and
//! the queue of posts waiting for it ([`super::super::Limits::post_conversation_queue`]).

use super::super::{Governor, Limits};
use crate::error::SlackError;
use slakio_core::model::ConversationId;
use std::collections::HashMap;
use std::sync::PoisonError;
use std::time::Duration;

/// Where a post goes: the team (workspace id) and conversation; spacing is keyed by both. Its
/// `Debug` print names neither.
#[derive(Clone, Copy)]
pub struct PostPlace<'a> {
    pub team: &'a str,
    pub conversation: &'a ConversationId,
}

impl std::fmt::Debug for PostPlace<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PostPlace(..)")
    }
}

/// A conversation's next post's turn, and how many posts wait for it.
#[derive(Debug, Default)]
pub(super) struct Place {
    next: Duration,
    waiting: usize,
}

/// Each conversation's [`Place`], by team and conversation.
pub(super) type Places = HashMap<(String, ConversationId), Place>;

/// Why a post is refused when its conversation's queue is full.
const QUEUE_FULL: &str = "messages to this conversation are sent too fast; slow down";

/// Whether a post to `place` may wait for its turn at `now`: refused when its conversation's
/// queue is full (that many posts to it are let through and not sent yet). Conversations nobody
/// waits for and whose turn has come are forgotten.
pub(super) fn room(
    places: &mut Places,
    place: PostPlace<'_>,
    now: Duration,
    limits: &Limits,
) -> Result<(), SlackError> {
    places.retain(|_, p| p.waiting > 0 || p.next > now);
    let full = places.get(&key(place)).is_some_and(|p| p.waiting >= limits.post_conversation_queue);
    if full {
        return Err(SlackError::CapReached { why: QUEUE_FULL });
    }
    Ok(())
}

/// A post to `place` let through: its place in the queue, held until it takes its turn or is
/// given up.
pub(super) fn enqueue<'g>(governor: &'g Governor, places: &mut Places, place: PostPlace<'_>) -> Queued<'g> {
    let key = key(place);
    places.entry(key.clone()).or_default().waiting += 1;
    Queued { governor, key }
}

/// Take a post's turn at `place` at `now`, just before it is sent (the first of the run included:
/// it sets the next one): how long it waits for it.
pub(super) fn take_turn(places: &mut Places, place: PostPlace<'_>, now: Duration, spacing: Duration) -> Duration {
    let p = places.entry(key(place)).or_default();
    let at = p.next.max(now);
    p.next = at + spacing;
    at - now
}

fn key(place: PostPlace<'_>) -> (String, ConversationId) {
    (place.team.to_owned(), place.conversation.clone())
}

/// A post's place in its conversation's queue: given back when dropped, also when the post is
/// given up (its future dropped).
pub(super) struct Queued<'g> {
    governor: &'g Governor,
    key: (String, ConversationId),
}

impl Drop for Queued<'_> {
    fn drop(&mut self) {
        let mut c = self.governor.counts.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(p) = c.writes.places.get_mut(&self.key) {
            p.waiting = p.waiting.saturating_sub(1);
        }
    }
}
