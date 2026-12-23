//! The mouse over the list of people, or of emoji. A click picks whom it is pressed and let go on, by a hand:
//! only once the same people have been on the same rows for [`LINK_SETTLE`] before the press,
//! and with the release read apart from it ([`App::released_apart`]); a press sooner only
//! highlights them. The wheel over the list scrolls it, whoever is highlighted staying so (a
//! trackpad still coasting when it opens chooses no one). A press outside only closes it, and
//! presses nothing under it; on a Send button it says so. Beside a list of emoji it also does what
//! it does there.

use super::view::MentionView;
use crate::app::App;
use crate::app::mouse::LINK_SETTLE;
use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use slakio_core::i18n::{Label, Msg};
use std::time::Instant;

/// A left press on someone, that a release on them picks: who, and the burst it was read in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Press {
    person: usize,
    burst: u64,
}

impl App {
    /// `m` over the screen while the list shows: `None` when it is not the list's, else whether
    /// the screen changed.
    pub(in crate::app) fn mention_mouse(&mut self, m: MouseEvent, now: Instant) -> Option<bool> {
        let v = self.mention_view()?;
        // Anything but a move comes before a key kept, wherever it is.
        if m.kind != MouseEventKind::Moved {
            self.mention_give_up();
        }
        let at = Position { x: m.column, y: m.row };
        let inside = v.rect.contains(at);
        match m.kind {
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if inside => {
                self.mention_wheel(m.kind == MouseEventKind::ScrollDown);
            }
            // Nothing was at stake for an `Enter`, nor is for this press: it does what it does there.
            MouseEventKind::Down(_) if !inside && self.emoji_offered().is_some() => {
                self.mention_leave(now);
                return None;
            }
            MouseEventKind::Down(button) if !inside => {
                self.mention_leave(now);
                let send = self.frame().pane_at(at).and_then(|p| p.parts.send).is_some_and(|b| b.contains(at));
                if send && button == MouseButton::Left && self.messages_allowed() {
                    // Said now: the next click sends.
                    self.mention_missed();
                    self.info(Msg::Label(Label::MentionNoOneClick), now);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let Some(person) = v.person_at(at) else { return Some(false) };
                let armed = self.mention_settled(&v, now);
                let press = Press { person, burst: self.burst.id };
                let list = self.mentions.list.as_mut()?;
                list.choose(person);
                list.press = armed.then_some(press);
            }
            // Dragged off whoever was pressed: letting go picks no one.
            MouseEventKind::Drag(MouseButton::Left) => {
                let list = self.mentions.list.as_mut()?;
                list.press = list.press.filter(|p| v.person_at(at) == Some(p.person));
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let press = self.mentions.list.as_mut()?.press.take()?;
                if self.released_apart(press.burst)
                    && v.person_at(at) == Some(press.person)
                    && self.mention_settled(&v, now)
                {
                    self.click_spent(Rect { y: at.y, height: 1, ..v.rect }, now);
                    match self.emoji_offered() {
                        Some(_) => self.emoji_pick_offered(press.person, now),
                        None => self.mention_pick(press.person, now),
                    }
                }
            }
            MouseEventKind::Down(_) => return Some(false),
            _ => return None,
        }
        Some(true)
    }

    /// The people of `v` are on the rows drawn last, and have been for [`LINK_SETTLE`].
    fn mention_settled(&self, v: &MentionView, now: Instant) -> bool {
        let Some(list) = self.mention_shown() else { return false };
        let drawn = list.drawn.borrow();
        let same = drawn.as_ref().filter(|d| (&d.view.shown, d.view.rows) == (&v.shown, v.rows));
        same.is_some_and(|d| now.saturating_duration_since(d.view_since) >= LINK_SETTLE)
    }
}
