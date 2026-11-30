//! Unicode's canonical composition (NFC), so one name typed or kept in two forms (a Latin letter
//! and a combining accent, or the accented letter; decomposed Hangul jamo, or the syllables) is
//! one name. The data is Unicode 15.0's, the version of the digits and format characters of
//! [`crate::images::emoji`]: each character's full canonical decomposition ([`DECOMPOSED`]), the
//! pairs that compose ([`COMPOSED`]) and the combining classes ([`CLASSES`]); the Hangul
//! syllables compose by rule ([`crate::images::emoji::compose_hangul`]'s).
//!
//! The tables are generated: for every code point (surrogates and Hangul syllables left out),
//! `DECOMPOSED` holds `normalize("NFD", c)` where it differs from `c`; `COMPOSED` holds the
//! pair of each two-character canonical `decomposition(c)` with `normalize("NFC", c) == c`;
//! `CLASSES` holds the runs of equal non-zero `combining(c)`. Each table is sorted.

mod composed;
mod decomposed;

use composed::{CLASSES, COMPOSED};
use decomposed::DECOMPOSED;
use std::borrow::Cow;

/// `s` in Unicode's canonical composition (NFC); `s` itself (borrowed) when it is already.
pub fn nfc(s: &str) -> Cow<'_, str> {
    if s.is_ascii() {
        return Cow::Borrowed(s);
    }
    let mut chars: Vec<char> = Vec::with_capacity(s.len());
    for c in s.chars() {
        decompose(c, &mut chars);
    }
    order(&mut chars);
    let composed = compose(&chars);
    if composed == s { Cow::Borrowed(s) } else { Cow::Owned(composed) }
}

/// Push `c`'s full canonical decomposition onto `out` (`c` itself when it has none). A Hangul
/// syllable stays as it is: composition only ever gives it back.
fn decompose(c: char, out: &mut Vec<char>) {
    match DECOMPOSED.binary_search_by_key(&u32::from(c), |(from, _)| *from) {
        Ok(i) => out.extend(DECOMPOSED[i].1.chars()),
        Err(_) => out.push(c),
    }
}

/// The canonical combining class of `c` (0 for a starter).
fn class(c: char) -> u8 {
    let c = u32::from(c);
    match CLASSES.binary_search_by(|(from, to, _)| {
        if *to < c {
            std::cmp::Ordering::Less
        } else if *from > c {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    }) {
        Ok(i) => CLASSES[i].2,
        Err(_) => 0,
    }
}

/// Put each run of marks in canonical order: by combining class, stable (a starter, class 0,
/// never moves).
fn order(chars: &mut [char]) {
    for i in 1..chars.len() {
        let mut j = i;
        while j > 0 {
            let (before, at) = (class(chars[j - 1]), class(chars[j]));
            if at == 0 || before <= at {
                break;
            }
            chars.swap(j - 1, j);
            j -= 1;
        }
    }
}

/// The character `a` and `b` compose into, if they do.
fn pair(a: char, b: char) -> Option<char> {
    if let Some(syllable) = crate::images::emoji::joined(a, b) {
        return Some(syllable);
    }
    let key = (u32::from(a), u32::from(b));
    let i = COMPOSED.binary_search_by_key(&key, |(x, y, _)| (*x, *y)).ok()?;
    char::from_u32(COMPOSED[i].2)
}

/// `chars` (decomposed, in canonical order) composed: each character joins the last starter
/// before it when nothing between blocks it (a starter, or a mark of the same or a higher class).
fn compose(chars: &[char]) -> String {
    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    // The last starter's place in `out`, and the class of the last character after it.
    let mut starter: Option<usize> = None;
    let mut last: Option<u8> = None;
    for &c in chars {
        let cc = class(c);
        if let Some(s) = starter {
            let blocked = last.is_some_and(|l| l == 0 || l >= cc);
            if !blocked && let Some(joined) = pair(out[s], c) {
                out[s] = joined;
                continue;
            }
        }
        if cc == 0 {
            starter = Some(out.len());
            last = None;
        } else {
            last = Some(cc);
        }
        out.push(c);
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests;
