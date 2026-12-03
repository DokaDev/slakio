//! Where the keyboard is: the views' rows, the list panel or the work area — one [`Region`] field of
//! the app, changed in one place ([`App::set_focus`]) and read by the key map, drawing and the
//! mouse alike ([`App::focus`]). Which pane of the work area has it is not kept twice: it is the
//! work area's active pane (the one the keyboard goes back to there), so the focus can never
//! name a pane that is closed. The shell and the work area never move the focus: they hand back
//! where it should go.

use super::query::{Focus, PaneHandle};
use super::shell::Region;
use super::{App, Overlay};
use crate::action::{PaneAction, ShellAction};
use crate::keymap::Ctx;
use slakio_core::layout::PaneId;
use std::time::Instant;

impl Focus {
    /// The focus on pane `id`.
    pub(crate) fn on(id: PaneId) -> Self {
        Self::Pane(PaneHandle::of(id))
    }

    /// A pane has the keyboard.
    pub fn is_pane(self) -> bool {
        matches!(self, Self::Pane(_))
    }
}

impl App {
    /// Where the keyboard is: the top popup, else the screen.
    pub fn key_context(&self) -> Ctx {
        match self.overlay() {
            Some(Overlay::Dialog(_)) => Ctx::Dialog,
            Some(Overlay::Help) if self.help.as_ref().is_some_and(|h| h.typing) => Ctx::HelpFilter,
            Some(Overlay::Help) => Ctx::Help,
            Some(Overlay::Palette) => Ctx::CommandLine,
            Some(Overlay::EmojiPick) => Ctx::EmojiPick,
            Some(Overlay::Search) => Ctx::Search,
            Some(Overlay::Switcher) => Ctx::Switcher,
            Some(Overlay::Settings) => Ctx::Settings,
            None => self.region_context(),
        }
    }

    /// Where the keyboard is on the screen under any popup.
    pub fn screen_context(&self) -> Ctx {
        if self.cmdline.is_open() {
            return Ctx::CommandLine;
        }
        self.region_context()
    }

    /// Where the keyboard is in the regions of the screen, under the command line too (the keys
    /// the palette shows are those of this context).
    pub fn region_context(&self) -> Ctx {
        if self.backend.is_none() || self.sign_in.state.is_some() {
            return if self.picking() || self.backend.is_some() { Ctx::SignIn } else { Ctx::Root };
        }
        match self.focus() {
            Focus::ViewSwitcher => Ctx::ViewSwitcher,
            Focus::List => Ctx::List,
            Focus::Pane(_) if self.work.insert() => Ctx::ComposerInsert,
            Focus::Pane(_) if self.work.focused().is_some_and(|p| p.visual.is_some()) => Ctx::PaneVisual,
            Focus::Pane(_) | Focus::Work => Ctx::PaneNormal,
        }
    }

    /// Where the keyboard is, under any popup: in the work area, its active pane (or the work
    /// area itself, with no pane open).
    pub fn focus(&self) -> Focus {
        match self.region {
            Region::ViewSwitcher => Focus::ViewSwitcher,
            Region::List => Focus::List,
            Region::Work => self.work.active().map_or(Focus::Work, Focus::on),
        }
    }

    /// Give the keyboard to `focus`. Moving to another pane leaves Insert mode; a pane that is
    /// not open takes nothing.
    pub(crate) fn set_focus(&mut self, focus: Focus) {
        self.region = match focus {
            Focus::ViewSwitcher => Region::ViewSwitcher,
            Focus::List => Region::List,
            Focus::Work => Region::Work,
            Focus::Pane(h) if self.work.pane(h.id()).is_some() => {
                if self.work.active() != Some(h.id()) {
                    self.work.set_insert(false);
                }
                // Also a pane active already (a new one): the keyboard came to it last.
                self.work.activate(h.id());
                Region::Work
            }
            Focus::Pane(_) => {
                debug_assert!(false, "focus on a pane that is not open: {focus:?}");
                return;
            }
        };
    }

    /// The keyboard goes to the work area (its active pane).
    pub(crate) fn focus_work(&mut self) {
        self.set_focus(Focus::Work);
    }

    /// The region the focus is in, as the shell knows them.
    pub(crate) fn region(&self) -> Region {
        self.region
    }

    /// The focus goes to `region` (the work area: its active pane).
    pub(crate) fn focus_region(&mut self, region: Region) {
        match region {
            Region::ViewSwitcher => self.set_focus(Focus::ViewSwitcher),
            Region::List => self.set_focus(Focus::List),
            Region::Work => self.focus_work(),
        }
    }

    /// Move the focus to the next (`1`) or previous (`-1`) panel: the views, the list, the panes
    /// in reading order (left to right, top to bottom; a thread panel after its pane), round again. A hidden
    /// list (and its views) or a closed pane is skipped.
    pub(super) fn cycle(&mut self, step: isize) {
        let mut stops = Vec::new();
        if !self.shell.list_hidden {
            stops.extend([Focus::ViewSwitcher, Focus::List]);
        }
        stops.extend(self.work.ids().into_iter().map(Focus::on));
        let at = stops.iter().position(|s| *s == self.focus());
        let n = stops.len() as isize;
        let to = match at {
            Some(i) => stops[(i as isize + step).rem_euclid(n) as usize],
            None if n > 0 => stops[0],
            None => return,
        };
        self.work.set_insert(false);
        self.set_focus(to);
    }

    /// The list panel gets the keyboard, its cursor on the conversation `target` names.
    pub(super) fn focus_list(&mut self, target: Option<slakio_core::model::Target>) {
        self.work.set_insert(false);
        self.shell.list_hidden = false;
        self.set_focus(Focus::List);
        if let Some(t) = target {
            let height = self.list_height();
            self.shell.reveal(&self.model, &t, height);
        }
    }

    /// `Esc` in a pane: one step out (see the table at the top).
    pub(super) fn escape(&mut self, main: Option<slakio_core::model::Target>) {
        let Some(p) = self.work.focused_mut() else {
            return self.focus_list(None);
        };
        if p.visual.take().is_some() {
            return;
        }
        // A message selected, or the row of one sent from here: the selection goes.
        if p.selected.take().is_some() | p.echo.take().is_some() {
            p.bottom.set(None);
            p.follow();
            return;
        }
        if let Some(owner) = self.work.active().and_then(|a| self.work.owner(a)) {
            return self.set_focus(Focus::on(owner));
        }
        if !self.shell.list_hidden {
            self.focus_list(main);
        }
    }

    /// A shell action: the focus between the regions, the views, the list panel (what the
    /// shell opens, the work area opens).
    pub(super) fn shell(&mut self, a: ShellAction, now: Instant) {
        if self.backend.is_none() {
            return;
        }
        match a {
            ShellAction::FocusNext => return self.cycle(1),
            ShellAction::FocusPrev => return self.cycle(-1),
            ShellAction::FocusUp | ShellAction::FocusDown => {
                return self.focus_vertical(a == ShellAction::FocusUp, now);
            }
            ShellAction::FocusLeft if self.focus().is_pane() => return self.pane(PaneAction::Left, now),
            // Never onto an empty work area: nothing there takes a key.
            ShellAction::FocusRight if self.focus() == Focus::List && self.work.ids().is_empty() => return,
            ShellAction::FocusRight if self.focus().is_pane() => return self.pane(PaneAction::Right, now),
            ShellAction::SwitcherNext
            | ShellAction::SwitcherPrev
            | ShellAction::SwitcherChoose
            | ShellAction::SwitcherClose => return self.switcher_key(a),
            // Saved in the config file: the app's.
            ShellAction::ToggleNavRows => return self.toggle_nav_rows(now),
            ShellAction::NavSelect if self.shell.nav_folded => return self.toggle_nav_rows(now),
            ShellAction::SortSection => return self.sort_section(now),
            ShellAction::TodoToggle
            | ShellAction::TodoMove
            | ShellAction::TodoClear
            | ShellAction::TodoFilter
            | ShellAction::TodoSort => return self.todo(a, now),
            ShellAction::ListOpen | ShellAction::ListPeek if self.shell.item_at_cursor(&self.model).is_some() => {
                return self.open_item(a == ShellAction::ListOpen);
            }
            ShellAction::ListOpen if self.on_filter_row() => return self.todo(ShellAction::TodoFilter, now),
            ShellAction::ListOpen | ShellAction::ListPeek if self.notice_at_cursor().is_some() => {
                return self.open_notice(a == ShellAction::ListOpen, now);
            }
            _ => {}
        }
        let height = self.list_height();
        let mut here = self.region();
        let open = self.shell.update(a, &self.model, height, &mut here);
        if here != self.region() {
            self.focus_region(here);
        }
        if let Some(open) = open {
            self.open(open.target, open.focus);
        }
    }
}
