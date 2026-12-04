//! What the app may change in Slack, and what it offers for it: no change of a saved item while
//! nothing can be changed in the workspace shown ([`App::read_only`]), a reaction only while
//! reactions may be sent ([`App::reactions_allowed`]), a message only while messages may be
//! ([`App::messages_allowed`]), and writing in a composer only where a message could be posted
//! ([`App::can_compose`]; with sending switched off a draft may still be written).

use super::App;
use super::palette::react::{Gate, gate};
use crate::action::{Action, ComposerAction};
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::Target;
use std::time::Instant;

impl App {
    /// Nothing can be changed in the workspace shown: no change is offered.
    pub fn read_only(&self) -> bool {
        self.backend.is_some_and(|c| c.read_only) || self.boot_here().is_some_and(|b| b.read_only)
    }

    /// What every write needs, whatever its kind: `SLAKIO_WRITES=off` did not switch writes off
    /// for the run, and the network is on.
    fn writes_base(&self) -> bool {
        self.prefs.writes_env.is_none() && !self.offline()
    }

    /// A reaction may be added or removed now: the backend can react, the `reactions` setting
    /// is on, and writes may be sent (`writes_base`). The one rule for every reaction:
    /// while it is false no reaction is offered and none is asked for.
    pub fn reactions_allowed(&self) -> bool {
        self.backend.is_some_and(|c| c.reactions) && self.prefs.config.reactions == "on" && self.writes_base()
    }

    /// A message (or a thread reply) may be sent now: the backend can post, the `messages`
    /// setting is on, and writes may be sent (`writes_base`). Apart from reactions: either
    /// setting leaves the other kind of write as it is.
    pub fn messages_allowed(&self) -> bool {
        self.backend.is_some_and(|c| c.messages) && self.prefs.config.messages == "on" && self.writes_base()
    }

    /// `action` is offered as far as its writes go: one that sends a reaction while reactions
    /// may be sent, one that sends a message while messages may be ([`Gate`]); any other always.
    pub fn write_open(&self, action: Action) -> bool {
        self.write_gates()(action)
    }

    /// [`App::write_open`] as it stands now, held apart from the app (for while it is borrowed).
    pub(crate) fn write_gates(&self) -> impl Fn(Action) -> bool + use<> {
        let (reactions, messages) = (self.reactions_allowed(), self.messages_allowed());
        move |action| match gate(action) {
            Some(Gate::Reactions) => reactions,
            Some(Gate::Messages) => messages,
            None => true,
        }
    }

    /// Why no message may be sent now, in words: the first thing that stops it (meant for when
    /// [`App::messages_allowed`] is false).
    pub fn send_off_why(&self) -> Msg {
        Msg::Label(if !self.backend.is_some_and(|c| c.messages) {
            Label::FailReadOnly
        } else if self.prefs.writes_env.is_some() {
            Label::SendOffEnv
        } else if self.prefs.config.messages != "on" {
            Label::SendOffSetting
        } else {
            Label::SendNetOff
        })
    }

    /// The composer of `target` may be written in: the backend can post, the workspace has
    /// booted from it (one shown only from the cache of an earlier run takes no text), and the
    /// conversation is one of the user's ([`Model::can_post`]). Else why not, in words. Whether
    /// a message may be sent now is apart ([`App::messages_allowed`]): with sending switched off
    /// a draft may still be written.
    ///
    /// [`Model::can_post`]: super::model::Model::can_post
    pub(crate) fn can_compose(&self, target: &Target) -> Result<(), Msg> {
        let posts = self.backend.is_some_and(|c| c.messages);
        if !posts || !self.model.is_fresh(target.workspace()) {
            return Err(Msg::Label(Label::ComposerReadOnly));
        }
        // Not in the list: the model has no name for it either.
        if !self.model.can_post(target) {
            return Err(Msg::Label(Label::SendNotMemberUnnamed));
        }
        Ok(())
    }

    /// A message may be sent to `target` now: its composer may be written in
    /// ([`App::can_compose`]), a message may be sent ([`App::messages_allowed`]) and its
    /// workspace is still signed in. Else why not, in words (the first that stops it). Checked
    /// at the `Enter` (or the `m s`) and again right before the message goes, after its last
    /// question: anything may have changed while one was open.
    pub(crate) fn may_send(&self, target: &Target) -> Result<(), Msg> {
        self.can_compose(target)?;
        if !self.messages_allowed() {
            return Err(self.send_off_why());
        }
        if self.signed_out_in(target.workspace()) {
            return Err(Msg::Label(Label::SignedOut));
        }
        Ok(())
    }

    /// The action is offered here: a change of a saved item ([`Action::changes`]) only while
    /// something can be changed in the workspace shown ([`App::read_only`]), writing a message
    /// ([`Action::composes`]) only where the active pane's composer may be written in
    /// ([`App::can_compose`]), and sending it only while a message may be sent
    /// ([`App::messages_allowed`]: else `Enter` keeps the text and says why); a reply also sent to
    /// its conversation only in a thread pane whose reply may be sent ([`App::may_send`]); any
    /// other action always.
    pub(crate) fn offers(&self, a: Action) -> bool {
        if a == Action::Composer(ComposerAction::AlsoChannel) {
            return self.work.focused().is_some_and(|p| p.is_thread() && self.may_send(&p.target).is_ok());
        }
        if a.composes() {
            let sends = a == Action::Composer(ComposerAction::Send);
            return self.work.focused().is_some_and(|p| self.can_compose(&p.target).is_ok())
                && (!sends || self.messages_allowed());
        }
        !a.changes() || !self.read_only()
    }

    /// Write in the focused pane's composer; where it may not be written in, say why instead.
    pub(super) fn write(&mut self, now: Instant) {
        let Some(target) = self.work.focused().map(|p| p.target.clone()) else { return };
        match self.can_compose(&target) {
            Ok(()) => self.work.set_insert(true),
            Err(why) => self.info(why, now),
        }
    }
}
