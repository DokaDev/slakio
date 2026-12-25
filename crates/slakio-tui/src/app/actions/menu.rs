//! The menu of a message's actions (`m m`, a right-click on a message): the actions the message
//! offers ([`super::offered`]), one per row with its key after `m`, in a small box hanging from
//! the message's first row. It opens on the first row that sends nothing (a stray `Enter` never
//! reacts). `j`/`k` and the arrows move, `Enter` runs the row under the cursor (so the thread's
//! row shows no key of its own), an action's own key runs it, `Esc`, `q` and `Ctrl+C` close,
//! and any other key closes it and is dropped (with the rest of a sequence it begins).
//! With the mouse: a release over the row pressed runs it, a press outside closes it; a row that
//! sends something follows the chips' guards ([`crate::app::mouse::chips`]): not just after the
//! terminal got the focus back, not the first press after a long idle, not let go in the read of
//! its press or in pasted input ([`App::released_apart`]); and a key on such a row does nothing in
//! pasted input or right as the menu opens ([`App::drops_write`]). The terminal losing the focus
//! closes it. It takes the keys before any context, as the list of files does
//! ([`crate::app::files`]), so a Korean input source's jamo work too. On the row of a message
//! sent from here it lists that row's actions instead ([`MenuOn::Echo`]).
use super::{App, MENU, MessageAction, QUICK, offered};
use crate::action::{Action, LinksAction, PaneAction};
use crate::app::Focus;
use crate::keymap::{Ctx, KeyChord, Resolved, parse_keys};
use crate::text::width;
use ratatui::crossterm::event::{KeyCode, MouseButton, MouseEventKind};
use ratatui::layout::{Position, Rect};
use slakio_core::i18n::{Label, Msg};
use slakio_core::layout::PaneId;
use slakio_core::model::{ClientMsgId, Ts};
use std::time::Instant;

/// What a menu is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuOn {
    /// The message at this time of its pane.
    Message(Ts),
    /// The row of the message sent from here with this id.
    Echo(ClientMsgId),
}

/// The menu while it is open.
#[derive(Clone, Debug)]
pub struct Menu {
    /// The message it is for.
    pub pane: PaneId,
    pub on: MenuOn,
    /// The actions listed, in the table's order.
    pub items: Vec<&'static MessageAction>,
    /// The quick reactions as they were when it opened (what `1` to `3` send).
    pub quick: Vec<String>,
    pub cursor: usize,
    /// The row the left button went down on, whether a row that sends something may run on its
    /// release (the press was the user's, not the one that brought the window forward), and the
    /// input it was read in.
    pressed: Option<(usize, bool, u64)>,
}

impl App {
    /// Open the menu for the message at `ts` of pane `pane` (the strip's `⋯`, a right-click,
    /// `m m`): the message is selected and its pane gets the keyboard, out of its composer (as a
    /// click on a message leaves it); nothing is sent. `false` when the message is not there.
    pub(crate) fn open_message_menu(&mut self, pane: PaneId, ts: Ts) -> bool {
        let Some(i) = self.work.pane(pane).and_then(|p| self.work.timeline(p).position(ts)) else { return false };
        self.set_focus(Focus::on(pane));
        self.work.set_insert(false);
        self.work.with_pane(|p, tl| {
            p.select_index(i, tl);
            p.visual = None;
        });
        let Some(ctx) = self.action_ctx_of(pane, ts) else { return false };
        let Some(ws) = self.work.pane(pane).map(|p| p.target.workspace().clone()) else { return false };
        self.emoji_use.want(&ws);
        let Some(quick) = self.work.pane(pane).map(|p| self.quick_for(p, ts)) else { return false };
        self.show_menu(pane, MenuOn::Message(ts), ctx, quick);
        true
    }

    /// Open the menu for the row of message `client` sent from here, in pane `pane` (`m m` on
    /// it, a right-click): its actions, nothing run. `false` when the row is not there.
    pub(crate) fn open_echo_menu(&mut self, pane: PaneId, client: ClientMsgId) -> bool {
        let Some(e) = self.work.pane(pane).and_then(|p| self.echo_rows(p).find(|e| e.client == client)) else {
            return false;
        };
        let ctx = self.echo_ctx(e);
        self.set_focus(Focus::on(pane));
        self.work.set_insert(false);
        self.select_echo(pane, client);
        self.show_menu(pane, MenuOn::Echo(client), ctx, Vec::new());
        true
    }

    /// The menu of what `ctx` offers, for `on` of pane `pane`, over the rest (whatever else was
    /// open closes), its cursor on the first row that sends nothing.
    fn show_menu(&mut self, pane: PaneId, on: MenuOn, ctx: super::ActionCtx, quick: Vec<String>) {
        (self.help, self.switcher, self.picker, self.file_picker) = (None, None, None, None);
        self.tips.detail = None;
        self.cmdline.close();
        self.tips.hush();
        let items: Vec<&'static MessageAction> = offered(ctx).filter(|a| a.action != MENU).collect();
        let cursor = items.iter().position(|a| !a.write).unwrap_or(0);
        self.menu_tail = false;
        self.menu = Some(Menu { pane, on, items, quick, cursor, pressed: None });
    }

    /// `m m`: the menu for the selected message of the active pane.
    pub(in crate::app) fn open_selected_menu(&mut self, now: Instant) {
        match self.selected_message() {
            Some((pane, i)) => {
                let ts = self.work.pane(pane).map(|p| self.work.timeline(p).items[i].ts);
                if let Some(ts) = ts {
                    self.open_message_menu(pane, ts);
                }
            }
            None => self.info(Msg::Label(Label::StatusNoMessage), now),
        }
    }

    /// The menu, while it is open.
    pub fn message_menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
    }

    /// Where the menu hangs from for message `i` of pane `pane`: its first row as drawn, a
    /// little in from the pane's left edge (the top of the pane's messages when it is not drawn).
    fn message_anchor(&self, pane: PaneId, i: usize) -> Position {
        let frame = self.frame();
        let messages = frame.pane(pane).map(|l| l.parts.messages).unwrap_or(self.size);
        let p = self.work.pane(pane);
        let y = p.and_then(|p| p.hits.borrow().iter().find(|h| h.message == i).map(|h| h.y));
        Position { x: messages.x + 2, y: y.unwrap_or(messages.y) }
    }

    /// Where the menu hangs from for the row of message `client` sent from here, in pane `pane`:
    /// its first row as drawn (the top of the pane's messages when it is not drawn).
    fn echo_anchor(&self, pane: PaneId, client: ClientMsgId) -> Position {
        let frame = self.frame();
        let messages = frame.pane(pane).map(|l| l.parts.messages).unwrap_or(self.size);
        let p = self.work.pane(pane);
        let y = p.and_then(|p| p.echo_hits.borrow().iter().find(|(_, c)| *c == client).map(|(y, _)| *y));
        Position { x: messages.x + 2, y: y.unwrap_or(messages.y) }
    }

    /// The key after `m` that runs `action` in the key map now.
    fn menu_key_of(&self, action: Action) -> Option<KeyChord> {
        let m = parse_keys("m").ok()?;
        (self.keymap.bindings(Ctx::PaneNormal))
            .find(|(k, a)| *a == action && k.len() == 2 && k[0] == m[0])
            .map(|(k, _)| k[1])
    }

    /// The menu's rows as shown: the key, then the label (a quick reaction: its emoji and name).
    pub fn menu_rows(&self) -> Vec<(String, String)> {
        let Some(m) = self.menu.as_ref() else { return Vec::new() };
        (m.items.iter())
            .map(|a| {
                // `Enter` runs the row under the cursor here, not this one row.
                let key = match self.menu_key_of(a.action) {
                    Some(k) if k.code == KeyCode::Enter => String::new(),
                    None if a.key == "enter" => String::new(),
                    k => k.map_or_else(|| a.key.to_string(), |k| k.label()),
                };
                let label = match a.action {
                    Action::Pane(PaneAction::QuickReact(n)) => (m.quick.get(usize::from(n).wrapping_sub(1)))
                        .map_or_else(String::new, |name| match crate::emoji::get(name) {
                            Some(glyph) => format!("{glyph}  :{name}:"),
                            // A workspace's own: its name once.
                            None => format!(":{name}:"),
                        }),
                    a => self.i18n.label(super::label_on(a, matches!(m.on, MenuOn::Echo(_)))).to_string(),
                };
                (key, label)
            })
            .collect()
    }

    /// Where the menu is, and its rows, while it shows: hanging from its message (or row) where
    /// it is drawn now, kept on the screen above the status line.
    pub(crate) fn menu_rects(&self) -> Option<(Rect, Rect)> {
        let m = self.menu.as_ref()?;
        let anchor = match m.on {
            MenuOn::Message(ts) => {
                let at = self.work.pane(m.pane).and_then(|p| self.work.timeline(p).position(ts))?;
                self.message_anchor(m.pane, at)
            }
            MenuOn::Echo(client) => self.echo_anchor(m.pane, client),
        };
        let body = Rect { height: self.size.height.saturating_sub(1), ..self.size };
        let rows = self.menu_rows();
        let key_w = rows.iter().map(|(k, _)| width(k)).max().unwrap_or(1);
        let label_w = rows.iter().map(|(_, l)| width(l)).max().unwrap_or(1);
        let title_w = width(&self.i18n.label(Label::MenuTitle)) + 4;
        let w = ((key_w + 2 + label_w + 4).max(title_w) as u16).min(body.width);
        let h = (rows.len() as u16 + 2).min(body.height);
        let x = anchor.x.min(body.right().saturating_sub(w)).max(body.x);
        let y = if anchor.y + h <= body.bottom() { anchor.y } else { body.bottom().saturating_sub(h) };
        let rect = Rect::new(x, y, w, h);
        Some((rect, crate::screen::inner(rect)))
    }

    /// The first row of the menu shown, `rows` of them showing.
    pub fn menu_top(&self, rows: usize) -> usize {
        let Some(m) = self.menu.as_ref() else { return 0 };
        (m.cursor + 1).saturating_sub(rows).min(m.items.len().saturating_sub(rows))
    }

    /// A key while the menu is open.
    pub(in crate::app) fn menu_key(&mut self, key: KeyChord, now: Instant) {
        let Some(mut m) = self.menu.take() else { return };
        let bound = self.keymap.bindings(Ctx::Links).find(|(k, _)| *k == [key]).map(|(_, a)| a);
        let last = m.items.len().saturating_sub(1);
        let row = match bound {
            Some(Action::Links(LinksAction::Open)) => Some(m.cursor),
            Some(Action::Links(LinksAction::Cancel)) => return,
            _ if key == KeyChord::char('q') => return,
            _ => m.items.iter().position(|a| self.menu_key_of(a.action) == Some(key)),
        };
        if let Some(i) = row {
            // The emoji picker's row only opens it: the picker holds its own keys.
            let writes = |a: &&MessageAction| a.write && a.action != Action::Pane(PaneAction::EmojiPick);
            if m.items.get(i).is_some_and(writes) && self.drops_write(now) {
                self.menu = Some(m);
                return;
            }
            return self.run_menu(&m, i, now);
        }
        match bound {
            Some(Action::Links(LinksAction::Down)) => m.cursor = (m.cursor + 1).min(last),
            Some(Action::Links(LinksAction::Up)) => m.cursor = m.cursor.saturating_sub(1),
            // Any other key closes it and is dropped, with the rest of a sequence it begins in
            // the pane (`space 2` sends no quick reaction, `space t u` undoes nothing).
            _ => return self.menu_tail_key(key),
        }
        self.menu = Some(m);
    }

    /// A key dropped after the menu closed: while it continues a sequence of the pane's, the
    /// keys after it are dropped as well.
    pub(in crate::app) fn menu_tail_key(&mut self, key: KeyChord) {
        if !self.menu_tail {
            self.keys.clear();
        }
        let ctx = self.key_context();
        self.menu_tail = matches!(self.keymap.feed(&mut self.keys, ctx, key), Resolved::Pending);
        if !self.menu_tail {
            self.keys.clear();
        }
    }

    /// The menu goes once its message has left its pane's timeline (deleted, or the pane shows
    /// another conversation), or its row left (settled, dropped), so it never takes a key for
    /// what is no longer there.
    pub(in crate::app) fn forget_unseen_menu(&mut self) {
        let there = |m: &Menu| {
            let Some(p) = self.work.pane(m.pane) else { return false };
            match m.on {
                MenuOn::Message(ts) => self.work.timeline(p).position(ts).is_some(),
                MenuOn::Echo(client) => self.echo_rows(p).any(|e| e.client == client),
            }
        };
        if self.menu.as_ref().is_some_and(|m| !there(m)) {
            self.menu = None;
        }
    }

    /// Run row `i` of menu `m` (closed already) on its message (or row).
    fn run_menu(&mut self, m: &Menu, i: usize, now: Instant) {
        let Some(a) = m.items.get(i) else { return };
        let ts = match m.on {
            MenuOn::Message(ts) => ts,
            MenuOn::Echo(client) => {
                self.set_focus(Focus::on(m.pane));
                self.select_echo(m.pane, client);
                return self.dispatch(a.action, now);
            }
        };
        let Some(at) = self.work.pane(m.pane).and_then(|p| self.work.timeline(p).position(ts)) else { return };
        self.set_focus(Focus::on(m.pane));
        self.work.with_pane(|p, tl| {
            p.select_index(at, tl);
            p.visual = None;
        });
        match a.action {
            // What the menu showed, even if the order changed since.
            Action::Pane(PaneAction::QuickReact(n)) => {
                if let Some(name) = m.quick.get(usize::from(n).wrapping_sub(1)).filter(|_| usize::from(n) <= QUICK) {
                    self.react_named(m.pane, ts, &name.clone(), now);
                }
            }
            action => self.dispatch(action, now),
        }
    }

    /// The menu's row at `at` sends a message again.
    pub(in crate::app) fn menu_posts_at(&self, at: Position) -> bool {
        let (Some(m), Some((_, inner))) = (self.menu.as_ref(), self.menu_rects()) else { return false };
        let row = inner.contains(at).then(|| self.menu_top(usize::from(inner.height)) + usize::from(at.y - inner.y));
        row.and_then(|i| m.items.get(i)).is_some_and(|a| a.action == Action::Pane(PaneAction::SendAgain))
    }

    /// The mouse while the menu is open: a release over the row pressed runs it, the wheel and
    /// a move over a row move the cursor, a press outside closes it. `None` when it is not open.
    pub(in crate::app) fn menu_mouse(&mut self, kind: MouseEventKind, at: Position, now: Instant) -> Option<bool> {
        let (rect, inner) = self.menu_rects()?;
        let top = self.menu_top(usize::from(inner.height));
        let (fresh, focused) = (self.pointer.clicks.fresh(now), self.pointer.clicks.focused(now));
        let apart = self.menu.as_ref().and_then(|m| m.pressed).is_some_and(|(.., b)| self.released_apart(b));
        let burst = self.burst.id;
        let m = self.menu.as_mut()?;
        let row = inner.contains(at).then(|| top + usize::from(at.y - inner.y)).filter(|&i| i < m.items.len());
        let last = m.items.len().saturating_sub(1);
        match kind {
            MouseEventKind::Moved | MouseEventKind::Drag(_) => match row {
                Some(i) if i != m.cursor => m.cursor = i,
                _ => return Some(false),
            },
            MouseEventKind::ScrollDown => m.cursor = (m.cursor + 1).min(last),
            MouseEventKind::ScrollUp => m.cursor = m.cursor.saturating_sub(1),
            MouseEventKind::Down(MouseButton::Left) if rect.contains(at) => {
                m.pressed = row.map(|i| (i, fresh, burst));
                return Some(false);
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let pressed = m.pressed.take();
                // A row that sends something: only on a press of the user's, with the focus, let
                // go in a later read.
                let runs = |i: usize, armed: bool| !m.items[i].write || (armed && focused && apart);
                match row.filter(|&i| pressed.is_some_and(|(p, armed, _)| p == i && runs(i, armed))) {
                    Some(i) => {
                        let m = self.menu.take()?;
                        self.click_spent(Rect { y: at.y, height: 1, ..rect }, now);
                        self.run_menu(&m, i, now);
                    }
                    None => return Some(false),
                }
            }
            MouseEventKind::Down(_) if rect.contains(at) => return Some(false),
            MouseEventKind::Down(button) => {
                self.menu = None;
                // A right-click beside it may be on the way to another menu.
                if button == MouseButton::Left {
                    self.press_closed(inner, 1, at, now);
                }
            }
            _ => return Some(false),
        }
        Some(true)
    }

    /// A right-click in the work area at `at`: the message (or row of one sent from here) under
    /// it is selected and its menu opens. Nothing is ever sent. `false` off every message.
    pub(in crate::app) fn right_click_work(&mut self, at: Position) -> bool {
        let Some(&layout) = self.frame().pane_at(at) else { return false };
        let Some(p) = self.work.pane(layout.id) else { return false };
        let echo = p.echo_hits.borrow().iter().find(|(y, _)| *y == at.y).map(|(_, c)| *c);
        if let Some(client) = echo.filter(|_| layout.parts.messages.contains(at)) {
            return self.open_echo_menu(layout.id, client);
        }
        let Some(hit) = p.hit(at.y).filter(|_| layout.parts.messages.contains(at)) else { return false };
        let Some(ts) = self.work.timeline(p).items.get(hit.message).map(|m| m.ts) else { return false };
        self.open_message_menu(layout.id, ts)
    }
}
