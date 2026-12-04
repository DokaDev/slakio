# slakio key bindings

<!-- Generated from crates/slakio-tui/src/keymap.rs and the action registry. Do not edit;
     run `SLAKIO_BLESS=1 cargo test -p slakio-tui --test keybindings_doc` at the repository root. -->

The keys of *Always* work everywhere, also while typing. Other keys resolve in the current context first, then in its parents. A text input context (marked **[text]**) has no parent: every key it does not bind is typed. A modal context (marked **[modal]**) has no parent either: only its own keys work there. `?`, `F1` or `Space ?` show these keys in the app; after `Space` (or another first key of a sequence) a popup lists what may follow.

## Always (also while typing) (`global`)

| Keys | Action | Id |
|---|---|---|
| `Ctrl+Q` | Quit | `app.quit` |
| `F1` | Keyboard help | `help.open` |
| `Ctrl+P` | Command palette: every command, with its keys | `palette.open` |

## Everywhere (`root`)

| Keys | Action | Id |
|---|---|---|
| `:` | Open the command line | `cmdline.open` |
| `?` | Keyboard help | `help.open` |
| `Ctrl+C` | Cancel what is pending (Ctrl+Q quits) | `app.interrupt` |

## Sign-in: Slack desktop app workspaces (`signin`)

| Keys | Action | Id |
|---|---|---|
| `Enter` | Sign in to the marked workspaces, else to this one | `signin.pick` |
| `Space` | Mark this workspace to sign in to it too (again: unmark it) | `signin.mark` |
| `j` | Next workspace | `signin.down` |
| `Down` | Next workspace | `signin.down` |
| `k` | Previous workspace | `signin.up` |
| `Up` | Previous workspace | `signin.up` |
| `p` | Paste a browser request instead | `signin.paste` |
| `Esc` | Back to the app, signed in as before | `signin.cancel` |

## Main screen (`shell`)

| Keys | Action | Id |
|---|---|---|
| `Tab` | Next panel | `focus.next` |
| `F6` | Next panel | `focus.next` |
| `Shift+Tab` | Previous panel | `focus.prev` |
| `Shift+F6` | Previous panel | `focus.prev` |
| `Ctrl+R` | View switcher (in the list panel) | `nav.focus` |
| `Space r` | View switcher (in the list panel) | `nav.focus` |
| `Ctrl+H` | Pane to the left (or the list) | `focus.left` |
| `Ctrl+J` | Pane below | `focus.down` |
| `Ctrl+K` | Pane above | `focus.up` |
| `Ctrl+L` | Pane to the right | `focus.right` |
| `Space w h` | Pane to the left (or the list) | `focus.left` |
| `Space w j` | Pane below | `focus.down` |
| `Space w k` | Pane above | `focus.up` |
| `Space w l` | Pane to the right | `focus.right` |
| `Space w c` | Close the pane, then its tab | `pane.close` |
| `Space w v` | Split right (thread, else same) | `pane.split_right` |
| `Space w s` | Split below (thread, else same) | `pane.split_below` |
| `Space w z` | Zoom the pane, or show every pane again | `pane.zoom` |
| `Space w =` | Even room for the panes | `pane.equalize` |
| `Space w >` | Wider pane | `pane.wider` |
| `Space w <` | Narrower pane | `pane.narrower` |
| `Space w +` | Taller pane | `pane.taller` |
| `Space w -` | Shorter pane | `pane.shorter` |
| `Space h` | Show Home | `view.home` |
| `Space d` | Show DMs | `view.dms` |
| `Space a` | Show Activity | `view.activity` |
| `Space f` | Show Files | `view.files` |
| `Space o` | Show To-dos | `view.todos` |
| `Space l` | Show To-dos | `view.todos` |
| `Space e` | Show or hide the list panel | `list.toggle_panel` |
| `Space v` | Fold the view switcher to the view shown, or unfold it | `nav.toggle_rows` |
| `Space W` | Switch workspace | `workspace.choose` |
| `r` | Retry what could not be loaded | `app.retry` |
| `Ctrl+O` | Back to the conversation before | `history.back` |
| `Alt+Left` | Back to the conversation before | `history.back` |
| `Space [` | Back to the conversation before | `history.back` |
| `Ctrl+I` | Forward again | `history.forward` |
| `Alt+Right` | Forward again | `history.forward` |
| `Space ]` | Forward again | `history.forward` |
| `g t` | Next tab | `tab.next` |
| `g T` | Previous tab | `tab.prev` |
| `Ctrl+PageDown` | Next tab | `tab.next` |
| `Ctrl+PageUp` | Previous tab | `tab.prev` |
| `Space 1` | Tab 1 | `tab.go.1` |
| `Space 2` | Tab 2 | `tab.go.2` |
| `Space 3` | Tab 3 | `tab.go.3` |
| `Space 4` | Tab 4 | `tab.go.4` |
| `Space 5` | Tab 5 | `tab.go.5` |
| `Space 6` | Tab 6 | `tab.go.6` |
| `Space 7` | Tab 7 | `tab.go.7` |
| `Space 8` | Tab 8 | `tab.go.8` |
| `Space 9` | Tab 9 | `tab.go.9` |
| `Alt+1` | Tab 1 | `tab.go.1` |
| `Alt+2` | Tab 2 | `tab.go.2` |
| `Alt+3` | Tab 3 | `tab.go.3` |
| `Alt+4` | Tab 4 | `tab.go.4` |
| `Alt+5` | Tab 5 | `tab.go.5` |
| `Alt+6` | Tab 6 | `tab.go.6` |
| `Alt+7` | Tab 7 | `tab.go.7` |
| `Alt+8` | Tab 8 | `tab.go.8` |
| `Alt+9` | Tab 9 | `tab.go.9` |
| `Space t n` | Open in a new tab (a message: its thread) | `tab.open` |
| `Space t c` | Close the tab | `tab.close` |
| `Space t u` | Reopen the tab closed last | `tab.reopen` |
| `Space t r` | Rename the tab | `tab.rename` |
| `Space t h` | Move the tab left | `tab.move_left` |
| `Space t l` | Move the tab right | `tab.move_right` |
| `Space ?` | Keyboard help | `help.open` |
| `Space /` | Open the command line | `cmdline.open` |
| `/` | Search messages | `search.open` |
| `Space s` | Search messages | `search.open` |
| `Space j` | Read the conversation from a day | `jump.date` |
| `Space q` | Quit | `app.quit` |
| `Space ,` | Settings | `settings.open` |

## View switcher (`nav`)

| Keys | Action | Id |
|---|---|---|
| `j` | Next view on the view switcher (from the last, the list) | `nav.next` |
| `Down` | Next view on the view switcher (from the last, the list) | `nav.next` |
| `k` | Previous view on the view switcher | `nav.prev` |
| `Up` | Previous view on the view switcher | `nav.prev` |
| `g g` | First view on the view switcher | `nav.first` |
| `Home` | First view on the view switcher | `nav.first` |
| `G` | Last view on the view switcher | `nav.last` |
| `End` | Last view on the view switcher | `nav.last` |
| `Enter` | Show the view (the folded row: unfold it) | `nav.select` |
| `Esc` | Back to the list | `nav.leave` |

## List panel (`list`)

| Keys | Action | Id |
|---|---|---|
| `j` | Next row | `list.next` |
| `Down` | Next row | `list.next` |
| `k` | Previous row | `list.prev` |
| `Up` | Previous row | `list.prev` |
| `g g` | First row | `list.first` |
| `Home` | First row | `list.first` |
| `G` | Last row | `list.last` |
| `End` | Last row | `list.last` |
| `Ctrl+D` | Half a page down | `list.half_down` |
| `Ctrl+U` | Half a page up | `list.half_up` |
| `PageDown` | A page down | `list.page_down` |
| `PageUp` | A page up | `list.page_up` |
| `Enter` | Open the conversation, or fold the section | `list.open` |
| `l` | Open, staying in the list (or unfold) | `list.peek` |
| `Right` | Open, staying in the list (or unfold) | `list.peek` |
| `h` | To the section header, fold it, then the view switcher | `list.fold` |
| `Left` | To the section header, fold it, then the view switcher | `list.fold` |
| `{` | Previous section | `list.section_prev` |
| `}` | Next section | `list.section_next` |
| `[` | Show the previous view | `view.prev` |
| `]` | Show the next view | `view.next` |
| `t` | Open in a new tab (a message: its thread) | `tab.open` |
| `v` | Open beside (the one at the cursor) | `pane.open_beside` |
| `x` | Complete the to-do, or reopen it | `todo.toggle` |
| `m` | Move the item to Saved, or back to To-dos | `todo.move` |
| `d` | Clear the saved item (asks first) | `todo.clear` |
| `f` | Filter To-dos by state or reminder | `todo.filter` |
| `s` | Order To-dos | `todo.sort` |

## Work area (Normal mode) (`pane.normal`)

| Keys | Action | Id |
|---|---|---|
| `j` | Next message (extends a VISUAL range) | `pane.next` |
| `Down` | Next message (extends a VISUAL range) | `pane.next` |
| `k` | Previous message (extends a VISUAL range) | `pane.prev` |
| `Up` | Previous message (extends a VISUAL range) | `pane.prev` |
| `g g` | Oldest message loaded; each press loads one more page | `pane.first` |
| `Home` | Oldest message loaded; each press loads one more page | `pane.first` |
| `G` | Newest message | `pane.last` |
| `End` | Newest message | `pane.last` |
| `Ctrl+D` | Half a page of messages down | `pane.half_down` |
| `Ctrl+U` | Half a page of messages up | `pane.half_up` |
| `PageDown` | A page of messages down | `pane.page_down` |
| `PageUp` | A page of messages up | `pane.page_up` |
| `Enter` | Open the thread (with none selected: write) | `pane.open_thread` |
| `x` | Show all of a long message, or fold it again | `pane.more` |
| `i` | Write in the composer | `pane.insert` |
| `a` | Write in the composer | `pane.insert` |
| `y` | Copy the selected messages | `pane.copy` |
| `o` | Open a message's link (or :open &lt;url&gt;) | `pane.open_link` |
| `f` | Download a file shared in a message | `pane.files` |
| `F` | Stop the downloads on their way | `pane.files_cancel` |
| `w` | Show who reacted to a message | `pane.reactions` |
| `K` | Show who reacted to a message | `pane.reactions` |
| `u` | Undo last reaction | `pane.undo_reaction` |
| `e` | React to message… | `pane.emoji_pick` |
| `c` | Copy a link to the message | `pane.copy_link` |
| `m 1` | React with quick reaction 1 | `pane.quick_react.1` |
| `m 2` | React with quick reaction 2 | `pane.quick_react.2` |
| `m 3` | React with quick reaction 3 | `pane.quick_react.3` |
| `m e` | React to message… | `pane.emoji_pick` |
| `m Enter` | Open the thread (with none selected: write) | `pane.open_thread` |
| `m r` | Reply in thread | `pane.reply_in_thread` |
| `m c` | Copy a link to the message | `pane.copy_link` |
| `m y` | Copy the selected messages | `pane.copy` |
| `m w` | Show who reacted to a message | `pane.reactions` |
| `m o` | Open a message's link (or :open &lt;url&gt;) | `pane.open_link` |
| `m f` | Download a file shared in a message | `pane.files` |
| `m u` | Undo last reaction | `pane.undo_reaction` |
| `m m` | All actions on the message | `pane.message_menu` |
| `m s` | Send again | `pane.send_again` |
| `m i` | Edit | `pane.edit_unsent` |
| `m d` | Discard | `pane.discard_unsent` |
| `m l` | Check again | `pane.check_again` |
| `V` | Select a range of messages (VISUAL) | `pane.visual` |
| `t` | Open in a new tab (a message: its thread) | `tab.open` |
| `v` | Split right (thread, else same) | `pane.split_right` |
| `s` | Split below (thread, else same) | `pane.split_below` |
| `z` | Zoom the pane, or show every pane again | `pane.zoom` |
| `Esc` | One step out (VISUAL, selection, thread, list) | `pane.escape` |
| `h` | Pane to the left (or the list) | `pane.left` |
| `Left` | Pane to the left (or the list) | `pane.left` |
| `l` | Pane to the right | `pane.right` |
| `Right` | Pane to the right | `pane.right` |
| `Ctrl+W` | Close the pane, then its tab | `pane.close` |

## Command line (`cmdline`) **[text]**

| Keys | Action | Id |
|---|---|---|
| `Enter` | Run the typed command | `cmdline.run` |
| `Esc` | Close the command line | `cmdline.cancel` |
| `Ctrl+C` | Close the command line | `cmdline.cancel` |
| `Down` | Next entry of the command list | `cmdline.next` |
| `Tab` | Next entry of the command list | `cmdline.next` |
| `Ctrl+N` | Next entry of the command list | `cmdline.next` |
| `Up` | Previous entry of the command list | `cmdline.prev` |
| `Shift+Tab` | Previous entry of the command list | `cmdline.prev` |

## Composer (Insert mode) (`composer.insert`) **[text]**

| Keys | Action | Id |
|---|---|---|
| `Enter` | Send | `composer.send` |
| `Shift+Enter` | New line | `composer.newline` |
| `Ctrl+J` | New line | `composer.newline` |
| `Alt+Enter` | New line | `composer.newline` |
| `Esc` | Stop writing (Normal mode) | `composer.leave` |
| `Ctrl+C` | Stop writing (Normal mode) | `composer.leave` |
| `Ctrl+W` | Delete the word before the cursor | `composer.delete_word` |
| `Ctrl+U` | Delete to the start of the line | `composer.delete_line` |
| `Ctrl+K` | Delete to the end of the line | `composer.delete_to_end` |
| `Ctrl+T` | Also send a thread reply to its conversation (on or off) | `composer.also_channel` |

## Keyboard help (`help`) **[modal]**

| Keys | Action | Id |
|---|---|---|
| `j` | Next row | `help.next` |
| `Down` | Next row | `help.next` |
| `k` | Previous row | `help.prev` |
| `Up` | Previous row | `help.prev` |
| `PageDown` | A page down | `help.page_down` |
| `Ctrl+D` | A page down | `help.page_down` |
| `PageUp` | A page up | `help.page_up` |
| `Ctrl+U` | A page up | `help.page_up` |
| `g g` | First row | `help.first` |
| `Home` | First row | `help.first` |
| `G` | Last row | `help.last` |
| `End` | Last row | `help.last` |
| `Enter` | Run the key's action, or open the section | `help.run` |
| `l` | Open the section | `help.expand` |
| `Right` | Open the section | `help.expand` |
| `h` | Close the section | `help.collapse` |
| `Left` | Close the section | `help.collapse` |
| `/` | Search the keys | `help.search` |
| `Esc` | Close the help | `help.close` |
| `q` | Close the help | `help.close` |
| `?` | Close the help | `help.close` |
| `Ctrl+C` | Close the help | `help.close` |

## Keyboard help search (`help.filter`) **[text]**

| Keys | Action | Id |
|---|---|---|
| `Enter` | Stop typing the search | `help.search_done` |
| `Down` | Stop typing the search | `help.search_done` |
| `Esc` | Clear the search | `help.search_cancel` |
| `Ctrl+C` | Clear the search | `help.search_cancel` |

## Question (`dialog`) **[modal]**

| Keys | Action | Id |
|---|---|---|
| `y` | Yes | `dialog.yes` |
| `n` | No | `dialog.no` |
| `Esc` | No | `dialog.no` |
| `Ctrl+C` | No | `dialog.no` |
| `Enter` | The answer with the focus | `dialog.choose` |
| `Tab` | The other answer | `dialog.toggle` |
| `Left` | The other answer | `dialog.toggle` |
| `Right` | The other answer | `dialog.toggle` |
| `h` | The other answer | `dialog.toggle` |
| `l` | The other answer | `dialog.toggle` |

## Workspace switcher (`switcher`) **[modal]**

| Keys | Action | Id |
|---|---|---|
| `j` | Next workspace | `switcher.next` |
| `Down` | Next workspace | `switcher.next` |
| `k` | Previous workspace | `switcher.prev` |
| `Up` | Previous workspace | `switcher.prev` |
| `Enter` | Switch to the workspace | `switcher.choose` |
| `Esc` | Close the workspace switcher | `switcher.close` |
| `q` | Close the workspace switcher | `switcher.close` |
| `Ctrl+C` | Close the workspace switcher | `switcher.close` |

## Picking a link (o): the letters on a link open it (`links`) **[modal]**

| Keys | Action | Id |
|---|---|---|
| `o` | Show the links as a list | `links.list` |
| `j` | Next link (letters showing: list them) | `links.down` |
| `Down` | Next link (letters showing: list them) | `links.down` |
| `k` | Previous link (letters showing: list them) | `links.up` |
| `Up` | Previous link (letters showing: list them) | `links.up` |
| `Enter` | Open the link under the list's cursor | `links.open` |
| `Backspace` | Take the last letter typed back | `links.back` |
| `Esc` | Stop picking, open nothing | `links.cancel` |
| `Ctrl+C` | Stop picking, open nothing | `links.cancel` |

## Search popup (`search`) **[text]**

| Keys | Action | Id |
|---|---|---|
| `Enter` | Search the words, or open the result | `search.run` |
| `Down` | Next result | `search.next` |
| `Ctrl+N` | Next result | `search.next` |
| `Up` | Previous result | `search.prev` |
| `PageDown` | Next page of results | `search.page_next` |
| `PageUp` | Previous page of results | `search.page_prev` |
| `Tab` | Search the next workspace | `search.scope_next` |
| `Shift+Tab` | Search the previous workspace | `search.scope_prev` |
| `Ctrl+U` | Clear the words | `search.clear` |
| `Esc` | Close the search | `search.close` |
| `Ctrl+C` | Close the search | `search.close` |

## Emoji picker (`emoji_pick`) **[text]**

| Keys | Action | Id |
|---|---|---|
| `Enter` | React with the emoji, or take yours back | `emoji_pick.pick` |
| `Right` | Next emoji | `emoji_pick.next` |
| `Tab` | Next emoji | `emoji_pick.next` |
| `Ctrl+N` | Next emoji | `emoji_pick.next` |
| `Left` | Previous emoji | `emoji_pick.prev` |
| `Shift+Tab` | Previous emoji | `emoji_pick.prev` |
| `Down` | Emoji below | `emoji_pick.down` |
| `Up` | Emoji above | `emoji_pick.up` |
| `Ctrl+U` | Clear the search | `emoji_pick.clear` |
| `Esc` | Close the emoji picker | `emoji_pick.close` |
| `Ctrl+C` | Close the emoji picker | `emoji_pick.close` |

## Commands

Type `:` and the command, then `Enter`.

| Command | Also | Action |
|---|---|---|
| `:qa` | `:qall` `:quitall` | Quit |
| `:workspace` |  | Switch workspace |
| `:retry` |  | Retry what could not be loaded |
| `:help` |  | Keyboard help |
| `:avatars` |  | Show or hide avatars (initials or photos) |
| `:images` |  | Show or hide picture previews and profile photos |
| `:icons` |  | Show Nerd Font icons, or text instead |
| `:density` |  | Comfortable or compact messages |
| `:net` |  | Switch the network off, or on again |
| `:login` |  | Sign in again: a workspace Slack signed out, or another |
| `:search` |  | Search messages |
| `:jump` |  | Read the conversation from a day |
| `:settings` |  | Settings |
| `:nav` | `:rail` | View switcher (in the list panel) |
| `:list` |  | Show or hide the list panel |
| `:navrows` |  | Fold the view switcher to the view shown, or unfold it |
| `:home` |  | Show Home |
| `:dms` |  | Show DMs |
| `:activity` |  | Show Activity |
| `:files` |  | Show Files |
| `:todos` | `:later` | Show To-dos |
| `:filter` |  | Filter To-dos by state or reminder |
| `:sort` |  | Order To-dos |
| `:sort-section` |  | Order the section by name, or the newest first |
| `:open` |  | Open a message's link (or :open &lt;url&gt;) |
| `:download` |  | Download a file shared in a message |
| `:reactions` |  | Show who reacted to a message |
| `:react` |  | React to a message |
| `:unreact` |  | Remove your reaction from a message |
| `:undo` |  | Undo last reaction |
| `:vsplit` | `:vs` | Split right (thread, else same) |
| `:split` | `:sp` | Split below (thread, else same) |
| `:zoom` |  | Zoom the pane, or show every pane again |
| `:equalize` | `:equalise` | Even room for the panes |
| `:q` | `:quit` `:close` | Close the pane, then its tab |
| `:back` |  | Back to the conversation before |
| `:forward` |  | Forward again |
| `:tabnext` | `:tabn` | Next tab |
| `:tabprevious` | `:tabp` | Previous tab |
| `:tabclose` | `:tabc` | Close the tab |
| `:reopen` |  | Reopen the tab closed last |
| `:rename` |  | Rename the tab |

## Keys that need the kitty keyboard protocol or Option as Alt

Without the kitty keyboard protocol a terminal sends `Ctrl+I` as `Tab`, `Ctrl+M` and `Shift+Enter` as `Enter`, `Ctrl+[` as `Esc`, and on some terminals `Backspace` as `Ctrl+H`; on macOS, `Alt` keys need "Option as Alt" (Ghostty: `macos-option-as-alt = true`). Each of these keys has another key that works everywhere.

| Keys | Action | Also |
|---|---|---|
| `Ctrl+H` | Pane to the left (or the list) | `Space w h` |
| `Alt+Left` | Back to the conversation before | `Ctrl+O` `Space [` |
| `Ctrl+I` (bound only with the kitty keyboard protocol) | Forward again | `Space ]` |
| `Alt+Right` | Forward again | `Space ]` |
| `Alt+1` | Tab 1 | `Space 1` |
| `Alt+2` | Tab 2 | `Space 2` |
| `Alt+3` | Tab 3 | `Space 3` |
| `Alt+4` | Tab 4 | `Space 4` |
| `Alt+5` | Tab 5 | `Space 5` |
| `Alt+6` | Tab 6 | `Space 6` |
| `Alt+7` | Tab 7 | `Space 7` |
| `Alt+8` | Tab 8 | `Space 8` |
| `Alt+9` | Tab 9 | `Space 9` |
| `Shift+Enter` (bound only with the kitty keyboard protocol) | New line | `Ctrl+J` |
| `Alt+Enter` | New line | `Ctrl+J` |
