//! The mouse over the emoji picker. The wheel moves the highlight a row; a press outside closes
//! the picker. A click picks what was on screen where it landed, never an emoji the list only
//! just brought there, as a reaction chip does ([`LINK_SETTLE`]):
//!
//! * a press picks nothing, only highlights, unless the list as it is now is the list last drawn,
//!   and that has stayed as it is (the same emoji in the same places) for [`LINK_SETTLE`]: a
//!   wheel turn or a list that changed (typed words, a reaction, the workspace's own emoji
//!   coming) just before the click, or queued with it, makes it a highlight;
//! * the wheel, a drag off the emoji or a list that changed between press and release ends the
//!   press;
//! * the release picks only over the emoji pressed (the same name).

use super::super::App;
use super::view::{Built, PickView};
use crate::action::EmojiPickAction;
use crate::app::mouse::LINK_SETTLE;
use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use std::rc::Rc;
use std::time::Instant;

/// The list as shown: what it holds, its first line, where it is.
#[derive(Clone, Debug)]
pub struct Shown {
    built: Rc<Built>,
    top: usize,
    list: Rect,
}

impl Shown {
    fn of(v: &PickView) -> Self {
        Self { built: Rc::clone(&v.built), top: v.top, list: v.list }
    }

    /// The same emoji in the same places.
    fn same(&self, other: &Shown) -> bool {
        Rc::ptr_eq(&self.built, &other.built) && self.top == other.top && self.list == other.list
    }
}

/// A left press on an emoji that a release on it picks.
#[derive(Clone, Debug)]
pub struct Press {
    at: usize,
    name: String,
    shown: Shown,
}

impl App {
    /// The picker drawn at `now` as `v`: when it shows other emoji, or the same ones elsewhere,
    /// than the frame before, the list moved then.
    pub(crate) fn emoji_pick_drawn(&self, v: &PickView, now: Instant) {
        let Some(p) = self.reacting.pick.as_ref() else { return };
        let shown = Shown::of(v);
        let mut drawn = p.drawn.borrow_mut();
        if !drawn.as_ref().is_some_and(|d| d.same(&shown)) {
            *drawn = Some(shown);
            p.moved.set(Some(now));
        }
    }

    /// The list as it is now (`v`) is the one drawn, unchanged for [`LINK_SETTLE`] at `now`.
    fn pick_settled(&self, v: &PickView, now: Instant) -> bool {
        let Some(p) = self.reacting.pick.as_ref() else { return false };
        let seen = p.drawn.borrow().as_ref().is_some_and(|d| d.same(&Shown::of(v)));
        seen && p.moved.get().is_none_or(|t| now.saturating_duration_since(t) >= LINK_SETTLE)
    }

    /// The mouse over the picker. `true` when the screen changed.
    pub(in crate::app) fn emoji_pick_mouse(&mut self, m: MouseEvent, now: Instant) -> bool {
        // The pointer moving (and any other button) does nothing here: nothing to look up.
        let wanted = matches!(
            m.kind,
            MouseEventKind::ScrollDown
                | MouseEventKind::ScrollUp
                | MouseEventKind::Down(MouseButton::Left)
                | MouseEventKind::Drag(MouseButton::Left)
                | MouseEventKind::Up(MouseButton::Left)
        );
        if !wanted {
            return false;
        }
        let Some(v) = self.emoji_pick_view() else { return false };
        let at = Position { x: m.column, y: m.row };
        let hit = v.item_at(at);
        let settled = self.pick_settled(&v, now);
        let Some(p) = self.reacting.pick.as_mut() else { return false };
        match m.kind {
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                p.pressed = None;
                let down = m.kind == MouseEventKind::ScrollDown;
                self.emoji_pick_action(if down { EmojiPickAction::Down } else { EmojiPickAction::Up }, now);
            }
            MouseEventKind::Down(MouseButton::Left) if !v.rect.contains(at) => {
                self.reacting.pick = None;
                self.press_closed(v.rect, 1, at, now);
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let press =
                    |i: usize| Some(Press { at: i, name: v.built.items.get(i)?.name.clone(), shown: Shown::of(&v) });
                p.pressed = hit.filter(|_| settled).and_then(press);
                let Some(i) = hit else { return false };
                (p.at, p.chosen) = (i, v.id(i));
            }
            // Dragged off the emoji pressed: letting go picks nothing.
            MouseEventKind::Drag(MouseButton::Left) if p.pressed.as_ref().is_some_and(|pr| hit != Some(pr.at)) => {
                p.pressed = None;
            }
            // Let go on the emoji pressed, the list as it was (the highlight may have moved
            // meanwhile): that one is sent.
            MouseEventKind::Up(MouseButton::Left) => {
                let Some(press) = p.pressed.take() else { return false };
                let same = press.shown.same(&Shown::of(&v)) && settled;
                let item = hit.and_then(|i| v.built.items.get(i)).filter(|item| same && item.name == press.name);
                if let Some(item) = item {
                    self.pick_item(item.clone(), now);
                    // It stays open where what was picked may not go out.
                    if self.reacting.pick.is_none() {
                        self.click_spent(Rect { y: at.y, height: 1, ..v.rect }, now);
                    }
                }
            }
            _ => return false,
        }
        true
    }
}
