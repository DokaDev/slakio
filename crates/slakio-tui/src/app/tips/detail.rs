//! The reactions popup (`K`, `:reactions`): every reaction of the selected message and who
//! reacted with it, by the keyboard, and first its author's status while it holds (the words the
//! tips say under the mouse). A message with neither is said in the status line instead.
//!
//! It sits in the middle of the pane's messages (never over the composer). `j`/`k` (and the
//! arrows) scroll it, any other key closes it; the wheel scrolls it, a press outside it closes
//! it. Text only, as the tips.

use super::super::App;
use super::super::overlay::Layer;
use super::words;
use crate::action::{Action, LinksAction};
use crate::keymap::{Ctx, KeyChord};
use crate::text::{clip, width, wrap};
use ratatui::crossterm::event::MouseEventKind;
use ratatui::layout::{Position, Rect};
use slakio_core::i18n::{Label, Msg};
use slakio_core::layout::PaneId;
use slakio_core::model::Ts;
use std::time::Instant;

/// The widest the popup is.
const WIDTH_MAX: u16 = 56;
/// The most lines one text of it takes (the last one cut with `…`).
const LINES_MAX: usize = 3;

/// The message whose reactions show, and the first row shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Detail {
    pub pane: PaneId,
    pub ts: Ts,
    pub top: usize,
}

/// A row of the popup, in words (sanitised).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// A line of the author's status: who, then the status and until when.
    Status(String),
    /// A reaction: its emoji (a standard one's glyph and `:name:`, else `:name:`) and how many
    /// reacted with it.
    Reaction(String, u64),
    /// A line of who reacted with the reaction above.
    Names(String),
}

/// `text` wrapped at `w`, [`LINES_MAX`] lines at most, the last one cut with `…`.
fn lines(text: &str, w: usize) -> Vec<String> {
    let (mut out, more) = wrap(text, w, LINES_MAX);
    if more && let Some(last) = out.last_mut() {
        let cut = format!("{last}…");
        *last = if width(&cut) <= w { cut } else { clip(&cut, w) };
    }
    out
}

impl App {
    /// `K`: the reactions of the selected message of the active pane, and its author's status;
    /// with neither, the status line says so.
    pub(in crate::app) fn open_reactions(&mut self, now: Instant) {
        let selected = self.work.active().and_then(|id| {
            let p = self.work.pane(id)?;
            let tl = self.work.timeline(p);
            let (a, _) = p.range(tl)?;
            Some((id, tl.items[a].ts))
        });
        let rows = selected.and_then(|(pane, ts)| self.reaction_rows(pane, ts, usize::from(WIDTH_MAX)));
        match selected.filter(|_| rows.is_some_and(|r| !r.is_empty())) {
            Some((pane, ts)) => {
                self.tips.detail = Some(Detail { pane, ts, top: 0 });
                self.tips.hush();
            }
            None => self.info(Msg::Label(Label::StatusNoReactions), now),
        }
    }

    /// The rows of the popup over message `ts` of `pane`, its text `w` cells wide.
    fn reaction_rows(&self, pane: PaneId, ts: Ts, w: usize) -> Option<Vec<Row>> {
        let p = self.work.pane(pane)?;
        let ws = p.target.workspace();
        let m = self.work.timeline(p).items.iter().find(|m| m.ts == ts)?;
        let mut rows = Vec::new();
        let status = self.model.user(ws, &m.user).and_then(|u| u.status.as_ref());
        let now = self.now_ts().0 / 1_000_000;
        if let Some(line) = status.and_then(|s| words::status_line(&self.i18n, &self.zone, s, now)) {
            let you = self.i18n.label(Label::TipYouName);
            let author: &str = if m.own { you.as_ref() } else { m.author.as_str() };
            rows.extend(lines(&format!("{author} \u{b7} {line}"), w).into_iter().map(Row::Status));
        }
        for r in &m.reactions {
            let name = r.name.as_str();
            let emoji = match crate::emoji::get(name) {
                Some(glyph) => format!("{glyph} :{name}:"),
                None => format!(":{name}:"),
            };
            let who = words::reactors(&self.model, ws, r, usize::MAX);
            rows.push(Row::Reaction(emoji, who.total));
            let names = words::names_line(&self.i18n, &who);
            rows.extend(lines(&names, w.saturating_sub(2)).into_iter().map(Row::Names));
        }
        Some(rows)
    }

    /// The popup while it shows: where it is, its rows, and the first row shown.
    pub(crate) fn reactions_popup(&self) -> Option<(Rect, Vec<Row>, usize)> {
        let d = self.tips.detail.filter(|_| !crate::screen::too_small(self.size))?;
        let bounds = self.frame().pane(d.pane)?.parts.messages;
        let w = bounds.width.min(WIDTH_MAX);
        if w < 10 || bounds.height < 3 {
            return None;
        }
        let rows = self.reaction_rows(d.pane, d.ts, usize::from(w - 4))?;
        let h = (rows.len() as u16).saturating_add(2).min(bounds.height);
        let rect =
            Rect { x: bounds.x + (bounds.width - w) / 2, y: bounds.y + (bounds.height - h) / 2, width: w, height: h };
        let top = d.top.min(rows.len().saturating_sub(usize::from(h - 2)));
        Some((rect, rows, top))
    }

    /// The popup goes once it can no longer be drawn (its message left the timeline, its pane
    /// is gone or shows another conversation, its area is too small), so it never takes a key,
    /// the wheel or the hover unseen.
    pub(in crate::app) fn forget_unseen_reactions(&mut self) {
        if self.tips.detail.is_some() && self.reactions_popup().is_none() {
            self.tips.detail = None;
        }
    }

    /// The popup is the top one.
    pub(in crate::app) fn reactions_on_top(&self) -> bool {
        self.layers(None).first() == Some(&Layer::Reactions)
    }

    /// Scroll the popup `by` rows (down when positive), as far as its rows go.
    fn scroll_reactions(&mut self, by: isize) {
        let top = self.reactions_popup().map(|(_, _, top)| top);
        let max = self.reactions_popup().map(|(r, rows, _)| rows.len().saturating_sub(usize::from(r.height - 2)));
        if let (Some(d), Some(top), Some(max)) = (self.tips.detail.as_mut(), top, max) {
            d.top = top.saturating_add_signed(by).min(max);
        }
    }

    /// A key while the popup is up: the list's `j`/`k` ([`Ctx::Links`]) scroll it; any other key
    /// closes it. No key goes on to the rest of the app.
    pub(in crate::app) fn detail_key(&mut self, key: KeyChord) {
        let bound = self.keymap.bindings(Ctx::Links).find(|(k, _)| *k == [key]).map(|(_, a)| a);
        match bound {
            Some(Action::Links(LinksAction::Down)) => self.scroll_reactions(1),
            Some(Action::Links(LinksAction::Up)) => self.scroll_reactions(-1),
            _ => self.tips.detail = None,
        }
    }

    /// The mouse while the popup is up: the wheel scrolls it, a press outside it closes it,
    /// anything else changes nothing. `None` when it is not the top popup.
    pub(in crate::app) fn detail_mouse(&mut self, kind: MouseEventKind, at: Position) -> Option<bool> {
        if !self.reactions_on_top() {
            return None;
        }
        let rect = self.reactions_popup().map(|(r, _, _)| r);
        match kind {
            MouseEventKind::ScrollDown => self.scroll_reactions(1),
            MouseEventKind::ScrollUp => self.scroll_reactions(-1),
            MouseEventKind::Down(_) if rect.is_some_and(|r| r.contains(at)) => return Some(false),
            MouseEventKind::Down(_) => self.tips.detail = None,
            _ => return Some(false),
        }
        Some(true)
    }
}
