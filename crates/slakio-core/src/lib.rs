//! UI-free and network-free core of slakio: what the terminal UI and the adapters (Slack
//! client, authentication, local store) share.
//!
//! * [`model`] — the domain model: workspaces, people, sections, conversations, messages.
//! * [`backend`] — the command/event protocol between the UI and a backend.
//! * [`layout`] — the work area's panes as a tree, and where each one goes.
//! * [`paths`] — the config, data, state and cache directories; [`fsutil`] — atomic file writes.
//! * [`emoji_name`] — an emoji's name as a reaction carries it, checked and canonical.
//! * [`config`] — the config file; [`download`] — saving a downloaded file safely; [`images`] —
//!   where pictures come from and how large they may be; [`picture_cache`] — the pictures kept
//!   on disk between runs.
//! * [`secret`] — the secret store interface, its in-memory implementation and the
//!   `SLAKIO_SECRET_STORE` switch.
//! * [`sanitize`] — the terminal-escape sanitiser and the [`sanitize::Remote`] text type that
//!   makes it mandatory for anything remote.
//! * [`fault`] — failures as data (a kind the UI words, a detail for the error log); [`diag`] —
//!   the opt-in picture diagnostics (stages and hosts only).
//! * [`i18n`] — the embedded en/ko message catalogs.
//! * [`theme_file`] — theme files (`themes/<name>.toml`), read and checked strictly.
//!
//! This crate must never depend on a UI crate (ratatui/crossterm), a network or database crate,
//! or another slakio crate.

pub mod backend;
pub mod change;
pub mod config;
pub mod diag;
pub mod download;
pub mod emoji_name;
pub mod fault;
pub mod fsutil;
pub mod i18n;
pub mod images;
pub mod layout;
pub mod model;
pub mod outgoing;
pub mod paths;
pub mod picture_cache;
pub mod sanitize;
pub mod secret;
pub mod theme_file;

#[cfg(test)]
#[path = "../tests/support/scratch.rs"]
mod scratch;
