//! The read that settles a message sent whose end is not known, or whose place is not
//! ([`Command::Recheck`]): asked once, at least [`RECHECK_AFTER`] after the send ended, of its
//! conversation (or thread) from a minute before the newest message held when it was sent
//! (Slack's own time, never this machine's clock; with none held, from no time at all).
//!
//! | The read | Not known | Not placed |
//! |---|---|---|
//! | holds it (the user's own, with its id) | sent | sent, at its place |
//! | holds the user's own without an id, with its text | sent | sent, at its place |
//! | holds the user's own without an id, with another text (Slack may change a text) | not known | not placed |
//! | holds the user's own with another id, with its text (Slack may keep its own id) | not known | not placed |
//! | covers the time it was sent at, without it | not there | not placed |
//! | does not reach so far back, has no time to reach, or failed | not known | not placed |
//! | any, while the user's own id is not known | not known | not placed |
//!
//! Only the user's own messages from the read's start on count; anyone else's never does.
//!
//! Nothing is read again on its own after that, and nothing is ever sent again: the user may
//! ask for another read, or send it again once Slack shows it is not there.
//!
//! [`RECHECK_AFTER`]: super::answered::RECHECK_AFTER

use super::echo::{Check, Echo, EchoState};
use crate::app::App;
use slakio_core::backend::{Command, Generation, Rechecked};
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::{ClientMsgId, Message, Ts, UserId, WorkspaceId};
use std::time::Instant;

/// How far before the newest message held when a message was sent its read starts: a minute,
/// in a `Ts`'s microseconds.
const BEFORE: u64 = 60_000_000;

/// Where the read of message `e` starts: a minute before the newest message held when it was
/// sent; none when nothing was held.
fn oldest(e: &Echo) -> Option<Ts> {
    e.anchor.map(|a| Ts(a.0.saturating_sub(BEFORE)))
}

/// What read `r` shows of message `e`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    /// It, at this `ts`.
    At(Ts),
    /// Not it, but a message of the user's that could be it.
    Maybe,
    /// Nothing that is or could be it.
    No,
}

/// What read `r` shows of message `e`: the user's (`me`) own message with its id, or one of the
/// user's own without an id (from the read's start on) with its text sent, is it; one of the
/// user's own without an id and another text (Slack may have changed the text), or with another
/// id and the text sent, may be it.
fn seen(e: &Echo, me: &UserId, r: &Rechecked) -> Seen {
    let sent = e.sent();
    if let Some(m) = r.messages.iter().find(|m| sent.settled_by(me, &r.target, m)) {
        return Seen::At(m.ts);
    }
    // Without a time the read starts from, an older message of the user's could be taken for it.
    let Some(from) = oldest(e).filter(|_| r.target == e.target) else { return Seen::No };
    let same = |m: &&Message| m.text.unsanitized() == e.text.wire();
    let own = |m: &&Message| &m.user == me && m.ts >= from;
    if let Some(m) = r.messages.iter().filter(own).filter(|m| m.client_msg_id.is_none()).find(same) {
        return Seen::At(m.ts);
    }
    // One of the user's own without an id (Slack may change a text), or with another id and the
    // text sent (Slack may keep an id of its own): it may be it, so never "not there". Never
    // "it" either: another client of the user's may have sent the same text.
    let maybe = r.messages.iter().filter(own).any(|m| m.client_msg_id.is_none() || same(&m));
    if maybe { Seen::Maybe } else { Seen::No }
}

impl App {
    /// Ask the reads that are due by `now`: each once, from where its message's read starts.
    /// `true` when one was asked.
    pub(in crate::app) fn rechecks_due(&mut self, now: Instant) -> bool {
        let due: Vec<ClientMsgId> = (self.sending.echoes.iter())
            .filter(|e| matches!(e.state.check(), Some(Check::Due(at)) if at <= now))
            .map(|e| e.client)
            .collect();
        for &client in &due {
            let Some(e) = self.sending.echoes.get(client) else { continue };
            let (target, oldest) = (e.target.clone(), oldest(e));
            let ws = target.workspace().clone();
            let id = self.work.requests.ask(Some(ws), Command::Recheck { target, oldest });
            if let Some(e) = self.sending.echoes.get_mut(client) {
                e.state.set_check(Check::Asked(id));
            }
        }
        !due.is_empty()
    }

    /// The read `id` came back (`r`): its message is sent (and where), not there, or still not
    /// known. `true` when it was one.
    pub(in crate::app) fn on_rechecked(&mut self, id: Generation, r: &Rechecked, now: Instant) -> bool {
        let Some(e) = self.sending.echoes.asked(id) else { return false };
        // Without the user's id, any message read may be theirs: never "not there".
        let me = self.model.me(e.target.workspace());
        let seen = me.map_or(Seen::Maybe, |me| seen(e, me, r));
        let state = match (seen, &e.state) {
            (Seen::At(ts), _) => EchoState::Sent { ts, answered: self.work.requests.last() },
            // Never without a time the read could reach, nor while a message may be it.
            (Seen::No, EchoState::Unknown { .. }) if r.covers && oldest(e).is_some() => EchoState::Absent,
            (_, EchoState::Unknown { .. }) => EchoState::Unknown { check: Check::Idle },
            // Slack said it took it: never "not there".
            (_, _) => EchoState::SentUnplaced { check: Check::Idle },
        };
        let absent = state == EchoState::Absent;
        let client = e.client;
        if let Some(e) = self.sending.echoes.get_mut(client) {
            (e.state, e.changed) = (state, now);
        }
        if absent {
            self.warn(Msg::Label(Label::SendAbsent), now);
        }
        true
    }

    /// The read `id` failed: its message stays as it was known, nothing read again on its own.
    /// Its workspace, and whether the screen changed; `None` when it was not one.
    pub(in crate::app) fn recheck_failed(&mut self, id: Generation, now: Instant) -> Option<(WorkspaceId, bool)> {
        let client = self.sending.echoes.asked(id)?.client;
        let e = self.sending.echoes.get_mut(client)?;
        e.state.set_check(Check::Idle);
        e.changed = now;
        Some((e.target.workspace().clone(), true))
    }
}
