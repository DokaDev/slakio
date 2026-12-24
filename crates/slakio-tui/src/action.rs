//! The action registry: every action the user can take, once. The key map, the `:` command
//! line, the hint line, the key help and `docs/keybindings.md` all read it, so an action has one
//! id, one label and one set of command names everywhere.
//!
//! An [`Action`] is namespaced by the part of the state that owns it
//! (`Action::CommandLine(CommandLineAction::Run)`), so dispatching one is routing, never a
//! single match over every action of the app.

use crate::app::shell::View;
use slakio_core::i18n::Label;

/// Something the user asked for, routed to the sub-state that owns it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    App(AppAction),
    CommandLine(CommandLineAction),
    Shell(ShellAction),
    Pane(PaneAction),
    Tab(TabAction),
    Composer(ComposerAction),
    Help(HelpAction),
    Dialog(DialogAction),
    SignIn(SignInAction),
    Links(LinksAction),
    Search(SearchAction),
    EmojiPick(EmojiPickAction),
}

impl Action {
    /// The action asks the backend to change a saved item (a to-do): a backend that changes
    /// nothing offers none of them.
    pub fn changes(self) -> bool {
        matches!(self, Action::Shell(ShellAction::TodoToggle | ShellAction::TodoMove | ShellAction::TodoClear))
    }

    /// The action only moves: a cursor, the view with it, or the keyboard to another panel. It opens,
    /// folds, writes and closes nothing.
    pub fn moves(self) -> bool {
        use {PaneAction as P, ShellAction as S};
        match self {
            Action::Shell(a) => matches!(
                a,
                S::FocusLeft
                    | S::FocusRight
                    | S::FocusUp
                    | S::FocusDown
                    | S::FocusNext
                    | S::FocusPrev
                    | S::FocusNav
                    | S::NavNext
                    | S::NavPrev
                    | S::NavFirst
                    | S::NavLast
                    | S::ListNext
                    | S::ListPrev
                    | S::ListFirst
                    | S::ListLast
                    | S::ListHalfDown
                    | S::ListHalfUp
                    | S::ListPageDown
                    | S::ListPageUp
                    | S::ListSectionPrev
                    | S::ListSectionNext
            ),
            Action::Pane(a) => matches!(
                a,
                P::Next
                    | P::Prev
                    | P::First
                    | P::Last
                    | P::HalfDown
                    | P::HalfUp
                    | P::PageDown
                    | P::PageUp
                    | P::Left
                    | P::Right
            ),
            _ => false,
        }
    }

    /// The action writes a message to send: writing in a composer, or sending what it holds.
    /// Offered only where a message can be written.
    pub fn composes(self) -> bool {
        matches!(self, Action::Pane(PaneAction::Insert) | Action::Composer(ComposerAction::Send))
    }
}

/// Actions of the app as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppAction {
    /// Quit; asks first when a composer holds text not sent.
    Quit,
    /// `Ctrl+C`: cancel what is pending and say how to quit.
    Interrupt,
    /// The command palette (the `:` command line); closes it when it is open.
    Palette,
    /// Pick another workspace (the switcher under the list panel's workspace chip).
    ChooseWorkspace,
    /// Ask again for what could not be loaded, when the reason may pass (`:retry`).
    Retry,
    /// Picture people by their initials chip, or not (`:avatars`); saved in the config file.
    ToggleAvatars,
    /// Pictures drawn or not (`:images auto|on|off`; alone: off, or back to `auto`); saved in
    /// the config file.
    ToggleImages,
    /// Nerd Font icons, or text instead (`:icons`); saved in the config file.
    ToggleIcons,
    /// Messages comfortable or compact (`:density`); saved in the config file.
    ToggleDensity,
    /// The network switched off, or on again (`:net`); for this run only.
    ToggleNetwork,
    /// Sign in again while the app runs (`:login`): a workspace Slack signed out, or another.
    SignInAgain,
    /// Search the messages of the workspace the keyboard is in (`:search <words>`).
    Search,
    /// Read the focused conversation from a day (`:jump <date>`); alone, the command line ready
    /// for the day.
    JumpDate,
    /// The settings screen (`:settings`): every setting with its value, changed and saved there.
    Settings,
}

/// Actions of the `:` command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommandLineAction {
    Open,
    Run,
    Cancel,
    /// The next entry of the list under the input (round again past the last).
    Next,
    Prev,
}

/// Actions of the shell: focus between the panels, the view switcher, the list panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShellAction {
    FocusLeft,
    FocusRight,
    /// The pane above (below) the one with the keyboard; with none, says so.
    FocusUp,
    FocusDown,
    /// The next panel: the views, the list, main pane, thread panel, round again.
    FocusNext,
    FocusPrev,
    /// Go to the views' rows, on the view shown (showing the list panel); from them, back to
    /// the list.
    FocusNav,
    /// The next view's row; from the last, the list's first row.
    NavNext,
    NavPrev,
    NavFirst,
    NavLast,
    /// Show the view under the views' cursor in the list panel; on the folded row, unfold it.
    NavSelect,
    /// Back to the list panel, showing nothing new.
    NavLeave,
    /// The workspace switcher's next and previous workspace, switching to it, closing it.
    SwitcherNext,
    SwitcherPrev,
    SwitcherChoose,
    SwitcherClose,
    ListNext,
    ListPrev,
    ListFirst,
    ListLast,
    ListHalfDown,
    ListHalfUp,
    ListPageDown,
    ListPageUp,
    /// Open the conversation under the cursor and move there, or fold its section.
    ListOpen,
    /// Open the conversation under the cursor and stay in the list, or unfold its section.
    ListPeek,
    /// To the conversation's section header; fold the section; from a folded one, the views.
    ListLeft,
    ListSectionPrev,
    ListSectionNext,
    /// Show the next (previous) view in the list panel, round again.
    ViewNext,
    ViewPrev,
    /// Show or hide the list panel.
    ToggleList,
    /// Fold the views to one row, the view shown, or unfold them (`:navrows`); saved in the
    /// config file (`nav_rows`).
    ToggleNavRows,
    /// Show a view in the list panel.
    Show(View),
    /// The to-do under the cursor completed, or a completed one in progress again.
    TodoToggle,
    /// The saved item under the cursor out of To-dos into Saved, or back (in progress).
    TodoMove,
    /// The saved item under the cursor cleared (asks first).
    TodoClear,
    /// Filter To-dos by state or reminder (`:filter <value>`; alone, the values to pick).
    TodoFilter,
    /// Order To-dos (`:sort <value>`; alone, the orders to pick).
    TodoSort,
    /// The section under the list's cursor ordered by name, or the newest first, whichever it
    /// is not (`:sort-section`); kept with the layout.
    SortSection,
}

/// Actions of the work area's panes (Normal and VISUAL mode) and its history.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PaneAction {
    /// The next (newer) message; extends a VISUAL range.
    Next,
    Prev,
    /// The oldest message (loading the rest of the history).
    First,
    /// The newest message.
    Last,
    HalfDown,
    HalfUp,
    PageDown,
    PageUp,
    /// `Enter`: the selected message's thread in the thread panel; with none selected, write.
    OpenThread,
    /// The selected message's thread opened (or focused where it is open), its composer written
    /// in; nothing is sent.
    ReplyInThread,
    /// Show the selected long message whole, or fold it again (its "Show more" row).
    More,
    /// Start or end a VISUAL range of messages.
    Visual,
    /// Copy the selected messages (the VISUAL range, or the selected one).
    Copy,
    /// Open the selected message's (first) link in the browser.
    OpenLink,
    /// Download a file of the selected message (picked among several).
    Files,
    /// Stop the downloads on their way (`:download cancel`).
    FilesCancel,
    /// The selected message's reactions and who reacted, and its author's status, in a popup.
    Reactions,
    /// Add the user's reaction to the selected message (`:react <name>`), or remove it
    /// (`:unreact <name>`); `:react` alone opens the emoji picker, `:unreact` alone says how to
    /// name the emoji.
    React,
    Unreact,
    /// Undo the last reaction added or removed, while its notice shows in its pane.
    UndoReaction,
    /// Pick an emoji to react to the selected message with, or to take back (the emoji picker).
    EmojiPick,
    /// React to the selected message with the user's `n`-th quick reaction (1 to 3: the emoji
    /// they use most), or take theirs back.
    QuickReact(u8),
    /// Copy a link to the selected message, made from its workspace's address (no request).
    CopyLink,
    /// Every action on the selected message, as a menu.
    MessageMenu,
    /// The selected message sent from here that Slack refused, or does not show: send it again
    /// (the same message; asked first when Slack may have it after all).
    SendAgain,
    /// The selected message sent from here and not in Slack (or not known to be): its text back
    /// in the composer.
    EditUnsent,
    /// Delete the selected message in Slack, once asked; one sent from here and not in Slack is
    /// only dropped here.
    Delete,
    /// The selected message, sent from here or deleted, whose end (or place) is not known: read
    /// again whether Slack has it.
    CheckAgain,
    /// One step out: VISUAL, the selection, the thread panel, the main pane.
    Escape,
    /// Write in the pane's composer (Insert mode).
    Insert,
    /// Close the focused pane: the thread panel, else the conversation.
    Close,
    /// The pane to the left, by place (from the leftmost, the list).
    Left,
    /// The pane to the right, by place.
    Right,
    /// Split the pane: the selected message's thread (else what it shows) beside it, or under
    /// it; the thread panel splits off as a pane of its own. From the list (`Space w v`), what
    /// is under its cursor.
    SplitRight,
    SplitBelow,
    /// From the list: what is under its cursor, in a new pane beside the one it opens into.
    OpenBeside,
    /// The active pane takes the whole tab, or every pane shows again.
    Zoom,
    /// The panes of the tab shown share its room evenly.
    Equalize,
    /// The active pane wider, narrower, taller or shorter (its neighbour gives or takes).
    Wider,
    Narrower,
    Taller,
    Shorter,
    /// What the pane showed before (each pane has its own back/forward history).
    Back,
    Forward,
}

/// Actions on the tabs of the work area. The app never reorders tabs; only these moves do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TabAction {
    /// `t`: what is under the list's cursor, or the selected message's thread, in a new tab
    /// (focused instead when it is open already).
    Open,
    Next,
    Prev,
    /// Show tab `n` (1 to 9).
    Go(u8),
    /// Close the tab shown and its panes.
    Close,
    /// Open the tab closed last again, where it was.
    Reopen,
    /// Name the tab shown (`:rename <name>`; an empty name: named after what it shows).
    Rename,
    MoveLeft,
    MoveRight,
}

/// Actions of a composer in Insert mode. Other keys type text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ComposerAction {
    Send,
    Newline,
    /// Back to Normal mode; the text stays.
    Leave,
    DeleteWord,
    DeleteLine,
    DeleteToEnd,
    /// A thread's reply goes to its conversation too, or no longer (`Ctrl+T`): only in a thread
    /// pane, until the reply is sent.
    AlsoChannel,
}

/// Actions of the keyboard help.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HelpAction {
    /// Open the help for where the keyboard is (closes it when open).
    Open,
    Close,
    Next,
    Prev,
    PageDown,
    PageUp,
    First,
    Last,
    /// Run the action of the row, or open or close a section.
    Run,
    Expand,
    Collapse,
    /// Type to filter the rows.
    Search,
    SearchDone,
    SearchCancel,
}

/// Actions of a question with two answers (quit with text not sent? use icons?).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DialogAction {
    Yes,
    No,
    /// The answer that has the focus (`No` first).
    Choose,
    /// Move the focus to the other answer.
    Toggle,
}

/// Actions while a message's link is picked (`o` on one with several links that open). The
/// letters drawn on the links are not actions: each one is the link it is drawn on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LinksAction {
    /// Show the links as a list.
    List,
    /// The list's next link (with letters on the links: show the list).
    Down,
    /// The list's previous link (with letters on the links: show the list).
    Up,
    /// Open the link under the list's cursor.
    Open,
    /// Take the last letter typed back.
    Back,
    /// Stop picking.
    Cancel,
}

/// Actions of the search popup. Other keys type the words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SearchAction {
    /// Search the words typed now; when they are what is shown, open the result under the cursor.
    Run,
    Next,
    Prev,
    /// The next (previous) page of results.
    PageNext,
    PagePrev,
    /// Search the next (previous) workspace signed in to.
    ScopeNext,
    ScopePrev,
    /// Clear the words.
    Clear,
    Close,
}

/// Actions of the emoji picker. Other keys type what to search.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EmojiPickAction {
    /// React with the highlighted emoji, or take the user's own back; the picker closes.
    Pick,
    Next,
    Prev,
    /// The emoji on the row below (above).
    Down,
    Up,
    /// Clear what was typed.
    Clear,
    Close,
}

/// Actions of the sign-in screen's picker of the Slack desktop app's workspaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SignInAction {
    Down,
    Up,
    /// Sign in to the marked workspaces, else to the one under the cursor.
    Pick,
    /// Mark the workspace under the cursor (or unmark it) to sign in to several at once.
    Mark,
    /// Paste a browser request instead.
    Paste,
    /// Back to the app (the sign-in screen over it, `:login`), signed in as before.
    Cancel,
}

/// One registered action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionSpec {
    pub action: Action,
    /// Stable id: config files (`[keymap.<ctx>]`) and the docs name the action by it.
    pub id: &'static str,
    pub label: Label,
    /// Names that run it from the `:` command line (the first is the one the docs show).
    pub commands: &'static [&'static str],
}

/// The registry entry of `action` (every action has one; a test checks it).
pub fn spec(action: Action) -> &'static ActionSpec {
    REGISTRY.iter().find(|s| s.action == action).expect("every action is registered")
}

mod rank;
mod registry;
pub use rank::{by_command, rank, rank_spec, search, word_score};
pub use registry::REGISTRY;

#[cfg(test)]
mod tests;
