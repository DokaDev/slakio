//! An emoji's name as a reaction carries it, checked once and made canonical ([`EmojiName`]):
//! what a live frame's reaction is matched by, and what a reaction's request will carry.
//!
//! * An optional skin tone `::skin-tone-2` to `::skin-tone-6` is read first; it stays part of
//!   the name (`+1::skin-tone-3` is never `+1`).
//! * The rest, in Unicode's canonical composition ([`nfc`]), is 1 to [`BASE_BYTES`] bytes, with
//!   no `:`, no blank, no control or format character (bidi controls, zero-width joiners,
//!   [`crate::images::emoji::FORMAT`]), none of what a shortcode never holds either (private
//!   use, conjoining Hangul jamo and fillers, lookalikes of ASCII letters and digits), no
//!   variation selector or combining grapheme joiner, and none of `& = % ? # /`; never only
//!   marks that join the character before them.
//! * A standard emoji's other names are the one Slack keeps ([`standard`]): `thumbsup` is
//!   `+1`, `simple_smile` is `slightly_smiling_face`. Any other name (a workspace's own emoji)
//!   is kept as it is.
//! * A name a write may carry is checked once more ([`sendable`]): allowed letters only, and a
//!   standard name or one of the workspace's own.
//! * Standard emoji have Korean search names ([`ko_names`], [`ko_named`]) and everyday words
//!   ([`ko_words`]), never sent.

mod korean;
mod nfc;
mod safe;
mod standard;

pub use korean::{ko_named, ko_names, ko_words, name_key};
pub use nfc::nfc;
pub use safe::{WRITABLE, sendable};
pub use standard::{ALIASES, SPELLED, standard};

use std::fmt;

/// The most bytes of a name, its skin tone left out.
pub const BASE_BYTES: usize = 100;

/// The most bytes of a name looked at before it is composed (decomposed Hangul is three times
/// its syllables), its skin tone left out.
const RAW_BYTES: usize = 3 * BASE_BYTES;

/// The characters a name never holds besides blanks, controls and format characters: they mean
/// something in a request's form body or address.
const SYMBOLS: [char; 6] = ['&', '=', '%', '?', '#', '/'];

/// `c` never stands in a name: a `:`, a blank, a control or format character, what a shortcode
/// never holds ([`crate::images::emoji::refused`]), a variation selector or the combining
/// grapheme joiner (both draw nothing), or one of [`SYMBOLS`].
fn refused(c: char) -> bool {
    c == ':'
        || c.is_whitespace()
        || c.is_control()
        || crate::images::emoji::format(c)
        || crate::images::emoji::refused(c)
        || ('\u{FE00}'..='\u{FE0F}').contains(&c)
        || c == '\u{034F}'
        || SYMBOLS.contains(&c)
}

/// A checked, canonical emoji name (no colons around it): its base and its skin tone, if any.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EmojiName {
    /// The whole name as Slack keeps it: the base, then `::skin-tone-N` when it has one.
    name: String,
    /// The skin tone, 2 to 6.
    tone: Option<u8>,
}

impl EmojiName {
    /// `raw` (a name without colons) checked and made canonical; `None` when it is not one.
    pub fn parse(raw: &str) -> Option<Self> {
        let (base, tone) = match raw.split_once("::") {
            Some((base, suffix)) => (base, Some(skin_tone(suffix)?)),
            None => (raw, None),
        };
        if base.len() > RAW_BYTES {
            return None;
        }
        let base = nfc(base);
        let marks_only = base.chars().all(crate::images::emoji::joins);
        if base.is_empty() || base.len() > BASE_BYTES || base.chars().any(refused) || marks_only {
            return None;
        }
        let base = standard(&base).and_then(standard::slack_name).unwrap_or(base.as_ref());
        let name = match tone {
            Some(t) => format!("{base}::skin-tone-{t}"),
            None => base.to_string(),
        };
        Some(Self { name, tone })
    }

    /// The whole name, as Slack keeps it (`+1`, `+1::skin-tone-3`).
    pub fn as_str(&self) -> &str {
        &self.name
    }

    /// The name without its skin tone.
    pub fn base(&self) -> &str {
        match self.tone {
            Some(_) => self.name.rsplit_once("::").map_or(self.name.as_str(), |(base, _)| base),
            None => &self.name,
        }
    }

    /// The skin tone, 2 to 6, when it has one.
    pub fn skin_tone(&self) -> Option<u8> {
        self.tone
    }
}

impl fmt::Display for EmojiName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// The tone of suffix `skin-tone-N`, N 2 to 6.
fn skin_tone(suffix: &str) -> Option<u8> {
    match suffix.strip_prefix("skin-tone-")? {
        "2" => Some(2),
        "3" => Some(3),
        "4" => Some(4),
        "5" => Some(5),
        "6" => Some(6),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
