//! A post's one way out ([`Client::post`]) and how it ended ([`PostOutcome`]). As for every
//! write, what happens before the send starts is a refusal and anything after it is unknown unless
//! Slack's answer says. A post is stricter than a reaction in one way: an `ok: false` code that is
//! not on Slack's documented list of refusals ([`REFUSED`]) is unknown, since a code Slack does not
//! document might follow a stored message, and a wrong "refused" invites a duplicate. Nothing here
//! ever sends a post again by itself.

use super::{Client, now_ms};
use crate::error::SlackError;
use crate::governor::PostPlace;
use crate::method::WriteMethod;
use crate::request::{At, Ids, Os, PostCall, prepare_post};
use crate::response::{NOT_JSON, Raw, api_error, retry_after};
use serde_json::Value;
use slakio_core::model::Ts;
use std::sync::PoisonError;

/// How a post ended. Its `Debug` print says whether the message was placed, never its `ts`.
#[derive(Clone, PartialEq, Eq)]
pub enum PostOutcome {
    /// Slack said `ok`: the message is at `ts`, or somewhere not known when the answer gave no
    /// usable `ts` or named another conversation.
    Applied { ts: Option<Ts> },
    /// Definite: nothing was posted. Refused before anything was sent, or answered with one of
    /// the documented refusals ([`REFUSED`]), an `Auth` code, or a rate limit (HTTP 429,
    /// `ratelimited`, `rate_limited`).
    Refused(SlackError),
    /// The bytes may have left and nothing says what became of them: the network switched off
    /// while sending, a timeout, a connection reset, an answer cut off or not Slack's JSON, a
    /// status other than 2xx and 429, or any `ok: false` code not documented as a refusal.
    Unknown(SlackError),
}

impl std::fmt::Debug for PostOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Applied { ts } => f.debug_struct("Applied").field("placed", &ts.is_some()).finish(),
            Self::Refused(e) => f.debug_tuple("Refused").field(e).finish(),
            Self::Unknown(e) => f.debug_tuple("Unknown").field(e).finish(),
        }
    }
}

/// The `ok: false` codes Slack documents for `chat.postMessage` that say nothing was posted.
/// (`msg_too_long` is no longer documented; its old meaning was "not posted".) Every other code
/// is [`PostOutcome::Unknown`], apart from the sign-in's codes and the rate limits.
pub const REFUSED: &[&str] = &[
    "access_denied",
    "app_access_restricted",
    "as_user_not_supported",
    "cannot_reply_to_message",
    "channel_not_found",
    "duplicate_channel_not_found",
    "ekm_access_denied",
    "invalid_arguments",
    "invalid_form_data",
    "is_archived",
    "message_limit_exceeded",
    "messages_tab_disabled",
    "missing_scope",
    "msg_too_long",
    "no_permission",
    "no_text",
    "not_allowed_token_type",
    "not_in_channel",
    "posting_to_channel_denied",
    "restricted_action",
    "restricted_action_non_threadable_channel",
    "restricted_action_read_only_channel",
    "restricted_action_thread_locked",
    "restricted_action_thread_only_channel",
    "slack_connect_canvas_sharing_blocked",
    "slack_connect_file_link_sharing_blocked",
    "slack_connect_lists_sharing_blocked",
    "team_access_not_granted",
];

impl Client {
    /// Post `call`, at most once and never again by itself: past the sign-in, the governor's write
    /// rails for a post to this team's conversation (its windows, and the spacing that may make it
    /// wait), and a last look after that wait: writes still open for posts, still signed in, the
    /// network on, and the same team. Only the answer's `ok`, `error`, `ts` and `channel` are read.
    /// A rate limit pauses every write; an answer of the `Auth` kind signs the client out.
    pub async fn post(&self, call: &PostCall) -> PostOutcome {
        if let Err(e) = self.still_signed_in() {
            return PostOutcome::Refused(e);
        }
        let Some(team) = self.team() else {
            return PostOutcome::Refused(SlackError::Offline { why: "a write needs a signed-in workspace" });
        };
        let place = PostPlace { team: &team, conversation: call.channel() };
        let _slot = match self.governor.admit_write(&self.lane, WriteMethod::ChatPostMessage, Some(place)).await {
            Ok(slot) => slot,
            Err(e) => return PostOutcome::Refused(e),
        };
        let prepared = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let (session, ids) = &mut *state;
            let ids: &mut dyn Ids = ids;
            let (credentials, endpoints) = (&self.credentials, &self.endpoints);
            let at = At { credentials, session, endpoints, now_ms: now_ms(), os: Os::current() };
            prepare_post(call, &at, ids)
        };
        let prepared = match prepared {
            Ok(p) => p,
            Err(e) => return PostOutcome::Refused(e),
        };
        // The last look, after the wait for the conversation's turn.
        if let Err(e) = self.governor.writes_open(WriteMethod::ChatPostMessage).and_then(|()| self.still_signed_in()) {
            return PostOutcome::Refused(e);
        }
        if !self.governor.is_on() {
            return PostOutcome::Refused(SlackError::Offline { why: "the network was switched off" });
        }
        if self.team().as_deref() != Some(team.as_str()) {
            return PostOutcome::Refused(SlackError::Offline { why: "the workspace changed before sending" });
        }
        let raw = tokio::select! {
            biased;
            () = self.governor.stopped() => {
                return PostOutcome::Unknown(SlackError::Offline { why: "the network was switched off while sending" });
            }
            raw = crate::http::send(&self.endpoints, &prepared) => raw,
        };
        let raw = match raw {
            Ok(raw) => raw,
            // The wire's own allowlist refuses before it connects: nothing left.
            Err(e @ SlackError::NotAllowed { .. }) => return PostOutcome::Refused(e),
            Err(e) => return PostOutcome::Unknown(e),
        };
        let outcome = outcome(&raw, call);
        match &outcome {
            PostOutcome::Refused(SlackError::RateLimited { retry_after }) => self.governor.pause_writes(*retry_after),
            PostOutcome::Refused(SlackError::Auth { .. }) => self.sign_out(),
            _ => {}
        }
        outcome
    }
}

/// What answer `raw` says of post `call`.
fn outcome(raw: &Raw, call: &PostCall) -> PostOutcome {
    let after = || retry_after(raw.retry_after.as_deref());
    if raw.status == 429 {
        return PostOutcome::Refused(SlackError::RateLimited { retry_after: after() });
    }
    if !(200..300).contains(&raw.status) {
        return PostOutcome::Unknown(SlackError::Network { detail: format!("HTTP {}", raw.status) });
    }
    let not_json = || PostOutcome::Unknown(SlackError::Network { detail: NOT_JSON.to_string() });
    let Ok(answer) = serde_json::from_slice::<Value>(&raw.body) else { return not_json() };
    match answer.get("ok").and_then(Value::as_bool) {
        Some(true) => {
            let ts = answer.get("ts").and_then(Value::as_str).and_then(crate::wire::ts).map(Ts);
            let here = answer.get("channel").and_then(Value::as_str) == Some(call.channel().as_str());
            PostOutcome::Applied { ts: ts.filter(|_| here) }
        }
        Some(false) => {
            let code = answer.get("error").and_then(Value::as_str).unwrap_or("no_error_code");
            match api_error(code.to_string()) {
                SlackError::RateLimited { .. } => {
                    PostOutcome::Refused(SlackError::RateLimited { retry_after: after() })
                }
                _ if code == "rate_limited" => PostOutcome::Refused(SlackError::RateLimited { retry_after: after() }),
                e @ SlackError::Auth { .. } => PostOutcome::Refused(e),
                e if REFUSED.contains(&code) => PostOutcome::Refused(e),
                e => PostOutcome::Unknown(e),
            }
        }
        None => not_json(),
    }
}

#[cfg(test)]
mod tests;
