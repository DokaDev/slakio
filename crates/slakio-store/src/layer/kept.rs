//! Live reactions kept while a page of their conversation (or of a thread of it) is on its way:
//! the page replaces the rows it covers when it is kept, and Slack may have read it before the
//! reaction, so each one that came after the page was asked is applied to the page again before
//! it is kept. Which came after is told by request ids (the order the requests were handed on
//! in), never by when the answer arrived. A reaction is kept only while a page asked before it is
//! on its way, [`KEPT_MAX`] at most.
//!
//! Applied again by the same rule ([`slakio_core::model::react`]), a page that already has the
//! reaction is left as it is: the user's own goes by `mine`, someone named by who they are. Only
//! someone the page does not name, on a reaction whose people it names in part, is counted again
//! (or taken off again); that count stays approximate until the next page.

use super::Asked;
use crate::cache::Reacted;
use slakio_core::backend::{Generation, Page};
use slakio_core::model::{Reaction, react};
use slakio_core::sanitize::Remote;
use std::collections::{HashMap, VecDeque};

/// The most live reactions kept for the pages on their way (the oldest go first).
pub const KEPT_MAX: usize = 64;

/// The live reactions kept, each with the newest request handed on when it came (every request
/// up to that id was asked before it).
#[derive(Default)]
pub(super) struct Kept {
    kept: VecDeque<(Generation, Reacted)>,
}

/// `asked` is a page of `r`'s conversation (or of a thread of it).
fn covers(asked: &Asked, r: &Reacted) -> bool {
    matches!(asked, Asked::Page { target, .. } if *target.conversation() == r.conversation)
}

impl Kept {
    /// Keep reaction `r`, which came when `latest` was the newest request handed on, while a page
    /// it may be missing from is on its way.
    pub(super) fn keep(&mut self, latest: Generation, r: Reacted, asked: &HashMap<Generation, Asked>) {
        if !asked.values().any(|a| covers(a, &r)) {
            return;
        }
        if self.kept.len() >= KEPT_MAX {
            self.kept.pop_front();
        }
        self.kept.push_back((latest, r));
    }

    /// Request `id`'s answer `page`, with the reactions that came after it was asked applied
    /// again, in the order they came.
    pub(super) fn apply(&self, id: Generation, page: &mut Page) {
        let mine = self.kept.iter().filter(|(after, r)| *after >= id && r.conversation == *page.target.conversation());
        for (_, r) in mine {
            if let Some(m) = page.messages.iter_mut().find(|m| m.ts == r.ts) {
                let new = |count, mine, users| Reaction { name: Remote::new(r.name.as_str()), count, mine, users };
                react(&mut m.reactions, &r.name, (&r.user, r.me), r.added, new);
            }
        }
    }

    /// Forget the reactions no page on its way was asked before.
    pub(super) fn forget(&mut self, asked: &HashMap<Generation, Asked>) {
        if self.kept.is_empty() {
            return;
        }
        self.kept.retain(|(after, r)| asked.iter().any(|(id, a)| id <= after && covers(a, r)));
    }
}
