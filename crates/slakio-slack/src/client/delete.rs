//! A deletion's one way out ([`Client::delete`]). As a post it is strict about what it takes for
//! an answer: a code Slack does not document as a refusal, or an `ok` that does not name the message
//! it was asked for, is unknown, and one read of the message tells.

use super::once::Stopped;
use super::{Client, WriteOutcome};
use crate::error::SlackError;
use crate::http::Ready;
use crate::method::WriteMethod;
use crate::request::{DeleteCall, prepare_delete};
use crate::response::{NOT_JSON, Raw, api_error, retry_after};
use serde_json::Value;

/// The `ok: false` codes Slack documents for `chat.delete` that say nothing was deleted. Every
/// other code is [`WriteOutcome::Unknown`], apart from the sign-in's codes and the rate limits.
const REFUSED: &[&str] = &[
    "access_denied",
    "accesslimited",
    "cant_delete_message",
    "channel_not_found",
    "deprecated_endpoint",
    "ekm_access_denied",
    "enterprise_is_restricted",
    "invalid_arg_name",
    "invalid_arguments",
    "invalid_array_arg",
    "invalid_channel_id",
    "invalid_charset",
    "invalid_form_data",
    "invalid_post_type",
    "message_not_found",
    "method_deprecated",
    "missing_argument",
    "missing_post_type",
    "missing_scope",
    "no_permission",
    "not_allowed_token_type",
    "org_login_required",
    "team_access_not_granted",
    "team_added_to_org",
    "two_factor_setup_required",
];

impl Client {
    /// Delete the message `call` names, at most once and never again by itself ([`Client::once`]).
    /// Slack deletes whatever the session may delete, for an admin anyone's message: whoever asks
    /// has looked at the message, and `last` says whether that look still holds just before the
    /// request leaves. Only the answer's `ok`, `error`, `channel` and `ts` are read.
    #[cfg_attr(not(test), expect(dead_code, reason = "nothing deletes yet: the look at the message comes first"))]
    pub(crate) async fn delete(&self, call: &DeleteCall, last: Ready<'_>) -> WriteOutcome {
        let sent = self.once(WriteMethod::ChatDelete, call.channel(), |at, ids| prepare_delete(call, at, ids), last);
        let outcome = match sent.await {
            Ok(raw) => outcome(&raw, call),
            Err(Stopped::Unsent(e)) => WriteOutcome::Refused(e),
            Err(Stopped::Lost(e)) => WriteOutcome::Unknown(e),
        };
        self.told_by_write(&outcome);
        outcome
    }
}

/// What answer `raw` says of deletion `call`.
fn outcome(raw: &Raw, call: &DeleteCall) -> WriteOutcome {
    let slow_down =
        || WriteOutcome::Refused(SlackError::RateLimited { retry_after: retry_after(raw.retry_after.as_deref()) });
    let unknown = |detail: &str| WriteOutcome::Unknown(SlackError::Network { detail: detail.to_string() });
    if raw.status == 429 {
        return slow_down();
    }
    if !(200..300).contains(&raw.status) {
        return unknown(&format!("HTTP {}", raw.status));
    }
    let Ok(answer) = serde_json::from_slice::<Value>(&raw.body) else { return unknown(NOT_JSON) };
    let text = |key: &str| answer.get(key).and_then(Value::as_str);
    match answer.get("ok").and_then(Value::as_bool) {
        Some(true) => {
            let here = text("channel") == Some(call.channel().as_str());
            if here && text("ts").and_then(crate::wire::ts) == Some(call.ts().0) {
                WriteOutcome::Applied
            } else {
                unknown("the answer names another message")
            }
        }
        Some(false) => {
            let code = text("error").unwrap_or("no_error_code");
            match api_error(code.to_string()) {
                SlackError::RateLimited { .. } => slow_down(),
                _ if code == "rate_limited" => slow_down(),
                e @ SlackError::Auth { .. } => WriteOutcome::Refused(e),
                e if REFUSED.contains(&code) => WriteOutcome::Refused(e),
                e => WriteOutcome::Unknown(e),
            }
        }
        None => unknown(NOT_JSON),
    }
}

#[cfg(test)]
mod tests;
