//! What a whole new boot does not say of people: their status (kept for the session only, never
//! stored), their real name and whether they are deactivated. A boot whose record of someone says
//! nothing of one of these (a cached boot, a person the start did not look up) keeps what was
//! known of them.

use slakio_core::model::{User, UserId, WorkspaceId};
use std::collections::HashMap;

/// `new` (the people of a new boot), each keeping what was known of them in `old` unless its
/// record says what it is now ([`User::status_over`], [`User::keep_unsaid`]).
pub(super) fn keep(old: &[User], new: &mut [User]) {
    let known: HashMap<(&WorkspaceId, &UserId), &User> = old.iter().map(|u| ((&u.workspace, &u.id), u)).collect();
    for u in new {
        let old = known.get(&(&u.workspace, &u.id)).copied();
        u.status = u.status_over(old.and_then(|o| o.status.as_ref()));
        if let Some(old) = old {
            u.keep_unsaid(old);
        }
    }
}
