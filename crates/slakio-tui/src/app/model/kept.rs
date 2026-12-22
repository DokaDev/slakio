//! The people the local cache kept from earlier runs ([`slakio_core::backend::Live::Kept`]), apart
//! from the people of this run: what is looked through at every frame (a name two people have,
//! the photos shown) stays as small as this run is, and a new boot answer leaves them. They are
//! offered to mention after everyone met in this run, and name whom a message mentions. Their
//! names may be old, so what this run says of someone goes first; a live profile change is told
//! to both.

use super::Model;
use slakio_core::model::{User, UserId, WorkspaceId};
use std::collections::HashMap;

/// The people kept of one workspace, the one Slack named last first, and where each is.
#[derive(Clone, Debug, Default)]
pub(super) struct Kept {
    users: Vec<User>,
    at: HashMap<UserId, usize>,
}

impl Model {
    /// The people the cache kept of `ws`, in place of those it told before; one of another
    /// workspace is left out.
    pub fn keep_people(&mut self, ws: &WorkspaceId, users: Vec<User>) {
        let users: Vec<User> = users.into_iter().filter(|u| &u.workspace == ws).collect();
        let at = users.iter().enumerate().map(|(i, u)| (u.id.clone(), i)).collect();
        self.kept.insert(ws.clone(), Kept { users, at });
    }

    /// People of `ws` whose profile changed: those kept go by their new names, and one whose
    /// account was deactivated is known to be. `true` when a mention of one is drawn by another name
    /// now (a workspace's every change comes this way: a new status draws nothing).
    pub fn change_kept(&mut self, ws: &WorkspaceId, users: &[User]) -> bool {
        let Some(kept) = self.kept.get_mut(ws) else { return false };
        let mut changed = false;
        for u in users.iter().filter(|u| &u.workspace == ws) {
            if let Some(old) = kept.at.get(&u.id).map(|i| &mut kept.users[*i]) {
                let mut new = User { org: old.org.clone(), bot: old.bot, avatar: None, status: None, ..u.clone() };
                new.keep_unsaid(old);
                changed |= old.display_name != new.display_name;
                *old = new;
            }
        }
        changed
    }

    /// Person `id` as the cache kept them of `ws`, whether or not this run knows them too.
    pub fn kept(&self, ws: &WorkspaceId, id: &UserId) -> Option<&User> {
        let kept = self.kept.get(ws)?;
        kept.at.get(id).map(|i| &kept.users[*i])
    }

    /// The people kept of `ws` whom this run does not know, the one Slack named last first.
    pub fn kept_people<'a>(&'a self, ws: &'a WorkspaceId) -> impl Iterator<Item = &'a User> {
        let known: std::collections::HashSet<&UserId> = self.people(ws).map(|u| &u.id).collect();
        let kept = self.kept.get(ws).map_or(&[][..], |k| k.users.as_slice());
        kept.iter().filter(move |u| !known.contains(&u.id))
    }

    /// Person `id` of `ws` as this run knows them ([`Model::user`]), else as the cache kept them:
    /// for whom a message mentions.
    pub fn person(&self, ws: &WorkspaceId, id: &UserId) -> Option<&User> {
        self.user(ws, id).or_else(|| self.kept(ws, id))
    }

    /// This run knows person `id` in `ws` itself.
    pub fn knows(&self, ws: &WorkspaceId, id: &UserId) -> bool {
        self.users.contains_key(&(ws.clone(), id.clone()))
    }
}

#[cfg(test)]
mod tests;
