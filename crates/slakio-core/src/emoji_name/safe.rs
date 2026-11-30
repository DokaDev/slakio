//! Which names a write may carry ([`sendable`]). A reaction sent under a name that only looks
//! like the one the user meant reacts with something else, so a name is sent only when:
//!
//! * its base (the name without its skin tone) is a standard emoji's ([`super::standard`]), or
//!   is in the workspace's own emoji list (the caller looks that up: the core has no list); and
//! * its base holds only characters of a short allowed set ([`EmojiName::write_safe`],
//!   [`WRITABLE`]): ASCII lowercase letters and digits, `_`, `-`, `+` and `'`; Hangul syllables
//!   and compatibility letters (not the fillers, which draw as nothing); hiragana and katakana
//!   (not the halfwidth ones) with the prolonged sound mark; CJK ideographs and the iteration
//!   mark.
//!
//! An allowed set, not a list of what to refuse: a character of no listed block (another
//! script's look-alike letters, a mark, a variation selector, a blank, a private use one) is
//! refused without being named. So a workspace's own Korean or Japanese name is sent when it is
//! in its list, and `tada` spelled with a Cyrillic a (U+0430) never is, even when a list holds
//! it. A name of another script (Thai, Arabic, the digits of other scripts) is not sent either:
//! the price of a rule that fails closed.

use super::EmojiName;

/// The characters a name to write may hold, besides ASCII lowercase letters, digits, `_`, `-`,
/// `+` and `'`.
pub const WRITABLE: &[(char, char)] = &[
    ('\u{3005}', '\u{3005}'),   // ideographic iteration mark
    ('\u{3041}', '\u{3096}'),   // hiragana
    ('\u{309D}', '\u{309F}'),   // hiragana iteration marks, digraph
    ('\u{30A1}', '\u{30FA}'),   // katakana
    ('\u{30FC}', '\u{30FF}'),   // prolonged sound mark, katakana iteration marks, digraph
    ('\u{3131}', '\u{3163}'),   // Hangul compatibility letters (U+3164, the filler, left out)
    ('\u{3165}', '\u{318E}'),   // the rest of them
    ('\u{3400}', '\u{4DBF}'),   // CJK Unified Ideographs Extension A
    ('\u{4E00}', '\u{9FFF}'),   // CJK Unified Ideographs
    ('\u{AC00}', '\u{D7A3}'),   // Hangul syllables
    ('\u{20000}', '\u{2EBEF}'), // CJK Unified Ideographs Extensions B to F
    ('\u{30000}', '\u{3134F}'), // CJK Unified Ideographs Extension G
];

/// `c` may be in a name to write.
fn writable(c: char) -> bool {
    matches!(c, 'a'..='z' | '0'..='9' | '_' | '-' | '+' | '\'')
        || WRITABLE.iter().any(|(from, to)| (*from..=*to).contains(&c))
}

impl EmojiName {
    /// The script rule of a name to write: its base holds only characters of the allowed set
    /// (ASCII and [`WRITABLE`]). Only half of what a write needs ([`sendable`]); the half a
    /// backend can check without the workspace's emoji list.
    pub fn write_safe(&self) -> bool {
        self.base().chars().all(writable)
    }
}

/// `name` may be sent in a write: it passes the script rule ([`EmojiName::write_safe`]), and its
/// base is a standard emoji's or one the workspace's own list holds (`in_custom_list` is asked
/// with the base, the skin tone left out).
pub fn sendable(name: &EmojiName, in_custom_list: impl Fn(&str) -> bool) -> bool {
    name.write_safe() && (super::standard(name.base()).is_some() || in_custom_list(name.base()))
}

#[cfg(test)]
mod tests;
