//! A pane's composer: multiline text with a cursor, edited by grapheme cluster so Korean
//! syllables and emoji sequences are never split. Text arrives typed, committed by an IME or
//! pasted; whatever arrives goes through the composer's sanitiser first, so the composer never
//! holds an escape sequence, a control character or a bidi control, whoever put it on the
//! clipboard. Its debug print shows the length only: a draft never reaches a log.
//!
//! A person picked from the list that `@` opens is in the text by their name, as one unit
//! ([`units`]): the cursor steps over it, and it is deleted whole. Only [`Composer::mention`]
//! and [`Composer::put_back`] (a message taken back, with those picked in it) put one in.
//!
//! The view wraps lines by cell width ([`Composer::view`]) and says where the cursor is, so the
//! terminal's own cursor (and an IME's preedit) sits exactly where the next character goes.

mod units;

use crate::text::grapheme_width;
use slakio_core::outgoing::{Mention, Mentionable, Piece, Typed};
use slakio_core::sanitize::{BLOCK_MAX_CHARS, sanitize_composer};
use std::fmt;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Composer {
    text: String,
    /// Byte index, always between two units.
    cursor: usize,
    /// The people picked, in the order of the text, each over their words.
    mentions: Vec<Mention>,
}

/// The length and the cursor, never the text.
impl fmt::Debug for Composer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Composer").field("chars", &self.text.chars().count()).field("cursor", &self.cursor).finish()
    }
}

/// The composer laid out for a width: its lines, the cursor's (line, column), and the cells
/// that name a person picked (line, first column, column past the last).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub lines: Vec<String>,
    pub cursor: (usize, usize),
    pub mentions: Vec<(usize, usize, usize)>,
}

impl Composer {
    /// Nothing written.
    pub const EMPTY: Self = Self { text: String::new(), cursor: 0, mentions: Vec::new() };

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The cursor (a byte index).
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The message it holds: the text, and the people picked in it.
    pub fn typed(&self) -> Typed {
        Typed::with_mentions(self.text.as_str(), self.mentions.clone())
    }

    /// How many more characters fit in one message.
    fn room(&self) -> usize {
        BLOCK_MAX_CHARS.saturating_sub(self.text.chars().count())
    }

    /// Insert `s` at the cursor, sanitised (a pasted escape sequence, control character or bidi
    /// control never gets in) and cut to what fits in one message.
    pub fn insert(&mut self, s: &str) {
        let clean: String = sanitize_composer(s).as_str().chars().take(self.room()).collect();
        self.put(&clean);
    }

    /// Put person `who`, shown as `shown` (`@` and their name), in place of the text from byte
    /// `from` to the cursor, and a blank after them unless a blank or punctuation follows. Whole
    /// or not at all: `false`, and nothing changed, where they do not fit, their words are not
    /// one line that begins with `@`, or that text holds a person picked already.
    pub fn mention(&mut self, from: usize, who: Mentionable, shown: &str) -> bool {
        let replaced = from..self.cursor;
        let Some(typed) = self.text.get(replaced.clone()).filter(|_| !self.holds_person(from)) else { return false };
        let room = self.room() + typed.chars().count();
        let next = self.text[self.cursor..].chars().next();
        let apart = next.is_some_and(|c| c.is_whitespace() || c.is_ascii_punctuation());
        let shown = sanitize_composer(shown).into_string();
        let whole = shown.starts_with('@') && !shown.contains('\n');
        if !whole || shown.chars().count() + usize::from(!apart) > room {
            return false;
        }
        self.cut(replaced);
        self.cursor = from;
        self.put_mention(who, shown);
        if !apart {
            self.put(" ");
        }
        true
    }

    /// The text from byte `from` to the cursor holds a person picked, or a part of their name: it is
    /// not written over.
    pub fn holds_person(&self, from: usize) -> bool {
        self.mentions.iter().any(|m| m.at < self.cursor && m.range().end > from)
    }

    /// Put `shown` in place of the text from byte `from` to the cursor, with `blank` as
    /// [`Composer::mention`] puts one after it. Whole or not at all, as there.
    pub fn complete(&mut self, from: usize, shown: &str, blank: bool) -> bool {
        let Some(typed) = self.text.get(from..self.cursor).map(|t| t.chars().count()) else { return false };
        let next = self.text[self.cursor..].chars().next();
        let blank = blank && !next.is_some_and(|c| c.is_whitespace() || c.is_ascii_punctuation());
        if self.holds_person(from) || shown.chars().count() + usize::from(blank) > self.room() + typed {
            return false;
        }
        self.cut(from..self.cursor);
        self.cursor = from;
        self.insert(shown);
        if blank {
            self.put(" ");
        }
        true
    }

    /// Person `who` at the cursor, which goes after them.
    fn put_mention(&mut self, who: Mentionable, shown: String) {
        let at = self.cursor;
        self.put(&shown);
        let i = self.mentions.partition_point(|m| m.at < at);
        self.mentions.insert(i, Mention { at, who, shown });
    }

    /// Put back the text of a message written before after the whole text, with the people picked
    /// in it; the cursor after it. One of them who does not fit whole is left out.
    pub fn put_back(&mut self, message: &Typed) {
        self.cursor = self.text.len();
        for p in message.pieces() {
            match p {
                Piece::Text(s) => self.insert(s),
                Piece::Mention { who, shown } if shown.chars().count() <= self.room() => {
                    self.put_mention(who.clone(), shown.to_string());
                }
                Piece::Mention { .. } => {}
            }
        }
    }

    /// Add `s` after the whole text (as [`Composer::insert`] takes it), the cursor after it.
    pub fn append(&mut self, s: &str) {
        self.cursor = self.text.len();
        self.insert(s);
    }

    pub fn newline(&mut self) {
        self.insert("\n");
    }

    /// Empty it and hand back what was written.
    pub fn take(&mut self) -> String {
        std::mem::take(self).text
    }

    pub fn backspace(&mut self) -> bool {
        match self.prev_boundary() {
            Some(i) => {
                self.cut(i..self.cursor);
                self.cursor = i;
                true
            }
            None => false,
        }
    }

    pub fn delete(&mut self) -> bool {
        match self.next_boundary() {
            Some(j) => {
                self.cut(self.cursor..j);
                true
            }
            None => false,
        }
    }

    pub fn left(&mut self) {
        if let Some(i) = self.prev_boundary() {
            self.cursor = i;
        }
    }

    pub fn right(&mut self) {
        if let Some(j) = self.next_boundary() {
            self.cursor = j;
        }
    }

    /// The start of the cursor's line.
    fn line_start(&self) -> usize {
        self.text[..self.cursor].rfind('\n').map_or(0, |i| i + 1)
    }

    /// The end of the cursor's line.
    fn line_end(&self) -> usize {
        self.text[self.cursor..].find('\n').map_or(self.text.len(), |i| self.cursor + i)
    }

    pub fn home(&mut self) {
        self.cursor = self.line_start();
    }

    pub fn end(&mut self) {
        self.cursor = self.line_end();
    }

    /// Move to the line above (`-1`) or below (`1`), keeping the column in graphemes; one inside
    /// the name of a person picked is their start.
    pub fn vertical(&mut self, step: i8) {
        let start = self.line_start();
        let column = self.text[start..self.cursor].graphemes(true).count();
        let target = if step < 0 {
            if start == 0 {
                return;
            }
            self.text[..start - 1].rfind('\n').map_or(0, |i| i + 1)
        } else {
            let end = self.line_end();
            if end == self.text.len() {
                return;
            }
            end + 1
        };
        let line_end = self.text[target..].find('\n').map_or(self.text.len(), |i| target + i);
        let offset: usize = self.text[target..line_end].graphemes(true).take(column).map(str::len).sum();
        let to = target + offset;
        let inside = self.mentions.iter().find(|m| m.at < to && to < m.range().end);
        self.cursor = inside.map_or(to, |m| m.at);
    }

    /// Delete the word before the cursor (`Ctrl+W`): the blanks before it, then a run of
    /// letters, digits and `_`, or of other symbols, or one person picked. Never past the start
    /// of the line.
    pub fn delete_word_back(&mut self) -> bool {
        let units = self.units(self.line_start()..self.cursor);
        let mut a = units.len();
        while a > 0 && units[a - 1].blank() {
            a -= 1;
        }
        if a > 0 && units[a - 1].mention {
            a -= 1;
        } else if a > 0 {
            let w = units[a - 1].word();
            while a > 0 && !units[a - 1].mention && units[a - 1].word() == w && !units[a - 1].blank() {
                a -= 1;
            }
        }
        let Some(from) = units.get(a).map(|u| u.at) else {
            // At the start of a line: join it to the line above.
            return self.backspace();
        };
        self.cut(from..self.cursor);
        self.cursor = from;
        true
    }

    /// Delete from the start of the line to the cursor (`Ctrl+U`).
    pub fn delete_line_back(&mut self) -> bool {
        let start = self.line_start();
        if start == self.cursor {
            return false;
        }
        self.cut(start..self.cursor);
        self.cursor = start;
        true
    }

    /// Delete from the cursor to the end of the line (`Ctrl+K`).
    pub fn delete_to_end(&mut self) -> bool {
        let end = self.line_end();
        if end == self.cursor {
            return false;
        }
        self.cut(self.cursor..end);
        true
    }

    /// The lines for a width of `w` cells (a line that fills `w` wraps, so the cursor always has
    /// a cell), and where the cursor is. The name of a person picked wraps as text does, its
    /// cells noted on every line it is on.
    pub fn view(&self, w: usize) -> View {
        let w = w.max(2);
        let mut v = View { lines: vec![String::new()], ..View::default() };
        let mut col = 0;
        for u in self.units(0..self.text.len()) {
            if u.at == self.cursor {
                v.cursor = (v.lines.len() - 1, col);
            }
            for g in u.text.graphemes(true) {
                if g == "\n" {
                    v.lines.push(String::new());
                    col = 0;
                    continue;
                }
                let gw = grapheme_width(g);
                if col + gw > w {
                    v.lines.push(String::new());
                    col = 0;
                }
                let line = v.lines.len() - 1;
                v.lines[line].push_str(g);
                if u.mention {
                    match v.mentions.last_mut() {
                        Some(m) if (m.0, m.2) == (line, col) => m.2 += gw,
                        _ => v.mentions.push((line, col, col + gw)),
                    }
                }
                col += gw;
                if col >= w {
                    v.lines.push(String::new());
                    col = 0;
                }
            }
        }
        if self.cursor == self.text.len() {
            v.cursor = (v.lines.len() - 1, col);
        }
        // A line that filled the width opened an empty one the cursor does not need.
        let last = v.lines.len() - 1;
        if last > 0 && v.lines[last].is_empty() && v.cursor.0 < last && !self.text.ends_with('\n') {
            v.lines.pop();
        }
        v
    }
}

#[cfg(test)]
mod tests;
