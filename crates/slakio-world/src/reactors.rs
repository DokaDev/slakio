//! Who reacted to a message of the demo: the conversation's people, and the user only when the
//! reaction is the user's. Each reaction draws from a generator of its own, so no other draw of
//! the world moves.

use crate::rng::Rng;
use slakio_core::model::{Reaction, UserId};

/// The people who reacted with `reaction` to message `index` of `conversation`: at most its
/// count, the user (`me`) among them exactly when it is the user's. A conversation of fewer
/// people than that names fewer (the rest unknown, as Slack may leave them).
pub(crate) fn of(
    seed: u64,
    conversation: &str,
    index: usize,
    reaction: &Reaction,
    posters: &[UserId],
    me: Option<&UserId>,
) -> Vec<UserId> {
    let key = format!("{conversation}/reactors/{}", reaction.name.unsanitized());
    let mut r = Rng::keyed(seed, &key, index as u64);
    let mut people: Vec<&UserId> = Vec::new();
    for p in posters {
        if Some(p) != me && !people.contains(&p) {
            people.push(p);
        }
    }
    for i in (1..people.len()).rev() {
        people.swap(i, r.below(i as u64 + 1) as usize);
    }
    let me = me.filter(|_| reaction.mine);
    let others = (reaction.count as usize).saturating_sub(usize::from(me.is_some()));
    let mut users: Vec<UserId> = people.into_iter().take(others).cloned().collect();
    if let Some(me) = me {
        let at = r.below(users.len() as u64 + 1) as usize;
        users.insert(at, me.clone());
    }
    users
}
