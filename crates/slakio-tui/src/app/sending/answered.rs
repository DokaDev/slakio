//! How a message sent ends ([`Event::Posted`], never a failure: nothing sends it again), and what
//! settles it: Slack's own copy of it, read live or on a page asked after its answer came that a
//! timeline took ([`Echoes::settle`]).
//!
//! | Outcome | Echo | Says |
//! |---|---|---|
//! | applied, at a `ts` | sent | nothing (as Slack says nothing) |
//! | applied, no `ts` | sent, its place not known | nothing |
//! | refused | failed: nothing was sent, the text kept with it | why |
//! | unknown | not known: it may be in Slack, so it is never sent again by itself | not sure |
//!
//! A refusal for the sign-in signs the workspace out, as for any other request. One the backend
//! made itself because it has not read the place since it signed in reads it again, so that
//! sending it again goes. The error log gets the kind of failure and Slack's code, never the
//! text.
//!
//! [`Event::Posted`]: slakio_core::backend::Event::Posted
//! [`Echoes::settle`]: super::echo::Echoes::settle

use super::echo::{Check, EchoState};
use super::words;
use crate::app::{App, Effect};
use slakio_core::backend::{Command, FailKind, Generation, Page, Posted, WriteOutcome};
use slakio_core::fault::Fault;
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::{Message, Target};
use std::time::{Duration, Instant};

/// How long after an answer that leaves a message's place or arrival not known the read that
/// tells is due.
pub(in crate::app) const RECHECK_AFTER: Duration = Duration::from_secs(5);

impl App {
    /// The send `p.request` of a message ended at `now`. An answer to a send not the latest of
    /// its message, or of a message settled already, changes nothing. `true` when the screen
    /// changed.
    pub(in crate::app) fn on_posted(&mut self, p: &Posted, now: Instant) -> bool {
        let latest = self.sending.echoes.get(p.client).is_some_and(|e| e.request == p.request && e.target == p.target);
        if !latest {
            return false;
        }
        let (state, say) = match &p.outcome {
            WriteOutcome::Applied => match p.ts {
                Some(ts) => (EchoState::Sent { ts, answered: self.work.requests.last() }, None),
                None => (EchoState::SentUnplaced { check: Check::Due(now + RECHECK_AFTER) }, None),
            },
            WriteOutcome::Refused { kind, detail } => {
                self.record_post(kind, detail);
                if *kind == FailKind::ReadOnly && words::unread(detail) {
                    self.read_for_send(&p.target);
                }
                let also = self.sending.echoes.get(p.client).is_some_and(|e| e.also_channel);
                let why = words::refused_as_sent(kind, detail, self.prefs.writes_env.is_some(), also);
                (EchoState::Failed { why: why.clone() }, Some(why))
            }
            WriteOutcome::Unknown { kind, detail } => {
                self.record_post(kind, detail);
                (EchoState::Unknown { check: Check::Due(now + RECHECK_AFTER) }, Some(Msg::Label(Label::SendUnsure)))
            }
        };
        if let Some(e) = self.sending.echoes.get_mut(p.client) {
            (e.state, e.changed, e.ended) = (state, now, Some(now));
        }
        if let Some(why) = say {
            self.warn(why, now);
        }
        let ws = p.target.workspace();
        if matches!(&p.outcome, WriteOutcome::Refused { kind: FailKind::Auth, .. }) && self.model.is_fresh(ws) {
            self.signed_out(ws.clone(), now);
        }
        true
    }

    /// The backend refused a send to `target` before it left, as it has not read it since it
    /// signed in (a sign-in again reads again only some of what is open): one message of it is
    /// read again, in the background (a thread's own message for a reply), so that sending it
    /// again goes there. Nothing waits for that read, and nothing is sent by itself.
    pub(in crate::app) fn read_for_send(&mut self, target: &Target) {
        let at = match target {
            Target::Thread { thread, .. } => *thread,
            Target::Conversation { .. } => {
                let newest = self.work.timelines.get(target).and_then(|tl| tl.items.last()).map(|m| m.ts);
                newest.unwrap_or_else(|| self.now_ts())
            }
        };
        let command = Command::Reread { target: target.clone(), at };
        self.work.requests.ask(Some(target.workspace().clone()), command);
    }

    /// A send's failure in the error log: its kind and Slack's code (or a transport word).
    fn record_post(&mut self, kind: &FailKind, detail: &str) {
        let fault = Fault::other(format!("{kind:?}: {}", crate::app::answers::log_safe(detail)));
        self.effects.push(Effect::Record { context: "post", fault });
    }

    /// Page `id` was read and a timeline took it: the messages it holds read now (not served
    /// from a kept copy) settle the echoes of messages sent there. `true` when one did.
    pub(in crate::app) fn settle_page(&mut self, id: Generation, page: &Page) -> bool {
        let Some(me) = self.model.me(page.target.workspace()).cloned() else { return false };
        let read = page.messages.iter().filter(|m| page.read_now(m.ts));
        read.fold(false, |settled, m| self.sending.echoes.settle(&me, &page.target, m, Some(id)) | settled)
    }

    /// Message `m` came live in `at`: it settles the echo of the message sent there it is, if any.
    pub(in crate::app) fn settle_live(&mut self, at: &Target, m: &Message) -> bool {
        let Some(me) = self.model.me(at.workspace()).cloned() else { return false };
        self.sending.echoes.settle(&me, at, m, None)
    }
}
