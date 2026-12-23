//! A message deleted or changed live, wherever its text is listed outside the panes: Activity,
//! what a search found, the saved items, the row of one sent from here. A page of Activity or of
//! a search asked before the change came may still bring the text as it was: the change is kept
//! until no such page is on its way, and applied to it when it comes.

use super::App;
use slakio_core::backend::Generation;
use slakio_core::change::{Change, Changes};
use slakio_core::model::{ConversationId, Message, WorkspaceId};
use std::collections::HashMap;

/// The changes kept for the lists' pages on their way, by conversation.
pub(crate) type Later = HashMap<(WorkspaceId, ConversationId), Changes<Message>>;

impl App {
    /// `change` came for a message of `conversation` in `ws`. `true` when a list changed.
    pub(super) fn relist(&mut self, ws: &WorkspaceId, conversation: &ConversationId, change: Change<Message>) -> bool {
        let mut drawn = self.model.notices.changed(ws, conversation, &change);
        drawn |= self.search.changed(ws, conversation, &change);
        drawn |= self.model.saved_changed(ws, conversation, &change);
        if change.deletes() {
            drawn |= self.sending.echoes.deleted(ws, conversation, change.ts());
        }
        if self.search.asked.as_ref().is_some_and(|a| a.scope == *ws) || self.activity.waits(ws) {
            let after = self.work.requests.last();
            self.later.entry((ws.clone(), conversation.clone())).or_default().keep(after, change);
        } else {
            self.forget_later();
        }
        drawn
    }

    /// The page of a list asked for as request `id` came for `ws`: what became of its messages
    /// since is so in it. Forgotten once no page is on its way.
    pub(super) fn relist_page(&mut self, id: Generation, ws: &WorkspaceId) {
        for ((w, conversation), changes) in self.later.iter().filter(|((w, _), _)| w == ws) {
            for change in changes.missed(id, None) {
                self.model.notices.changed(w, conversation, change);
                self.search.changed(w, conversation, change);
            }
        }
        self.forget_later();
    }

    /// Forget the changes kept, when no page of a list is on its way.
    pub(super) fn forget_later(&mut self) {
        if self.search.asked.is_none() && !self.activity.waiting() {
            self.later.clear();
        }
    }
}
