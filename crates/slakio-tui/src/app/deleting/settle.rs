//! How a deletion ends ([`Event::Changed`], never a failure: nothing sends it again), and what
//! settles one whose end is not known.
//!
//! | Outcome | The message | Says |
//! |---|---|---|
//! | applied | goes, by the update told before the answer; for all but a reply one read brings the placeholder, if replies are left | nothing |
//! | refused | as before; read once where Slack said it is not there | why |
//! | unknown | not known, read once 5 s later | not sure |
//!
//! | The read | Then |
//! |---|---|
//! | nothing there, or a placeholder | the message goes, as told before the answer |
//! | the message | `Still there when checked`: a deletion told later still takes it away |
//! | failed | not known; only `m l` reads again |
//!
//! [`Event::Changed`]: slakio_core::backend::Event::Changed

use super::{Mark, State, key, words};
use crate::action::{Action, PaneAction};
use crate::app::sending::echo::Check;
use crate::app::work::live::Place;
use crate::app::{App, Effect};
use crate::keymap::Ctx;
use crate::keymap::hints::key_label;
use slakio_core::backend::{Changed, FailKind, Generation, Is, MessageAt, Original, Page, WriteOutcome};
use slakio_core::fault::Fault;
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::{ConversationId, Message, Ts, WorkspaceId};
use std::time::Instant;

impl App {
    /// Deletion `c.request` ended at `now`. `true` when the screen changed.
    pub(in crate::app) fn on_changed(&mut self, c: &Changed, now: Instant) -> bool {
        let Some(sent) = self.deleting.sent.remove(&c.request) else { return false };
        let k = key(&sent.at);
        match &c.outcome {
            WriteOutcome::Applied => {
                self.deleting.marks.remove(&k);
                // It may have got its first reply since it was asked about.
                if sent.at.thread().is_none_or(|root| root == sent.at.ts()) {
                    let id = self.read_original(&sent.at);
                    self.deleting.after.insert(id, sent);
                }
            }
            WriteOutcome::Refused { kind, detail } => {
                self.record_deletion(kind, detail);
                self.deleting.marks.remove(&k);
                self.warn(words::refused(kind, detail, c.why), now);
                match kind {
                    FailKind::Api { code } if code == words::NOT_FOUND => {
                        let state = State::Unsure(Check::Asked(self.read_original(&sent.at)));
                        self.deleting.marks.insert(k, Mark { at: sent.at, state, lost: false });
                    }
                    FailKind::ReadOnly if c.why.is_none() && crate::app::sending::unread(detail) => {
                        self.read_for_send(sent.at.seen());
                    }
                    FailKind::Auth if self.model.is_fresh(&k.0) => self.signed_out(k.0, now),
                    _ => {}
                }
            }
            WriteOutcome::Unknown { kind, detail } => {
                self.record_deletion(kind, detail);
                // Without a mark it was told gone meanwhile.
                let Some(m) = self.deleting.marks.get_mut(&k) else { return true };
                (m.state, m.lost) = (State::Unsure(Check::Due(now + crate::app::sending::RECHECK_AFTER)), true);
                self.warn(Msg::Label(Label::DeleteUnsure), now);
            }
        }
        true
    }

    /// A deletion's failure in the error log: its kind and Slack's code (or a transport word).
    fn record_deletion(&mut self, kind: &FailKind, detail: &str) {
        let fault = Fault::other(format!("{kind:?}: {}", crate::app::answers::log_safe(detail)));
        self.effects.push(Effect::Record { context: "delete", fault });
    }

    /// When the first read that tells about a deletion is due.
    pub(in crate::app) fn deletion_due(&self) -> Option<Instant> {
        let due = self.deleting.marks.values().filter_map(|m| match m.state {
            State::Unsure(Check::Due(at)) => Some(at),
            _ => None,
        });
        due.min()
    }

    /// Ask the reads that are due by `now`, each once. `true` when one was asked.
    pub(in crate::app) fn deletions_due(&mut self, now: Instant) -> bool {
        let due = |m: &Mark| matches!(m.state, State::Unsure(Check::Due(at)) if at <= now);
        let due: Vec<MessageAt> = self.deleting.marks.values().filter(|m| due(m)).map(|m| m.at.clone()).collect();
        for at in &due {
            let id = self.read_original(at);
            if let Some(m) = self.deleting.marks.get_mut(&key(at)) {
                m.state = State::Unsure(Check::Asked(id));
            }
        }
        !due.is_empty()
    }

    /// Read `id` of one message came back: for the question, or to settle a deletion. `true` when
    /// the screen changed.
    pub(in crate::app) fn on_original(&mut self, id: Generation, read: &Original, now: Instant) -> bool {
        if self.delete_question_read(id, read, now) {
            return true;
        }
        let after = self.deleting.after.remove(&id);
        let k = key(&read.at);
        let checked = self.deleting.marks.get(&k).is_some_and(|m| m.state == State::Unsure(Check::Asked(id)));
        if after.is_none() && !checked {
            return false;
        }
        let Is::Found(current) = &read.is else {
            // Told already, as a deletion made elsewhere is.
            return self.deletion_told(&k.0, &k.1, k.2, now);
        };
        if let Some(sent) = after {
            // One without replies leaves nothing: a list that still has it is only behind.
            if !sent.replies {
                return false;
            }
            // Slack said it was deleted, and it is there: back where it was, and nothing claimed.
            let (thread, broadcast) = (None, false);
            let at = Place { workspace: &k.0, conversation: &k.1, thread, broadcast };
            self.work.put_back(at, &current.message, &self.model);
        }
        self.deleting.marks.insert(k, Mark { at: read.at.clone(), state: State::Still, lost: true });
        self.warn(Msg::Label(Label::DeleteStill), now);
        true
    }

    /// Read `id` failed: when it was the question's or a deletion's, its workspace, and whether the
    /// screen changed. Nothing is read again by itself.
    pub(in crate::app) fn original_failed(
        &mut self,
        id: Generation,
        kind: &FailKind,
        now: Instant,
    ) -> Option<(WorkspaceId, bool)> {
        let asked = self.asked_delete().map(|a| a.at.seen().workspace().clone());
        if self.delete_question_failed(id, kind, now) {
            return asked.map(|ws| (ws, true));
        }
        if let Some(sent) = self.deleting.after.remove(&id) {
            return Some((sent.at.seen().workspace().clone(), false));
        }
        let m = self.deleting.marks.values_mut().find(|m| m.state == State::Unsure(Check::Asked(id)))?;
        m.state = State::Unsure(Check::Idle);
        let ws = m.at.seen().workspace().clone();
        let check = Action::Pane(PaneAction::CheckAgain);
        let keys = key_label(&self.keymap, check, Ctx::PaneNormal).unwrap_or_default();
        self.warn(Msg::DeleteUnchecked { keys }, now);
        Some((ws, true))
    }

    /// The message at `ts` of `conversation` in `ws` is gone, or only its placeholder is left: what
    /// was asked about it is settled. `true` when the screen changed.
    pub(in crate::app) fn deletion_told(
        &mut self,
        ws: &WorkspaceId,
        conversation: &ConversationId,
        ts: Ts,
        now: Instant,
    ) -> bool {
        let asked = self.asked_went(ws, conversation, ts, now);
        let Some(m) = self.deleting.marks.remove(&(ws.clone(), conversation.clone(), ts)) else { return asked };
        if m.lost && m.state != State::UnderWay {
            self.status.forget(now, words::of_deleting);
            self.info(Msg::Label(Label::DeleteDone), now);
        }
        true
    }

    /// A new copy `m` of a message of `conversation` in `ws` came live. `true` when the screen
    /// changed.
    pub(in crate::app) fn deletion_copy(
        &mut self,
        ws: &WorkspaceId,
        conversation: &ConversationId,
        m: &Message,
        now: Instant,
    ) -> bool {
        match slakio_core::change::Placed::placeholder(m) {
            true => self.deletion_told(ws, conversation, m.ts, now),
            false => self.asked_changed(ws, conversation, m),
        }
    }

    /// A page read now holds messages found still there after a deletion: it shows them as they
    /// are, with nothing more to say.
    pub(in crate::app) fn deletion_page(&mut self, page: &Page) {
        if self.deleting.marks.is_empty() {
            return;
        }
        let (ws, conversation) = (page.target.workspace(), page.target.conversation());
        for m in page.messages.iter().filter(|m| page.read_now(m.ts)) {
            let k = (ws.clone(), conversation.clone(), m.ts);
            if self.deleting.marks.get(&k).is_some_and(|m| m.state == State::Still) {
                self.deleting.marks.remove(&k);
            }
        }
    }

    /// Slack signed `ws` out: a question about a message of it says so, and a deletion on its way
    /// is no longer waited for on screen (its answer, should it come, still counts).
    pub(in crate::app) fn deletions_signed_out(&mut self, ws: &WorkspaceId, now: Instant) {
        self.asked_signed_out(ws, now);
        for m in self.deleting.marks.values_mut() {
            if m.at.seen().workspace() == ws && m.state == State::UnderWay {
                (m.state, m.lost) = (State::Unsure(Check::Idle), true);
            }
        }
    }
}
