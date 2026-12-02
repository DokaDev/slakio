//! What the app may change in Slack, and what it offers for it: no change while nothing can be
//! changed in the workspace shown ([`App::read_only`]), a reaction only while reactions may be
//! sent ([`App::reactions_allowed`]), and writing in a composer ([`App::write`]).

use super::App;
use crate::action::Action;
use slakio_core::i18n::{Label, Msg};
use std::time::Instant;

impl App {
    /// Nothing can be changed in the workspace shown: no change is offered.
    pub fn read_only(&self) -> bool {
        self.backend.is_some_and(|c| c.read_only) || self.boot_here().is_some_and(|b| b.read_only)
    }

    /// A reaction may be added or removed now: the backend can react, the `reactions` setting
    /// is on, `SLAKIO_WRITES=off` did not switch writes off for the run, and the network is on.
    /// The one rule for every write: while it is false no write is offered and none is asked for.
    pub fn reactions_allowed(&self) -> bool {
        self.backend.is_some_and(|c| c.reactions)
            && self.prefs.config.reactions == "on"
            && self.prefs.writes_env.is_none()
            && !self.offline()
    }

    /// The action is offered here: a change of a saved item ([`Action::changes`]) or writing a
    /// message ([`Action::composes`]) only while something can be changed in the workspace
    /// shown ([`App::read_only`]); any other action always.
    pub(crate) fn offers(&self, a: Action) -> bool {
        !(a.changes() || a.composes()) || !self.read_only()
    }

    /// Write in the focused pane's composer; a read-only backend sends nothing, so it says so
    /// instead.
    pub(super) fn write(&mut self, now: Instant) {
        if self.read_only() {
            self.info(Msg::Label(Label::ComposerReadOnly), now);
        } else if self.work.focused().is_some() {
            self.work.set_insert(true);
        }
    }
}
