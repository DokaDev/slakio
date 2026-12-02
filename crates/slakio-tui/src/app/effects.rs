//! What only the binary can do, queued by the app and done by its loop.

use super::signin::Pasted;
use slakio_core::fault::Fault;

/// Something only the binary can do, done by its loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Put text on the system clipboard (OSC 52; the terminal does it, no clipboard library
    /// is touched).
    Copy(String),
    /// Save `key = value` in the config file (an answer the app asked for).
    Save { key: &'static str, value: String },
    /// Append `fault` to the error log, as having happened while `context`.
    Record { context: &'static str, fault: Fault },
    /// Sign in with a pasted request ([`super::signin`]).
    SignIn(Pasted),
    /// Sign in with the desktop workspaces of these team ids, picked in the picker, in its order
    /// ([`super::signin`]); the binary reads their credentials (the keychain may prompt) and
    /// checks them with Slack, one after the other.
    DesktopPick(Vec<String>),
    /// Switch the network off (`false`) or on again for the rest of the run (`:net`): the binary
    /// tells the app whether it is as asked ([`super::App::net_switched`]).
    Network(bool),
    /// Let reactions be sent (`true`) or refuse every one not yet on the wire (`false`): the
    /// `reactions` setting changed. `SLAKIO_WRITES=off` keeps them refused whatever this says.
    Reactions(bool),
    /// Let messages be sent (`true`) or refuse every one not yet on the wire (`false`): the
    /// `messages` setting changed. `SLAKIO_WRITES=off` keeps them refused whatever this says.
    Messages(bool),
    /// Offer signing in again while the app runs (`:login`): the desktop picker with the cursor
    /// on the workspace of this team id, when one is named, else the paste screen.
    SignInAgain(Option<String>),
    /// Open this web address in the browser (checked: `http` or `https`); nothing goes to Slack.
    OpenLink(String),
    /// Open this file, saved and of a kind a viewer shows, in the app the system uses for it
    /// (the user said yes).
    OpenFile(std::path::PathBuf),
    /// Decode this picture (or look for it in the cache on disk) off the loop's thread and
    /// hand the result back ([`crate::images::cached::run`], [`crate::images::Images::decoded`]).
    Decode(crate::images::Job),
}
