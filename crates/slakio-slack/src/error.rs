//! Why a call failed, as the transport tells it apart, and how the UI hears of it
//! ([`SlackError::kind`]): the core's [`FailKind`], plus a detail for the error log that never
//! holds a token, a cookie or a message.

use slakio_core::backend::FailKind;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlackError {
    /// The method is not on the allowlist: refused before anything was sent.
    NotAllowed { method: String },
    /// Signed out, or the sign-in is no longer accepted (Slack's `code`).
    Auth { code: String },
    /// Slack asked to slow down (HTTP 429, or `ratelimited`), for `retry_after` when it said.
    RateLimited { retry_after: Option<Duration> },
    /// The request did not get a usable answer (connection, timeout, a non-2xx status, a body
    /// that is not Slack's JSON).
    Network { detail: String },
    /// Nothing was sent: the network is switched off, or the address is one this version never
    /// reaches.
    Offline { why: &'static str },
    /// Nothing reached the server: it could not be connected to, or TLS could not be set up,
    /// before any byte of the request was written.
    Unreached { why: &'static str },
    /// More calls wait for a free slot than the transport queues: nothing was sent.
    Busy,
    /// A newer page of the same target came first: this one was not sent, or its answer dropped.
    Superseded,
    /// The request cap is reached: nothing was sent.
    CapReached { why: &'static str },
    /// Slack answered `ok: false` with `code`.
    Api { code: String },
    /// A file is larger than the most a download takes.
    TooLarge,
    /// A file downloaded could not be saved (`detail`: the folder's error, no name in it).
    Unsaved { detail: String },
    /// The user stopped a download: nothing of it was kept.
    Cancelled,
    /// A download's bytes stopped coming for too long.
    Stalled,
}

impl SlackError {
    /// Nothing of the request left this machine (an error of sending it, before it was written):
    /// refused by the allowlist or the address rules, or the server could not be reached. A write
    /// that ends so was not sent, so it is refused, never unknown.
    pub(crate) fn sent_nothing(&self) -> bool {
        matches!(self, SlackError::NotAllowed { .. } | SlackError::Offline { .. } | SlackError::Unreached { .. })
    }

    /// The core's words for it.
    pub fn kind(&self) -> FailKind {
        match self {
            SlackError::NotAllowed { .. } => FailKind::ReadOnly,
            SlackError::Auth { .. } => FailKind::Auth,
            SlackError::RateLimited { retry_after } => FailKind::RateLimited { retry_after: *retry_after },
            SlackError::Network { .. } | SlackError::Unreached { .. } => FailKind::Network,
            SlackError::Offline { .. } => FailKind::Offline,
            SlackError::Busy | SlackError::Superseded => FailKind::Busy,
            SlackError::CapReached { why: crate::governor::CDN_RUN_REACHED } => FailKind::RunLimit,
            SlackError::CapReached { .. } => FailKind::CapReached,
            SlackError::Api { code } => FailKind::Api { code: code.clone() },
            SlackError::TooLarge => FailKind::TooLarge,
            SlackError::Unsaved { .. } => FailKind::Unsaved,
            SlackError::Cancelled => FailKind::Cancelled,
            SlackError::Stalled => FailKind::Stalled,
        }
    }

    /// One line for the error log: method names, Slack's error codes, statuses and fixed
    /// words only.
    pub fn detail(&self) -> String {
        match self {
            SlackError::NotAllowed { method } => format!("method not allowed: {method}"),
            SlackError::Auth { code } | SlackError::Api { code } => code.clone(),
            SlackError::RateLimited { retry_after: Some(d) } => format!("retry after {}s", d.as_secs()),
            SlackError::RateLimited { retry_after: None } => "rate limited".to_string(),
            SlackError::Network { detail } => detail.clone(),
            SlackError::Offline { why } | SlackError::CapReached { why } | SlackError::Unreached { why } => {
                (*why).to_string()
            }
            SlackError::Busy => "too many requests waiting".to_string(),
            SlackError::Superseded => "superseded by a newer request".to_string(),
            SlackError::TooLarge => "the file is larger than the download cap".to_string(),
            SlackError::Unsaved { detail } => format!("not saved: {detail}"),
            SlackError::Cancelled => "cancelled".to_string(),
            SlackError::Stalled => "the download stalled".to_string(),
        }
    }
}
