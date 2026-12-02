//! A write's one way out ([`Client::write`]), and how it ended ([`WriteOutcome`]): the line
//! between "nothing was sent" and "the bytes may have left" is drawn here, in the transport,
//! never by whoever reads a bare error.

use super::{Client, now_ms};
use crate::error::SlackError;
use crate::request::{At, Ids, Os, WriteCall, prepare_write};
use crate::response::{NOT_JSON, Raw, api_error, retry_after};
use serde_json::Value;
use std::sync::PoisonError;

/// How a write ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteOutcome {
    /// Slack said `ok`.
    Applied,
    /// Definite: nothing was applied. Refused before anything was sent (signed out, the
    /// network or writes off, a budget or pause, not signed in to a team, the allowlist), or
    /// answered `ok: false` (but for the codes that say nothing definite) or HTTP 429.
    Refused(SlackError),
    /// The bytes may have left and no answer says what became of them: the network switched off
    /// while sending, a timeout, a connection reset, an answer cut off, a status other than 2xx
    /// and 429, an answer that is not Slack's JSON, or an `ok: false` whose code says the server
    /// failed or gave up (`internal_error`, `fatal_error`, `request_timeout`,
    /// `service_unavailable`).
    Unknown(SlackError),
}

impl Client {
    /// Send write `call`, at most once and never again by itself: past the sign-in, the
    /// governor's write rails ([`crate::Governor::admit_write`]) and a last look at the write
    /// lock and pause, the sign-in and the switch just before it is sent. Everything before the send
    /// starts is [`WriteOutcome::Refused`]; anything after is [`WriteOutcome::Unknown`] unless
    /// Slack's answer says. Only the answer's `ok` and `error` are read. A 429 or `ratelimited` pauses
    /// every write; an answer of the `Auth` kind signs the client out, as for a read.
    pub(crate) async fn write(&self, call: &WriteCall) -> WriteOutcome {
        if let Err(e) = self.still_signed_in() {
            return WriteOutcome::Refused(e);
        }
        let _slot = match self.governor.admit_write(&self.lane, call.method(), None).await {
            Ok(slot) => slot,
            Err(e) => return WriteOutcome::Refused(e),
        };
        let prepared = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let (session, ids) = &mut *state;
            let ids: &mut dyn Ids = ids;
            let (credentials, endpoints) = (&self.credentials, &self.endpoints);
            let at = At { credentials, session, endpoints, now_ms: now_ms(), os: Os::current() };
            prepare_write(call, &at, ids)
        };
        let prepared = match prepared {
            Ok(p) => p,
            Err(e) => return WriteOutcome::Refused(e),
        };
        // The last look before the bytes may leave (another write may have locked or paused
        // writes, or signed the client out, while this one waited for its turn).
        if let Err(e) = self.governor.writes_open(call.method()).and_then(|()| self.still_signed_in()) {
            return WriteOutcome::Refused(e);
        }
        if !self.governor.is_on() {
            return WriteOutcome::Refused(SlackError::Offline { why: "the network was switched off" });
        }
        let raw = tokio::select! {
            biased;
            () = self.governor.stopped() => {
                return WriteOutcome::Unknown(SlackError::Offline { why: "the network was switched off while sending" });
            }
            raw = crate::http::send(&self.endpoints, &prepared) => raw,
        };
        let raw = match raw {
            Ok(raw) => raw,
            // The wire's own allowlist refuses before it connects: nothing left.
            Err(e @ SlackError::NotAllowed { .. }) => return WriteOutcome::Refused(e),
            Err(e) => return WriteOutcome::Unknown(e),
        };
        let outcome = outcome(&raw);
        match &outcome {
            WriteOutcome::Refused(SlackError::RateLimited { retry_after }) => self.governor.pause_writes(*retry_after),
            WriteOutcome::Refused(SlackError::Auth { .. }) => self.sign_out(),
            _ => {}
        }
        outcome
    }
}

/// The `ok: false` codes that do not say nothing was applied: Slack documents `internal_error`
/// and `fatal_error` as possibly done in part, and a timeout or an unavailable service says
/// nothing definite.
const UNKNOWN_CODES: [&str; 4] = ["internal_error", "fatal_error", "request_timeout", "service_unavailable"];

/// What answer `raw` says of a write: only its status, its `Retry-After` and its JSON's `ok`
/// and `error` are read.
fn outcome(raw: &Raw) -> WriteOutcome {
    let after = || retry_after(raw.retry_after.as_deref());
    if raw.status == 429 {
        return WriteOutcome::Refused(SlackError::RateLimited { retry_after: after() });
    }
    if !(200..300).contains(&raw.status) {
        return WriteOutcome::Unknown(SlackError::Network { detail: format!("HTTP {}", raw.status) });
    }
    let not_json = || WriteOutcome::Unknown(SlackError::Network { detail: NOT_JSON.to_string() });
    let Ok(answer) = serde_json::from_slice::<Value>(&raw.body) else { return not_json() };
    match answer.get("ok").and_then(Value::as_bool) {
        Some(true) => WriteOutcome::Applied,
        Some(false) => {
            let code = answer.get("error").and_then(Value::as_str).unwrap_or("no_error_code");
            match api_error(code.to_string()) {
                SlackError::RateLimited { .. } => {
                    WriteOutcome::Refused(SlackError::RateLimited { retry_after: after() })
                }
                e if UNKNOWN_CODES.contains(&code) => WriteOutcome::Unknown(e),
                e => WriteOutcome::Refused(e),
            }
        }
        None => not_json(),
    }
}

#[cfg(test)]
mod tests;
