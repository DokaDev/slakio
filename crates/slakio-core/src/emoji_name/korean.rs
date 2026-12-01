//! Korean search names of standard emoji, from Unicode CLDR's Korean annotations (the
//! generated `emoji_name.*` block of `locales/ko.toml`, [`EMOJI_NAMES_KO`]). They are search
//! terms only: a reaction always carries the emoji's Slack name.

use crate::i18n::EMOJI_NAMES_KO;

/// The key of `glyph` in [`EMOJI_NAMES_KO`]: its code points in lowercase hex joined by `_`,
/// U+FE0F left out (`"1f44d"`).
pub fn name_key(glyph: &str) -> String {
    let hex: Vec<String> = glyph.chars().filter(|&c| c != '\u{FE0F}').map(|c| format!("{:x}", u32::from(c))).collect();
    hex.join("_")
}

/// The emoji text of key `key` (U+FE0F left out), if it is code points.
fn glyph_of(key: &str) -> Option<String> {
    key.split('_').map(|cp| u32::from_str_radix(cp, 16).ok().and_then(char::from_u32)).collect()
}

/// The Korean search names of standard emoji `glyph` (with or without U+FE0F), joined by
/// `" | "`, if CLDR has any.
pub fn ko_names(glyph: &str) -> Option<&'static str> {
    let key = name_key(glyph);
    EMOJI_NAMES_KO.binary_search_by(|(k, _)| (*k).cmp(key.as_str())).ok().map(|i| EMOJI_NAMES_KO[i].1)
}

/// Every standard emoji with Korean search names, with those names (joined by `" | "`), in
/// key order.
pub fn ko_named() -> impl Iterator<Item = (&'static emojis::Emoji, &'static str)> {
    EMOJI_NAMES_KO.iter().filter_map(|&(key, names)| Some((emojis::get(&glyph_of(key)?)?, names)))
}

#[cfg(test)]
mod tests;
