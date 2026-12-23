//! Messages deleted or changed live, over what is loaded and over the reads on their way: a read
//! asked before the change came may bring the message as it was, so the change is applied to its
//! answer again ([`slakio_core::change`]).

use super::Timeline;
use crate::app::pane::Shown;
use slakio_core::backend::Generation;
use slakio_core::change::{Change, Placed};
use slakio_core::model::{System, Ts};

impl Placed for Shown {
    fn ts(&self) -> Ts {
        self.ts
    }

    fn placeholder(&self) -> bool {
        self.system == Some(System::Deleted)
    }

    fn keep_unsaid(&mut self, old: &Self) {
        self.thread = self.thread.or(old.thread);
        self.parent = self.parent.or(old.parent);
        if self.reactions.is_empty() && !self.placeholder() {
            self.reactions.clone_from(&old.reactions);
        }
    }
}

impl Timeline {
    /// The message at `ts` was deleted: it goes (not the placeholder that stands there already),
    /// from the answers to the reads on their way too. `true` when it was loaded.
    pub fn remove(&mut self, ts: Ts) -> bool {
        self.change(Change::Gone(ts))
    }

    /// A new copy of a message came live (already sanitised): it replaces the one loaded, and the
    /// one the reads on their way may bring. `true` when it was loaded.
    pub fn renew(&mut self, shown: Shown) -> bool {
        self.change(Change::Copy(Box::new(shown)))
    }

    fn change(&mut self, change: Change<Shown>) -> bool {
        let changed = change.apply(&mut self.items);
        if let Some(after) = self.reads().max() {
            self.changes.keep(after, change);
        }
        changed
    }

    /// Read `id` is answered with `shown`, its messages older than `cached_before` served from a
    /// copy kept before: what became of them since it was asked is so in them.
    pub(super) fn rechange(&self, id: Option<Generation>, cached_before: Option<Ts>, shown: &mut Vec<Shown>) {
        // None: the local cache's copy, from before any of them.
        self.changes.apply(id.unwrap_or_default(), cached_before, shown);
    }
}
