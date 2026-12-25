//! The mouse over the main screen: the list panel's chip and views (click), the list (click,
//! wheel), the tab bar ([`super::tabs`]) and the panes (click, double click, the reply link, the
//! composer, wheel), the borders between panes (drag). Popups take the mouse first
//! ([`super::overlay`]). Where things are comes from the frame's one layout ([`crate::screen`]),
//! as drawn. A button pressed or let go in pasted input ([`App::pasted_input`]) is no hand's and
//! reaches nothing.

use super::model::Row;
use super::{App, DOUBLE_CLICK, Focus, Guide, Overlay, WHEEL_ROWS};
use crate::action::ShellAction;
use crate::screen;
use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Position;
use std::time::{Duration, Instant};

pub(super) mod answer;
pub(super) mod chips;
pub(super) mod send;
pub(super) mod spent;
pub(super) mod strip;

/// How long after a pane's links moved a click on one only selects its message.
pub const LINK_SETTLE: Duration = Duration::from_millis(400);

impl App {
    /// The mouse: a click on a view shows it, on the workspace chip opens the switcher, on a list
    /// row opens it, on the tab bar goes there ([`super::tabs`]), on a message selects it (twice:
    /// its thread; a right-click: its menu of actions), on a reply link opens the thread, on a
    /// composer writes in it, on its Send button sends it ([`send`]), on the row under a thread's
    /// composer (a plain click by hand, let go there) sends the reply to the conversation too, or
    /// no longer, on an answer of a question gives it ([`answer`]); the wheel scrolls
    /// what is under it. A move or a drag moves the pointer, and what is under it is drawn apart
    /// ([`super::hover`]). A button pressed or let go in pasted input does nothing: no menu opens,
    /// nothing is pressed or selected, the composer keeps the keys (the bytes after it stay text);
    /// on what can post a message, nor does one that only may be pasted ([`App::drops_button`]).
    /// `true` when the screen changed.
    pub(super) fn mouse(&mut self, m: MouseEvent, now: Instant) -> bool {
        let at = Position { x: m.column, y: m.row };
        if let MouseEventKind::Down(b) | MouseEventKind::Up(b) = m.kind
            && self.drops_button(at, b == MouseButton::Left, now)
        {
            return true;
        }
        if matches!(m.kind, MouseEventKind::Down(_)) && self.press_spent(at, now) {
            return false;
        }
        if matches!(m.kind, MouseEventKind::Up(_)) {
            self.spent_let_go(now);
        }
        let motion = matches!(m.kind, MouseEventKind::Moved | MouseEventKind::Drag(_));
        if motion {
            self.spent_left(at);
        }
        // A terminal reports many motions within one cell: nothing new is under the pointer, so
        // what is under it is not worked out again.
        if motion && self.pointer.at == Some(at) {
            return self.route(m, now);
        }
        let before = self.hover_key();
        if motion {
            self.pointer.at = Some(at);
        }
        let routed = self.route(m, now);
        // A move rests on what is under it; a drag (a held click), a click or the wheel ends
        // the rest.
        let tip = if m.kind == MouseEventKind::Moved { self.tip_moved(now) } else { self.tips.hush() };
        routed || self.hover_key() != before || tip
    }

    /// A left click at `at` can post a message, or changes where one goes: a Send button, the row
    /// under a thread's composer, the menu's row that sends a message again, or the yes of a
    /// question (which may send, delete, quit or open a link).
    pub(super) fn posts_at(&self, at: Position) -> bool {
        if self.dialog.is_some() {
            return self.answer_posts_at(at);
        }
        if self.message_menu().is_some() {
            return self.menu_posts_at(at);
        }
        let also = || self.frame().pane_at(at).is_some_and(|p| p.parts.also.is_some_and(|r| r.contains(at)));
        self.overlay().is_none() && (self.send_at(at).is_some() || also())
    }

    /// The mouse, to the popup that takes it or to the screen.
    fn route(&mut self, m: MouseEvent, now: Instant) -> bool {
        // A press on the row under a thread's composer lasts until the button is let go; any
        // other press ends it, one a popup takes too, so no later release turns the row on or off.
        if matches!(m.kind, MouseEventKind::Down(_)) {
            self.pointer.also = None;
        }
        if self.undrawn() {
            self.pointer.send.end();
            self.pointer.answer = None;
            return false;
        }
        match self.overlay() {
            // The settings screen takes keys only, a question a click on its answers. A press on a Send
            // button made before a question came up never sends after it.
            Some(Overlay::Dialog(_) | Overlay::Settings) => {
                self.pointer.send.end();
                return self.answer_mouse(m, now);
            }
            Some(Overlay::Palette) => return self.palette_mouse(m, now),
            Some(Overlay::EmojiPick) => return self.emoji_pick_mouse(m, now),
            Some(Overlay::Search) => return self.search_mouse(m, now),
            Some(Overlay::Switcher) => return self.switcher_mouse(m, now),
            _ => {}
        }
        if let Some(redraw) = self.mention_mouse(m, now) {
            return redraw;
        }
        if let Some(redraw) = self.menu_mouse(m.kind, Position { x: m.column, y: m.row }, now) {
            return redraw;
        }
        if let Some(redraw) = self.detail_mouse(m.kind, Position { x: m.column, y: m.row }) {
            return redraw;
        }
        if let Some(redraw) = self.file_mouse(m.kind, Position { x: m.column, y: m.row }, now) {
            return redraw;
        }
        let picking = self.picker.is_some();
        if let Some(redraw) = self.pick_mouse(m.kind, Position { x: m.column, y: m.row }, now) {
            return redraw;
        }
        // Letters stopped by a press or the wheel are drawn away, whatever else it did.
        let stopped = picking && self.picker.is_none();
        self.mouse_screen(m, now) || stopped
    }

    /// The mouse over the main screen, no popup taking it.
    fn mouse_screen(&mut self, m: MouseEvent, now: Instant) -> bool {
        // The sign-in screen over the app (`:login`) takes no click.
        if self.backend.is_none() || self.sign_in.state.is_some() || screen::too_small(self.size) {
            return false;
        }
        let at = Position { x: m.column, y: m.row };
        if self.help.is_some() {
            return self.help_wheel(m.kind);
        }
        let a = self.areas();
        let on_tabs = a.tabs.is_some_and(|r| r.contains(at));
        // A popup drawn over the screen that takes no mouse (the which-key popup): what is under
        // it is not pressed. A press there only closes it, as anywhere.
        let covered = !self.layers(Some(now)).is_empty();
        let chip = self.chip_at(at).filter(|_| !covered);
        self.chip_follow(m.kind, m.modifiers, chip.clone(), now);
        let item = self.strip_at(at).filter(|_| !covered);
        self.strip_follow(m.kind, m.modifiers, item.as_ref(), now);
        let send = self.send_at(at).filter(|_| !covered);
        self.send_follow(m.kind, m.modifiers, send, now);
        match m.kind {
            // A tab pressed follows the mouse along the bar until the button is let go.
            MouseEventKind::Drag(MouseButton::Left) if self.tab_drag.is_some() => self.tab_bar_mouse(m, false),
            // A border between panes pressed follows the mouse the same way.
            MouseEventKind::Drag(MouseButton::Left) if self.seam_drag.is_some() => self.seam_move(at, now),
            MouseEventKind::Up(MouseButton::Left) => {
                self.tab_drag.take().is_some()
                    | self.seam_release()
                    | self.chip_release(m.modifiers, chip, now)
                    | self.strip_release(m.modifiers, item.as_ref(), now)
                    | self.send_release(m.modifiers, send, now)
                    | self.also_release(at, m.modifiers, now)
            }
            // A pane's `×` (on its top border, maybe a seam too): the pane closes, as `Ctrl+W`.
            MouseEventKind::Down(MouseButton::Left) if self.close_press(at, now) => {
                self.keys.clear();
                self.guide = Guide::default();
                true
            }
            MouseEventKind::Down(MouseButton::Left) if a.work.contains(at) && self.seam_press(at) => {
                self.keys.clear();
                self.guide = Guide::default();
                true
            }
            MouseEventKind::Down(MouseButton::Middle) if on_tabs => self.tab_bar_mouse(m, false),
            // A right-click on a message: its menu (it never sends anything).
            MouseEventKind::Down(MouseButton::Right) if a.work.contains(at) => {
                self.keys.clear();
                self.guide = Guide::default();
                self.right_click_work(at)
            }
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let by = if m.kind == MouseEventKind::ScrollDown { 1 } else { -1 };
                if a.list.is_some_and(|l| l.contains(at)) {
                    let height = self.list_height();
                    self.shell.scroll_by(&self.model, by * WHEEL_ROWS, height);
                    return true;
                }
                // The view moves, not the selection (a key brings it back into view).
                let id = self.frame().pane_at(at).map(|p| p.id);
                self.work.scroll_in(id, by * WHEEL_ROWS);
                true
            }
            MouseEventKind::Down(MouseButton::Left) => {
                self.keys.clear();
                self.guide = Guide::default();
                // A press on a chip, a strip's item or a Send button never starts nor ends a
                // double click.
                let plain = chip.is_none() && item.is_none() && send.is_none();
                let last = self.pointer.last_click;
                let double = plain && last.is_some_and(|(t, p)| p == at && now.duration_since(t) <= DOUBLE_CLICK);
                self.pointer.last_click = plain.then_some((now, at));
                if let Some(list) = a.list.filter(|l| l.contains(at)) {
                    let rows = screen::list_parts(list, self.nav_rows()).rows;
                    // Below the rows shown (Activity's end) is not a row.
                    let row_at = usize::from(at.y.saturating_sub(rows.y));
                    if !self.nav_click(at, now) && rows.contains(at) && row_at < self.list_height() {
                        let row = self.shell.list_top + row_at;
                        self.click_list(row, at.x - rows.x, now);
                    }
                } else if on_tabs {
                    self.tab_bar_mouse(m, double);
                } else if a.work.contains(at) {
                    self.click_work(at, double, now);
                    // Nor the row under a thread's composer; there only a plain press by hand: no
                    // modifier, the focus settled, no pasted input.
                    let hand = m.modifiers.is_empty() && self.pointer.clicks.focused(now) && !self.pasted_input();
                    self.pointer.also = self.pointer.also.filter(|_| !covered && hand);
                }
                true
            }
            _ => false,
        }
    }

    /// The mouse over the keyboard help: the wheel scrolls it, nothing else reaches the screen.
    fn help_wheel(&mut self, kind: MouseEventKind) -> bool {
        let (open, sending) = (self.write_gates(), self.messages_allowed());
        let Some(h) = self.help.as_mut() else { return false };
        let by = match kind {
            MouseEventKind::ScrollDown => 1,
            MouseEventKind::ScrollUp => -1,
            _ => return false,
        };
        let n = h.rows(&self.keymap, &self.i18n, &open, sending).len();
        h.step(by, n);
        true
    }

    /// The left button let go at `at` (`mods` held, at `now`): over the row under a thread's
    /// composer it was pressed on, with no modifier, in a later read than the press and in no
    /// pasted input ([`App::released_apart`]), the reply goes to the conversation too, or no
    /// longer, as the status line says (it sends nothing). `false` anywhere else.
    fn also_release(&mut self, at: Position, mods: KeyModifiers, now: Instant) -> bool {
        let Some((id, burst)) = self.pointer.also.take() else { return false };
        if !mods.is_empty() || !self.released_apart(burst) {
            return false;
        }
        let over = self.frame().pane(id).and_then(|p| p.parts.also).is_some_and(|r| r.contains(at));
        let Some(target) = self.work.pane(id).map(|p| p.target.clone()).filter(|_| over) else { return false };
        self.toggle_also_channel(&target, now)
    }

    /// A press at `at` on a pane's close button: the pane gets the keyboard and closes as with
    /// `Ctrl+W`, which says where the keyboard goes then. `false` off every close button.
    fn close_press(&mut self, at: Position, now: Instant) -> bool {
        let Some(id) = self.frame().panes.iter().find(|p| p.close.is_some_and(|c| c.contains(at))).map(|p| p.id) else {
            return false;
        };
        self.set_focus(Focus::on(id));
        self.close_pane(now);
        true
    }

    /// A click on row `row` of the list, `x` cells from its left edge: a conversation or an
    /// item opens (a to-do's second line is its item's), a header folds, the filter row opens
    /// the values of the part clicked.
    fn click_list(&mut self, row: usize, x: u16, now: Instant) {
        let rows = self.shell.rows(&self.model);
        let row = if matches!(rows.get(row), Some(Row::ItemMeta(_) | Row::NoticeMeta(_))) { row - 1 } else { row };
        if !rows.get(row).is_some_and(|r| r.is_selectable()) {
            return;
        }
        self.set_focus(Focus::List);
        self.shell.list_cursor = row;
        self.shell.moved();
        match rows[row] {
            Row::Filter if x >= self.filter_row().sort_x => self.todo(ShellAction::TodoSort, now),
            Row::Filter => self.todo(ShellAction::TodoFilter, now),
            Row::Item(_) => self.open_item(true),
            Row::Notice(_) => self.open_notice(true, now),
            _ => {
                if let Some(t) = self.shell.open_row(&self.model) {
                    self.open(t, true);
                }
            }
        }
    }

    /// A click in the work area at `at` (`double`: the second of a double click); on a long
    /// message's "Show more" (or "Show less"), it is shown whole (or folded again); on a link of a
    /// message, it is selected and the link opened once (not again by a double click, and not
    /// within [`LINK_SETTLE`] of the pane's links moving: then it only selects).
    fn click_work(&mut self, at: Position, double: bool, now: Instant) {
        let Some(&layout) = self.frame().pane_at(at) else { return };
        self.set_focus(Focus::on(layout.id));
        let Some(pane) = self.work.focused() else { return };
        let target = pane.target.clone();
        let parts = layout.parts;
        let hit = pane.hit(at.y).filter(|_| parts.messages.contains(at));
        // The row of a message sent from here.
        let echo = pane.echo_hits.borrow().iter().find(|(y, _)| *y == at.y).map(|(_, c)| *c);
        let echo = echo.filter(|_| parts.messages.contains(at));
        let link = pane.links.borrow().iter().find(|l| l.y == at.y && (l.x0..l.x1).contains(&at.x)).cloned();
        // Just after the links moved, what is under the pointer may not be what was aimed at.
        let settled = pane.links_moved.get().is_none_or(|t| now.duration_since(t) >= LINK_SETTLE);
        // The row under a thread's composer: the release over it decides (`App::also_release`).
        let also = parts.also.is_some_and(|r| r.contains(at));
        self.pointer.also = also.then_some((layout.id, self.burst.id));
        // Into the composer only where it may be written in (else why not); on the row under it,
        // as it was; anywhere else, out.
        match parts.input.contains(at).then(|| self.can_compose(&target)) {
            Some(Ok(())) => self.work.set_insert(true),
            Some(Err(why)) => {
                self.work.set_insert(false);
                self.info(why, now);
            }
            None if also => {}
            None => self.work.set_insert(false),
        }
        if let Some(client) = echo {
            return self.select_echo(layout.id, client);
        }
        let Some(hit) = hit else { return };
        self.work.with_pane(|p, tl| {
            p.select_index(hit.message, tl);
            p.visual = None;
        });
        match link {
            // The second press of a double click opened it already.
            Some(l) if settled && !double => self.open_clicked(layout.id, &l, now),
            Some(_) => {}
            // A long message's "Show more" (or "Show less"): once, not again by a double click.
            None if hit.more => {
                if let Some(ts) = self.work.focused().and_then(|p| p.selected).filter(|_| !double) {
                    self.work.with_pane(|p, _| p.fold(ts));
                }
            }
            None if hit.link || double => self.open_thread(),
            None => {}
        }
    }
}
