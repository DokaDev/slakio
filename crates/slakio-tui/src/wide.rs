//! The terminal as frames are written to it, for emoji with a variation selector (U+2764 U+FE0F).
//!
//! A terminal multiplexer takes such an emoji for one cell, then widens it by the selector, and does
//! not see that it covers half of a wide letter that stood there. The blank written next, on the
//! letter's other half, clears the whole letter as the multiplexer has it: the emoji with it, until
//! the row is drawn anew. So the cells of such an emoji are written blank first, which clears the
//! letter, then the frame as it is. Any other terminal shows the same either way.

use crate::text::width;
use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};

/// Backend `B`, room made for each emoji with a variation selector before it is written.
#[derive(Debug)]
pub struct Roomy<B>(pub B);

impl<B: Backend> Backend for Roomy<B> {
    type Error = B::Error;

    fn draw<'a, I: Iterator<Item = (u16, u16, &'a Cell)>>(&mut self, content: I) -> Result<(), B::Error> {
        let cells: Vec<(u16, u16, &Cell)> = content.collect();
        let mut room: Vec<(u16, u16, Cell)> = Vec::new();
        for (x, y, cell) in cells.iter().filter(|(.., c)| c.symbol().contains('\u{FE0F}')) {
            let mut blank = (*cell).clone();
            blank.set_symbol(" ");
            room.extend((0..width(cell.symbol()) as u16).map(|k| (x + k, *y, blank.clone())));
        }
        if !room.is_empty() {
            self.0.draw(room.iter().map(|(x, y, c)| (*x, *y, c)))?;
        }
        self.0.draw(cells.into_iter())
    }

    fn append_lines(&mut self, n: u16) -> Result<(), B::Error> {
        self.0.append_lines(n)
    }

    fn hide_cursor(&mut self) -> Result<(), B::Error> {
        self.0.hide_cursor()
    }

    fn show_cursor(&mut self) -> Result<(), B::Error> {
        self.0.show_cursor()
    }

    fn get_cursor_position(&mut self) -> Result<Position, B::Error> {
        self.0.get_cursor_position()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> Result<(), B::Error> {
        self.0.set_cursor_position(position)
    }

    fn clear(&mut self) -> Result<(), B::Error> {
        self.0.clear()
    }

    fn clear_region(&mut self, clear_type: ClearType) -> Result<(), B::Error> {
        self.0.clear_region(clear_type)
    }

    fn size(&self) -> Result<Size, B::Error> {
        self.0.size()
    }

    fn window_size(&mut self) -> Result<WindowSize, B::Error> {
        self.0.window_size()
    }

    fn flush(&mut self) -> Result<(), B::Error> {
        self.0.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::CrosstermBackend;
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    use ratatui::style::Style;

    /// One row as a multiplexer keeps it: a wide character's second cell belongs to its first
    /// (`None`), writing on either half clears both, and a selector widens the character before it
    /// over the next cell, whatever half of another that was.
    fn multiplexed(bytes: &[u8], w: usize) -> String {
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        let mut row: Vec<Option<String>> = vec![Some(" ".to_string()); w];
        let (mut at, mut rest) = (0, text.as_str());
        while let Some(c) = rest.chars().next() {
            rest = &rest[c.len_utf8()..];
            match c {
                '\u{1b}' => {
                    let end = rest.find(|c: char| c.is_ascii_alphabetic()).unwrap();
                    if rest[end..].starts_with('H') {
                        at = rest[1..end].split(';').nth(1).unwrap().parse::<usize>().unwrap() - 1;
                    }
                    rest = &rest[end + 1..];
                }
                '\u{FE0F}' => {
                    row[at - 1].as_mut().unwrap().push(c);
                    row[at] = None;
                    at += 1;
                }
                c => {
                    let first = (0..=at).rev().find(|i| row[*i].is_some()).unwrap();
                    let past = (at + 1..w).find(|i| row[*i].is_some()).unwrap_or(w);
                    if first < at || past > at + 1 {
                        row[first..past].fill(Some(" ".to_string()));
                    }
                    row[at] = Some(c.to_string());
                    let wide = width(&c.to_string());
                    (1..wide).for_each(|k| row[at + k] = None);
                    at += wide;
                }
            }
        }
        row.into_iter().flatten().collect()
    }

    /// `frames` written in turn, by a backend as it is (`roomy` off) or through [`Roomy`].
    fn shown(frames: &[&str], roomy: bool) -> String {
        let area = Rect::new(0, 0, 12, 1);
        let (mut prev, mut out) = (Buffer::empty(area), Vec::new());
        for text in frames {
            let mut next = Buffer::empty(area);
            crate::ui::set_line(&mut next, area, &ratatui::text::Line::styled(*text, Style::default()));
            let diff = prev.diff(&next);
            if roomy {
                Roomy(CrosstermBackend::new(&mut out)).draw(diff.into_iter()).unwrap();
            } else {
                CrosstermBackend::new(&mut out).draw(diff.into_iter()).unwrap();
            }
            prev = next;
        }
        multiplexed(&out, 12).trim_end().to_string()
    }

    /// `:` and U+D558 U+D2B8, then the heart in their place: it covers the colon and half of a letter.
    #[test]
    fn a_heart_over_half_of_a_wide_letter_stays_on_a_multiplexer_s_screen() {
        let frames = ["a :\u{D558}\u{D2B8}", "a \u{2764}\u{FE0F}"];
        assert_eq!(shown(&frames, true), "a \u{2764}\u{FE0F}");
        assert_eq!(shown(&frames, false), "a", "what it does without the room");
        let frames = ["\u{D558}\u{D2B8}\u{D558}", "x\u{2764}\u{FE0F}y"];
        assert_eq!(shown(&frames, true), "x\u{2764}\u{FE0F}y");
    }
}
