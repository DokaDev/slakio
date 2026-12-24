//! Command line: `slakio [--demo] [--offline] [--config <path>]`, `slakio login`, `slakio
//! logout [<workspace> | --all]`, `--help`, `--version`.

use std::ffi::OsString;
use std::path::PathBuf;

pub(crate) const HELP: &str = "slakio - an unofficial terminal client for Slack (early development;
not affiliated with or endorsed by Slack). It sends messages, thread replies
and reactions only when you ask for them, as your own account.

usage: slakio [--demo] [--offline] [--config <path>]
       slakio login [--paste]   sign in to a workspace (from the Slack desktop app,
                                or a paste); the others stay signed in
       slakio logout [<workspace> | --all]
                                sign out of one workspace (its name, host or team
                                id; needed when several are signed in) or of all:
                                remove its credentials and its part of the cache

  --demo             try the interface with an invented workspace (nothing
                     connects anywhere)
  --offline          send nothing to Slack (as SLAKIO_NETWORK=off)
  --paste            sign in by pasting a browser request, skipping the
                     desktop-app import (slakio login --paste)
  --config <path>    config file (default: $XDG_CONFIG_HOME/slakio/config.toml,
                     else ~/.config/slakio/config.toml)
  -h, --help         show this help
  -V, --version      show the version

signing in: on macOS, `slakio login` first offers the workspaces the Slack
desktop app is signed in to; mark one or more with Space (Enter alone signs
in to the one under the cursor) and answer the \"Slack Safe Storage\"
keychain prompt with Allow (not Always Allow). If the app is not found (or
on Linux/Windows), or with `slakio login --paste`, sign in by pasting a
request instead: open your workspace in a browser, open the developer
tools (Network tab), reload, right-click any request to /api/ and choose
Copy > Copy as cURL, then run `slakio login --paste` and paste it (or
`pbpaste | slakio login`). The token and cookies go to the macOS Keychain.

messages: Enter in a composer sends what you wrote to Slack as your own
account, as the Slack web client would (Ctrl+J adds a new line; a paste never
sends: without bracketed paste only up to three characters and an Enter read
together count as typing). The first Enter asks once per account in each
workspace; @here, @channel or @everyone ask first; more than 4,000 characters
as sent (&, < and > count as more than one) are not sent.
`:set messages=off` (or messages = \"off\" in the config file) stops sending at
once, and deleting too. `m d` on a message of your own deletes it in Slack,
after a question; Slack cannot bring a deleted message back.

reactions: they are sent as your own account, as the Slack web client would.
Click a reaction chip to add yours (or remove it when it is yours);
`:react <name>` and `:unreact <name>` do the same on the selected message;
`u` undoes the last one while its notice shows, in the same pane.
`:set reactions=off` (or reactions = \"off\" in the config file) stops them at
once; a reaction already on its way to Slack cannot be called back.

environment:
  SLAKIO_SECRET_STORE=memory   keep credentials in memory only, never touch the OS
                               keychain (default: keychain)
  SLAKIO_NETWORK=off           never send anything to Slack (default: on, unless
                               the config file says network = \"off\")
  SLAKIO_WRITES=off            send nothing for the whole run: no message and no
                               reaction, whatever the messages and reactions
                               settings (default: on)
  SLAKIO_DEBUG_PICTURES=1      write picture diagnostics (stages and hosts only) to
                               pictures.log in the state folder
  SLAKIO_DEBUG_BLOCKS=1        count the rich text names slakio does not know in your
                               own messages (names and counts only) in blocks.log
                               in the state folder
  NO_COLOR=1                   draw without colours
";

const USAGE: &str =
    "usage: slakio [--demo] [--offline] [--config <path>] | slakio login | slakio logout [<workspace> | --all]";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Cli {
    Run {
        config: Option<PathBuf>,
        demo: bool,
        offline: bool,
    },
    /// Sign in (the app's sign-in screen, or a paste piped in).
    Login {
        config: Option<PathBuf>,
        offline: bool,
        /// Skip the desktop-app import and go straight to the paste flow (`--paste`).
        paste: bool,
    },
    /// Sign out of the workspace named, of all of them, or (`Which::Only`) of the one there is.
    Logout(Which),
    Help,
    Version,
}

/// Which workspaces `slakio logout` signs out of.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Which {
    /// The one signed in to (several: the user is asked to name one).
    Only,
    /// The one this names (name, host or team id).
    Named(String),
    All,
}

/// Parse the arguments (without the program name).
pub(crate) fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Cli, String> {
    use lexopt::prelude::*;
    let mut parser = lexopt::Parser::from_args(args);
    let mut config = None;
    let (mut demo, mut offline, mut paste, mut all) = (false, false, false, false);
    let mut command: Option<String> = None;
    let mut workspace: Option<String> = None;
    while let Some(arg) = parser.next().map_err(|e| format!("{e}\n{USAGE}"))? {
        match arg {
            Short('h') | Long("help") => return Ok(Cli::Help),
            Short('V') | Long("version") => return Ok(Cli::Version),
            Long("demo") => demo = true,
            Long("offline") => offline = true,
            Long("paste") => paste = true,
            Long("all") => all = true,
            Long("config") => config = Some(PathBuf::from(parser.value().map_err(|e| e.to_string())?)),
            Value(v) if command.is_none() && (v == "login" || v == "logout") => {
                command = v.into_string().ok();
            }
            Value(v) if command.as_deref() == Some("logout") && workspace.is_none() => {
                workspace = Some(v.into_string().map_err(|_| format!("a workspace name is text\n{USAGE}"))?);
            }
            other => return Err(format!("{}\n{USAGE}", other.unexpected())),
        }
    }
    match command.as_deref() {
        _ if paste && command.as_deref() != Some("login") => {
            Err(format!("--paste only signs in (slakio login)\n{USAGE}"))
        }
        _ if all && command.as_deref() != Some("logout") => {
            Err(format!("--all only signs out (slakio logout)\n{USAGE}"))
        }
        None => Ok(Cli::Run { config, demo, offline }),
        Some(_) if demo => Err(format!("--demo does not sign in or out\n{USAGE}")),
        Some("login") => Ok(Cli::Login { config, offline, paste }),
        _ if offline || config.is_some() => Err(format!("logout takes no options\n{USAGE}")),
        _ => match (workspace, all) {
            (Some(_), true) => Err(format!("name a workspace or --all, not both\n{USAGE}")),
            (Some(w), false) => Ok(Cli::Logout(Which::Named(w))),
            (None, true) => Ok(Cli::Logout(Which::All)),
            (None, false) => Ok(Cli::Logout(Which::Only)),
        },
    }
}

#[cfg(test)]
mod tests;
