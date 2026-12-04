//! The geometry of the main screen, shared by drawing ([`crate::ui`]) and by the mouse and
//! scrolling in the app state, so a click lands on exactly the row that was drawn there.
//!
//! ```text
//! ╭ ▌A company ▾ ──╮╭ main pane ─────────╮╭ thread ──────╮   the chip: the list's title
//! │ 󰋜 Home      @3 ││                    ││              │   the views, a row each
//! │ 󰍡 DMs       ●2 ││                    ││              │   (crate::navbar)
//! ├────────────────┤│                    ││              │
//! │ # backend      ││                    ││              │
//! │                │├─ Message #backend ─┤├─ Reply ──────┤
//! │                ││ › Press i to write ││ ›            │
//! ╰────────────────╯╰────────────────────╯╰──────────────╯
//!  status line
//! ```
//!
//! No row runs across the whole screen but the status line: the left column navigates (the
//! workspace, the views, the list), the right one is the work. With two tabs or more, the work
//! area's first row is the tab bar ([`crate::tabbar`]).
//!
//! Panes side by side (or one above the other) share the border between them.
//!
//! On a narrow screen an open thread panel takes the list panel's room (the list is left out
//! of the layout only, and comes back when the thread closes or the list is focused);
//! narrower still, the pane with the keyboard takes the whole work area.
//!
//! [`frame`] lays out a whole frame once — the regions, then each open pane with its messages
//! and composer — and drawing and the mouse both read that one [`FrameLayout`].

use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use slakio_core::layout::{Area, Dir, Node, PaneId, Share};

/// Below this the screen shows only how much room it needs.
pub const MIN_WIDTH: u16 = 50;
pub const MIN_HEIGHT: u16 = 10;
/// A work area narrower than this gives the list panel's room to an open thread panel.
pub const WORK_WIDE: u16 = 88;
/// The main pane keeps this much beside the thread panel, or the focused one takes it all.
pub const MAIN_MIN: u16 = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Areas {
    pub list: Option<Rect>,
    /// The tab bar, the work area's first row, while there are two tabs or more.
    pub tabs: Option<Rect>,
    pub work: Rect,
    pub status: Rect,
}

pub fn too_small(size: Rect) -> bool {
    size.width < MIN_WIDTH || size.height < MIN_HEIGHT
}

/// What the layout depends on besides the size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    /// The user hid the list panel.
    pub list_hidden: bool,
    /// The thread panel is open.
    pub thread: bool,
    /// The list panel has the focus (it is never left out then).
    pub list_focused: bool,
    /// There are two tabs or more: the tab bar shows.
    pub tabs: bool,
    /// The list shows Activity, whose notices read better wide ([`wide_list_width`]).
    pub wide_list: bool,
}

/// The width of the list panel on a screen `width` wide: a fifth or so, 30 to 36 cells.
pub fn list_width(width: u16) -> u16 {
    (width * 22 / 100).clamp(30, 36)
}

/// The width of the list panel showing Activity on a screen `width` wide: two fifths, up to 64
/// cells, never under [`list_width`]. With a thread panel open it takes [`list_width`] again.
pub fn wide_list_width(width: u16) -> u16 {
    (width * 2 / 5).min(64).max(list_width(width))
}

/// The areas for a screen of `size`.
pub fn areas(size: Rect, s: Shape) -> Areas {
    let [body, status] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(size);
    let mut list_w = match (s.list_hidden, s.wide_list) {
        (true, _) => 0,
        // Beside a thread panel it takes the room it has elsewhere.
        (false, true) if !s.thread => wide_list_width(body.width),
        (false, _) => list_width(body.width),
    };
    let work_w = body.width.saturating_sub(list_w);
    let squeezed = s.thread && work_w < WORK_WIDE && !s.list_focused;
    if squeezed {
        list_w = 0;
    }
    let [list, work] = Layout::horizontal([Constraint::Length(list_w), Constraint::Min(0)]).areas(body);
    let (tabs, work) = match s.tabs && work.height > 1 {
        true => (Some(Rect { height: 1, ..work }), Rect { y: work.y + 1, height: work.height - 1, ..work }),
        false => (None, work),
    };
    Areas { list: (list_w > 0).then_some(list), tabs, work, status }
}

/// The parts of the list panel: the workspace chip on its top border, the views (its first
/// rows), the rule under them (joined to the border) and the rows of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListParts {
    /// The title: the top border between its corners.
    pub title: Rect,
    pub views: Rect,
    /// `None` when the panel is too low for one.
    pub rule: Option<u16>,
    pub rows: Rect,
}

/// The parts of list panel `list` whose views take `nav` rows (one each, or one folded).
pub fn list_parts(list: Rect, nav: u16) -> ListParts {
    let inner = inner(list);
    let title = Rect { x: list.x + 1, y: list.y, width: list.width.saturating_sub(2), height: 1.min(list.height) };
    let views = Rect { height: inner.height.min(nav), ..inner };
    let rule = (inner.height >= nav + 2).then_some(inner.y + nav);
    let skip = if rule.is_some() { nav + 1 } else { views.height };
    let rows = Rect { y: inner.y + skip, height: inner.height - skip, ..inner };
    ListParts { title, views, rule, rows }
}

/// The most lines a composer shows before it scrolls.
pub const COMPOSER_MAX_LINES: u16 = 5;

/// How the auto thread panel first shares the work area with the conversation: two fifths, 34
/// to 60 cells, while the conversation keeps [`MAIN_MIN`]; where both do not fit, the pane with
/// the keyboard takes the whole area. Once the user resizes it, it takes [`THREAD_FREE`]'s
/// bounds instead.
pub const THREAD_SHARE: Share = Share { num: 2, den: 5, min: 34, max: 60, keep: MAIN_MIN };

/// The least room a pane split off another keeps: its border, a few messages and its composer.
pub const PANE_MIN_WIDTH: u16 = 24;
pub const PANE_MIN_HEIGHT: u16 = 8;

/// The bounds of a thread panel the user resized: no most, while the conversation keeps
/// [`PANE_MIN_WIDTH`].
pub const THREAD_FREE: Share = Share { num: 2, den: 5, min: 34, max: u16::MAX, keep: PANE_MIN_WIDTH };

/// How the user's splits share their room: a split along `dir` whose sides hold `first` and
/// `second` panes that way gives each pane the same room, never under the least a pane keeps;
/// where they do not fit (the screen shrank), the side with the keyboard takes the split.
pub fn split_share(dir: Dir, first: u16, second: u16) -> Share {
    let least = if dir == Dir::Row { PANE_MIN_WIDTH } else { PANE_MIN_HEIGHT };
    let (first, second) = (first.max(1), second.max(1));
    let (min, keep) = (least.saturating_mul(second), least.saturating_mul(first));
    Share { num: second, den: first.saturating_add(second), min, max: u16::MAX, keep }
}

/// A share a pane's auto thread panel has beside it (as [`THREAD_SHARE`] made it, or
/// [`THREAD_FREE`] once resized, however far): it gives way where the two do not fit, and evening
/// the room puts it back. A [`split_share`] is never one: its least sizes are multiples of
/// [`PANE_MIN_WIDTH`] or [`PANE_MIN_HEIGHT`].
pub fn is_thread_share(s: &Share) -> bool {
    [THREAD_SHARE, THREAD_FREE].iter().any(|t| (s.min, s.max, s.keep) == (t.min, t.max, t.keep))
}

/// The bounds a split takes when the user resizes it: a thread panel's are freed
/// ([`THREAD_FREE`]); any other split keeps its own.
pub fn free_thread(s: &Share) -> Option<Share> {
    is_thread_share(s).then_some(THREAD_FREE)
}

/// The least room a pane keeps along `dir`.
pub fn least(dir: Dir) -> u16 {
    if dir == Dir::Row { PANE_MIN_WIDTH } else { PANE_MIN_HEIGHT }
}

/// `tree` with each split needing the room its sides hold ([`Node::fitted`]).
pub fn fitted(tree: &Node) -> Node {
    tree.fitted(&is_thread_share, &least)
}

/// `work` as the layout tree's area.
pub fn work_area(work: Rect) -> Area {
    Area { x: work.x, y: work.y, width: work.width, height: work.height }
}

/// The panes of `tree` shown in `work`, and where (`focused` stays where two do not fit).
/// Neighbours share the border between them: a pane not at the work area's left (top) edge
/// starts on the last column (row) of the one before it, so each seam costs one cell.
pub fn work_panes(work: Rect, tree: &Node, focused: Option<PaneId>) -> Vec<(PaneId, Rect)> {
    tree.solve(work_area(work), focused)
        .into_iter()
        .map(|(id, a)| {
            let (left, up) = (u16::from(a.x > work.x), u16::from(a.y > work.y));
            (id, Rect::new(a.x - left, a.y - up, a.width + left, a.height + up))
        })
        .collect()
}

/// Inside a bordered area.
pub fn inner(r: Rect) -> Rect {
    r.inner(Margin { horizontal: 1, vertical: 1 })
}

/// The parts of a pane: its messages, the divider row of its composer (joined to the border),
/// the composer's lines (` › ` and the text), its Send button and, under a thread's composer, the
/// row that says whether the reply goes to its conversation too (`[ ] Also send to #general`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneParts {
    pub messages: Rect,
    /// `None` when the pane is too low for a composer.
    pub divider: Option<u16>,
    pub input: Rect,
    /// The row under the composer, where one was asked for and the pane is high enough for it:
    /// off, it goes before the composer does; on, it stays while the composer does.
    pub also: Option<Rect>,
    /// The composer's Send button ([`send_button`]), while it shows; the app lays it out, as it
    /// does a thread pane's close button.
    pub send: Option<Rect>,
}

/// The width the composer's text wraps at in a pane `area`: inside the border, one cell of
/// padding each side and the prompt.
pub fn composer_width(area: Rect) -> usize {
    usize::from(inner(area).width.saturating_sub(4)).max(2)
}

/// The fewest cells a composer's text keeps beside its Send button: a narrower composer has none.
pub const SEND_TEXT_MIN: usize = 16;

/// The width a composer whose text is `width` cells wide wraps at beside a Send button `button`
/// cells wide, a blank between them; `None` where less than [`SEND_TEXT_MIN`] would be left (no
/// button there).
pub fn beside_send(width: usize, button: usize) -> Option<usize> {
    width.checked_sub(button + 1).filter(|w| *w >= SEND_TEXT_MIN)
}

/// The Send button `button` cells wide on the last row of composer `input`, at the right end of
/// its text (before the blank at the border); `None` without a composer.
pub fn send_button(input: Rect, button: u16) -> Option<Rect> {
    let right = input.right().checked_sub(1)?;
    (input.height > 0 && input.width >= button + 4).then(|| Rect::new(right - button, input.bottom() - 1, button, 1))
}

/// The parts of pane `area` whose composer shows `lines` lines (at most
/// [`COMPOSER_MAX_LINES`]), with a row under it where `also` asks for one: `Some(on)`, `on` while
/// the reply goes to its conversation too. Off, the row goes first where the pane is low; on, the
/// composer gives up lines for it (its text scrolls) and goes whole with it only where not even
/// one line and the row fit, so what is sent is always shown with the composer.
pub fn pane_parts(area: Rect, lines: usize, also: Option<bool>) -> PaneParts {
    let inner = inner(area);
    let mut lines = (lines as u16).clamp(1, COMPOSER_MAX_LINES);
    if also == Some(true) {
        lines = lines.min(inner.height.saturating_sub(4));
    }
    if lines == 0 || inner.height < lines + 3 {
        let input = Rect { height: 0, ..inner };
        return PaneParts { messages: inner, divider: None, input, also: None, send: None };
    }
    let also = also.is_some() && inner.height >= lines + 4;
    let bottom = inner.bottom() - u16::from(also);
    let input = Rect { y: bottom - lines, height: lines, ..inner };
    let divider = input.y - 1;
    let messages = Rect { height: divider - inner.y, ..inner };
    let also = also.then_some(Rect { y: bottom, height: 1, ..inner });
    PaneParts { messages, divider: Some(divider), input, also, send: None }
}

/// A pane as laid out: which, its area, its parts and its close button (a thread pane's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneLayout {
    pub id: PaneId,
    pub rect: Rect,
    pub parts: PaneParts,
    /// The ` × ` drawn, hovered and clicked ([`close_button`]); `None` for a pane without one.
    pub close: Option<Rect>,
}

impl PaneLayout {
    /// The most cells its title takes on the top border, from the cell after the corner: two of
    /// the border are left before the other corner, or before the close button (` × `).
    pub fn title_room(&self) -> usize {
        usize::from(self.rect.width).saturating_sub(if self.close.is_some() { 6 } else { 4 })
    }
}

/// The narrowest pane with a close button: its title keeps six cells.
pub const CLOSE_MIN_WIDTH: u16 = 12;

/// The close button of pane `area`, the three cells of ` × ` on the top border before the corner
/// (`─ × ╮`): the `×` and a blank either side of it, the corner and the border before it left out;
/// `None` on a pane too narrow ([`CLOSE_MIN_WIDTH`]) or too low for it. Drawing puts ` × ` there,
/// and the pointer tints it and a click closes the pane on any of its cells.
pub fn close_button(area: Rect) -> Option<Rect> {
    (area.width >= CLOSE_MIN_WIDTH && area.height >= 2).then(|| Rect::new(area.right() - 4, area.y, 3, 1))
}

/// A whole frame: the regions and the panes shown in the work area.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameLayout {
    pub areas: Areas,
    /// The panes shown, in reading order; a pane left out has none.
    pub panes: Vec<PaneLayout>,
}

impl FrameLayout {
    /// Pane `id`, when it is shown.
    pub fn pane(&self, id: PaneId) -> Option<&PaneLayout> {
        self.panes.iter().find(|p| p.id == id)
    }

    /// The pane under `at`.
    pub fn pane_at(&self, at: Position) -> Option<&PaneLayout> {
        self.panes.iter().find(|p| p.rect.contains(at))
    }
}

/// The frame for a screen of `size` whose work area holds `tree` (none: no pane), `focused`
/// the pane with the keyboard. `composer(id, width)` is how many lines the composer of pane `id`
/// takes when it wraps at `width`, and whether a row goes under it, on or off
/// ([`PaneParts::also`], [`pane_parts`]). No pane has a close button yet (the app gives thread
/// panes theirs).
pub fn frame(
    size: Rect,
    s: Shape,
    tree: Option<&Node>,
    focused: Option<PaneId>,
    mut composer: impl FnMut(PaneId, usize) -> (usize, Option<bool>),
) -> FrameLayout {
    let areas = areas(size, s);
    let shown = tree.map(|t| work_panes(areas.work, t, focused)).unwrap_or_default();
    let panes = shown
        .into_iter()
        .map(|(id, rect)| {
            let (lines, also) = composer(id, composer_width(rect));
            PaneLayout { id, rect, parts: pane_parts(rect, lines, also), close: None }
        })
        .collect();
    FrameLayout { areas, panes }
}

/// The width of the workspace switcher.
pub const SWITCHER_WIDTH: u16 = 32;

/// Where the workspace switcher is drawn on a screen `size`: under the list panel's title, from
/// column `x` (the chip's), one row per workspace of `n` (the screen keeps it inside).
pub fn switcher(size: Rect, x: u16, n: usize) -> Rect {
    let w = SWITCHER_WIDTH.min(size.width);
    let h = (n as u16 + 2).min(size.height.saturating_sub(2));
    Rect::new(x.min(size.width - w), size.y + 1, w, h)
}

/// The first workspace the switcher shows, `rows` of them at a time, so `cursor` stays in view.
pub fn switcher_first(cursor: usize, rows: usize) -> usize {
    cursor.saturating_sub(rows.max(1) - 1)
}

/// The most entries the command palette lists at once (the list scrolls).
pub const PALETTE_ROWS: usize = 12;

/// Where the command palette is drawn: a box near the top, centered, its first line the input,
/// a rule, then the entries and, under them, `extra` lines (why `Enter` did nothing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaletteBox {
    pub rect: Rect,
    /// The input line (inside the border).
    pub input: Rect,
    /// The entries shown, one per line.
    pub list: Rect,
    /// The first entry shown (the selected one is kept in view).
    pub first: usize,
    /// Below the entries.
    pub extra: Rect,
}

/// The palette's width on a screen `width` wide: 60%, 60 to 100 cells, never wider than the
/// screen less a margin.
pub fn palette_width(width: u16) -> u16 {
    (width * 6 / 10).clamp(60, 100).min(width.saturating_sub(4)).max(8)
}

/// The palette for a screen of `size` listing `entries`, `selected` among them, with `extra`
/// lines under them; `None` on a screen too small for it.
pub fn palette(size: Rect, entries: usize, selected: usize, extra: u16) -> Option<PaletteBox> {
    if size.height < 6 || size.width < 12 {
        return None;
    }
    let w = palette_width(size.width);
    let x = size.x + (size.width - w) / 2;
    let top = size.y + (size.height / 6).max(1);
    // Borders, input and rule take four lines; the status line stays clear.
    let room = usize::from((size.y + size.height).saturating_sub(top + 4 + extra + 1));
    let n = entries.clamp(1, PALETTE_ROWS.min(room.max(1)));
    let rect = Rect::new(x, top, w, 4 + n as u16 + extra);
    let inner = inner(rect);
    let list = Rect { y: inner.y + 2, height: n as u16, ..inner };
    Some(PaletteBox {
        rect,
        input: Rect { height: 1, ..inner },
        list,
        first: selected.saturating_sub(n - 1),
        extra: Rect { y: list.bottom(), height: extra, ..inner },
    })
}

#[cfg(test)]
mod tests;
