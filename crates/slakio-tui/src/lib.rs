//! slakio terminal UI (Ratatui). The library holds all state and rendering so it can be tested
//! headless; the `slakio` binary (`main.rs`) only owns the terminal and the event loop.
//!
//! * [`app`]: application state: a thin router over sub-states that own their update.
//! * [`action`]: the action registry (ids, labels, `:` commands).
//! * [`keymap`]: key contexts, default bindings, key notation, `docs/keybindings.md`.
//! * [`screen`]: the geometry of the main screen, shared by drawing and the mouse.
//! * [`ui`]: drawing a frame.
//! * [`demo`]: the demo backend over the invented world (`slakio --demo`); [`exchange`]:
//!   requests and answers between the app and a backend; [`many`]: one backend of several
//!   workspaces, each with its own.
//! * [`theme`]: color and style tokens; [`avatar`]: a person's initials chip; [`images`]:
//!   picture previews and profile photos (the kitty graphics protocol).
//! * [`terminal`]: the terminal modes the binary sets and restores, and the cursor's shape.
//! * [`kitty`]: the kitty keyboard protocol flags.
//! * [`layout_file`]: the tabs and panes saved between runs.
//! * [`input`]: Hangul typed where a key command was meant; [`opener`]: links opened in the
//!   browser.
//! * [`mrkdwn`]: Slack's message markup read into styled pieces.
//! * [`text`]: display widths and wrapping; [`time`]: message dates and times.
//! * [`group_name`]: a group DM named by two of its people and how many more.
//! * [`first_send`]: whether the user said yes, per account in each workspace, to `Enter` sending
//!   to Slack.
//!
//! UI-independent logic lives in `slakio-core`.

pub mod action;
pub mod app;
pub mod avatar;
pub mod demo;
pub mod emoji;
pub mod emoji_use;
pub mod exchange;
pub mod first_send;
pub mod group_name;
pub mod images;
pub mod input;
pub mod keymap;
pub mod kitty;
pub mod layout_file;
pub mod many;
pub mod mrkdwn;
pub mod navbar;
pub mod opener;
pub mod permalink;
pub mod screen;
pub mod tabbar;
pub mod terminal;
pub mod text;
pub mod theme;
pub mod time;
pub mod ui;
pub mod when;
pub mod wide;

#[cfg(test)]
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
