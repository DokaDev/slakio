//! The read that settles a message sent whose end is not known, or whose place is not
//! ([`Command::Recheck`]): asked once, at least [`RECHECK_AFTER`] after the send ended, of its
//! conversation (or thread) from a minute before the newest message held when it was sent
//! (Slack's own time, never this machine's clock; with none held, from no time at all).
//!
//! | The read | Not known | Not placed |
//! |---|---|---|
//! | holds it (the user's own, with its id) | sent | sent, at its place |
//! | holds the user's own with its text, and no message has an id | sent | sent, at its place |
//! | covers the time it was sent at, without it | not there | not placed |
//! | does not reach so far back, has no time to reach, or failed | not known | not placed |
//!
//! Nothing is read again on its own after that, and nothing is ever sent again: the user may
//! ask for another read, or send it again once Slack shows it is not there.
//!
//! [`RECHECK_AFTER`]: super::answered::RECHECK_AFTER

use super::echo::{Check, Echo, EchoState};
use crate::app::App;
use slakio_core::backend::{Command, Generation, Rechecked};
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::{ClientMsgId, Ts, UserId, WorkspaceId};
use std::time::Instant;

/// How far before the newest message held when a message was sent its read starts: a minute,
/// in a `Ts`'s microseconds.
const BEFORE: u64 = 60_000_000;

/// Where the read of message `e` starts: a minute before the newest message held when it was
/// sent; none when nothing was held.
fn oldest(e: &Echo) -> Option<Ts> {
    e.anchor.map(|a| Ts(a.0.saturating_sub(BEFORE)))
}

/// The `ts` of message `e` in read `r`: the user's (`me`) own message with its id; or, only when
/// no message read has an id at all, the user's own with its text sent, from the read's start on.
fn found(e: &Echo, me: &UserId, r: &Rechecked) -> Option<Ts> {
    let sent = e.sent();
    if let Some(m) = r.messages.iter().find(|m| sent.settled_by(me, &r.target, m)) {
        return Some(m.ts);
    }
    if r.messages.iter().any(|m| m.client_msg_id.is_some()) || r.target != e.target {
        return None;
    }
    let from = oldest(e)?;
    let own = |m: &&slakio_core::model::Message| &m.user == me && m.text.unsanitized() == e.text.wire();
    r.messages.iter().filter(own).find(|m| m.ts >= from).map(|m| m.ts)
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
        let me = self.model.me(e.target.workspace()).cloned();
        let at = me.and_then(|me| found(e, &me, r));
        let state = match (at, &e.state) {
            (Some(ts), _) => EchoState::Sent { ts, answered: self.work.requests.last() },
            // Never without a time the read could reach.
            (None, EchoState::Unknown { .. }) if r.covers && oldest(e).is_some() => EchoState::Absent,
            (None, EchoState::Unknown { .. }) => EchoState::Unknown { check: Check::Idle },
            // Slack said it took it: never "not there".
            (None, _) => EchoState::SentUnplaced { check: Check::Idle },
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
