//! `:react <name>` and `:unreact <name>`: the user's reaction on the selected message added or
//! removed ([`App::react_typed`]); and the entries of the registry that send something to Slack,
//! each offered only while its kind of write may be sent ([`gate`]).

use super::{App, Row};
use crate::action::{Action, PaneAction, REGISTRY};
use slakio_core::i18n::Label;

/// The undo of the last reaction ([`App::undo_reaction`]).
pub(super) const UNDO: Action = Action::Pane(PaneAction::UndoReaction);

/// `:react <name>` (`true`) or `:unreact <name>` (`false`) typed, with a space after the command.
pub(super) fn of_line(line: &str) -> Option<bool> {
    let word = line.trim_start().split_once(char::is_whitespace)?.0;
    match word {
        "react" => Some(true),
        "unreact" => Some(false),
        _ => None,
    }
}

/// `line` sends a reaction when run: `:react` or `:unreact` with a space after it, or a command
/// of the undo typed whole.
pub(super) fn sends(line: &str) -> bool {
    of_line(line).is_some() || REGISTRY.iter().any(|s| s.action == UNDO && s.commands.contains(&line.trim()))
}

/// What follows `:react` or `:unreact` in `line`.
pub(super) fn name_of(line: &str) -> &str {
    line.trim_start().split_once(char::is_whitespace).map_or("", |(_, rest)| rest.trim())
}

/// The kind of write an action sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// A reaction: offered only while one may be sent.
    Reactions,
    /// A message: offered only while one may be sent.
    Messages,
}

/// The kind of write `action` sends to Slack, if it sends one (reply in thread sends nothing
/// itself, but is offered only where a reply could be sent).
pub fn gate(action: Action) -> Option<Gate> {
    match action {
        Action::Pane(
            PaneAction::React
            | PaneAction::Unreact
            | PaneAction::UndoReaction
            | PaneAction::EmojiPick
            | PaneAction::QuickReact(_),
        )
        | Action::EmojiPick(_) => Some(Gate::Reactions),
        Action::Pane(PaneAction::SendAgain | PaneAction::ReplyInThread) => Some(Gate::Messages),
        _ => None,
    }
}

impl App {
    /// The palette's row of `:react <name>` (`add`) or `:unreact <name>`.
    pub(super) fn react_row(&self, add: bool) -> Row {
        let name = name_of(self.cmdline.text());
        let shown =
            if name.is_empty() { self.i18n.label(Label::PaletteEmojiArg).to_string() } else { name.to_string() };
        let (command, label) =
            if add { ("react", Label::ActionPaneReact) } else { ("unreact", Label::ActionPaneUnreact) };
        Row { name: format!(":{command} {shown}"), label: self.i18n.label(label).to_string(), keys: String::new() }
    }
}
