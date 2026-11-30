//! One person's reaction added or removed, as the live updates tell it, applied to a message's
//! reactions as they were read ([`react`]): the same rule for the screen's copy and the cache's.

use super::{REACTION_USERS_MAX, REACTIONS_MAX, Reaction, UserId};
use crate::emoji_name::EmojiName;

/// A reaction as a message's list holds it: its name as it came, and its count, whether the
/// user is among those who reacted, and who did (may name fewer than the count).
pub trait Tally {
    fn name(&self) -> &str;
    fn tally(&mut self) -> (&mut u32, &mut bool, &mut Vec<UserId>);
}

impl Tally for Reaction {
    fn name(&self) -> &str {
        self.name.unsanitized()
    }

    fn tally(&mut self) -> (&mut u32, &mut bool, &mut Vec<UserId>) {
        (&mut self.count, &mut self.mine, &mut self.users)
    }
}

/// `user` (the user themself when `me`) added (`added`) or removed reaction `name` on the
/// message whose reactions are `list`; `new` makes a reaction of that name for one not listed
/// yet, from its count, `mine` and who reacted. `true` when `list` changed. Names are compared
/// as [`EmojiName`]s (an alias is its canonical name; skin tones stay apart).
///
/// * The user's own (an echo of what they did elsewhere, or here): by `mine` alone, so it never
///   counts twice.
/// * Someone `users` names already: an addition changes nothing; a removal takes them out and
///   one off the count.
/// * Someone it does not name, all who reacted named (`users` as long as the count): applied,
///   and named.
/// * Someone it does not name, not all named: the count changes (never below `mine`) and an
///   addition is named while fewer than [`REACTION_USERS_MAX`] are.
///
/// A reaction whose count comes to 0 goes; one of a new name is not added once the message has
/// [`REACTIONS_MAX`].
pub fn react<T: Tally>(
    list: &mut Vec<T>,
    name: &EmojiName,
    (user, me): (&UserId, bool),
    added: bool,
    new: impl FnOnce(u32, bool, Vec<UserId>) -> T,
) -> bool {
    let Some(i) = list.iter().position(|r| EmojiName::parse(r.name()).is_some_and(|n| n == *name)) else {
        let room = list.len() < REACTIONS_MAX;
        if added && room {
            list.push(new(1, me, vec![user.clone()]));
        }
        return added && room;
    };
    let (count, mine, users) = list[i].tally();
    let named = users.contains(user);
    let changed = match (me, added, named) {
        // The user's own, by `mine`: once added, once removed.
        (true, true, _) if *mine => false,
        (true, false, _) if !*mine => false,
        (false, true, true) => false,
        (true, true, _) | (false, true, false) => {
            *count = count.saturating_add(1);
            *mine |= me;
            if !named && users.len() < REACTION_USERS_MAX {
                users.push(user.clone());
            }
            true
        }
        (true, false, _) | (false, false, true) => {
            *mine &= !me;
            *count = count.saturating_sub(1).max(u32::from(*mine));
            users.retain(|u| u != user);
            true
        }
        // Everyone who reacted is named, and they are not: they had not reacted.
        (false, false, false) if users.len() >= *count as usize => false,
        (false, false, false) => {
            let fewer = count.saturating_sub(1).max(u32::from(*mine));
            std::mem::replace(count, fewer) != fewer
        }
    };
    let gone = changed && *count == 0;
    if gone {
        list.remove(i);
    }
    changed
}

#[cfg(test)]
mod tests;
