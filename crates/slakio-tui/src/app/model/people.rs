//! The people of the read model as the backend learns of them after the start: added, or merged
//! into what was known of them, and the direct messages named by them; and everyone known of a
//! workspace.

use super::Model;
use slakio_core::model::{ConversationKind, Presence, User, UserId, WorkspaceId};
use slakio_core::sanitize::Remote;

/// The names of one bot kept as people at most.
pub const BOT_NAMES: usize = 16;

impl Model {
    /// The people workspace `ws` lists, as far as they are known.
    pub fn people<'a>(&'a self, ws: &'a WorkspaceId) -> impl Iterator<Item = &'a User> {
        self.snapshot.users.iter().filter(move |u| &u.workspace == ws)
    }

    /// People the backend learned of after the start (a page's authors, of workspace `ws`): each
    /// is added, or replaces what was known of them in `ws` (a photo known stays when the new
    /// record has none, unless it says they have no photo of their own); one of another
    /// workspace is left out.
    pub fn add_users(&mut self, ws: &WorkspaceId, users: &[User]) {
        self.merge_users(ws, users, false);
    }

    /// [`Model::add_users`] for a live profile change: the photo it gives replaces the one known,
    /// a guess too ([`User::changed_over`]: the one known is older than the change).
    pub fn change_users(&mut self, ws: &WorkspaceId, users: &[User]) {
        self.merge_users(ws, users, true);
    }

    fn merge_users(&mut self, ws: &WorkspaceId, users: &[User], fresh: bool) {
        for u in users.iter().filter(|u| &u.workspace == ws) {
            let key = (u.workspace.clone(), u.id.clone());
            match self.users.get(&key) {
                Some(&i) => {
                    // A record without a photo does not say the photo is gone; one that says
                    // they have no photo of their own does.
                    let was = &self.snapshot.users[i];
                    let was = was.avatar.as_ref().map(|a| (a, was.avatar_guessed));
                    let (avatar, avatar_guessed) = if fresh { u.changed_over(was) } else { u.photo_over(was) };
                    // Nor does one that does not know whether they are around: a page of names
                    // keeps the do not disturb the start told of them.
                    let presence = match u.presence {
                        Presence::Unknown => self.snapshot.users[i].presence,
                        known => known,
                    };
                    // Nor does one without the profile's status fields: a page's authors keep the
                    // status a lookup told of them; a profile with an empty one clears it.
                    let status = u.status_over(self.snapshot.users[i].status.as_ref());
                    let old = self.snapshot.users[i].avatar.take();
                    self.photo_changed(old, avatar.as_ref());
                    // Nor does one that says nothing of their real name or of a deactivated account.
                    let mut new = User { avatar, avatar_guessed, presence, status, ..u.clone() };
                    new.keep_unsaid(&self.snapshot.users[i]);
                    self.snapshot.users[i] = new;
                }
                None => {
                    // A bot's author of one more name: past [`BOT_NAMES`] of that bot, it takes
                    // the place of its oldest name (its messages still carry their names and the
                    // `app` mark).
                    let bot = u.id.as_str().split_once('~').map(|(b, _)| (u.workspace.clone(), b.to_string()));
                    let names = bot.map(|b| self.bot_names.entry(b).or_default());
                    let reuse = names.and_then(|n| {
                        n.push_back(u.id.clone());
                        (n.len() > BOT_NAMES).then(|| n.pop_front()).flatten()
                    });
                    let i = match reuse.and_then(|old| self.users.remove(&(u.workspace.clone(), old))) {
                        Some(i) => {
                            self.snapshot.users[i] = u.clone();
                            i
                        }
                        None => {
                            self.snapshot.users.push(u.clone());
                            self.snapshot.users.len() - 1
                        }
                    };
                    self.users.insert(key, i);
                }
            }
        }
    }

    /// People of `ws` whose names changed: the DM with each is named by their display name
    /// again, and a group DM named by its people's names (as the boot named it) by theirs. Taken
    /// before [`Self::add_users`], which forgets the names the group DMs were named by.
    pub fn rename_dms(&mut self, ws: &WorkspaceId, users: &[User]) {
        let shown = |u: &User| !u.display_name.unsanitized().trim().is_empty();
        let new = |id: &UserId| users.iter().find(|u| &u.id == id).filter(|u| shown(u));
        let names = |ids: &[UserId], now: bool| -> Option<String> {
            let one = |id| if now { new(id).or_else(|| self.user(ws, id)) } else { self.user(ws, id) };
            let names: Option<Vec<&str>> = ids.iter().map(|id| one(id).map(|u| u.display_name.unsanitized())).collect();
            names.filter(|n| !n.is_empty()).map(|n| n.join(", "))
        };
        let renamed: Vec<(usize, Remote)> = (self.snapshot.conversations.iter().enumerate())
            .filter(|(_, c)| &c.workspace == ws)
            .filter_map(|(i, c)| match &c.kind {
                ConversationKind::Dm { user } => new(user).map(|u| (i, u.display_name.clone())),
                ConversationKind::GroupDm { users: ids } if ids.iter().any(|id| new(id).is_some()) => {
                    let named = names(ids, false).is_some_and(|n| c.name == n.as_str());
                    named.then(|| names(ids, true)).flatten().map(|n| (i, Remote::new(n)))
                }
                ConversationKind::Channel { .. } | ConversationKind::GroupDm { .. } => None,
            })
            .collect();
        for (i, name) in renamed {
            self.snapshot.conversations[i].name = name;
        }
    }
}
