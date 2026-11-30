//! The look of a reaction chip: a quiet pill a little apart from the background, the emoji in
//! body text and the count muted; the user's own on a light wash of the accent, its count in
//! the accent. With 24-bit colour each end of the pill is a rounded cap in the chip's colour.

use super::code::{contrast, mix};
use super::{Kind, Theme};
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier, Style};
use std::ops::Range;

/// The percent of body text mixed into the background for a reaction chip a theme file leaves
/// out ([`Theme::derive_reactions`]).
pub const REACTION_SHARE: u16 = 10;

/// The least contrast of a chip from the background: seen, never loud.
pub const CHIP_APART: f64 = 1.15;

/// The least a chip's colour differs, on some channel, from the bars and the other chip.
pub const CHANNEL_APART: u8 = 8;

/// The least contrast of the accent count on the user's own chip; under it the count is body
/// text.
const COUNT_ON_MINE: f64 = 3.0;

/// The least contrast of the small square standing in for an emoji from its box
/// ([`Theme::emoji_stand_in`]).
pub const STAND_IN_APART: f64 = 1.5;

/// The least contrast of the hint on a replies row under the pointer ([`Theme::replies_hint`]).
pub const HINT_APART: f64 = 2.0;

/// The least percent of the accent mixed into a chip's colour under the pointer
/// ([`Theme::paint_chip_hover`]).
pub const CHIP_HOVER_SHARE: u16 = 25;

/// The least contrast of the chip under the pointer from the row around it and from the
/// background ([`Theme::chip_hover`]).
pub const CHIP_HOVER_APART: f64 = 1.5;

/// How a reaction chip is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChipLook {
    /// The pad and the emoji (a picture's cells take its background only).
    pub body: Style,
    /// The count.
    pub count: Style,
    /// The rounded ends of the pill (the chip's colour on the row's background), where the chip
    /// has a background of its own.
    pub cap: Option<Style>,
}

/// The cap of a chip of background `bg`: its colour as the glyph's.
fn cap(bg: Option<Color>) -> Option<Style> {
    bg.filter(|c| *c != Color::Reset).map(|c| Style::new().fg(c))
}

/// The largest difference of two RGB colours on one channel (`None` for a terminal colour).
pub(super) fn channel_gap(a: Color, b: Color) -> Option<u8> {
    let (Color::Rgb(r, g, b1), Color::Rgb(r2, g2, b2)) = (a, b) else { return None };
    Some(r.abs_diff(r2).max(g.abs_diff(g2)).max(b1.abs_diff(b2)))
}

impl Theme {
    /// The look of a reaction chip, the user's own when `mine`. A theme file's `reaction` /
    /// `reaction_mine` style is the pad, the emoji and the count alike, its `bg` the cap's
    /// colour. Without a chip colour (the 16-color theme, no colour at all): muted text, the
    /// user's own in the accent and bold, no cap.
    pub fn reaction_chip(&self, mine: bool) -> ChipLook {
        let set = if mine { self.styles.reaction_mine } else { self.styles.reaction };
        if let Some(s) = set {
            return ChipLook { body: s, count: s, cap: cap(s.bg) };
        }
        let chip = if mine { self.reaction_mine } else { self.reaction };
        if self.kind != Kind::Truecolor || chip == Color::Reset {
            let body = if mine { self.muted().fg(self.accent).add_modifier(Modifier::BOLD) } else { self.muted() };
            return ChipLook { body, count: body, cap: None };
        }
        let body = self.text().bg(chip);
        let count = match mine {
            false => self.muted().bg(chip),
            true if contrast(self.accent, chip).is_some_and(|k| k < COUNT_ON_MINE) => body.add_modifier(Modifier::BOLD),
            true => self.accent().bg(chip).add_modifier(Modifier::BOLD),
        };
        ChipLook { body, count, cap: cap(Some(chip)) }
    }

    /// What stands in for a workspace's own emoji whose picture is not drawn: a dim small square
    /// in a box of the reaction chip's colour where that colour is RGB (the faint colour, else
    /// the muted one, else body text: the first [`STAND_IN_APART`] from the box), else dim alone.
    pub fn emoji_stand_in(&self) -> Style {
        match self.reaction_chip(false).body.bg {
            Some(chip @ Color::Rgb(..)) => {
                let seen = |c: &Color| contrast(*c, chip).is_none_or(|k| k >= STAND_IN_APART);
                let fg = [self.fg_dim, self.fg_muted].into_iter().find(seen).unwrap_or(self.fg);
                Style::new().fg(fg).bg(chip)
            }
            _ => self.faint(),
        }
    }

    /// Paint the reaction chip under the pointer, the cells `xs` of row `y` already drawn, so it
    /// reads as something to click: with 24-bit colour the chip's colour (its cells', its caps')
    /// becomes [`Theme::chip_hover`] on the row around it (the background of a cell next to it:
    /// the selection, the row's hover); any other cell of it (no chip colour: the 16-color theme,
    /// no colour at all, a theme file's style) is reversed. A picture's cell stays as it is.
    pub fn paint_chip_hover(&self, buf: &mut Buffer, y: u16, xs: Range<u16>) {
        let area = buf.area;
        if !(area.top()..area.bottom()).contains(&y) {
            return;
        }
        let xs = xs.start.max(area.left())..xs.end.min(area.right());
        // The row around the chip: the background of the cell next to it.
        let beside =
            [xs.start.checked_sub(1).filter(|x| *x >= area.left()), Some(xs.end).filter(|x| *x < area.right())];
        let row =
            (beside.into_iter().flatten().map(|x| buf[(x, y)].bg)).find(|c| !self.reaction_bg(*c)).unwrap_or(self.bg);
        let tint =
            |c: Color| (self.kind == Kind::Truecolor && self.reaction_bg(c)).then(|| self.chip_hover(c, row)).flatten();
        for x in xs {
            let cell = &mut buf[(x, y)];
            if crate::images::graphics::is_placeholder(cell.symbol()) {
                continue;
            }
            match (tint(cell.bg), tint(cell.fg)) {
                (Some(bg), _) => cell.bg = bg,
                (None, Some(fg)) => cell.fg = fg,
                (None, None) => {
                    cell.modifier.insert(Modifier::REVERSED);
                }
            }
        }
    }

    /// Paint the pill of a thread's "N replies" row under the pointer, the cells `row` already
    /// drawn (selected, hovered or plain): with 24-bit colour they take [`Theme::replies_tint`]
    /// of the row's background (read from the first of them); without one they are reversed, or
    /// no longer reversed where a selection drawn without colour already reversed them. A
    /// picture's cell stays as it is.
    pub fn paint_replies_hover(&self, buf: &mut Buffer, row: ratatui::layout::Rect) {
        let row = row.intersection(buf.area);
        if row.is_empty() {
            return;
        }
        let tint = self.replies_tint(buf[(row.x, row.y)].bg);
        for x in row.left()..row.right() {
            let cell = &mut buf[(x, row.y)];
            if crate::images::graphics::is_placeholder(cell.symbol()) {
                continue;
            }
            match tint {
                Some(bg) => cell.bg = bg,
                // Reversed the other way: a selection drawn reversed (no colour at all) changes too.
                None => cell.modifier.toggle(Modifier::REVERSED),
            }
        }
    }

    /// The colour of a replies row's pill under the pointer on a row of background `on`: the
    /// colour a reaction chip takes under the pointer there ([`Theme::chip_hover`] of the chip's
    /// colour). `None`: not 24-bit colour.
    pub fn replies_tint(&self, on: Color) -> Option<Color> {
        let on = if on == Color::Reset { self.bg } else { on };
        let chip = self.reaction_chip(false).body.bg.unwrap_or(self.reaction);
        (self.kind == Kind::Truecolor).then(|| self.chip_hover(chip, on)).flatten()
    }

    /// The faint "View thread ›" on a replies row under the pointer of background `on`: the faint
    /// colour, else the muted one, else body text, the first [`HINT_APART`] from `on` (where `on`
    /// is not RGB, the first that is not `on` itself, as a chip under the pointer reads; without
    /// colour at all, faint alone).
    pub fn replies_hint(&self, on: Color) -> Style {
        if self.plain() {
            return self.faint();
        }
        let rgb = matches!(on, Color::Rgb(..));
        let seen = |c: &Color| if rgb { contrast(*c, on).is_none_or(|k| k >= HINT_APART) } else { *c != on };
        Style::new().fg([self.fg_dim, self.fg_muted].into_iter().find(seen).unwrap_or(self.fg))
    }

    /// The colour of a chip of colour `chip` under the pointer, on a row of background `row`: the
    /// least share of the accent from [`CHIP_HOVER_SHARE`] percent, else of body text, that sets
    /// it [`CHIP_HOVER_APART`] from the row and from the background (where none does, the accent's
    /// least share). `None`: not RGB.
    pub fn chip_hover(&self, chip: Color, row: Color) -> Option<Color> {
        let apart =
            |c: &Color| [row, self.bg].into_iter().all(|on| contrast(*c, on).is_none_or(|k| k >= CHIP_HOVER_APART));
        let shares = || (CHIP_HOVER_SHARE..=100).step_by(5);
        (shares().filter_map(|p| mix(self.accent, chip, p)).find(apart))
            .or_else(|| shares().filter_map(|p| mix(self.fg, chip, p)).find(apart))
            .or_else(|| mix(self.accent, chip, CHIP_HOVER_SHARE))
    }

    /// `c` is the background of a reaction chip (kept under a bar painted over its row), and of
    /// nothing else a bar paints over: a surface or a bar that happens to be a chip's colour is
    /// still painted.
    pub(super) fn reaction_bg(&self, c: Color) -> bool {
        let bars = [self.surface, self.surface_alt, self.selection, self.cursor_line, self.range, self.hover];
        ![Color::Reset, self.bg].into_iter().chain(bars).any(|b| b == c)
            && [false, true].into_iter().any(|mine| self.reaction_chip(mine).body.bg == Some(c))
    }

    /// The chip colours a theme file leaves out, worked out from the colours it sets: body text
    /// [`REACTION_SHARE`] percent into the background where it sets `bg` or `fg`, and the least
    /// share of the accent (from 10 percent) [`CHIP_APART`] from the background and from the
    /// selection, body text 4.5:1 on it, and [`CHANNEL_APART`] from the selection, the hover
    /// colour and the other chip where it sets `bg` or `accent` (or a `selection` the base's own
    /// chip is not that far from); neither ever code's tint. A colour that is not RGB keeps the base theme's chip.
    pub(super) fn derive_reactions(&mut self, set: impl Fn(&str) -> bool) {
        // Never code's tint: a bar painted over a row keeps a chip, and tints code apart.
        let code = self.code_bg();
        if !set("reaction")
            && (set("bg") || set("fg"))
            && let Some(c) = [REACTION_SHARE, REACTION_SHARE - 1, REACTION_SHARE + 1]
                .into_iter()
                .filter_map(|p| mix(self.fg, self.bg, p))
                .find(|c| *c != code)
        {
            self.reaction = c;
        }
        // The user's own chip is seen on a selected row too: as far from the selection as from
        // the background.
        let seen =
            |c: Color| [self.bg, self.selection].into_iter().all(|on| contrast(c, on).is_some_and(|k| k >= CHIP_APART));
        let lost = set("selection") && !seen(self.reaction_mine);
        if !set("reaction_mine") && (set("bg") || set("accent") || lost) {
            let apart = |c: Color, from: Color| channel_gap(c, from).is_none_or(|d| d >= CHANNEL_APART);
            let wash = (10..=60).filter_map(|p| mix(self.accent, self.bg, p)).find(|c| {
                seen(*c)
                    && contrast(self.fg, *c).is_some_and(|k| k >= 4.5)
                    && *c != code
                    && apart(*c, self.selection)
                    && apart(*c, self.reaction)
                    && apart(*c, self.hover)
            });
            if let Some(c) = wash.or_else(|| mix(self.accent, self.bg, 40)) {
                self.reaction_mine = c;
            }
        }
    }
}
