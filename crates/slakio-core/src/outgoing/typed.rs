//! What the composer holds for one message: its text, and in it the people picked from the list
//! that `@` opens. Only a pick makes a [`Mention`]: a name typed or pasted, `<@U…>` too, is text.
//! A mention is the words shown for the person (`@Minsu Kim`), at their place in the text, and
//! the id that is sent instead of them ([`Mentionable`]: one Slack can mention, checked once,
//! when it is made); its words never go out.

use crate::model::UserId;
use std::fmt;
use std::ops::Range;

/// The id of a person a message can mention: `U` or `W`, then 2 to 31 upper-case letters or
/// digits (as Slack writes a person's id). So whatever id came from outside, `<@…>` around one
/// of these is a mention of one person and nothing else.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Mentionable(UserId);

impl Mentionable {
    /// `id`, when a message can mention it: not a bot's id (`B…`), nor one slakio made up for a
    /// name a bot posted as (`<bot>~<hash>`).
    pub fn new(id: &UserId) -> Option<Self> {
        let rest = id.as_str().strip_prefix(['U', 'W'])?;
        let known = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit();
        ((2..=31).contains(&rest.len()) && rest.bytes().all(known)).then(|| Self(id.clone()))
    }

    pub fn id(&self) -> &UserId {
        &self.0
    }
}

impl fmt::Debug for Mentionable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Mentionable")
    }
}

/// A person picked, at their place in a text.
#[derive(Clone, PartialEq, Eq)]
pub struct Mention {
    /// The byte of the text their words start at.
    pub at: usize,
    pub who: Mentionable,
    /// The words they were picked with, `@` first.
    pub shown: String,
}

impl Mention {
    /// The bytes of the text their words are.
    pub fn range(&self) -> Range<usize> {
        self.at..self.at + self.shown.len()
    }
}

impl fmt::Debug for Mention {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Mention")
    }
}

/// A part of a message: text as written, or a person picked.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Piece<'a> {
    Text(&'a str),
    Mention { who: &'a Mentionable, shown: &'a str },
}

/// What the user typed (or pasted) for one message, and whom they picked in it, as the composer
/// holds it. Its `Debug` print says how much it holds, never what.
#[derive(Clone, PartialEq, Eq)]
pub struct Typed {
    text: String,
    /// In the order of the text, apart from each other, each over exactly its own words.
    mentions: Vec<Mention>,
}

impl Typed {
    /// `text` with no one picked in it.
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), mentions: Vec::new() }
    }

    /// `text` with `mentions` in it. One that does not stand over exactly the words it was picked
    /// with, that starts with no `@`, or that overlaps the one before it is text: a mention put
    /// in the wrong place never sends its person instead of other words.
    pub fn with_mentions(text: impl Into<String>, mut mentions: Vec<Mention>) -> Self {
        let text = text.into();
        mentions.sort_by_key(|m| m.at);
        let mut end = 0;
        mentions.retain(|m| {
            let whole = m.shown.starts_with('@') && text.get(m.range()) == Some(m.shown.as_str());
            let fits = whole && m.at >= end;
            if fits {
                end = m.range().end;
            }
            fits
        });
        Self { text, mentions }
    }

    /// The text as shown, the names of the people picked in it.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn mentions(&self) -> &[Mention] {
        &self.mentions
    }

    /// The text in order: what is written, and each person picked.
    pub fn pieces(&self) -> Vec<Piece<'_>> {
        let mut out = Vec::with_capacity(2 * self.mentions.len() + 1);
        let mut at = 0;
        for m in &self.mentions {
            if at < m.at {
                out.push(Piece::Text(&self.text[at..m.at]));
            }
            out.push(Piece::Mention { who: &m.who, shown: &m.shown });
            at = m.range().end;
        }
        if at < self.text.len() {
            out.push(Piece::Text(&self.text[at..]));
        }
        out
    }

    /// The text with every mention's bytes a `.`: neither a blank nor part of a word, so what is
    /// looked for in the text (broadcast words, code, blank ends) is never found in a name, and
    /// a mention ends the words beside it. As long as the text: ranges hold in both.
    pub fn blanked(&self) -> String {
        let blank = |p: Piece<'_>| match p {
            Piece::Text(s) => s.to_string(),
            Piece::Mention { shown, .. } => ".".repeat(shown.len()),
        };
        self.pieces().into_iter().map(blank).collect()
    }

    /// It with its line ends made `\n`, its leading blank lines and its trailing blank space
    /// dropped (the indent of its first written line kept), as it is sent.
    pub(super) fn trimmed(&self) -> Self {
        let mut all = Self::new(String::with_capacity(self.text.len()));
        for p in self.pieces() {
            match p {
                Piece::Text(s) => all.text.push_str(&s.replace("\r\n", "\n").replace('\r', "\n")),
                Piece::Mention { who, shown } => {
                    all.mentions.push(Mention { at: all.text.len(), who: who.clone(), shown: shown.to_string() });
                    all.text.push_str(shown);
                }
            }
        }
        let blanked = all.blanked();
        let end = blanked.trim_end().len();
        let blank_lines = blanked[..end].split_inclusive('\n').take_while(|l| l.trim().is_empty());
        let start = blank_lines.map(str::len).sum::<usize>();
        for m in &mut all.mentions {
            m.at -= start;
        }
        Self { text: all.text[start..end].to_string(), mentions: all.mentions }
    }
}

impl fmt::Debug for Typed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Typed({} chars, {} mentions)", self.text.chars().count(), self.mentions.len())
    }
}
