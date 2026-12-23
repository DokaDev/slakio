//! A message on its way to Slack. Two things, never turned back into each other:
//!
//! * [`Typed`]: what the composer holds, the characters as typed or pasted and the people picked
//!   among them ([`Mention`]);
//! * [`OutgoingText`]: the wire text, made once at send by [`OutgoingText::from_typed`] and only
//!   there. `&`, `<` and `>` are escaped (`&` first), so nothing typed or pasted can form one of
//!   Slack's `<…>` sequences (`<!channel>`, `<@U…>`, `<#C…>`, `<url|label>`): only the encoder
//!   writes those, for a broadcast the user confirmed ([`Broadcast::Confirmed`]) and for a person
//!   the user picked (`<@U…>`, their checked id; the name shown for them never goes out).
//!
//! Neither prints its text: their `Debug` gives the length only, and `OutgoingText` has no
//! `Display`; a message's text never reaches a log or a panic message through them.

use crate::model::{ClientMsgId, Message, Target, Ts, UserId};
use std::fmt;
use std::ops::Range;

mod typed;
pub use typed::{Mention, Mentionable, Piece, Typed};

/// The most characters of escaped text Slack keeps of a message (it cuts the rest off).
pub const TEXT_MAX: usize = 40_000;

/// Above this many characters of escaped text ([`escaped_chars`]) a message is not sent at all:
/// Slack documents splitting longer ones into several, and one message sent stays one message.
pub const MESSAGE_MAX: usize = 4_000;

impl Typed {
    /// `other` goes out as the same message: the two are one text once trimmed as
    /// [`OutgoingText::from_typed`] trims them (line ends made `\n`, blank lines before the text
    /// and blank space after it dropped), naming the same people where they are picked, whatever
    /// name each is shown by. The same words with someone picked and without are two messages.
    pub fn sends_as(&self, other: &Typed) -> bool {
        encoded(&self.trimmed(), Broadcast::Plain) == encoded(&other.trimmed(), Broadcast::Plain)
    }
}

/// Whether the user confirmed that the broadcast words of a message notify everyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Broadcast {
    /// Not confirmed: a broadcast word goes as the literal word.
    Plain,
    /// Confirmed ("send and notify"): each broadcast word goes as Slack's own sequence.
    Confirmed,
}

/// Why a typed message cannot be sent as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotSendable {
    /// Nothing but blank space.
    Empty,
    /// The escaped text is this many characters over [`TEXT_MAX`].
    TooLong { over: usize },
}

/// One of the words that notify everyone in a conversation, in the order of how many they
/// notify (`@here` the fewest, `@everyone` the most).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BroadcastWord {
    Here,
    Channel,
    Everyone,
}

impl BroadcastWord {
    /// The word as it is typed: `@here`, `@channel` or `@everyone`.
    pub fn word(self) -> &'static str {
        match self {
            Self::Here => "@here",
            Self::Channel => "@channel",
            Self::Everyone => "@everyone",
        }
    }

    /// Slack's own sequence for it.
    fn token(self) -> &'static str {
        match self {
            Self::Here => "<!here>",
            Self::Channel => "<!channel>",
            Self::Everyone => "<!everyone>",
        }
    }
}

/// The wire text of one message. Made only by [`OutgoingText::from_typed`].
#[derive(Clone, PartialEq, Eq)]
pub struct OutgoingText(String);

impl OutgoingText {
    /// The wire text of `typed`: line ends made `\n`, blank lines at the start and blank space at
    /// the end dropped, `&`, `<` and `>` escaped, each person picked written as Slack's mention of
    /// their id and, when `broadcast` is [`Broadcast::Confirmed`], each broadcast word
    /// ([`broadcast_words`]) as Slack's sequence. At most [`TEXT_MAX`] characters once escaped.
    pub fn from_typed(typed: &Typed, broadcast: Broadcast) -> Result<Self, NotSendable> {
        let typed = typed.trimmed();
        if typed.text().is_empty() {
            return Err(NotSendable::Empty);
        }
        let out = encoded(&typed, broadcast);
        let n = out.chars().count();
        if n > TEXT_MAX {
            return Err(NotSendable::TooLong { over: n - TEXT_MAX });
        }
        Ok(Self(out))
    }

    /// The text as it is sent.
    pub fn wire(&self) -> &str {
        &self.0
    }

    /// Its length in characters (what [`TEXT_MAX`] counts).
    pub fn chars(&self) -> usize {
        self.0.chars().count()
    }
}

impl fmt::Debug for OutgoingText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "OutgoingText({} chars)", self.chars())
    }
}

/// A message the user sent from here, as far as it is known: where it went, the id it was sent
/// with, and its `ts` once Slack's answer gave one. Its `Debug` print names none of them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Sent<'a> {
    pub target: &'a Target,
    pub client: ClientMsgId,
    pub ts: Option<Ts>,
}

impl fmt::Debug for Sent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sent").field("placed", &self.ts.is_some()).finish_non_exhaustive()
    }
}

impl Sent<'_> {
    /// Whether `m`, read in `at` (a page, a live frame or a check), is this message's own copy:
    /// written by the user (`me`), in the same place, and with the same id or, once known, the same
    /// `ts`. Never by the id alone: a member who copies the id into their own message is not the
    /// user, and never by the text.
    pub fn settled_by(&self, me: &UserId, at: &Target, m: &Message) -> bool {
        &m.user == me
            && at == self.target
            && (m.client_msg_id == Some(self.client) || self.ts.is_some_and(|ts| ts == m.ts))
    }
}

/// `s` with `&`, `<` and `>` escaped as Slack's entities, `&` first.
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// `typed` (trimmed) as the wire text has it: escaped, but for Slack's own sequence of each
/// person picked and, once confirmed, of each broadcast word.
fn encoded(typed: &Typed, broadcast: Broadcast) -> String {
    let text = typed.text();
    let mentions = typed.mentions().iter().map(|m| (m.range(), format!("<@{}>", m.who.id().as_str())));
    let words = match broadcast {
        Broadcast::Plain => Vec::new(),
        Broadcast::Confirmed => broadcast_words(&typed.blanked()),
    };
    // A word is never found inside a mention (its bytes are blanked), so none overlap.
    let words = words.into_iter().map(|(range, word)| (range, word.token().to_string()));
    let mut tokens: Vec<(Range<usize>, String)> = mentions.chain(words).collect();
    tokens.sort_by_key(|(range, _)| range.start);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (range, token) in tokens {
        out.push_str(&escape(&text[at..range.start]));
        out.push_str(&token);
        at = range.end;
    }
    out.push_str(&escape(&text[at..]));
    out
}

/// The broadcast words of `text`, in order: `@here`, `@channel` and `@everyone` in any case,
/// with neither a letter, a digit nor `_` just before or after it (so `(@here)` and `@channel,`
/// are, `name@channel` and `@channels` are not), and never inside a `` `code` `` span or a
/// ```` ``` ```` block. Of a message, `text` is [`Typed::blanked`]: the name of a person picked
/// is no word.
fn broadcast_words(text: &str) -> Vec<(Range<usize>, BroadcastWord)> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if let Some(block) = rest.strip_prefix("```") {
            // An unclosed fence hides nothing (Slack shows it as written): detection errs towards
            // asking.
            if let Some(end) = block.find("```") {
                i += 3 + end + 3;
                continue;
            }
        }
        if let Some(span) = rest.strip_prefix('`') {
            let line = span.split('\n').next().unwrap_or_default();
            if let Some(end) = line.find('`') {
                i += end + 2;
                continue;
            }
        }
        if rest.starts_with('@') && boundary(text[..i].chars().next_back()) {
            let word = [
                ("here", BroadcastWord::Here),
                ("channel", BroadcastWord::Channel),
                ("everyone", BroadcastWord::Everyone),
            ]
            .into_iter()
            .find(|(w, _)| {
                rest.get(1..=w.len()).is_some_and(|s| s.eq_ignore_ascii_case(w))
                    && boundary(rest[1 + w.len()..].chars().next())
            });
            if let Some((w, kind)) = word {
                found.push((i..i + 1 + w.len(), kind));
                i += 1 + w.len();
                continue;
            }
        }
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    found
}

/// The broadcast word of `typed` that notifies the most ([`broadcast_words`]), if it has one. A
/// person picked whose name reads as one (`@channel`) is none.
pub fn widest(typed: &Typed) -> Option<BroadcastWord> {
    broadcast_words(&typed.blanked()).into_iter().map(|(_, word)| word).max()
}

/// `text` begins with a broadcast word, whole ([`broadcast_words`]).
pub fn starts_with_broadcast(text: &str) -> bool {
    broadcast_words(text).first().is_some_and(|(range, _)| range.start == 0)
}

/// The characters of `typed` the limits count ([`MESSAGE_MAX`], [`TEXT_MAX`]), as it is sent: its
/// text trimmed as [`OutgoingText::from_typed`] trims it, escaped, each person picked counted as
/// Slack's mention (not by the name shown) and each broadcast word as Slack's sequence (text with
/// one goes only as [`Broadcast::Confirmed`]); `0` when it is blank.
pub fn escaped_chars(typed: &Typed) -> usize {
    encoded(&typed.trimmed(), Broadcast::Confirmed).chars().count()
}

/// What is written after `text` is code: a ```` ``` ```` block, or on its last line a `` ` ``
/// span, is open at its end.
pub fn in_code(text: &str) -> bool {
    let mut rest = text;
    while let Some(i) = rest.find('`') {
        rest = &rest[i..];
        if let Some(block) = rest.strip_prefix("```") {
            let Some(end) = block.find("```") else { return true };
            rest = &block[end + 3..];
            continue;
        }
        let span = &rest[1..];
        match span.find(['`', '\n']) {
            None => return true,
            Some(end) => rest = &span[end + 1..],
        }
    }
    false
}

/// `text` in parts, in order, and whether each is code: a ```` ``` ```` block or a `` ` `` span of
/// one line, closed ([`in_code`]), with its backticks.
pub fn code_parts(text: &str) -> Vec<(bool, &str)> {
    let mut out = Vec::new();
    let (mut from, mut at) = (0, 0);
    while let Some(i) = text[at..].find('`') {
        let start = at + i;
        let rest = &text[start..];
        let fence = if rest.starts_with("```") { "```" } else { "`" };
        let inside = &rest[fence.len()..];
        let end = inside.find(fence).filter(|end| fence.len() > 1 || !inside[..*end].contains('\n'));
        let Some(end) = end.map(|end| start + 2 * fence.len() + end) else {
            at = start + fence.len();
            continue;
        };
        out.extend([(false, &text[from..start]), (true, &text[start..end])]);
        (from, at) = (end, end);
    }
    out.push((false, &text[from..]));
    out.retain(|(_, part)| !part.is_empty());
    out
}

/// A word may begin right after `before`: it ends with nothing, or with what joins no word.
pub fn word_may_begin(before: &str) -> bool {
    boundary(before.chars().next_back())
}

/// Nothing, or a character that does not join a word (not a letter, a digit or `_`).
fn boundary(c: Option<char>) -> bool {
    c.is_none_or(|c| !(c.is_alphanumeric() || c == '_'))
}

#[cfg(test)]
mod tests;
