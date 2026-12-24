//! A reaction's one way out ([`Client::write`]), and how a write ended ([`WriteOutcome`]): whether
//! nothing was sent or the bytes may have left is told by the transport ([`Client::once`]), never
//! by whoever reads a bare error.

use super::Client;
use super::once::Stopped;
use crate::error::SlackError;
use crate::request::{WriteCall, prepare_write};
use crate::response::{NOT_JSON, Raw, api_error, retry_after};
use serde_json::Value;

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
    /// Send write `call`, at most once and never again by itself ([`Client::once`]). Everything
    /// before the send starts is [`WriteOutcome::Refused`]; anything after is
    /// [`WriteOutcome::Unknown`] unless Slack's answer says. Only the answer's `ok` and
    /// `error` are read.
    pub(crate) async fn write(&self, call: &WriteCall) -> WriteOutcome {
        let sent = self.once(call.method(), call.channel(), |at, ids| prepare_write(call, at, ids), &|| Ok(()));
        let outcome = match sent.await {
            Ok(raw) => outcome(&raw),
            Err(Stopped::Unsent(e)) => WriteOutcome::Refused(e),
            Err(Stopped::Lost(e)) => WriteOutcome::Unknown(e),
        };
        self.told_by_write(&outcome);
        outcome
    }

    /// What a write's `outcome` means for what comes after it: a rate limit pauses every write,
    /// an answer of the `Auth` kind signs the client out.
    pub(super) fn told_by_write(&self, outcome: &WriteOutcome) {
        match outcome {
            WriteOutcome::Refused(SlackError::RateLimited { retry_after }) => self.governor.pause_writes(*retry_after),
            WriteOutcome::Refused(SlackError::Auth { .. }) => self.sign_out(),
            _ => {}
        }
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
