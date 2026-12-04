//! Where a message goes, named as the list names it (through the same sanitiser): a channel
//! `#name`, a DM its person's name, a group DM its people in short; for the composer's divider and
//! the questions asked before a send. With more than one workspace signed in, the workspace's
//! name too; a DM whose person's name another person of the workspace has too, their handle; a
//! conversation shared with another organisation, that it is.

use super::Model;
use slakio_core::i18n::I18n;
use slakio_core::model::{ConversationKind, Target, User};

/// Where a message to a target goes, in words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Destination {
    /// `#general`, `Minsu Kim`, `Ann, Bob and 6 others` (empty when the conversation is not
    /// known).
    pub name: String,
    /// The workspace's name, when more than one workspace is signed in.
    pub workspace: Option<String>,
    /// A DM's person's handle, when another person of the workspace has the same name.
    pub handle: Option<String>,
    /// Shared with another organisation (Slack Connect).
    pub shared: bool,
}

impl Destination {
    /// The name with the handle after it, when there is one: `Minsu Kim (@minsu.k)`.
    pub fn named(&self) -> String {
        match &self.handle {
            Some(handle) => format!("{} (@{handle})", self.name),
            None => self.name.clone(),
        }
    }
}

impl Model {
    /// Where a message to `target` goes ([`Destination`]).
    pub fn destination(&self, i18n: &I18n, target: &Target) -> Destination {
        let ws = target.workspace();
        let several = self.workspaces().len() > 1;
        let workspace = self.workspace(ws).filter(|_| several).map(|w| w.name.line().into_string());
        let Some(c) = self.target(target) else { return Destination { workspace, ..Destination::default() } };
        let name = crate::group_name::name(self, i18n, c);
        let name = if c.is_dm() { name } else { format!("#{name}") };
        let handle = match &c.kind {
            ConversationKind::Dm { user } => self.user(ws, user).filter(|u| self.name_shared(u)),
            _ => None,
        };
        let handle = handle.map(|u| u.name.line().into_string());
        Destination { name, workspace, handle, shared: c.external }
    }

    /// Another person of `u`'s workspace goes by `u`'s name, as drawn (any case).
    fn name_shared(&self, u: &User) -> bool {
        let name = u.display_name.line();
        let other = |o: &&User| o.workspace == u.workspace && o.id != u.id;
        let same = |o: &User| o.display_name.line().as_str().to_lowercase() == name.as_str().to_lowercase();
        self.snapshot.users.iter().filter(other).any(same)
    }
}
