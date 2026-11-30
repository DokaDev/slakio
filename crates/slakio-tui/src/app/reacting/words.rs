//! What the status line says of a reaction Slack did not apply: by why it was refused, never
//! with message text or anyone's name (an emoji name is sanitised, as Slack's codes are).

use slakio_core::backend::FailKind;
use slakio_core::emoji_name::EmojiName;
use slakio_core::i18n::{Label, Msg};
use slakio_core::sanitize::Remote;

/// How a refusal says reactions are switched off ([`FailKind::Offline`]'s detail).
const SWITCHED_OFF: &str = "reactions are switched off";
/// How a refusal says writes are locked for the run (`SLAKIO_WRITES=off`, or too many sent).
const LOCKED: &str = "writes are switched off for this run";
/// How a refusal says the run's ceiling of writes is reached.
const RUN_REACHED: &str = "the write cap of this run is reached";
/// The longest Slack code said.
const CODE_MAX: usize = 32;
/// How long a reaction Slack asked to slow down for waits, when it did not say.
const SLOW_DOWN: u64 = 30;

/// `name` as the status line shows it: `:name:`, sanitised.
pub(super) fn emoji(name: &EmojiName) -> String {
    format!(":{}:", Remote::new(name.as_str()).line().as_str())
}

/// Why reaction `name` was refused (`kind`, `detail` for how the run's switches say it), in
/// words; `env`: `SLAKIO_WRITES=off` switched writes off for the run.
pub(super) fn refused(kind: &FailKind, detail: &str, name: &EmojiName, env: bool) -> Msg {
    let label = match kind {
        FailKind::Offline if detail == SWITCHED_OFF => Label::ReactOffSetting,
        FailKind::Offline if detail == LOCKED && env => Label::ReactOffEnv,
        FailKind::Offline if detail == LOCKED => Label::ReactRunOff,
        FailKind::Offline => Label::ReactNetOff,
        FailKind::CapReached if detail == RUN_REACHED => Label::ReactRunOff,
        FailKind::CapReached | FailKind::RunLimit => Label::ReactCap,
        FailKind::RateLimited { retry_after } => {
            let secs = retry_after.map_or(SLOW_DOWN, |d| d.as_secs().max(1)).to_string();
            return Msg::ReactSlowDown { secs };
        }
        FailKind::ReadOnly => Label::ReactNotAllowed,
        FailKind::Api { code } => match code.as_str() {
            "too_many_reactions" | "too_many_emoji" => Label::ReactTooMany,
            "invalid_name" => return Msg::ReactInvalidName { emoji: emoji(name) },
            "is_archived" | "thread_locked" | "not_reactable" | "restricted_action" | "ekm_access_denied"
            | "not_in_channel" | "channel_not_found" => Label::ReactNotAllowed,
            "message_not_found" => Label::ReactGone,
            other => {
                let code = crate::text::clip(Remote::new(other).line().as_str(), CODE_MAX);
                return Msg::ReactRefused { code };
            }
        },
        other => super::super::failure_label(other),
    };
    Msg::Label(label)
}
