//! A deletion (`chat.delete`): its typed call ([`DeleteCall`]) and its one request
//! ([`prepare_delete`]): exactly `channel` and `ts`, never `as_user`.

use super::{At, Ids, Prepared, Wire};
use crate::error::SlackError;
use crate::method::WriteMethod;
use serde_json::Map;
use slakio_core::model::{ConversationId, Ts};

/// The one message to delete, by typed ids only. Its `Debug` print names the method and nothing
/// else.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct DeleteCall {
    channel: ConversationId,
    ts: Ts,
}

impl DeleteCall {
    /// Delete the message at `ts` in `channel` (a reply by its own `ts`, in the same channel).
    #[cfg_attr(not(test), expect(dead_code, reason = "nothing deletes yet: the look at the message comes first"))]
    pub(crate) fn new(channel: &ConversationId, ts: Ts) -> Self {
        Self { channel: channel.clone(), ts }
    }

    pub(crate) fn channel(&self) -> &ConversationId {
        &self.channel
    }

    pub(crate) fn ts(&self) -> Ts {
        self.ts
    }
}

impl std::fmt::Debug for DeleteCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeleteCall").field("method", &WriteMethod::ChatDelete.name()).finish_non_exhaustive()
    }
}

/// Build deletion `call`: on the workspace's own API host only, and only once signed in to a team.
pub(crate) fn prepare_delete(call: &DeleteCall, at: &At<'_>, ids: &mut dyn Ids) -> Result<Prepared, SlackError> {
    let ts = call.ts.to_string();
    let form = [("channel", call.channel.as_str()), ("ts", ts.as_str())];
    Prepared::new(Wire::Write(WriteMethod::ChatDelete), &form, &Map::new(), at, ids)
}
