//! A message deleted or changed live, in the page of results shown.

use super::{Search, runs};
use slakio_core::change::Change;
use slakio_core::model::{ConversationId, Message, WorkspaceId};

impl Search {
    /// `change` came for a message of `conversation` in `ws`: a result that is it goes, or says
    /// its new text (with no word marked: they were found in the old one). The cursor stays on its
    /// result. `true` when one changed.
    pub(crate) fn changed(
        &mut self,
        ws: &WorkspaceId,
        conversation: &ConversationId,
        change: &Change<Message>,
    ) -> bool {
        let Some(found) = self.found.as_mut().filter(|f| f.workspace == *ws) else { return false };
        let of = |h: &slakio_core::backend::Hit| h.conversation == *conversation && h.ts == change.ts();
        let Some(i) = found.hits.iter().position(of) else { return false };
        match change {
            Change::Copy(m) if !change.deletes() => {
                found.hits[i].text = m.text.clone();
                self.runs[i] = runs(&found.hits[i]);
            }
            _ => {
                found.hits.remove(i);
                self.runs.remove(i);
                self.selected -= usize::from(self.selected > i);
                self.selected = self.selected.min(found.hits.len().saturating_sub(1));
            }
        }
        true
    }
}
