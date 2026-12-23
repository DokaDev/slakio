//! slakio's Slack transport, reads by construction and writes only by type:
//!
//! * [`method`] — the allowlist: the read-only methods that may be called, the two reaction
//!   writes ([`method::WriteMethod`]), and nothing else;
//! * [`request`] — requests in the official web client's format (headers, token in the body,
//!   the `_x_*` parameters in order);
//! * [`response`] and [`wire`] — Slack's answers, decoded tolerantly, and its errors as data
//!   ([`error::SlackError`], worded by the core's `FailKind`);
//! * [`governor`] — the process-wide rails: the kill switch, the request cap, at most eight
//!   requests in flight;
//! * `http` (crate-private) — the wire: TLS to the workspace's own Slack hosts only, or plain
//!   HTTP to a server on this machine (the tests' fake Slack);
//! * [`login`] — whether credentials sign in (one `client.userBoot`); `people` (crate-private) —
//!   the names of the people messages and DMs name, looked up in batches and kept;
//! * [`download`] — a file a message shares, from Slack's file host only, saved safely;
//!   [`picture`] — a picture's bytes (a file's smaller copy, a profile photo), not saved;
//! * [`search`] — a workspace's messages a query finds, a page at a time; [`activity`] — the
//!   user's Activity, a page at a time;
//! * [`client`] — one workspace's calls through all of the above; [`adapter`] — the backend
//!   behind the UI's handle; [`live`] — the workspace's live updates (a socket that only
//!   receives).
//!
//! **The only way out is [`Client`]** (and [`serve`], which uses it): a request is built from
//! an allowed [`Method`] and sent only after the governor lets it through. Building a request
//! by hand and sending it is not possible from outside the crate:
//!
//! ```compile_fail
//! // The wire is crate-private.
//! use slakio_slack::http::send;
//! ```
//!
//! ```compile_fail
//! // So is a prepared request and its builder.
//! use slakio_slack::request::{Prepared, prepare};
//! ```
//!
//! ```compile_fail
//! // A write is built from typed ids inside the crate only, and sent by the backend alone.
//! use slakio_slack::request::{WriteCall, prepare_write};
//! ```
//!
//! The crate depends on `slakio-core` only. The terminal UI never names it but in the binary's
//! wiring; the authentication crate never depends on it (the binary hands it the credentials).

pub mod activity;
pub mod adapter;
pub mod block_names;
pub mod blocks;
pub(crate) mod boot;
pub mod client;
pub(crate) mod dated;
pub mod download;
pub(crate) mod emoji;
pub mod error;
pub mod governor;
pub(crate) mod groups;
pub(crate) mod http;
pub mod live;
pub mod login;
pub(crate) mod messages;
pub mod method;
pub(crate) mod people;
pub mod picture;
pub mod request;
pub mod response;
pub mod search;
pub(crate) mod sections;
pub(crate) mod shape;
pub(crate) mod sidebar;
pub(crate) mod threads;
pub mod wire;

pub use adapter::{serve, serve_live, serve_with};
pub use block_names::BlockNames;
pub use client::Client;
pub use error::SlackError;
pub use governor::{Governor, Limits, Priority};
pub use live::Realtime;
pub use method::Method;

#[cfg(test)]
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
