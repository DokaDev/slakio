//! Sending what the composer holds, from the `Enter` that sends it to Slack's answer. The text
//! belongs to the composer it was written in: `Enter` sends it where that composer's divider
//! says, never where the selection is. Before anything leaves, in this order (each stop keeps the
//! text in the composer and says why):
//!
//! 1. the composer may be written in ([`App::can_compose`]);
//! 2. a message may be sent now ([`App::messages_allowed`]), and the workspace is still signed
//!    in (these and the first are checked again right before it goes: [`App::may_send`]);
//! 3. there is something to send, and it is short enough: at most [`MESSAGE_MAX`] characters
//!    once escaped, since one message sent stays one message (Slack's own limit is ten times
//!    that); a longer one is said to be over by how much past [`MESSAGE_MAX`];
//! 4. the questions it calls for are answered yes, one at a time ([`ask`]), in this order: the
//!    first message sent in a workspace asks once ([`crate::first_send`]; never in the demo); a
//!    message with a word that notifies everyone in the conversation (`@here`, `@channel`,
//!    `@everyone`: [`widest`] names the one that notifies the most) asks in every conversation,
//!    DMs too, and only its yes lets the words notify; text taken back from a message not known
//!    to have arrived (any of them, when several were; also once it turned out sent), or from
//!    one Slack did not show, asks whether to send it again, as Slack may have it, while the
//!    draft still sends as it did right after it took that text (a change makes it a message of
//!    its own: [`super::drafts`]). `Esc` on any sends nothing, and the next `Enter` asks again.
//!
//! A thread's reply goes to its conversation too when its composer says so ("Also send to
//! #general", [`super::drafts::DraftStore::also_channel`]), as it said at the `Enter`.
//!
//! Then the composer is emptied (a held `Enter` finds nothing more to send, and the next reply
//! goes to the thread only) and the message is sent once, with an id of its own
//! ([`ClientMsgId`]); its [`echo`] follows it from then until its answer ([`answered`]) and
//! Slack's own copy of it settle it. Nothing sends it again without a gesture of the user's, and
//! a send's answer never reaches `r` or any backoff. Text that may not be in Slack counts as not
//! sent: quitting asks first.

pub mod actions;
mod answered;
mod ask;
pub mod echo;
mod recheck;
mod select;
mod words;

pub(in crate::app) use answered::RECHECK_AFTER;
pub(in crate::app) use words::unread;

use super::App;
use super::dialog::Question;
use echo::{Echo, EchoState};
use slakio_core::backend::{Command, Post};
use slakio_core::i18n::{Label, Msg, fmt_count};
use slakio_core::model::{ClientMsgId, Target, Ts};
use slakio_core::outgoing::{Broadcast, BroadcastWord, MESSAGE_MAX, OutgoingText, Typed, escaped_chars, widest};
use std::fmt;
use std::time::Instant;

/// The messages sent and not settled yet, and the one a question asks about.
#[derive(Debug, Default)]
pub struct Sending {
    pub(crate) echoes: echo::Echoes,
    /// The message a send question asks about, while one is asked.
    pub(crate) asking: Option<Ask>,
}

/// A message asked about before it is sent, and the questions still to ask about it, in order.
#[derive(Debug)]
pub struct Ask {
    pub pending: Pending,
    pub next: Vec<Question>,
}

/// A message on its way to being sent, as `Enter` left it.
pub struct Pending {
    /// Where it goes: the conversation or thread of the composer it was written in.
    pub target: Target,
    /// What the composer held at the `Enter`: sent only while the composer still holds it.
    pub typed: Typed,
    /// The broadcast word in it that notifies the most, if any.
    pub widest: Option<BroadcastWord>,
    /// The user confirmed that its broadcast words notify.
    pub confirmed: Broadcast,
    /// Sent again: the id of the message it is (the same text, from its echo).
    pub again: Option<ClientMsgId>,
    /// The composer's text came from a message not known to have arrived.
    pub from_unknown: bool,
    /// A thread's reply that goes to its conversation too.
    pub also_channel: bool,
}

impl fmt::Debug for Pending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending")
            .field("reply", &matches!(self.target, Target::Thread { .. }))
            .field("typed", &self.typed)
            .field("broadcast", &self.widest.is_some())
            .field("confirmed", &self.confirmed)
            .field("again", &self.again.is_some())
            .field("from_unknown", &self.from_unknown)
            .field("also_channel", &self.also_channel)
            .finish()
    }
}

impl App {
    /// Text the user wrote may not be in Slack: a draft, or a message sent that is on its way,
    /// not known to have arrived, not there, or refused.
    pub fn unsent(&self) -> bool {
        self.work.unsent() || self.sending.echoes.unsent()
    }

    /// `Enter` in the focused pane's composer: its text is sent to where the pane shows, once
    /// the checks pass and the questions it calls for are answered (see the module's doc).
    pub(in crate::app) fn send_composer(&mut self, now: Instant) {
        let Some(target) = self.work.focused().map(|p| p.target.clone()) else { return };
        if let Err(why) = self.may_send(&target) {
            return self.warn(why, now);
        }
        let typed = self.work.drafts.typed(&target);
        let chars = escaped_chars(&typed);
        if chars == 0 {
            return;
        }
        if let Some(over) = too_long(chars) {
            return self.warn(Msg::SendTooLong { over: fmt_count(over as u64) }, now);
        }
        let mut next = Vec::new();
        if !self.backend.is_some_and(|c| c.demo) && !self.first_send.accepted(target.workspace()) {
            next.push(Question::FirstSend);
        }
        // A word that notifies everyone (`@here`, `@channel`, `@everyone`) asks first, in every
        // conversation: without a yes it goes as the plain word.
        let widest = widest(&typed);
        if widest.is_some() {
            next.push(Question::Broadcast);
        }
        // The text of a message that may be in Slack already (one Slack did not show, or one
        // taken while not known that is anything but refused since: still not known, not there,
        // or sent; its row gone, it settled as sent), the draft that text now (as it was taken,
        // or changed back): asked again.
        let taken = self.work.drafts.taken(&target);
        let maybe =
            |c: &ClientMsgId| self.sending.echoes.get(*c).is_none_or(|e| !matches!(e.state, EchoState::Failed { .. }));
        let from_unknown = taken.absent || taken.unknown.iter().any(maybe);
        if from_unknown {
            next.push(Question::SendAgain);
        }
        // The rest of what was typed at a question just closed; one more question holds it itself.
        if next.is_empty() && self.send_rests(now) {
            return;
        }
        // To the conversation too, as the thread's composer says now: what the questions ask
        // about is what goes.
        let also_channel = self.work.drafts.also_channel(&target);
        let (confirmed, again) = (Broadcast::Plain, None);
        let pending = Pending { target, typed, widest, confirmed, again, from_unknown, also_channel };
        self.ask_next(Ask { pending, next }, now);
    }

    /// Send `pending` now: its text taken from the composer (a send again sends its echo's own,
    /// as it was typed), made into what goes on the wire (its broadcast words notify only with
    /// the yes asked for this send), and asked of the backend once with its id; its echo shows
    /// it on its way. Nothing is sent when a message may not be sent there now
    /// ([`App::may_send`]), when the composer no longer holds what was asked about, or when its
    /// id may be in Slack already (a second send of one on its way, sent or not known).
    fn post(&mut self, pending: Pending, now: Instant) {
        let Pending { target, typed, confirmed, again, also_channel, .. } = pending;
        // What a question waited for may have changed meanwhile: every check again, as at the
        // `Enter` (the text stays where it is, and why is said).
        if let Err(why) = self.may_send(&target) {
            return self.warn(why, now);
        }
        // The same words with someone else picked in them, or no one, are another message.
        if again.is_none() && self.work.drafts.typed(&target) != typed {
            return;
        }
        // A send again goes as its echo's text was typed (its echo gone, settled or dropped
        // since: nothing to send again).
        let typed = match again.map(|c| self.sending.echoes.get(c)) {
            Some(Some(e)) => e.typed.clone(),
            Some(None) => return,
            None => typed,
        };
        let Ok(text) = OutgoingText::from_typed(&typed, confirmed) else { return };
        let client = again.unwrap_or_else(ClientMsgId::random);
        if !self.sending.echoes.may_post(client) {
            return;
        }
        if again.is_none() {
            self.work.drafts.take(&target);
        }
        // A click ignored before is made up for, and that nothing was sent is no longer so.
        let stale = [Label::WritePastedClick, Label::SendTooSoon, Label::SendTypedOn, Label::SendEnterAgain];
        self.status.forget(now, |m| matches!(m, Msg::Label(l) if stale.contains(l)));
        self.mention_words_over(now);
        let (anchor, at) = (self.anchor(&target), self.now_ts());
        let post = Post { target: target.clone(), text: text.clone(), client, also_channel };
        let request = self.work.requests.ask(Some(target.workspace().clone()), Command::Post(Box::new(post)));
        // From the composer: the view back to the newest (a row sent again stays selected).
        if let Some(p) = self.work.focused_mut().filter(|p| p.target == target && again.is_none()) {
            p.echoed();
        }
        let state = EchoState::Sending;
        self.sending.echoes.put(Echo {
            client,
            target,
            typed,
            text,
            request,
            state,
            anchor,
            at,
            changed: now,
            ended: None,
            also_channel,
        });
    }

    /// The newest message's time held for `target`: in its own messages, else in any of its
    /// workspace's (those loaded, and the newest of each conversation the list knows), else none.
    fn anchor(&self, target: &Target) -> Option<Ts> {
        let newest = |items: &[super::pane::Shown]| items.iter().map(|m| m.ts).max();
        let own = self.work.timelines.get(target).and_then(|tl| newest(tl.items.as_slice()));
        own.or_else(|| {
            let ws = target.workspace();
            let held = (self.work.timelines.iter())
                .filter(|(t, _)| t.workspace() == ws)
                .filter_map(|(_, tl)| newest(tl.items.as_slice()));
            let listed = self.model.conversations().iter().filter(|c| &c.workspace == ws).filter_map(|c| c.latest);
            held.chain(listed).max()
        })
    }
}

/// How many characters a message `chars` long once escaped is over [`MESSAGE_MAX`], if it is.
/// Everything past it is refused (past Slack's own limit too), so it is the one counted against.
fn too_long(chars: usize) -> Option<usize> {
    Some(chars.saturating_sub(MESSAGE_MAX)).filter(|over| *over > 0)
}

#[cfg(test)]
mod tests;
