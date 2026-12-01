//! The emoji picker (`e`, `:react` alone, the palette's "React to message…"): a popup over the
//! selected message that lists what it may be reacted with ([`items`]) and sends the one picked
//! through [`App::react_to`], as a chip clicked does: the user's own reaction is taken back,
//! another one added. It opens with the message's own reactions first, so `e` then `Enter` joins
//! or leaves the first one.
//!
//! What is typed searches (text: Hangul typed is text, a paste is inserted with its line breaks
//! and other control and format characters left out, so it never acts as `Enter`). The arrows, `Tab` and
//! `Ctrl+N` move the highlight; `Enter` picks it and closes the picker (a held `Enter` sends
//! once); `Esc` or `Ctrl+C` closes it. A click picks the emoji it is pressed and let go on (the
//! same one still under the pointer); the wheel moves the highlight a row; a press outside closes it. It goes by itself once its
//! message or pane is gone. While no reaction may be sent it does not open (it says why).

mod items;
mod view;

pub use items::{Block, CUSTOM_MAX, FREQUENT, Item, RESULTS_MAX, Section, flat, search};
pub use view::{Cell, Face, LIST_MAX, Line, PickView};

use super::App;
use crate::action::EmojiPickAction;
use crate::keymap::KeyChord;
use ratatui::crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Position;
use slakio_core::emoji_name::EmojiName;
use slakio_core::i18n::{Label, Msg};
use slakio_core::images::emoji::format as emoji_format;
use slakio_core::layout::PaneId;
use slakio_core::model::{Target, Ts};
use slakio_core::sanitize::Remote;
use std::time::Instant;

/// The most characters typed.
pub const TYPED_MAX: usize = 100;

/// The open picker: the message it reacts to, what is typed, and where the highlight is.
#[derive(Clone, Debug)]
pub(crate) struct EmojiPick {
    pane: PaneId,
    target: Target,
    ts: Ts,
    query: String,
    /// The highlighted emoji (its index in the list, [`flat`]).
    at: usize,
    /// The first line of the list shown.
    top: usize,
    /// The emoji a left press went down on (its index and name): let go on it, it is picked.
    pressed: Option<(usize, String)>,
}

impl App {
    /// What is typed in the picker, while it is open.
    pub fn emoji_pick_query(&self) -> Option<&str> {
        self.reacting.pick.as_ref().map(|p| p.query.as_str())
    }

    /// Open the picker over the selected message of the active pane. While no reaction may be
    /// sent, or with no message selected, the status line says so instead.
    pub(in crate::app) fn open_emoji_pick(&mut self, now: Instant) {
        if !self.writes_allowed() {
            self.warn(self.writes_off_why(), now);
            return;
        }
        let selected = self.work.active().and_then(|id| {
            let p = self.work.pane(id)?;
            let tl = self.work.timeline(p);
            Some((id, p.target.clone(), tl.items.get(p.selected_index(tl)?)?.ts))
        });
        let Some((pane, target, ts)) = selected else {
            self.info(Msg::Label(Label::StatusNoMessage), now);
            return;
        };
        (self.help, self.switcher) = (None, None);
        self.cmdline.close();
        self.tips.hush();
        self.emoji_use.want(target.workspace());
        self.reacting.pick = Some(EmojiPick { pane, target, ts, query: String::new(), at: 0, top: 0, pressed: None });
    }

    /// A key typed in the picker's search line.
    pub(in crate::app) fn emoji_pick_key(&mut self, key: KeyChord) {
        match key.code {
            KeyCode::Char(c) if !key.mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                self.emoji_pick_insert(c.encode_utf8(&mut [0; 4]));
            }
            KeyCode::Backspace => {
                if let Some(p) = self.reacting.pick.as_mut() {
                    p.query.pop();
                    (p.at, p.top) = (0, 0);
                }
            }
            _ => {}
        }
    }

    /// Type `text` in the picker's search line (a paste too): control characters, line breaks
    /// among them, and format characters (bidi controls among them) are left out.
    pub(in crate::app) fn emoji_pick_insert(&mut self, text: &str) {
        let Some(p) = self.reacting.pick.as_mut() else { return };
        let room = TYPED_MAX.saturating_sub(p.query.chars().count());
        p.query.extend(text.chars().filter(|c| !c.is_control() && !emoji_format(*c)).take(room));
        (p.at, p.top) = (0, 0);
    }

    pub(in crate::app) fn emoji_pick_action(&mut self, a: EmojiPickAction, now: Instant) {
        let count = self.emoji_pick_blocks().map_or(0, |(_, b)| flat(&b).count());
        let Some(p) = self.reacting.pick.as_mut() else { return };
        match a {
            EmojiPickAction::Pick => return self.pick_highlighted(now),
            EmojiPickAction::Close => return self.reacting.pick = None,
            EmojiPickAction::Next => p.at = (p.at + 1).min(count.saturating_sub(1)),
            EmojiPickAction::Prev => p.at = p.at.min(count.saturating_sub(1)).saturating_sub(1),
            EmojiPickAction::Clear => (p.query, p.at, p.top) = (String::new(), 0, 0),
            EmojiPickAction::Down => self.pick_row(true),
            EmojiPickAction::Up => self.pick_row(false),
        }
        self.keep_pick_top();
    }

    /// The highlight to the nearest emoji of the next row down (`down`) or up, if there is one.
    fn pick_row(&mut self, down: bool) {
        let Some(v) = self.emoji_pick_view() else { return };
        let Some((line, x)) = v.place(v.at) else { return };
        let next = if down {
            v.lines.iter().skip(line + 1).find_map(|l| l.nearest(x))
        } else {
            v.lines[..line].iter().rev().find_map(|l| l.nearest(x))
        };
        if let (Some(i), Some(p)) = (next, self.reacting.pick.as_mut()) {
            p.at = i;
        }
    }

    /// Keep the list scrolled where it is drawn (the highlight in view).
    fn keep_pick_top(&mut self) {
        let view = self.emoji_pick_view();
        if let (Some(v), Some(p)) = (view, self.reacting.pick.as_mut()) {
            (p.at, p.top) = (v.at, v.top);
        }
    }

    /// The highlighted emoji, as drawn, sent and the picker closed. While the picker is not
    /// drawn (the screen too small) nothing is picked.
    fn pick_highlighted(&mut self, now: Instant) {
        // Nothing found: nothing to pick, the picker stays.
        let Some(item) = self.emoji_pick_view().and_then(|v| v.items.get(v.at).cloned()) else { return };
        self.pick_item(item, now);
    }

    /// `item` sent (the user's own taken back, another one added), and the picker closed.
    fn pick_item(&mut self, item: Item, now: Instant) {
        let Some(pick) = self.reacting.pick.take() else { return };
        match EmojiName::parse(&item.name) {
            Some(name) => {
                self.react_to(pick.pane, pick.ts, name, !item.mine, now);
            }
            None => {
                let emoji = crate::text::clip(&format!(":{}:", Remote::new(&item.name).line().as_str()), 24);
                self.warn(Msg::ReactUnsendable { emoji }, now);
            }
        }
    }

    /// The mouse over the picker. `true` when the screen changed.
    pub(in crate::app) fn emoji_pick_mouse(&mut self, m: MouseEvent, now: Instant) -> bool {
        let Some(v) = self.emoji_pick_view() else { return false };
        let at = Position { x: m.column, y: m.row };
        let hit = v.item_at(at);
        let Some(p) = self.reacting.pick.as_mut() else { return false };
        match m.kind {
            MouseEventKind::ScrollDown => self.emoji_pick_action(EmojiPickAction::Down, now),
            MouseEventKind::ScrollUp => self.emoji_pick_action(EmojiPickAction::Up, now),
            MouseEventKind::Down(MouseButton::Left) if !v.rect.contains(at) => self.reacting.pick = None,
            MouseEventKind::Down(MouseButton::Left) => {
                p.pressed = hit.and_then(|i| Some((i, v.items.get(i)?.name.clone())));
                let Some(i) = hit else { return false };
                p.at = i;
            }
            // Dragged off the emoji pressed: letting go picks nothing.
            MouseEventKind::Drag(MouseButton::Left) if p.pressed.as_ref().is_some_and(|(i, _)| hit != Some(*i)) => {
                p.pressed = None;
            }
            // Let go on the emoji pressed, the same one still there (the list or the highlight may
            // have moved meanwhile): that one is sent.
            MouseEventKind::Up(MouseButton::Left) => {
                let Some((_, name)) = p.pressed.take() else { return false };
                if let Some(item) = hit.and_then(|i| v.items.get(i)).filter(|item| item.name == name) {
                    self.pick_item(item.clone(), now);
                }
            }
            _ => return false,
        }
        true
    }

    /// The picker goes once its message is gone (its pane closed, or showing another
    /// conversation), so it never takes a key unseen.
    pub(in crate::app) fn forget_unseen_pick(&mut self) {
        if self.reacting.pick.is_some() && self.emoji_pick_blocks().is_none() {
            self.reacting.pick = None;
        }
    }
}

#[cfg(test)]
mod tests;
