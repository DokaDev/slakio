//! The question before a message is deleted ([`Question::Delete`]). It opens at once and reads the
//! message as Slack has it now; until that is there, and when it is not one to delete, it has only
//! the safe answer. "Keep it" has the focus. A yes is `y`, `Enter` once the focus was moved to it,
//! or a click on it, and only
//!
//! * once [`HELD_KEY`] passed since the message showed, and since any key the question did not take;
//! * from a key pressed alone, in no input that opened the question, is pasted, or may have moved
//!   the keyboard ([`App::write_may_stray`]);
//! * while the screen is large enough to draw it.
//!
//! `Enter` waits for the same pause on either answer, so one held since the menu closes nothing; `n`,
//! `Esc` and `Ctrl+C` keep the message at once. Any other key does nothing, and is typed nowhere.
//! The key that answered does nothing more while it is held ([`App::key_wrote`]).
//!
//! The question never goes away by itself, so that no key meant for it reaches what is behind:
//! when the message goes, changes, or its workspace is signed out, it says so and can only be
//! closed; signed in to as someone else, it no longer says where the message was either. A copy
//! that comes live with other words is read again, and only what Slack itself counts as a change
//! ([`Basis`]) ends the question: a link's preview does not.
//!
//! [`HELD_KEY`]: crate::app::burst::HELD_KEY

use super::{Mark, Sent, State, key, words};
use crate::action::{Action, DialogAction};
use crate::app::App;
use crate::app::dialog::{Dialog, Question};
use crate::input::hangul;
use crate::keymap::{Ctx, KeyChord};
use ratatui::crossterm::event::KeyCode;
use slakio_core::backend::{
    Basis, Command, Current, FailKind, Generation, Is, MessageAt, MessageChange, Original, What,
};
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::{ConversationId, Message, Ts, WorkspaceId};
use std::time::Instant;

/// The message asked about.
#[derive(Debug)]
pub(crate) struct Asking {
    pub at: MessageAt,
    /// Its conversation, as a composer's divider names it (none: no longer the user's to see).
    pub place: Option<String>,
    pub is: Asked,
    /// What it was when it was shown: the yes is to that.
    basis: Option<Basis>,
}

/// What the question knows of its message.
#[derive(Debug)]
pub(crate) enum Asked {
    /// On its way: this request.
    Reading(Generation),
    /// Shown, and may be deleted.
    Found(Box<Current>),
    /// Not to be deleted: why.
    Closed(Msg),
}

impl App {
    /// `m d`: ask whether to delete the selected message; where it is not one to delete now, the
    /// status line says why. Nothing is sent but the read.
    pub(in crate::app) fn ask_delete(&mut self, now: Instant) {
        let Some((at, m)) = self.selected_at() else {
            return self.info(Msg::Label(Label::StatusNoMessage), now);
        };
        let why = match (m.system.is_some(), m.own) {
            (true, _) => Some(Label::DeleteOtherKind),
            (false, false) => Some(Label::DeleteNotYours),
            _ if self.deletion(at.seen(), at.ts()) == Some(State::UnderWay) => Some(Label::DeleteUnderWay),
            _ => None,
        };
        // A warning, so that one still showing does not hide it.
        if let Some(why) = why {
            return self.warn(Msg::Label(why), now);
        }
        if let Err(why) = self.may_delete(&at) {
            return self.warn(why, now);
        }
        self.help = None;
        self.pointer.send.end();
        self.pointer.answer = None;
        let place = Some(self.model.destination(&self.i18n, at.seen()).named());
        let is = Asked::Reading(self.read_original(&at));
        self.deleting.asking = Some(Asking { at, place, is, basis: None });
        self.dialog = Some(Dialog::careful(Question::Delete, self.burst.id, now));
    }

    /// Ask the backend for the message `at` as Slack has it now.
    pub(super) fn read_original(&mut self, at: &MessageAt) -> Generation {
        self.work.requests.ask(Some(at.seen().workspace().clone()), Command::Original(at.clone()))
    }

    /// A message may be deleted there now, as one may be sent ([`App::may_send`]); else why not.
    fn may_delete(&self, at: &MessageAt) -> Result<(), Msg> {
        self.may_send(at.seen()).map_err(|why| match why {
            Msg::Label(Label::SendOffEnv) => Msg::Label(Label::DeleteWritesOff),
            Msg::Label(Label::SendOffSetting) => Msg::Label(Label::DeleteOffSetting),
            Msg::Label(Label::SendNetOff) => Msg::Label(Label::DeleteNetOff),
            Msg::Label(Label::SendNotMemberUnnamed) => Msg::Label(Label::DeleteNotIn),
            Msg::Label(Label::SignedOut) => Msg::Label(Label::DeleteSignedOut),
            why => why,
        })
    }

    /// The question about a message to delete, while it is asked.
    pub(crate) fn asked_delete(&self) -> Option<&Asking> {
        self.deleting.asking.as_ref().filter(|_| self.question() == Some(Question::Delete))
    }

    /// The question shows its message, so that yes is one of its answers.
    pub(in crate::app) fn delete_shown(&self) -> bool {
        self.asked_delete().is_some_and(|a| matches!(a.is, Asked::Found(_)))
    }

    /// The question's message is on its way.
    pub(in crate::app) fn delete_reads(&self) -> bool {
        self.asked_delete().is_some_and(|a| matches!(a.is, Asked::Reading(_)))
    }

    /// `key` at `now` while the question is asked: a key of the question's own in the key map (a
    /// jamo as the key at its place) answers, any other holds it on.
    pub(in crate::app) fn delete_question_key(&mut self, pressed: KeyChord, now: Instant) {
        let key = match pressed.code {
            KeyCode::Char(c) if pressed.mods.is_empty() => match hangul::keys(c).as_deref() {
                Some([one]) => KeyChord::char(*one),
                _ => pressed,
            },
            _ => pressed,
        };
        let bound = self.keymap.bindings(Ctx::Dialog).find(|(k, _)| *k == [key]).map(|(_, a)| a);
        match bound {
            Some(Action::Dialog(a)) => self.answer(a, now),
            _ => self.hold_question(false, now),
        }
        if self.dialog.is_none() {
            self.key_wrote(now);
        }
    }

    /// The question takes `a` now, as far as its message goes: a yes only while it shows, the other
    /// answer only while there is one.
    pub(in crate::app) fn delete_takes(&self, a: DialogAction, yes: bool) -> bool {
        self.delete_shown() || !(yes || a == DialogAction::Toggle)
    }

    /// The question was answered: a yes deletes the message it showed, once, as it was shown.
    pub(in crate::app) fn answer_delete(&mut self, yes: bool, now: Instant) {
        let Some(asking) = self.deleting.asking.take() else { return };
        let (at, Asked::Found(current), Some(basis)) = (asking.at, asking.is, asking.basis) else { return };
        if !yes {
            return;
        }
        // Anything may have changed while it was asked.
        if let Err(why) = self.may_delete(&at) {
            return self.warn(why, now);
        }
        let k = key(&at);
        if self.deleting.marks.get(&k).is_some_and(|m| m.state == State::UnderWay) {
            return self.warn(Msg::Label(Label::DeleteUnderWay), now);
        }
        // What was said of an attempt before, or of a click too soon, is over.
        self.status.forget(now, |m| words::of_deleting(m) || *m == Msg::Label(Label::SendTooSoon));
        let change = MessageChange { at: at.clone(), basis, what: What::Delete };
        let request = self.work.requests.ask(Some(k.0.clone()), Command::Change(Box::new(change)));
        let replies = current.message.thread.is_some();
        self.deleting.sent.insert(request, Sent { at: at.clone(), replies });
        self.deleting.marks.insert(k, Mark { at, state: State::UnderWay, lost: false });
    }

    /// Read `id` is the question's: its message shows, the yes held from now on, or the question
    /// says why it is not one to delete. `false` when it is another read.
    pub(super) fn delete_question_read(&mut self, id: Generation, read: &Original, now: Instant) -> bool {
        let Some(a) = self.deleting.asking.as_mut().filter(|a| matches!(a.is, Asked::Reading(r) if r == id)) else {
            return false;
        };
        let current = match &read.is {
            Is::Found(current) => current,
            Is::Placeholder(_) | Is::Gone => {
                self.close_delete(Label::DeleteGone, now);
                return true;
            }
        };
        if let Err(why) = current.deletable() {
            self.close_delete(words::not_changed(why), now);
        } else if a.basis.is_some_and(|was| was != current.basis) {
            self.close_delete(Label::DeleteChanged, now);
        } else {
            (a.is, a.basis) = (Asked::Found(current.clone()), Some(current.basis));
            self.hold_question(false, now);
        }
        true
    }

    /// Read `id`, the question's, failed. `false` when it is another read.
    pub(super) fn delete_question_failed(&mut self, id: Generation, kind: &FailKind, now: Instant) -> bool {
        let reads = |a: &super::Asking| matches!(a.is, Asked::Reading(r) if r == id);
        let ours = self.deleting.asking.as_ref().is_some_and(reads);
        if ours {
            let why = if *kind == FailKind::Auth { Label::DeleteSignedOut } else { Label::DeleteNotRead };
            self.close_delete(why, now);
        }
        ours
    }

    /// The message asked about, at `ts` of `conversation` in `ws`, went. `true` when it was asked
    /// about.
    pub(super) fn asked_went(&mut self, ws: &WorkspaceId, conversation: &ConversationId, ts: Ts, now: Instant) -> bool {
        let ours = self.asks_about(ws, conversation, ts);
        if ours {
            self.close_delete(Label::DeleteGone, now);
        }
        ours
    }

    /// A new copy `m` of a message came live: when it is the one asked about and not as it shows,
    /// it is read again before a yes counts. `true` when the question changed.
    pub(super) fn asked_changed(&mut self, ws: &WorkspaceId, conversation: &ConversationId, m: &Message) -> bool {
        if !self.asks_about(ws, conversation, m.ts) {
            return false;
        }
        let Some(a) = self.deleting.asking.as_ref() else { return false };
        let same = |c: &Current| (&c.message.text, &c.message.files, c.message.edited) == (&m.text, &m.files, m.edited);
        let at = match &a.is {
            Asked::Closed(_) => return false,
            Asked::Found(c) if same(c) => return false,
            // A read on its way may have been answered before the change.
            Asked::Found(_) | Asked::Reading(_) => a.at.clone(),
        };
        let id = self.read_original(&at);
        if let Some(a) = self.deleting.asking.as_mut() {
            a.is = Asked::Reading(id);
        }
        if let Some(d) = self.dialog.as_mut() {
            d.yes = false;
        }
        true
    }

    /// Slack signed `ws` out while a message of it was asked about: the question says so.
    pub(super) fn asked_signed_out(&mut self, ws: &WorkspaceId, now: Instant) {
        if self.asked_delete().is_some_and(|a| a.at.seen().workspace() == ws) {
            self.close_delete(Label::DeleteSignedOut, now);
        }
    }

    /// Workspace `ws` is signed in to as someone else while a message of it was asked about: the
    /// question can only be closed, and shows nothing of the user before.
    pub(super) fn asked_as_another(&mut self, ws: &WorkspaceId, now: Instant) {
        self.asked_signed_out(ws, now);
        if let Some(a) = self.deleting.asking.as_mut().filter(|a| a.at.seen().workspace() == ws) {
            a.place = None;
        }
    }

    fn asks_about(&self, ws: &WorkspaceId, conversation: &ConversationId, ts: Ts) -> bool {
        self.asked_delete().is_some_and(|a| {
            let seen = a.at.seen();
            (seen.workspace(), seen.conversation(), a.at.ts()) == (ws, conversation, ts)
        })
    }

    /// The question says `why` its message is not deleted, and can only be closed. What it said
    /// first stays.
    fn close_delete(&mut self, why: Label, now: Instant) {
        let Some(a) = self.deleting.asking.as_mut().filter(|a| !matches!(a.is, Asked::Closed(_))) else { return };
        a.is = Asked::Closed(Msg::Label(why));
        if let Some(d) = self.dialog.as_mut() {
            (d.yes, d.dropped) = (false, false);
        }
        self.hold_question(false, now);
    }
}
