//! Which names a write may carry ([`sendable`]). A reaction sent under a name that only looks
//! like the one the user meant reacts with something else, so a name is sent only when:
//!
//! * its base (the name without its skin tone) is a standard emoji's ([`super::standard`]), or
//!   is in the workspace's own emoji list (the caller looks that up: the core has no list); and
//! * its base holds no character of a script or block whose letters pass for ASCII ones
//!   ([`EmojiName::write_safe`], [`CONFUSABLE`]): Latin beyond ASCII (Latin-1 Supplement, Latin
//!   Extended A to G and Additional, IPA, phonetic extensions, spacing modifier letters),
//!   combining marks, Greek and Coptic, Cyrillic (every block), Armenian, Cherokee, fullwidth
//!   and halfwidth forms, letterlike symbols, number forms, enclosed and mathematical
//!   alphanumerics, and the dashes, quotes, plus and minus that pass for `-`, `+` and `'`.
//!
//! ASCII letters and digits, `-`, `_`, `+`, `'`, Hangul, CJK, kana and the digits of other
//! scripts stay allowed (but not the halfwidth kana and Hangul of the fullwidth and halfwidth
//! forms), so a workspace's own Korean or Japanese name is sent when it is in its list, and
//! `tada` spelled with a Cyrillic a (U+0430) never is, even when a list holds it.

use super::EmojiName;

/// The blocks whose characters a name to write never holds: they pass for ASCII letters,
/// digits, `-`, `+` or `'`, or put a mark on them.
pub const CONFUSABLE: &[(char, char)] = &[
    // Latin-1 Supplement, Latin Extended-A and -B, IPA Extensions, Spacing Modifier Letters,
    // Combining Diacritical Marks, Greek and Coptic, Cyrillic and its Supplement, Armenian.
    ('\u{0080}', '\u{058F}'),
    ('\u{13A0}', '\u{13FF}'), // Cherokee
    ('\u{1AB0}', '\u{1AFF}'), // Combining Diacritical Marks Extended
    ('\u{1C80}', '\u{1C8F}'), // Cyrillic Extended-C
    // Phonetic Extensions and their Supplement, Combining Diacritical Marks Supplement, Latin
    // Extended Additional, Greek Extended.
    ('\u{1D00}', '\u{1FFF}'),
    ('\u{2010}', '\u{201F}'),   // dashes and quotes
    ('\u{2032}', '\u{2037}'),   // primes
    ('\u{2070}', '\u{209F}'),   // Superscripts and Subscripts
    ('\u{20D0}', '\u{20FF}'),   // Combining Diacritical Marks for Symbols
    ('\u{2100}', '\u{218F}'),   // Letterlike Symbols, Number Forms
    ('\u{2212}', '\u{2213}'),   // minus, minus-or-plus
    ('\u{2460}', '\u{24FF}'),   // Enclosed Alphanumerics
    ('\u{2C60}', '\u{2CFF}'),   // Latin Extended-C, Coptic
    ('\u{2DE0}', '\u{2DFF}'),   // Cyrillic Extended-A
    ('\u{A640}', '\u{A69F}'),   // Cyrillic Extended-B
    ('\u{A720}', '\u{A7FF}'),   // Latin Extended-D
    ('\u{AB30}', '\u{AB6F}'),   // Latin Extended-E
    ('\u{AB70}', '\u{ABBF}'),   // Cherokee Supplement
    ('\u{FB00}', '\u{FB17}'),   // Latin and Armenian ligatures
    ('\u{FE20}', '\u{FE2F}'),   // Combining Half Marks
    ('\u{FE50}', '\u{FE6F}'),   // Small Form Variants
    ('\u{FF00}', '\u{FFEF}'),   // Halfwidth and Fullwidth Forms
    ('\u{10780}', '\u{107BF}'), // Latin Extended-F
    ('\u{1D400}', '\u{1D7FF}'), // Mathematical Alphanumeric Symbols
    ('\u{1DF00}', '\u{1DFFF}'), // Latin Extended-G
    ('\u{1E030}', '\u{1E08F}'), // Cyrillic Extended-D
    ('\u{1F100}', '\u{1F1FF}'), // Enclosed Alphanumeric Supplement
];

/// `c` is one of [`CONFUSABLE`].
fn confusable(c: char) -> bool {
    CONFUSABLE.iter().any(|(from, to)| (*from..=*to).contains(&c))
}

impl EmojiName {
    /// The script rule of a name to write: its base holds no character of [`CONFUSABLE`]. Only
    /// half of what a write needs ([`sendable`]); the half a backend can check without the
    /// workspace's emoji list.
    pub fn write_safe(&self) -> bool {
        !self.base().chars().any(confusable)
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
