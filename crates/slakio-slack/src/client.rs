//! One workspace's client: every call passes the allowlist, then the process's rails
//! ([`Governor`], through this workspace's own lane of it), then goes out in the web client's format and comes back decoded.
//! Once Slack no longer accepts the sign-in (any answer of the `Auth` kind), the client sends
//! nothing more: every later call and socket fails the same way without leaving the machine, so a
//! workspace signed out while running never retries in a loop.

use crate::error::SlackError;
use crate::governor::{Governor, Lane, Priority};
use crate::method::Method;
use crate::request::{Call, Endpoints, Ids, Os, RandomIds, Session, opening, prepare};
use crate::response::decode;
use serde::de::DeserializeOwned;
use slakio_core::secret::Credentials;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

mod delete;
mod once;
mod post;
mod write;
pub use post::{PostOutcome, REFUSED};
pub use write::WriteOutcome;

#[derive(Debug)]
pub struct Client {
    credentials: Credentials,
    endpoints: Endpoints,
    governor: Arc<Governor>,
    /// This workspace's share of the governor's slots.
    lane: Arc<Lane>,
    state: Mutex<(Session, RandomIds)>,
    /// Slack no longer accepts the sign-in: nothing more is sent.
    signed_out: AtomicBool,
    /// Told when [`Client::signed_out`] becomes true.
    told: tokio::sync::Notify,
    /// The picture diagnostics (off unless asked for, [`slakio_core::diag`]).
    diag: slakio_core::diag::Diag,
    /// The look at the names in the user's own messages (off unless asked for).
    block_names: crate::BlockNames,
}

impl Client {
    pub fn new(credentials: Credentials, endpoints: Endpoints, governor: Arc<Governor>) -> Self {
        let lane = Arc::new(governor.lane());
        Self::with_lane(credentials, endpoints, governor, lane)
    }

    /// [`Client::new`] for workspace `team`, on its lane ([`Governor::lane_of`]): a client signed
    /// in again shares the one before's, while that one lasts.
    pub fn of_team(credentials: Credentials, endpoints: Endpoints, governor: Arc<Governor>, team: &str) -> Self {
        let lane = governor.lane_of(team);
        Self::with_lane(credentials, endpoints, governor, lane)
    }

    fn with_lane(credentials: Credentials, endpoints: Endpoints, governor: Arc<Governor>, lane: Arc<Lane>) -> Self {
        let mut ids = RandomIds::default();
        let session = Session::new(&mut ids);
        let (signed_out, told) = (AtomicBool::new(false), tokio::sync::Notify::new());
        let diag = slakio_core::diag::Diag::default();
        let (state, block_names) = (Mutex::new((session, ids)), crate::BlockNames::default());
        Self { credentials, endpoints, governor, lane, state, signed_out, told, diag, block_names }
    }

    /// This client, writing the picture diagnostics to `diag` ([`slakio_core::diag`]).
    #[must_use]
    pub fn with_diag(mut self, diag: slakio_core::diag::Diag) -> Self {
        self.diag = diag;
        self
    }

    /// The picture diagnostics (off unless asked for).
    pub(crate) fn diag(&self) -> &slakio_core::diag::Diag {
        &self.diag
    }

    /// This client, looking at the names in the user's own messages for `names`.
    #[must_use]
    pub fn with_block_names(mut self, names: crate::BlockNames) -> Self {
        self.block_names = names;
        self
    }

    /// The look at the names in the user's own messages (off unless asked for).
    pub(crate) fn block_names(&self) -> &crate::BlockNames {
        &self.block_names
    }

    /// Signed in to `team`: later requests carry it.
    pub fn set_team(&self, team: &str) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).0.set_team(team);
    }

    /// The team signed in to, once signed in.
    pub(crate) fn team(&self) -> Option<String> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).0.team().map(str::to_string)
    }

    /// Call `call` and decode its answer as `T`. With the network off, or the cap reached,
    /// nothing is sent; switching the network off while it is in flight ends it.
    pub async fn call<T: DeserializeOwned>(&self, call: &Call, priority: Priority) -> Result<T, SlackError> {
        self.still_signed_in()?;
        let _slot = self.governor.admit_in(&self.lane, call.method, priority).await?;
        let (prepared, team) = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let (session, ids) = &mut *state;
            let ids: &mut dyn Ids = ids;
            crate::shape::sending(&self.diag, call.method, session.signed_in());
            let team = session.team().map(str::to_string);
            (prepare(call, &self.credentials, session, &self.endpoints, now_ms(), ids, Os::current())?, team)
        };
        // The switch is looked at first: once it is off, nothing more of the request is written.
        let raw = tokio::select! {
            biased;
            () = self.governor.stopped() => return Err(SlackError::Offline { why: "the network was switched off" }),
            raw = crate::http::send(&self.endpoints, &prepared) => raw?,
        };
        crate::shape::answered(&self.diag, call.method, &raw, team.as_deref());
        self.block_names.answered(call.method, &raw.body);
        let answer = decode(&raw);
        match &answer {
            Err(SlackError::RateLimited { retry_after }) => self.governor.pause(call.method, *retry_after),
            // A read the workspace does without (the sidebar's sections): its refusal is a line of
            // the diagnostics (`sections failed signed-out`), never the end of the sign-in. Told
            // by the call's own flag, never by its method.
            Err(SlackError::Auth { .. }) if !call.no_sign_out => self.sign_out(),
            _ => {}
        }
        answer
    }

    /// Slack no longer accepts this sign-in: nothing more is sent, and whoever waits on
    /// [`Client::signed_out`] is told.
    pub(crate) fn sign_out(&self) {
        self.signed_out.store(true, Ordering::SeqCst);
        self.told.notify_waiters();
    }

    /// `Err` (nothing to send) once Slack no longer accepts this sign-in.
    fn still_signed_in(&self) -> Result<(), SlackError> {
        if self.signed_out.load(Ordering::SeqCst) {
            return Err(SlackError::Auth { code: "signed out earlier in this run".to_string() });
        }
        Ok(())
    }

    /// Ends once Slack no longer accepts this sign-in (at once when it already does not).
    pub(crate) async fn signed_out(&self) {
        loop {
            let told = self.told.notified();
            tokio::pin!(told);
            told.as_mut().enable();
            if self.signed_out.load(Ordering::SeqCst) {
                return;
            }
            told.await;
        }
    }

    /// Open the live updates' socket: past the kill switch and the cap (an opening counts as
    /// one request), to the realtime host only. Switching the network off while it opens ends it.
    pub(crate) async fn open_socket(&self) -> Result<crate::http::Upgraded, SlackError> {
        self.still_signed_in()?;
        self.governor.dial(&self.lane)?;
        let opening = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let (session, ids) = &mut *state;
            opening(&self.credentials, session, &self.endpoints, ids, Os::current())?
        };
        let socket = tokio::select! {
            biased;
            () = self.governor.stopped() => Err(SlackError::Offline { why: "the network was switched off" }),
            socket = crate::http::socket(&self.endpoints, &opening) => socket,
        };
        if let Err(SlackError::Auth { .. }) = &socket {
            self.sign_out();
        }
        socket
    }

    /// Ask the file host for `url` (an address on it, [`crate::download::address`]): past the
    /// kill switch and the cap (each ask counts as one request), with the session's cookie and
    /// never the token. Switching the network off while it is asked ends it.
    pub(crate) async fn fetch_file(&self, url: &str) -> Result<crate::http::Fetched, SlackError> {
        self.still_signed_in()?;
        self.governor.fetch()?;
        let headers = crate::download::headers(&self.credentials, Os::current());
        tokio::select! {
            biased;
            () = self.governor.stopped() => Err(SlackError::Offline { why: "the network was switched off" }),
            fetched = crate::http::fetch(&self.endpoints, url, &headers) => fetched,
        }
    }

    /// Ask for picture `url` (a file's smaller copy on the file host, with the session's cookie
    /// as for a file; or a profile photo on an avatar host, or an emoji on the emoji host, with
    /// no cookie and no token): past the kill switch, a pause of its host (it answered 429), and
    /// the budget its host keeps to. A copy counts as one background request of this workspace
    /// (one for the `list` in its part of the pictures' share); a photo or an emoji counts in the
    /// picture hosts' budget only ([`Governor::cdn`]), never against the API's.
    /// Switching the network off while it is asked ends it.
    pub(crate) async fn fetch_picture(
        &self,
        url: &str,
        source: &slakio_core::images::Source,
        list: bool,
    ) -> Result<crate::http::Fetched, SlackError> {
        self.still_signed_in()?;
        let host = slakio_core::images::host_of(url)
            .ok_or_else(|| SlackError::Api { code: "not_a_picture_address".to_string() })?;
        if let Some(left) = self.governor.host_paused(host) {
            return Err(SlackError::RateLimited { retry_after: Some(left) });
        }
        match source {
            slakio_core::images::Source::Thumb(_) => self.governor.list_picture_if(&self.lane, list)?,
            slakio_core::images::Source::Avatar(_) | slakio_core::images::Source::Emoji(_) => {
                self.governor.cdn(host, list)?;
            }
        }
        let headers = match source {
            slakio_core::images::Source::Thumb(_) => crate::picture::thumb_headers(&self.credentials, Os::current()),
            slakio_core::images::Source::Avatar(_) | slakio_core::images::Source::Emoji(_) => {
                crate::picture::avatar_headers(Os::current())
            }
        };
        tokio::select! {
            biased;
            () = self.governor.stopped() => Err(SlackError::Offline { why: "the network was switched off" }),
            fetched = crate::http::fetch(&self.endpoints, url, &headers) => fetched,
        }
    }

    /// The process's rails.
    pub(crate) fn governor(&self) -> &Governor {
        &self.governor
    }

    /// Call the method named `name` with form parameters `params`: a name that is not on the
    /// allowlist is refused before anything is counted or sent.
    pub async fn call_named(
        &self,
        name: &str,
        params: &[(&str, &str)],
        priority: Priority,
    ) -> Result<serde_json::Value, SlackError> {
        let method = Method::parse(name)?;
        self.call(&Call::form(method, params), priority).await
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}
