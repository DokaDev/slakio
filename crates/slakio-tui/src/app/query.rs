//! What the app shows, asked from outside: where the keyboard is, which popup is up, the panes
//! and what they hold, the list panel and its view switcher, the keyboard help. Tests read the app through
//! these queries, never through the sub-states (which are private to the crate), so the state
//! can change shape without touching them. Panes are named by a [`PaneHandle`], never by their
//! place, so the queries hold when the work area gains splits.
//!
//! A few drivers at the end put the app in a state keys would take long to reach; they are for
//! tests only and hidden from the docs.

use super::App;
use super::composer::Composer;
use super::dialog::Question;
use super::help;
use super::model::Row;
use super::pane::{Pane, Shown};
use super::shell::View;
use super::timelines::Timeline;
use crate::keymap::Ctx;
use ratatui::layout::Rect;
use slakio_core::layout::PaneId;
use slakio_core::model::Target;

/// An open pane, as long as it stays open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PaneHandle(PaneId);

impl PaneHandle {
    /// The handle of pane `id`.
    pub(crate) fn of(id: PaneId) -> Self {
        Self(id)
    }

    pub(crate) fn id(self) -> PaneId {
        self.0
    }
}

/// Where the keyboard is, under any popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// The view switcher, the list panel's first rows (a row per view).
    ViewSwitcher,
    List,
    Pane(PaneHandle),
    /// The work area with no pane open.
    Work,
}

/// What a pane shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneKind {
    Conversation,
    Thread,
}

/// The popup on top, which takes the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    Dialog(Question),
    Help,
    Palette,
    /// The emoji picker.
    EmojiPick,
    /// The search popup.
    Search,
    /// The workspace switcher.
    Switcher,
    /// The settings screen.
    Settings,
}

/// A pane, read only.
#[derive(Clone, Copy, Debug)]
pub struct PaneRef<'a> {
    pane: &'a Pane,
    handle: PaneHandle,
    timeline: &'a Timeline,
    draft: &'a Composer,
}

impl<'a> PaneRef<'a> {
    pub fn handle(self) -> PaneHandle {
        self.handle
    }

    pub fn kind(self) -> PaneKind {
        if self.pane.is_thread() { PaneKind::Thread } else { PaneKind::Conversation }
    }

    pub fn target(self) -> &'a Target {
        &self.pane.target
    }

    /// The loaded messages, oldest first.
    pub fn messages(self) -> &'a [Shown] {
        &self.timeline.items
    }

    /// The oldest message is loaded.
    pub fn complete(self) -> bool {
        self.timeline.complete
    }

    /// The newest messages are not among those loaded (a thread read in part, a conversation
    /// read around a link's message).
    pub fn cut(self) -> bool {
        self.timeline.cut
    }

    /// The message a link opened, while it is marked.
    pub fn flashed(self) -> Option<slakio_core::model::Ts> {
        self.pane.flash.map(|(ts, _)| ts)
    }

    /// The selected message (index into [`Self::messages`]).
    pub fn selected(self) -> Option<usize> {
        self.pane.selected_index(self.timeline)
    }

    /// The selected messages: the VISUAL range, or the selected one.
    pub fn range(self) -> Option<(usize, usize)> {
        self.pane.range(self.timeline)
    }

    /// The rows drawn last, top down: (message, screen row) for each row of a message.
    pub fn drawn_rows(self) -> Vec<(usize, u16)> {
        self.pane.hits.borrow().iter().map(|h| (h.message, h.y)).collect()
    }

    /// The reactions and emoji pictures drawn last, top down, each where it is.
    pub fn tip_spots(self) -> Vec<super::pane::TipSpot> {
        let strip = |t: &&super::pane::TipSpot| matches!(t.tip, super::pane::Tip::Action(_));
        self.pane.tips.borrow().iter().filter(|t| !strip(t)).cloned().collect()
    }

    /// The items of the strip of actions drawn last, left to right, each where it is.
    pub fn strip_spots(self) -> Vec<super::pane::TipSpot> {
        let strip = |t: &&super::pane::TipSpot| matches!(t.tip, super::pane::Tip::Action(_));
        self.pane.tips.borrow().iter().filter(strip).cloned().collect()
    }

    /// What its composer holds.
    pub fn composer_text(self) -> &'a str {
        self.draft.text()
    }

    /// The words of the people picked in its composer, in order.
    pub fn composer_mentions(self) -> Vec<String> {
        self.draft.typed().mentions().iter().map(|m| m.shown.clone()).collect()
    }
}

impl App {
    fn pane_ref(&self, id: PaneId) -> Option<PaneRef<'_>> {
        let pane = self.work.pane(id)?;
        let (timeline, draft) = (self.work.timeline(pane), self.work.draft(pane));
        Some(PaneRef { pane, handle: PaneHandle(id), timeline, draft })
    }

    /// The messages sent to `target` from here and not settled yet, in send order.
    pub fn echoes<'a>(&'a self, target: &'a Target) -> Vec<&'a super::sending::echo::Echo> {
        self.sending.echoes.of(target).collect()
    }

    /// The row of a message sent from here selected in the active pane, by its id.
    pub fn selected_echo(&self) -> Option<slakio_core::model::ClientMsgId> {
        self.echo_selected().map(|(_, e)| e.client)
    }

    /// The pane `handle` names, while it is open.
    pub fn pane_for(&self, handle: PaneHandle) -> Option<PaneRef<'_>> {
        self.pane_ref(handle.0)
    }

    /// The pane with the keyboard, if a pane has it.
    pub fn focused_pane(&self) -> Option<PaneRef<'_>> {
        match self.focus() {
            Focus::Pane(h) => self.pane_for(h),
            _ => None,
        }
    }

    /// Every open pane, shown or not, in reading order.
    pub fn open_panes(&self) -> Vec<PaneRef<'_>> {
        self.work.ids().into_iter().filter_map(|id| self.pane_ref(id)).collect()
    }

    /// The panes on screen and where each is drawn (a narrow screen leaves some out).
    pub fn panes_on_screen(&self) -> Vec<(PaneRef<'_>, Rect)> {
        let frame = self.frame();
        frame.panes.iter().filter_map(|l| self.pane_ref(l.id).map(|p| (p, l.rect))).collect()
    }

    /// Where the messages of pane `handle` are drawn, while it is on screen.
    pub fn message_area(&self, handle: PaneHandle) -> Option<Rect> {
        self.frame().pane(handle.0).map(|l| l.parts.messages)
    }

    /// Where the row under pane `handle`'s composer is drawn (`[ ] Also send to #general`), while
    /// it is.
    pub fn also_row(&self, handle: PaneHandle) -> Option<Rect> {
        self.frame().pane(handle.0).and_then(|l| l.parts.also)
    }

    /// Where pane `handle`'s composer has its Send button (`↵ Send`), while it does.
    pub fn send_button(&self, handle: PaneHandle) -> Option<Rect> {
        self.frame().pane(handle.0).and_then(|l| l.parts.send)
    }

    /// The reply written to `target` goes to its conversation too.
    pub fn also_channel(&self, target: &Target) -> bool {
        self.work.drafts.also_channel(target)
    }

    /// The names on the rows of the list of people to mention, top down, while it shows (none:
    /// it says that no one is found).
    pub fn mention_names(&self) -> Option<Vec<String>> {
        let v = self.mention_view().filter(|_| self.emoji_offered().is_none())?;
        Some(v.shown.iter().filter_map(|i| self.mention_people().get(*i)).map(|p| p.name.clone()).collect())
    }

    /// The words the composer would show for the one highlighted in that list, when on a row.
    pub fn mention_highlighted(&self) -> Option<String> {
        self.mention_people().get(self.mention_view()?.on?).map(super::mention::Person::words)
    }

    /// The names on the rows of the list of emoji that `:` opens in a composer, top down, while it
    /// shows, and which of them is highlighted.
    pub fn emoji_listed(&self) -> Option<(Vec<String>, Option<String>)> {
        let (v, (_, items)) = (self.mention_view()?, self.emoji_offered()?);
        let name = |i: &usize| items.get(*i).map(|item| item.name.clone());
        Some((v.shown.iter().filter_map(name).collect(), v.on.as_ref().and_then(name)))
    }

    /// Where the list of people or of emoji is drawn, while it shows.
    pub fn mention_rect(&self) -> Option<Rect> {
        self.mention_view().map(|v| v.rect)
    }

    /// The question asked, as it was opened (the answer with the focus and, for one whose yes
    /// sends, the input that opened it and until when its yes is held), while it is: one asked
    /// again is another.
    pub fn asked(&self) -> Option<super::dialog::Dialog> {
        self.dialog
    }

    /// The open pane that shows `target`.
    pub fn pane_showing(&self, target: &Target) -> Option<PaneRef<'_>> {
        self.open_panes().into_iter().find(|p| p.target() == target)
    }

    /// The conversation open in the work area.
    pub fn open_target(&self) -> Option<&Target> {
        self.work.home().map(|p| &p.target)
    }

    /// The tabs' titles, in their order.
    pub fn tab_titles(&self) -> Vec<String> {
        self.work.tabs().all().iter().map(|t| self.tab_title(t)).collect()
    }

    /// The index of the tab shown; `None` with no tab open.
    pub fn current_tab(&self) -> Option<usize> {
        self.work.tabs().current()
    }

    /// The tabs closed this session that can be opened again.
    pub fn closed_tabs(&self) -> usize {
        self.work.closed_tabs()
    }

    /// The rows of the list panel, top down.
    pub fn list_rows(&self) -> Vec<Row> {
        self.shell.rows(&self.model)
    }

    /// The row of the list panel's cursor.
    pub fn list_cursor(&self) -> usize {
        self.shell.list_cursor
    }

    /// The first row the list panel shows.
    pub fn list_top(&self) -> usize {
        self.shell.list_top
    }

    /// The user hid the list panel.
    pub fn list_hidden(&self) -> bool {
        self.shell.list_hidden
    }

    /// What the list panel lists.
    pub fn view(&self) -> View {
        self.shell.view
    }

    /// The workspace shown (index into the model's workspaces).
    pub fn workspace(&self) -> usize {
        self.shell.current(&self.model).and_then(|w| self.model.position(&w.id)).unwrap_or(0)
    }

    /// The view under the view switcher's cursor (index into [`super::shell::View::ALL`]).
    pub fn nav_cursor(&self) -> usize {
        self.shell.nav_cursor
    }

    /// The workspace switcher's cursor (index into the workspaces), while it is open.
    pub fn switcher(&self) -> Option<usize> {
        self.switcher
    }

    /// The rows of the keyboard help, while it is open (else none).
    pub fn help_rows(&self) -> Vec<help::Row> {
        self.help
            .as_ref()
            .map(|h| h.rows(&self.keymap, &self.i18n, &|a| self.write_open(a), self.messages_allowed()))
            .unwrap_or_default()
    }

    /// Where the keyboard was when the help opened, while it is open.
    pub fn help_origin(&self) -> Option<Ctx> {
        self.help.as_ref().map(|h| h.origin)
    }

    /// The help's filter is being typed.
    pub fn help_typing(&self) -> bool {
        self.help.as_ref().is_some_and(|h| h.typing)
    }

    /// Test driver: select message `index` (the last one if past it) of the focused pane, as a
    /// click does but without asking for older messages.
    #[doc(hidden)]
    pub fn select_message(&mut self, index: usize) {
        if !self.focus().is_pane() {
            return;
        }
        let Some(p) = self.work.focused() else { return };
        let tl = self.work.timeline(p);
        let Some(ts) = tl.items.len().checked_sub(1).map(|last| tl.items[index.min(last)].ts) else { return };
        if let Some(p) = self.work.focused_mut() {
            p.selected = Some(ts);
        }
    }

    /// Test driver: show `target` in a second pane beside the conversation, with the keyboard
    /// (the work area offers no such split yet; two panes on one target share its messages).
    #[doc(hidden)]
    pub fn open_beside(&mut self, target: Target) {
        if let Some(id) = self.work.show_beside(target) {
            self.set_focus(Focus::on(id));
        }
    }

    /// Test driver: put the list panel's cursor on row `row` (the last one if past it).
    #[doc(hidden)]
    pub fn move_list_cursor_to(&mut self, row: usize) {
        let last = self.list_rows().len().saturating_sub(1);
        self.shell.list_cursor = row.min(last);
        self.shell.moved();
    }

    /// Test driver: the list panel gets the keyboard, its cursor on row `row`.
    #[doc(hidden)]
    pub fn focus_list_row(&mut self, row: usize) {
        self.set_focus(Focus::List);
        self.move_list_cursor_to(row);
    }

    /// Test driver: the list panel lists `view` with every section unfolded.
    #[doc(hidden)]
    pub fn show_unfolded(&mut self, view: View) {
        self.shell.view = view;
        self.shell.collapsed.clear();
        self.shell.moved();
    }
}
