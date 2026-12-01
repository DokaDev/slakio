//! The reactions popup (`K`, `:reactions`): every reaction of the selected message and who
//! reacted with it, by the keyboard, and first its author's status while it holds (the words the
//! tips say under the mouse). A message with neither is said in the status line instead.
//!
//! It sits in the middle of the pane's messages (never over the composer). It scrolls by
//! reaction, so who reacted always shows under its reaction. The status, while it shows, is a
//! first line that never scrolls; the reactions get the rows before it does. `j`/`k` (and the
//! arrows) scroll it, any other key closes it; the wheel scrolls it, a press outside it closes
//! it. Text only, as the tips.

use super::super::App;
use super::super::overlay::Layer;
use super::words;
use crate::action::{Action, LinksAction};
use crate::keymap::{Ctx, KeyChord};
use crate::text::{clip, width, wrap_kept};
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

/// The message whose reactions show, and the first reaction shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Detail {
    pub pane: PaneId,
    pub ts: Ts,
    pub top: usize,
}

/// A row of the popup, in words (sanitised).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// The author's status, on one line: who, then the status and until when.
    Status(String),
    /// A reaction: its emoji (a standard one's glyph and `:name:`, else `:name:`) and how many
    /// reacted with it.
    Reaction(String, u64),
    /// A line of who reacted with the reaction above.
    Names(String),
}

/// A reaction of the popup: its emoji, how many reacted, and the lines of who did.
struct Group {
    emoji: String,
    count: u64,
    names: Vec<String>,
}

impl Group {
    fn height(&self) -> usize {
        1 + self.names.len()
    }
}

/// The popup as it shows: where it is, its rows in view, and which reactions they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub rect: Rect,
    pub rows: Vec<Row>,
    /// The first and the last reaction in view (from 1), and how many there are.
    pub first: usize,
    pub last: usize,
    pub total: usize,
    /// It scrolls: not every reaction shows at once.
    pub scrolls: bool,
    /// The first reaction in view (from 0), and the furthest it scrolls to.
    top: usize,
    max: usize,
}

/// `text` wrapped at `w` (never inside one of `keep`), [`LINES_MAX`] lines at most, the last one
/// cut with `…`.
fn lines(text: &str, keep: &[String], w: usize) -> Vec<String> {
    let (mut out, more) = wrap_kept(text, keep, w, LINES_MAX);
    if more && let Some(last) = out.last_mut() {
        *last = ellipsis(last, w);
    }
    out
}

/// `line` cut with `…` to `w` cells.
fn ellipsis(line: &str, w: usize) -> String {
    let cut = format!("{line}\u{2026}");
    if width(&cut) <= w { cut } else { clip(&cut, w) }
}

/// The rows `room` rows show from reaction `top` on, names `w` cells wide, and the reaction
/// after the last one in view. Each reaction shows whole, with who reacted under it (never who
/// without the reaction), the first one in view cut to fit if it must be.
fn layout(groups: &[Group], top: usize, room: usize, w: usize) -> (Vec<Row>, usize) {
    let mut rows = Vec::new();
    let mut end = top;
    for g in groups.iter().skip(top) {
        let left = room - rows.len();
        if g.height() > left && end > top {
            break;
        }
        rows.push(Row::Reaction(g.emoji.clone(), g.count));
        let fit = g.names.len().min(left.saturating_sub(1));
        rows.extend(g.names[..fit].iter().cloned().map(Row::Names));
        if fit < g.names.len()
            && let Some(Row::Names(last)) = rows.last_mut()
        {
            *last = ellipsis(last, w);
        }
        end += 1;
    }
    (rows, end)
}

/// The furthest reaction `groups` scroll to in `room` rows: the first from which every one
/// left shows whole (the last one, when even that one alone does not).
fn furthest(groups: &[Group], room: usize) -> usize {
    let mut used = 0;
    let mut top = groups.len();
    while top > 0 && used + groups[top - 1].height() <= room {
        top -= 1;
        used += groups[top].height();
    }
    top.min(groups.len().saturating_sub(1))
}

impl App {
    /// `K`: the reactions of the selected message of the active pane, and its author's status;
    /// with neither, or with no message selected, the status line says so.
    pub(in crate::app) fn open_reactions(&mut self, now: Instant) {
        let selected = self.work.active().and_then(|id| {
            let p = self.work.pane(id)?;
            let tl = self.work.timeline(p);
            let (a, _) = p.range(tl)?;
            Some((id, tl.items[a].ts))
        });
        let parts = selected.and_then(|(pane, ts)| self.reaction_parts(pane, ts, usize::from(WIDTH_MAX)));
        match selected.filter(|_| parts.is_some_and(|(status, groups)| status.is_some() || !groups.is_empty())) {
            Some((pane, ts)) => {
                self.tips.detail = Some(Detail { pane, ts, top: 0 });
                self.tips.hush();
            }
            None if selected.is_none() => self.info(Msg::Label(Label::StatusNoMessage), now),
            None => self.info(Msg::Label(Label::StatusNoReactions), now),
        }
    }

    /// What the popup over message `ts` of `pane` says, its text `w` cells wide: the author's
    /// status on one line (cut with `…`), and each reaction with who reacted.
    fn reaction_parts(&self, pane: PaneId, ts: Ts, w: usize) -> Option<(Option<String>, Vec<Group>)> {
        let p = self.work.pane(pane)?;
        let ws = p.target.workspace();
        let m = self.work.timeline(p).items.iter().find(|m| m.ts == ts)?;
        let status = self.model.user(ws, &m.user).and_then(|u| u.status.as_ref());
        let now = self.now_ts().0 / 1_000_000;
        let status = status.and_then(|s| words::status_line(&self.i18n, &self.zone, s, now)).map(|line| {
            let you = self.i18n.label(Label::TipYouName);
            let author: &str = if m.own { you.as_ref() } else { m.author.as_str() };
            clip(&format!("{author} \u{b7} {line}"), w)
        });
        let groups = (self.drawn_reactions(&p.target, m).iter())
            .map(|r| {
                let name = r.name.as_str();
                let emoji = match crate::emoji::get(name) {
                    Some(glyph) => format!("{glyph} :{name}:"),
                    None => format!(":{name}:"),
                };
                let who = words::reactors(&self.model, ws, r, usize::MAX);
                let keep = words::kept(&self.i18n, &who);
                let names = lines(&words::names_line(&self.i18n, &who), &keep, w.saturating_sub(2));
                Group { emoji, count: who.total, names }
            })
            .collect();
        Some((status, groups))
    }

    /// The popup while it shows.
    pub(crate) fn reactions_popup(&self) -> Option<View> {
        let d = self.tips.detail.filter(|_| !crate::screen::too_small(self.size))?;
        let bounds = self.frame().pane(d.pane)?.parts.messages;
        let w = bounds.width.min(WIDTH_MAX);
        if w < 10 || bounds.height < 3 {
            return None;
        }
        let (status, groups) = self.reaction_parts(d.pane, d.ts, usize::from(w - 4))?;
        let need = usize::from(status.is_some()) + groups.iter().map(Group::height).sum::<usize>();
        let h = u16::try_from(need).unwrap_or(u16::MAX).saturating_add(2).min(bounds.height);
        let rect =
            Rect { x: bounds.x + (bounds.width - w) / 2, y: bounds.y + (bounds.height - h) / 2, width: w, height: h };
        // The author's status is a first line that never scrolls, kept while every reaction
        // still fits whole under it (so it never comes and goes as the popup scrolls); the
        // reactions get the rows before it does.
        let tallest = groups.iter().map(Group::height).max().unwrap_or(0);
        let header = status.filter(|_| usize::from(h - 2) > tallest);
        let room = usize::from(h - 2) - usize::from(header.is_some());
        let max = furthest(&groups, room);
        let top = d.top.min(max);
        let (mut rows, end) = layout(&groups, top, room, usize::from(w - 6));
        if let Some(line) = header {
            rows.insert(0, Row::Status(line));
        }
        let scrolls = max > 0;
        Some(View { rect, rows, first: top + 1, last: end, total: groups.len(), scrolls, top, max })
    }

    /// The popup goes once it can no longer be drawn (its message left the timeline, its pane
    /// is gone or shows another conversation, its area is too small), so it never takes a key,
    /// the wheel or the hover unseen; so do the emoji picker and the action menu once their message
    /// has gone.
    pub(in crate::app) fn forget_unseen_reactions(&mut self) {
        if self.tips.detail.is_some() && self.reactions_popup().is_none() {
            self.tips.detail = None;
        }
        self.forget_unseen_pick();
        self.forget_unseen_menu();
    }

    /// The popup is the top one.
    pub(in crate::app) fn reactions_on_top(&self) -> bool {
        self.layers(None).first() == Some(&Layer::Reactions)
    }

    /// Scroll the popup `by` reactions (down when positive), as far as they go.
    fn scroll_reactions(&mut self, by: isize) {
        let view = self.reactions_popup();
        if let (Some(d), Some(v)) = (self.tips.detail.as_mut(), view) {
            d.top = v.top.saturating_add_signed(by).min(v.max);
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
        let rect = self.reactions_popup().map(|v| v.rect);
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
