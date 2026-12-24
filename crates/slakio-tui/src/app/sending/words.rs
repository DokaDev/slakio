//! What the status line says of a message that was not sent, by why: never its text or anyone's
//! name (a Slack code is sanitised and cut, as for reactions).

use slakio_core::backend::{FailKind, UNREAD_CONVERSATION, UNREAD_THREAD};
use slakio_core::i18n::{Label, Msg};
use slakio_core::sanitize::Remote;

/// How a refusal says sending messages is switched off ([`FailKind::Offline`]'s detail).
const MESSAGES_OFF: &str = "sending messages is switched off";
/// How a refusal says writes are locked for the run (`SLAKIO_WRITES=off`, or too many sent).
const LOCKED: &str = "writes are switched off for this run";
/// How a refusal says the run's ceiling of messages is reached (they are locked from then).
const POSTS_REACHED: &str = "the message cap of this run is reached";
/// How a refusal says the run's ceiling of writes is reached.
const WRITES_REACHED: &str = "the write cap of this run is reached";
/// The longest Slack code said.
const CODE_MAX: usize = 32;
/// How long a message Slack asked to slow down for waits, when it did not say.
const SLOW_DOWN: u64 = 30;

/// Slack's codes that say the user is not in the conversation, or it is not there.
const NOT_IN: &[&str] = &["not_in_channel", "channel_not_found", "duplicate_channel_not_found"];

/// Slack's code that says the thread is locked: no reply may be posted in it (`thread_locked`
/// alone is no code Slack documents for a post: such a post is not known to be refused).
const THREAD_LOCKED: &str = "restricted_action_thread_locked";

/// Slack's codes that say posting is not allowed there (or not for this user).
const NOT_ALLOWED: &[&str] = &[
    "access_denied",
    "app_access_restricted",
    "cannot_reply_to_message",
    "ekm_access_denied",
    "messages_tab_disabled",
    "no_permission",
    "posting_to_channel_denied",
    "restricted_action",
    "restricted_action_non_threadable_channel",
    "restricted_action_read_only_channel",
    "restricted_action_thread_only_channel",
    "team_access_not_granted",
];

/// Why a message was not sent (`kind`, `detail` for how the run's switches say it), in words;
/// `env`: `SLAKIO_WRITES=off` switched writes off for the run.
pub(super) fn refused(kind: &FailKind, detail: &str, env: bool) -> Msg {
    let label = match kind {
        FailKind::Offline if detail == MESSAGES_OFF => Label::SendOffSetting,
        FailKind::Offline if detail == LOCKED && env => Label::SendOffEnv,
        FailKind::Offline if detail == LOCKED => Label::SendRunOff,
        FailKind::Offline => Label::SendNetOff,
        FailKind::CapReached if detail == POSTS_REACHED || detail == WRITES_REACHED => Label::SendRunOff,
        FailKind::CapReached | FailKind::RunLimit => Label::SendCap,
        FailKind::RateLimited { retry_after } => {
            let secs = retry_after.map_or(SLOW_DOWN, |d| d.as_secs().max(1)).to_string();
            return Msg::SendSlowDown { secs };
        }
        // Refused, so nothing left this machine: it could not reach Slack.
        FailKind::Network => Label::SendUnreached,
        // Refused by the backend itself: it has not read the place since it signed in.
        FailKind::ReadOnly if unread(detail) => Label::SendReadAgain,
        FailKind::ReadOnly => Label::SendNotAllowed,
        FailKind::Api { code } if NOT_IN.contains(&code.as_str()) => Label::SendNotIn,
        FailKind::Api { code } if code == "is_archived" => Label::SendArchived,
        FailKind::Api { code } if code == THREAD_LOCKED => Label::SendThreadLocked,
        FailKind::Api { code } if NOT_ALLOWED.contains(&code.as_str()) => Label::SendNotAllowed,
        FailKind::Api { code } => {
            let code = crate::text::clip(Remote::new(code).line().as_str(), CODE_MAX);
            return Msg::SendRefused { code };
        }
        other => crate::app::failure_label(other),
    };
    Msg::Label(label)
}

/// [`refused`] for a message sent with `also` (a thread reply sent to its conversation too):
/// where Slack does not allow posting, that may be the conversation's part only (a channel where
/// only some may post, whose threads anyone may reply in), so the words say to try without it.
pub(super) fn refused_as_sent(kind: &FailKind, detail: &str, env: bool, also: bool) -> Msg {
    match kind {
        FailKind::Api { code } if also && NOT_ALLOWED.contains(&code.as_str()) => Msg::Label(Label::SendNotAllowedAlso),
        _ => refused(kind, detail, env),
    }
}

/// A refusal's `detail` says the backend has not read the conversation, or the thread, since it
/// signed in (a sign-in again starts afresh): once read, the message may be sent there.
pub(in crate::app) fn unread(detail: &str) -> bool {
    detail == UNREAD_CONVERSATION || detail == UNREAD_THREAD
}

#[cfg(test)]
mod tests;
