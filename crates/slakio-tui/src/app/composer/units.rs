//! The composer's text as units: a person picked, whole, or else one grapheme. The cursor moves,
//! deletes and wraps by units, so it is never inside the words of a person picked, their words
//! never change, and a mark typed right after them never joins their last letter. Every change
//! of the text goes through [`Composer::cut`] and [`Composer::put`], which keep each person
//! picked at their words.

use super::Composer;
use slakio_core::outgoing::Mention;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// A unit of the text: where it starts, and its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Unit<'a> {
    pub at: usize,
    pub text: &'a str,
    /// It is a person picked.
    pub mention: bool,
}

impl Unit<'_> {
    pub fn blank(&self) -> bool {
        !self.mention && self.text.chars().all(char::is_whitespace)
    }

    /// It is part of a word (a letter, a digit, `_`), not a symbol.
    pub fn word(&self) -> bool {
        self.text.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_')
    }
}

impl Composer {
    /// The units of `range`, which starts and ends between two.
    pub(super) fn units(&self, range: Range<usize>) -> Vec<Unit<'_>> {
        let mut out = Vec::new();
        let mut at = range.start;
        let graphemes = |from: usize, to: usize| {
            let units = self.text[from..to].grapheme_indices(true);
            units.map(move |(i, text)| Unit { at: from + i, text, mention: false })
        };
        for m in self.mentions.iter().map(Mention::range).filter(|m| m.start >= range.start && m.end <= range.end) {
            out.extend(graphemes(at, m.start));
            out.push(Unit { at: m.start, text: &self.text[m.clone()], mention: true });
            at = m.end;
        }
        out.extend(graphemes(at, range.end));
        out
    }

    /// The start of the unit before the cursor.
    pub(super) fn prev_boundary(&self) -> Option<usize> {
        let before = self.mentions.iter().map(Mention::range).rev().find(|m| m.end <= self.cursor);
        match before {
            Some(m) if m.end == self.cursor => Some(m.start),
            m => {
                let from = m.map_or(0, |m| m.end);
                self.text[from..self.cursor].grapheme_indices(true).next_back().map(|(i, _)| from + i)
            }
        }
    }

    /// The end of the unit after the cursor.
    pub(super) fn next_boundary(&self) -> Option<usize> {
        let after = self.mentions.iter().map(Mention::range).find(|m| m.start >= self.cursor);
        match after {
            Some(m) if m.start == self.cursor => Some(m.end),
            m => {
                let to = m.map_or(self.text.len(), |m| m.start);
                self.text[self.cursor..to].graphemes(true).next().map(|g| self.cursor + g.len())
            }
        }
    }

    /// Take `range` (between units) out of the text, and whoever is picked in it.
    pub(super) fn cut(&mut self, range: Range<usize>) {
        self.text.drain(range.clone());
        self.mentions.retain(|m| m.range().end <= range.start || m.at >= range.end);
        for m in self.mentions.iter_mut().filter(|m| m.at >= range.end) {
            m.at -= range.len();
        }
    }

    /// Put `s` (sanitised) into the text at the cursor, which goes after it.
    pub(super) fn put(&mut self, s: &str) {
        self.text.insert_str(self.cursor, s);
        for m in self.mentions.iter_mut().filter(|m| m.at >= self.cursor) {
            m.at += s.len();
        }
        self.cursor += s.len();
    }
}
