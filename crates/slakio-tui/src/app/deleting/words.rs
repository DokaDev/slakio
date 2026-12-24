//! What the status line says of a message that was not deleted, by why. The look at the message
//! right before the deletion comes first, then the kind of failure; a Slack code is sanitised and
//! cut, as for a message sent.

use slakio_core::backend::{FailKind, NotChanged};
use slakio_core::i18n::{Label, Msg};
use slakio_core::sanitize::Remote;

/// How a refusal says sending messages, and so deleting them, is switched off.
const MESSAGES_OFF: &str = "sending messages is switched off";
/// How a refusal says every write is locked for the run.
const LOCKED: &str = "writes are switched off for this run";
/// How a refusal says the run's ceiling of deletions is reached.
const DELETIONS_REACHED: &str = "the deletion cap of this run is reached";
/// How a refusal says the run's ceiling of writes is reached.
const WRITES_REACHED: &str = "the write cap of this run is reached";
/// The longest Slack code said.
const CODE_MAX: usize = 32;
/// How long to wait where Slack asked to slow down and did not say.
const SLOW_DOWN: u64 = 30;

/// Slack's codes that say the message may not be deleted (there, or by this user).
const NOT_ALLOWED: &[&str] = &[
    "access_denied",
    "accesslimited",
    "cant_delete_message",
    "ekm_access_denied",
    "enterprise_is_restricted",
    "no_permission",
    "team_access_not_granted",
];

/// Slack's code that says the message is not there.
pub(super) const NOT_FOUND: &str = "message_not_found";

/// Why the look at the message right before the deletion refused it.
pub(super) fn not_changed(why: NotChanged) -> Label {
    match why {
        NotChanged::NotChecked => Label::DeleteNotChecked,
        NotChanged::Gone => Label::DeleteGone,
        NotChanged::NotYours => Label::DeleteNotYours,
        NotChanged::NotThisKind => Label::DeleteOtherKind,
        NotChanged::ChangedMeanwhile => Label::DeleteChanged,
    }
}

/// Why a message was not deleted: `why`, when the look at it refused it, else `kind` (`detail` for
/// how the run's switches say it).
pub(super) fn refused(kind: &FailKind, detail: &str, why: Option<NotChanged>) -> Msg {
    if let Some(why) = why {
        return Msg::Label(not_changed(why));
    }
    Msg::Label(match kind {
        FailKind::Offline if detail == MESSAGES_OFF => Label::DeleteOffSetting,
        FailKind::Offline if detail == LOCKED => Label::DeleteWritesOff,
        FailKind::Offline => Label::DeleteNetOff,
        FailKind::CapReached if detail == DELETIONS_REACHED => Label::DeleteRunOff,
        FailKind::CapReached if detail == WRITES_REACHED => Label::DeleteWritesOff,
        FailKind::CapReached | FailKind::RunLimit => Label::DeleteCap,
        FailKind::RateLimited { retry_after } => {
            let secs = retry_after.map_or(SLOW_DOWN, |d| d.as_secs().max(1)).to_string();
            return Msg::DeleteSlowDown { secs };
        }
        // Refused, so nothing left this machine: it could not reach Slack.
        FailKind::Network => Label::DeleteUnreached,
        FailKind::Busy => Label::DeleteBusy,
        FailKind::Auth => Label::DeleteSignedOut,
        // Refused by the backend itself: it has not read the place since it signed in.
        FailKind::ReadOnly if crate::app::sending::unread(detail) => Label::DeleteReadAgain,
        FailKind::ReadOnly => Label::DeleteNotAllowed,
        FailKind::Api { code } if code == NOT_FOUND => Label::DeleteGone,
        FailKind::Api { code } if code == "channel_not_found" => Label::DeleteNotIn,
        FailKind::Api { code } if NOT_ALLOWED.contains(&code.as_str()) => Label::DeleteNotAllowed,
        FailKind::Api { code } => {
            let code = crate::text::clip(Remote::new(code).line().as_str(), CODE_MAX);
            return Msg::DeleteRefused { code };
        }
        other => crate::app::failure_label(other),
    })
}

/// `msg` says how an attempt to delete ended, which the next one makes stale.
pub(super) fn of_deleting(msg: &Msg) -> bool {
    use Label::*;
    match msg {
        Msg::DeleteRefused { .. } | Msg::DeleteUnchecked { .. } | Msg::DeleteSlowDown { .. } => true,
        Msg::Label(l) => matches!(
            l,
            DeleteGone
                | DeleteChanged
                | DeleteNotChecked
                | DeleteNotAllowed
                | DeleteCap
                | DeleteUnreached
                | DeleteBusy
                | DeleteReadAgain
                | DeleteUnsure
                | DeleteStill
                | DeleteDone
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
