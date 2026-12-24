//! The one way any write leaves ([`Client::once`]): let through by the governor, looked at one last
//! time, sent at most once and never again by itself. The line between "nothing was sent" and "the
//! bytes may have left" is drawn here: at the first byte of the request, once connected.

use super::{Client, now_ms};
use crate::error::SlackError;
use crate::governor::PostPlace;
use crate::http::Ready;
use crate::method::WriteMethod;
use crate::request::{At, Ids, Os, Prepared};
use crate::response::Raw;
use slakio_core::model::ConversationId;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, Ordering};

/// Why a write has no answer.
pub(super) enum Stopped {
    /// Nothing of it was sent.
    Unsent(SlackError),
    /// Its bytes may have left.
    Lost(SlackError),
}

impl Client {
    /// Whether a write of `method` may go now: signed in to a workspace, writes open for it, the
    /// network on. The workspace signed in to.
    pub(crate) fn may_write(&self, method: WriteMethod) -> Result<String, SlackError> {
        self.still_signed_in()?;
        self.governor.writes_open(method)?;
        if !self.governor.is_on() {
            return Err(SlackError::Offline { why: "the network was switched off" });
        }
        self.team().ok_or(SlackError::Offline { why: "a write needs a signed-in workspace" })
    }

    /// Send the write `method` that `prepare` builds (to `conversation`): past the sign-in and the
    /// governor's write rails ([`crate::Governor::admit_write`]), where it may wait for its turn.
    /// Then it is looked at once more, before connecting and again once connected, just before its
    /// first byte: whether it may still go ([`Client::may_write`]), to the same workspace, and
    /// `last`. Slack's answer comes back as it came.
    pub(super) async fn once(
        &self,
        method: WriteMethod,
        conversation: &ConversationId,
        prepare: impl FnOnce(&At<'_>, &mut dyn Ids) -> Result<Prepared, SlackError>,
        last: Ready<'_>,
    ) -> Result<Raw, Stopped> {
        self.still_signed_in().map_err(Stopped::Unsent)?;
        let team =
            self.team().ok_or(Stopped::Unsent(SlackError::Offline { why: "a write needs a signed-in workspace" }))?;
        let place = PostPlace { team: &team, conversation };
        let _slot = self.governor.admit_write(&self.lane, method, Some(place)).await.map_err(Stopped::Unsent)?;
        let prepared = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let (session, ids) = &mut *state;
            let ids: &mut dyn Ids = ids;
            let (credentials, endpoints) = (&self.credentials, &self.endpoints);
            let at = At { credentials, session, endpoints, now_ms: now_ms(), os: Os::current() };
            prepare(&at, ids).map_err(Stopped::Unsent)?
        };
        // What may have changed while it waited: another write may have locked or paused writes,
        // or signed the client out.
        let look = || {
            if self.may_write(method)? != team {
                return Err(SlackError::Offline { why: "the workspace changed before sending" });
            }
            last()
        };
        look().map_err(Stopped::Unsent)?;
        let started = AtomicBool::new(false);
        let ready = || {
            look()?;
            started.store(true, Ordering::SeqCst);
            Ok(())
        };
        let raw = tokio::select! {
            biased;
            () = self.governor.stopped() => {
                Err(SlackError::Offline { why: "the network was switched off while sending" })
            }
            raw = crate::http::send_if(&self.endpoints, &prepared, &ready) => raw,
        };
        raw.map_err(|e| if started.load(Ordering::SeqCst) { Stopped::Lost(e) } else { Stopped::Unsent(e) })
    }
}
