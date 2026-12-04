//! The registry itself: every action with its id, label and command names, in the order the
//! docs and the key help list them.

use super::*;

const fn spec_of(action: Action, id: &'static str, label: Label, commands: &'static [&'static str]) -> ActionSpec {
    ActionSpec { action, id, label, commands }
}

const fn app(a: AppAction, id: &'static str, label: Label, commands: &'static [&'static str]) -> ActionSpec {
    spec_of(Action::App(a), id, label, commands)
}

const fn shell(a: ShellAction, id: &'static str, label: Label, commands: &'static [&'static str]) -> ActionSpec {
    spec_of(Action::Shell(a), id, label, commands)
}

const fn pane(a: PaneAction, id: &'static str, label: Label, commands: &'static [&'static str]) -> ActionSpec {
    spec_of(Action::Pane(a), id, label, commands)
}

const fn tab(a: TabAction, id: &'static str, label: Label, commands: &'static [&'static str]) -> ActionSpec {
    spec_of(Action::Tab(a), id, label, commands)
}

const fn composer(a: ComposerAction, id: &'static str, label: Label) -> ActionSpec {
    spec_of(Action::Composer(a), id, label, &[])
}

const fn help(a: HelpAction, id: &'static str, label: Label, commands: &'static [&'static str]) -> ActionSpec {
    spec_of(Action::Help(a), id, label, commands)
}

const fn dialog(a: DialogAction, id: &'static str, label: Label) -> ActionSpec {
    spec_of(Action::Dialog(a), id, label, &[])
}

const fn find(a: SearchAction, id: &'static str, label: Label) -> ActionSpec {
    spec_of(Action::Search(a), id, label, &[])
}

const fn pick(a: EmojiPickAction, id: &'static str, label: Label) -> ActionSpec {
    spec_of(Action::EmojiPick(a), id, label, &[])
}

/// Every action, in the order the docs and the key help list them.
pub const REGISTRY: &[ActionSpec] = &[
    app(AppAction::Quit, "app.quit", Label::ActionQuit, &["qa", "qall", "quitall"]),
    app(AppAction::Interrupt, "app.interrupt", Label::ActionInterrupt, &[]),
    app(AppAction::Palette, "palette.open", Label::ActionPalette, &[]),
    app(AppAction::ChooseWorkspace, "workspace.choose", Label::ActionWorkspaceChoose, &["workspace"]),
    app(AppAction::Retry, "app.retry", Label::ActionRetry, &["retry"]),
    help(HelpAction::Open, "help.open", Label::ActionHelpOpen, &["help"]),
    app(AppAction::ToggleAvatars, "avatars.toggle", Label::ActionAvatars, &["avatars"]),
    app(AppAction::ToggleImages, "images.toggle", Label::ActionImages, &["images"]),
    app(AppAction::ToggleIcons, "icons.toggle", Label::ActionIcons, &["icons"]),
    app(AppAction::ToggleDensity, "density.toggle", Label::ActionDensity, &["density"]),
    app(AppAction::ToggleNetwork, "net.toggle", Label::ActionNet, &["net"]),
    app(AppAction::SignInAgain, "signin.again", Label::ActionSigninAgain, &["login"]),
    app(AppAction::Search, "search.open", Label::ActionSearchOpen, &["search"]),
    app(AppAction::JumpDate, "jump.date", Label::ActionJumpDate, &["jump"]),
    app(AppAction::Settings, "settings.open", Label::ActionSettings, &["settings"]),
    spec_of(Action::CommandLine(CommandLineAction::Open), "cmdline.open", Label::ActionCmdlineOpen, &[]),
    spec_of(Action::CommandLine(CommandLineAction::Run), "cmdline.run", Label::ActionCmdlineRun, &[]),
    spec_of(Action::CommandLine(CommandLineAction::Cancel), "cmdline.cancel", Label::ActionCmdlineCancel, &[]),
    spec_of(Action::CommandLine(CommandLineAction::Next), "cmdline.next", Label::ActionCmdlineNext, &[]),
    spec_of(Action::CommandLine(CommandLineAction::Prev), "cmdline.prev", Label::ActionCmdlinePrev, &[]),
    shell(ShellAction::FocusNext, "focus.next", Label::ActionFocusNext, &[]),
    shell(ShellAction::FocusPrev, "focus.prev", Label::ActionFocusPrev, &[]),
    shell(ShellAction::FocusLeft, "focus.left", Label::ActionFocusLeft, &[]),
    shell(ShellAction::FocusDown, "focus.down", Label::ActionFocusDown, &[]),
    shell(ShellAction::FocusUp, "focus.up", Label::ActionFocusUp, &[]),
    shell(ShellAction::FocusRight, "focus.right", Label::ActionFocusRight, &[]),
    // `:rail` is the name it had before the top bar, which the view switcher replaced.
    shell(ShellAction::FocusNav, "nav.focus", Label::ActionNavFocus, &["nav", "rail"]),
    shell(ShellAction::NavNext, "nav.next", Label::ActionNavNext, &[]),
    shell(ShellAction::NavPrev, "nav.prev", Label::ActionNavPrev, &[]),
    shell(ShellAction::NavFirst, "nav.first", Label::ActionNavFirst, &[]),
    shell(ShellAction::NavLast, "nav.last", Label::ActionNavLast, &[]),
    shell(ShellAction::NavSelect, "nav.select", Label::ActionNavSelect, &[]),
    shell(ShellAction::NavLeave, "nav.leave", Label::ActionNavLeave, &[]),
    shell(ShellAction::SwitcherNext, "switcher.next", Label::ActionSwitcherNext, &[]),
    shell(ShellAction::SwitcherPrev, "switcher.prev", Label::ActionSwitcherPrev, &[]),
    shell(ShellAction::SwitcherChoose, "switcher.choose", Label::ActionSwitcherChoose, &[]),
    shell(ShellAction::SwitcherClose, "switcher.close", Label::ActionSwitcherClose, &[]),
    shell(ShellAction::ListNext, "list.next", Label::ActionListNext, &[]),
    shell(ShellAction::ListPrev, "list.prev", Label::ActionListPrev, &[]),
    shell(ShellAction::ListFirst, "list.first", Label::ActionListFirst, &[]),
    shell(ShellAction::ListLast, "list.last", Label::ActionListLast, &[]),
    shell(ShellAction::ListHalfDown, "list.half_down", Label::ActionListHalfDown, &[]),
    shell(ShellAction::ListHalfUp, "list.half_up", Label::ActionListHalfUp, &[]),
    shell(ShellAction::ListPageDown, "list.page_down", Label::ActionListPageDown, &[]),
    shell(ShellAction::ListPageUp, "list.page_up", Label::ActionListPageUp, &[]),
    shell(ShellAction::ListOpen, "list.open", Label::ActionListOpen, &[]),
    shell(ShellAction::ListPeek, "list.peek", Label::ActionListPeek, &[]),
    shell(ShellAction::ListLeft, "list.fold", Label::ActionListFold, &[]),
    shell(ShellAction::ListSectionPrev, "list.section_prev", Label::ActionListSectionPrev, &[]),
    shell(ShellAction::ListSectionNext, "list.section_next", Label::ActionListSectionNext, &[]),
    shell(ShellAction::ViewNext, "view.next", Label::ActionViewNext, &[]),
    shell(ShellAction::ViewPrev, "view.prev", Label::ActionViewPrev, &[]),
    shell(ShellAction::ToggleList, "list.toggle_panel", Label::ActionListTogglePanel, &["list"]),
    shell(ShellAction::ToggleNavRows, "nav.toggle_rows", Label::ActionNavRows, &["navrows"]),
    shell(ShellAction::Show(View::Home), "view.home", Label::ActionViewHome, &["home"]),
    shell(ShellAction::Show(View::Dms), "view.dms", Label::ActionViewDms, &["dms"]),
    shell(ShellAction::Show(View::Activity), "view.activity", Label::ActionViewActivity, &["activity"]),
    shell(ShellAction::Show(View::Files), "view.files", Label::ActionViewFiles, &["files"]),
    // `:later` is To-dos' name before Slack renamed it.
    shell(ShellAction::Show(View::Todos), "view.todos", Label::ActionViewTodos, &["todos", "later"]),
    shell(ShellAction::TodoToggle, "todo.toggle", Label::ActionTodoToggle, &[]),
    shell(ShellAction::TodoMove, "todo.move", Label::ActionTodoMove, &[]),
    shell(ShellAction::TodoClear, "todo.clear", Label::ActionTodoClear, &[]),
    shell(ShellAction::TodoFilter, "todo.filter", Label::ActionTodoFilter, &["filter"]),
    shell(ShellAction::TodoSort, "todo.sort", Label::ActionTodoSort, &["sort"]),
    shell(ShellAction::SortSection, "list.sort_section", Label::ActionSortSection, &["sort-section"]),
    pane(PaneAction::Next, "pane.next", Label::ActionPaneNext, &[]),
    pane(PaneAction::Prev, "pane.prev", Label::ActionPanePrev, &[]),
    pane(PaneAction::First, "pane.first", Label::ActionPaneFirst, &[]),
    pane(PaneAction::Last, "pane.last", Label::ActionPaneLast, &[]),
    pane(PaneAction::HalfDown, "pane.half_down", Label::ActionPaneHalfDown, &[]),
    pane(PaneAction::HalfUp, "pane.half_up", Label::ActionPaneHalfUp, &[]),
    pane(PaneAction::PageDown, "pane.page_down", Label::ActionPanePageDown, &[]),
    pane(PaneAction::PageUp, "pane.page_up", Label::ActionPanePageUp, &[]),
    pane(PaneAction::OpenThread, "pane.open_thread", Label::ActionPaneOpenThread, &[]),
    pane(PaneAction::ReplyInThread, "pane.reply_in_thread", Label::ActionPaneReplyInThread, &[]),
    pane(PaneAction::More, "pane.more", Label::ActionPaneMore, &[]),
    pane(PaneAction::Insert, "pane.insert", Label::ActionPaneInsert, &[]),
    pane(PaneAction::Visual, "pane.visual", Label::ActionPaneVisual, &[]),
    pane(PaneAction::Copy, "pane.copy", Label::ActionPaneCopy, &[]),
    pane(PaneAction::OpenLink, "pane.open_link", Label::ActionPaneOpenLink, &["open"]),
    pane(PaneAction::Files, "pane.files", Label::ActionPaneFiles, &["download"]),
    pane(PaneAction::FilesCancel, "pane.files_cancel", Label::ActionPaneFilesCancel, &[]),
    pane(PaneAction::Reactions, "pane.reactions", Label::ActionPaneReactions, &["reactions"]),
    pane(PaneAction::React, "pane.react", Label::ActionPaneReact, &["react"]),
    pane(PaneAction::Unreact, "pane.unreact", Label::ActionPaneUnreact, &["unreact"]),
    pane(PaneAction::UndoReaction, "pane.undo_reaction", Label::ActionPaneUndoReaction, &["undo"]),
    pane(PaneAction::EmojiPick, "pane.emoji_pick", Label::ActionPaneEmojiPick, &[]),
    pane(PaneAction::QuickReact(1), "pane.quick_react.1", Label::ActionPaneQuickReact1, &[]),
    pane(PaneAction::QuickReact(2), "pane.quick_react.2", Label::ActionPaneQuickReact2, &[]),
    pane(PaneAction::QuickReact(3), "pane.quick_react.3", Label::ActionPaneQuickReact3, &[]),
    pane(PaneAction::CopyLink, "pane.copy_link", Label::ActionPaneCopyLink, &[]),
    pane(PaneAction::MessageMenu, "pane.message_menu", Label::ActionPaneMessageMenu, &[]),
    pane(PaneAction::SendAgain, "pane.send_again", Label::ActionPaneSendAgain, &[]),
    pane(PaneAction::EditUnsent, "pane.edit_unsent", Label::ActionPaneEditUnsent, &[]),
    pane(PaneAction::DiscardUnsent, "pane.discard_unsent", Label::ActionPaneDiscardUnsent, &[]),
    pane(PaneAction::CheckAgain, "pane.check_again", Label::ActionPaneCheckAgain, &[]),
    pane(PaneAction::Escape, "pane.escape", Label::ActionPaneEscape, &[]),
    pane(PaneAction::Left, "pane.left", Label::ActionPaneLeft, &[]),
    pane(PaneAction::Right, "pane.right", Label::ActionPaneRight, &[]),
    pane(PaneAction::SplitRight, "pane.split_right", Label::ActionPaneSplitRight, &["vsplit", "vs"]),
    pane(PaneAction::SplitBelow, "pane.split_below", Label::ActionPaneSplitBelow, &["split", "sp"]),
    pane(PaneAction::OpenBeside, "pane.open_beside", Label::ActionPaneOpenBeside, &[]),
    pane(PaneAction::Zoom, "pane.zoom", Label::ActionPaneZoom, &["zoom"]),
    pane(PaneAction::Equalize, "pane.equalize", Label::ActionPaneEqualize, &["equalize", "equalise"]),
    pane(PaneAction::Wider, "pane.wider", Label::ActionPaneWider, &[]),
    pane(PaneAction::Narrower, "pane.narrower", Label::ActionPaneNarrower, &[]),
    pane(PaneAction::Taller, "pane.taller", Label::ActionPaneTaller, &[]),
    pane(PaneAction::Shorter, "pane.shorter", Label::ActionPaneShorter, &[]),
    // `:q` closes as in vim (the pane, then its tab), never the app: that is `:qa`.
    pane(PaneAction::Close, "pane.close", Label::ActionPaneClose, &["q", "quit", "close"]),
    pane(PaneAction::Back, "history.back", Label::ActionHistoryBack, &["back"]),
    pane(PaneAction::Forward, "history.forward", Label::ActionHistoryForward, &["forward"]),
    tab(TabAction::Open, "tab.open", Label::ActionTabOpen, &[]),
    tab(TabAction::Next, "tab.next", Label::ActionTabNext, &["tabnext", "tabn"]),
    tab(TabAction::Prev, "tab.prev", Label::ActionTabPrev, &["tabprevious", "tabp"]),
    tab(TabAction::Go(1), "tab.go.1", Label::ActionTabGo1, &[]),
    tab(TabAction::Go(2), "tab.go.2", Label::ActionTabGo2, &[]),
    tab(TabAction::Go(3), "tab.go.3", Label::ActionTabGo3, &[]),
    tab(TabAction::Go(4), "tab.go.4", Label::ActionTabGo4, &[]),
    tab(TabAction::Go(5), "tab.go.5", Label::ActionTabGo5, &[]),
    tab(TabAction::Go(6), "tab.go.6", Label::ActionTabGo6, &[]),
    tab(TabAction::Go(7), "tab.go.7", Label::ActionTabGo7, &[]),
    tab(TabAction::Go(8), "tab.go.8", Label::ActionTabGo8, &[]),
    tab(TabAction::Go(9), "tab.go.9", Label::ActionTabGo9, &[]),
    tab(TabAction::Close, "tab.close", Label::ActionTabClose, &["tabclose", "tabc"]),
    tab(TabAction::Reopen, "tab.reopen", Label::ActionTabReopen, &["reopen"]),
    tab(TabAction::Rename, "tab.rename", Label::ActionTabRename, &["rename"]),
    tab(TabAction::MoveLeft, "tab.move_left", Label::ActionTabMoveLeft, &[]),
    tab(TabAction::MoveRight, "tab.move_right", Label::ActionTabMoveRight, &[]),
    composer(ComposerAction::Send, "composer.send", Label::ActionComposerSend),
    composer(ComposerAction::Newline, "composer.newline", Label::ActionComposerNewline),
    composer(ComposerAction::Leave, "composer.leave", Label::ActionComposerLeave),
    composer(ComposerAction::DeleteWord, "composer.delete_word", Label::ActionComposerDeleteWord),
    composer(ComposerAction::DeleteLine, "composer.delete_line", Label::ActionComposerDeleteLine),
    composer(ComposerAction::DeleteToEnd, "composer.delete_to_end", Label::ActionComposerDeleteToEnd),
    composer(ComposerAction::AlsoChannel, "composer.also_channel", Label::ActionComposerAlsoChannel),
    help(HelpAction::Close, "help.close", Label::ActionHelpClose, &[]),
    help(HelpAction::Next, "help.next", Label::ActionHelpNext, &[]),
    help(HelpAction::Prev, "help.prev", Label::ActionHelpPrev, &[]),
    help(HelpAction::PageDown, "help.page_down", Label::ActionHelpPageDown, &[]),
    help(HelpAction::PageUp, "help.page_up", Label::ActionHelpPageUp, &[]),
    help(HelpAction::First, "help.first", Label::ActionHelpFirst, &[]),
    help(HelpAction::Last, "help.last", Label::ActionHelpLast, &[]),
    help(HelpAction::Run, "help.run", Label::ActionHelpRun, &[]),
    help(HelpAction::Expand, "help.expand", Label::ActionHelpExpand, &[]),
    help(HelpAction::Collapse, "help.collapse", Label::ActionHelpCollapse, &[]),
    help(HelpAction::Search, "help.search", Label::ActionHelpSearch, &[]),
    help(HelpAction::SearchDone, "help.search_done", Label::ActionHelpSearchDone, &[]),
    help(HelpAction::SearchCancel, "help.search_cancel", Label::ActionHelpSearchCancel, &[]),
    dialog(DialogAction::Yes, "dialog.yes", Label::ActionDialogYes),
    dialog(DialogAction::No, "dialog.no", Label::ActionDialogNo),
    dialog(DialogAction::Choose, "dialog.choose", Label::ActionDialogChoose),
    dialog(DialogAction::Toggle, "dialog.toggle", Label::ActionDialogToggle),
    spec_of(Action::SignIn(SignInAction::Down), "signin.down", Label::ActionSigninDown, &[]),
    spec_of(Action::SignIn(SignInAction::Up), "signin.up", Label::ActionSigninUp, &[]),
    spec_of(Action::SignIn(SignInAction::Pick), "signin.pick", Label::ActionSigninPick, &[]),
    spec_of(Action::SignIn(SignInAction::Mark), "signin.mark", Label::ActionSigninMark, &[]),
    spec_of(Action::SignIn(SignInAction::Paste), "signin.paste", Label::ActionSigninPaste, &[]),
    spec_of(Action::SignIn(SignInAction::Cancel), "signin.cancel", Label::ActionSigninCancel, &[]),
    spec_of(Action::Links(LinksAction::List), "links.list", Label::ActionLinksList, &[]),
    spec_of(Action::Links(LinksAction::Down), "links.down", Label::ActionLinksDown, &[]),
    spec_of(Action::Links(LinksAction::Up), "links.up", Label::ActionLinksUp, &[]),
    spec_of(Action::Links(LinksAction::Open), "links.open", Label::ActionLinksOpen, &[]),
    spec_of(Action::Links(LinksAction::Back), "links.back", Label::ActionLinksBack, &[]),
    spec_of(Action::Links(LinksAction::Cancel), "links.cancel", Label::ActionLinksCancel, &[]),
    find(SearchAction::Run, "search.run", Label::ActionSearchRun),
    find(SearchAction::Next, "search.next", Label::ActionSearchNext),
    find(SearchAction::Prev, "search.prev", Label::ActionSearchPrev),
    find(SearchAction::PageNext, "search.page_next", Label::ActionSearchPageNext),
    find(SearchAction::PagePrev, "search.page_prev", Label::ActionSearchPagePrev),
    find(SearchAction::ScopeNext, "search.scope_next", Label::ActionSearchScopeNext),
    find(SearchAction::ScopePrev, "search.scope_prev", Label::ActionSearchScopePrev),
    find(SearchAction::Clear, "search.clear", Label::ActionSearchClear),
    find(SearchAction::Close, "search.close", Label::ActionSearchClose),
    pick(EmojiPickAction::Pick, "emoji_pick.pick", Label::ActionEmojiPickPick),
    pick(EmojiPickAction::Next, "emoji_pick.next", Label::ActionEmojiPickNext),
    pick(EmojiPickAction::Prev, "emoji_pick.prev", Label::ActionEmojiPickPrev),
    pick(EmojiPickAction::Down, "emoji_pick.down", Label::ActionEmojiPickDown),
    pick(EmojiPickAction::Up, "emoji_pick.up", Label::ActionEmojiPickUp),
    pick(EmojiPickAction::Clear, "emoji_pick.clear", Label::ActionEmojiPickClear),
    pick(EmojiPickAction::Close, "emoji_pick.close", Label::ActionEmojiPickClose),
];
