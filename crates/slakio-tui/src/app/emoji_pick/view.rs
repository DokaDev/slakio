//! Where the emoji picker is drawn, which the drawing, the keys that move by row and the mouse
//! all read: a box near the top, as wide as the palette, the search line, a rule, then the
//! list. A section is its label on a line of its own, then its emoji side by side ([`Cell`]s,
//! as many rows as they take); results are one to a line. The list scrolls so the highlighted
//! emoji always shows, with its section's label when it is on the section's first row.

use super::super::App;
use super::items::{Block, Inputs, Item, Section, flat};
use crate::emoji;
use crate::screen;
use crate::text::{clip, width};
use ratatui::layout::{Position, Rect};
use slakio_core::i18n::Label;
use slakio_core::images::emoji::Custom;
use slakio_core::model::WorkspaceId;
use slakio_core::sanitize::Remote;
use std::rc::Rc;

/// The most lines of the list shown at once.
pub const LIST_MAX: u16 = 16;

/// Cells between two emoji of a row.
pub const GAP: u16 = 2;

/// The most cells a name drawn as text takes.
pub const NAME_MAX: usize = 32;

/// How an emoji is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Face {
    /// A standard emoji (or a workspace's alias of one): its glyph.
    Glyph(&'static str),
    /// A workspace's own picture, at this address (pictures on): two cells.
    Picture(String),
    /// `:name:`, sanitised and cut to [`NAME_MAX`].
    Text(String),
}

impl Face {
    pub fn width(&self) -> u16 {
        match self {
            Face::Glyph(g) => width(g) as u16,
            Face::Picture(_) => 2,
            Face::Text(t) => width(t) as u16,
        }
    }
}

/// An emoji of a row: the item, and its place along the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub item: usize,
    pub x: u16,
    pub w: u16,
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Head(Section),
    Cells(Vec<Cell>),
    Note(Label),
    /// A result, on a line of its own.
    Item(usize),
}

impl Line {
    /// Where item `i` is on this line, if it is.
    fn place(&self, i: usize) -> Option<u16> {
        match self {
            Line::Cells(cells) => cells.iter().find(|c| c.item == i).map(|c| c.x),
            Line::Item(item) if *item == i => Some(0),
            _ => None,
        }
    }

    /// The item of this line nearest `x`.
    fn nearest(&self, x: u16) -> Option<usize> {
        match self {
            Line::Cells(cells) => cells.iter().min_by_key(|c| c.x.abs_diff(x)).map(|c| c.item),
            Line::Item(item) => Some(*item),
            _ => None,
        }
    }
}

/// The picker's list as built for [`Inputs`]: kept while they stay the same, so neither a key
/// that only moves the highlight, nor the pointer, nor a frame searches or lays it out again.
#[derive(Debug)]
pub struct Built {
    pub inputs: Inputs,
    /// Every emoji listed, in order.
    pub items: Vec<Item>,
    /// The section of each emoji listed.
    pub sections: Vec<Section>,
    /// Its lines, in a list as wide as [`Inputs::size`] makes it.
    pub lines: Vec<Line>,
}

/// The picker as it shows.
#[derive(Clone, Debug)]
pub struct PickView {
    pub ws: WorkspaceId,
    /// The list.
    pub built: Rc<Built>,
    pub rect: Rect,
    /// The search line (inside the border).
    pub input: Rect,
    /// Where the list's lines go.
    pub list: Rect,
    /// The first line shown.
    pub top: usize,
    /// Where the highlight is drawn: the emoji last chosen, or where it was when that one is
    /// no longer listed (then `lost`).
    pub at: usize,
    /// The emoji last chosen is no longer listed (or none was): nothing is highlighted, and
    /// `Enter` picks nothing until the highlight moves.
    pub lost: bool,
}

impl PickView {
    /// The line item `i` is on, and where along it.
    pub fn place(&self, i: usize) -> Option<(usize, u16)> {
        self.built.lines.iter().enumerate().find_map(|(k, l)| Some((k, l.place(i)?)))
    }

    /// The highlighted emoji, unless the one chosen is no longer listed.
    pub fn highlighted(&self) -> Option<usize> {
        (!self.lost).then_some(self.at)
    }

    /// Which emoji item `i` is: its section and name.
    pub fn id(&self, i: usize) -> Option<(Section, String)> {
        Some((*self.built.sections.get(i)?, self.built.items.get(i)?.name.clone()))
    }

    /// The emoji nearest the highlight on the next row down (`down`) or up, if there is one.
    pub fn row(&self, down: bool) -> Option<usize> {
        let (line, x) = self.place(self.at)?;
        if down {
            self.built.lines.iter().skip(line + 1).find_map(|l| l.nearest(x))
        } else {
            self.built.lines[..line].iter().rev().find_map(|l| l.nearest(x))
        }
    }

    /// The emoji drawn at `at`, if one is.
    pub fn item_at(&self, at: Position) -> Option<usize> {
        if !self.list.contains(at) {
            return None;
        }
        let line = self.built.lines.get(self.top + usize::from(at.y - self.list.y))?;
        let x = at.x - self.list.x;
        match line {
            Line::Cells(cells) => cells.iter().find(|c| (c.x..c.x + c.w).contains(&x)).map(|c| c.item),
            Line::Item(i) => Some(*i),
            _ => None,
        }
    }
}

/// The lines `blocks` take in a list `room` cells wide, each emoji `w` cells (with its count).
pub fn lines(blocks: &[Block], room: u16, w: impl Fn(&Item) -> u16) -> Vec<Line> {
    let mut out = Vec::new();
    let mut i = 0;
    for b in blocks {
        out.push(Line::Head(b.section));
        out.extend(b.note.map(Line::Note));
        if b.section == Section::Results {
            out.extend((i..i + b.items.len()).map(Line::Item));
            i += b.items.len();
            continue;
        }
        let (mut row, mut x) = (Vec::new(), 0);
        for item in &b.items {
            let cw = w(item).clamp(1, room.max(1));
            if !row.is_empty() && x + cw > room {
                out.push(Line::Cells(std::mem::take(&mut row)));
                x = 0;
            }
            row.push(Cell { item: i, x, w: cw });
            (x, i) = (x + cw + GAP, i + 1);
        }
        if !row.is_empty() {
            out.push(Line::Cells(row));
        }
    }
    out
}

/// The first line shown of `lines` in `h` rows, from `top`, so that line `at` shows (with the
/// label over it when it is its section's first row).
fn scrolled(lines: &[Line], h: usize, top: usize, at: usize) -> usize {
    let mut top = top.min(at);
    if top == at && at > 0 && h > 1 && matches!(lines[at - 1], Line::Head(_)) {
        top = at - 1;
    }
    if at >= top + h {
        top = at + 1 - h;
    }
    top.min(lines.len().saturating_sub(h))
}

impl App {
    /// How emoji `name` of workspace `ws` is drawn ([`Face`]).
    pub fn emoji_face(&self, ws: &WorkspaceId, name: &str) -> Face {
        if let Some(glyph) = emoji::get(name) {
            return Face::Glyph(glyph);
        }
        let text = || Face::Text(clip(&format!(":{}:", Remote::new(name).line().as_str()), NAME_MAX));
        match self.images.customs.lookup(ws, name) {
            Some(Custom::Standard(s)) => emoji::get(s).map_or_else(text, Face::Glyph),
            Some(Custom::Picture(address)) if self.images.on => Face::Picture(address.clone()),
            _ => text(),
        }
    }

    /// The cells emoji `item` of workspace `ws` takes in a row: its face, and its count.
    fn cell_width(&self, ws: &WorkspaceId, item: &Item) -> u16 {
        let count = if item.count > 0 { 1 + item.count.to_string().len() as u16 } else { 0 };
        self.emoji_face(ws, &item.name).width() + count
    }

    /// The picker's list now: built again only when what it is built from changed ([`Built`]);
    /// `None` while it is closed or its message is gone.
    pub(crate) fn emoji_pick_built(&self) -> Option<Rc<Built>> {
        let inputs = self.emoji_pick_inputs()?;
        let pick = self.reacting.pick.as_ref()?;
        if let Some(built) = pick.built.borrow().as_ref().filter(|b| b.inputs == inputs) {
            return Some(Rc::clone(built));
        }
        pick.builds.set(pick.builds.get() + 1);
        let blocks = self.emoji_pick_blocks(&inputs);
        let list_w = screen::palette_width(inputs.size.width).saturating_sub(4);
        let lines = lines(&blocks, list_w, |item| self.cell_width(&inputs.ws, item));
        let sections = blocks.iter().flat_map(|b| b.items.iter().map(|_| b.section)).collect();
        let items = flat(&blocks).cloned().collect();
        let built = Rc::new(Built { inputs, items, sections, lines });
        *pick.built.borrow_mut() = Some(Rc::clone(&built));
        Some(built)
    }

    /// Where the picker is drawn now, and what it shows (`None` when it is closed, its message
    /// is gone, or the screen is too small for it).
    pub fn emoji_pick_view(&self) -> Option<PickView> {
        let pick = self.reacting.pick.as_ref()?;
        let size = self.size;
        if size.height < 10 || size.width < 24 || screen::too_small(size) {
            return None;
        }
        let built = self.emoji_pick_built()?;
        let w = screen::palette_width(size.width);
        let (x, y) = (size.x + (size.width - w) / 2, size.y + (size.height / 8).max(1));
        let list_w = w.saturating_sub(4);
        // Borders, the search line and a rule take four lines; the status line stays clear.
        let room = (size.y + size.height).saturating_sub(y + 4 + 1).clamp(1, LIST_MAX);
        let list_h = u16::try_from(built.lines.len()).unwrap_or(u16::MAX).clamp(1, room);
        // The emoji chosen, found again by name wherever the list moved it.
        let found = (pick.chosen.as_ref())
            .and_then(|(s, n)| built.items.iter().zip(&built.sections).position(|(i, sec)| sec == s && i.name == *n));
        let at = found.unwrap_or(pick.at.min(built.items.len().saturating_sub(1)));
        let line = built.lines.iter().position(|l| l.place(at).is_some()).unwrap_or(0);
        let top = scrolled(&built.lines, usize::from(list_h), pick.top, line);
        let rect = Rect::new(x, y, w, 4 + list_h);
        let input = Rect::new(x + 1, y + 1, w - 2, 1);
        let list = Rect::new(x + 2, y + 3, list_w, list_h);
        let ws = built.inputs.ws.clone();
        Some(PickView { ws, built, rect, input, list, top, at, lost: found.is_none() })
    }
}
