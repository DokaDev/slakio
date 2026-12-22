//! How what is typed after `@` finds a person by one of their names. Both are compared lowercase
//! and composed (NFC). Hangul is found as it is typed: by the given name alone, by the initial
//! consonants of the syllables, and with the last syllable unfinished (its vowel or its final
//! consonant still to come, or a final consonant that the next syllable will take).

use crate::input::hangul::{is_initial, parts, syllable};

/// How well a name fits what is typed, the better first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// It, or a word of it, begins so (every name, with nothing typed).
    Start,
    /// The initial consonants of its syllables.
    Initials,
    /// Inside a word.
    Inside,
}

/// How `name` fits `query` (both [`crate::text::folded`]), if it does.
pub fn fit(name: &str, query: &str) -> Option<Fit> {
    if query.is_empty() {
        return Some(Fit::Start);
    }
    let starts = word_starts(name);
    if starts.iter().any(|i| begins(&name[*i..], query)) || words_in_any_order(name, query) {
        return Some(Fit::Start);
    }
    if starts_with_initials(name, query) {
        return Some(Fit::Initials);
    }
    let inside = || name.char_indices().any(|(i, _)| begins(&name[i..], query));
    (query.chars().count() >= 2 && inside()).then_some(Fit::Inside)
}

/// The words of `name`: runs of letters and digits, and where each is.
fn words(name: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    name.split(|c: char| !c.is_alphanumeric()).filter_map(move |word| {
        let start = at;
        // Past the one character it was split at.
        at += word.len() + name[at + word.len()..].chars().next().map_or(0, char::len_utf8);
        (!word.is_empty()).then_some((start, word))
    })
}

/// Where what is typed may begin in `name`: at its start, at each word, and in a Hangul word of
/// 3 or 4 syllables at the second, where the given name is.
fn word_starts(name: &str) -> Vec<usize> {
    let mut out = vec![0];
    for (at, word) in words(name) {
        out.push(at);
        let n = word.chars().count();
        if (3..=4).contains(&n) && word.chars().all(|c| syllable(c).is_some()) {
            out.extend(word.chars().next().map(|c| at + c.len_utf8()));
        }
    }
    out
}

/// `text` begins with `query`, whose last syllable may be unfinished.
fn begins(text: &str, query: &str) -> bool {
    let mut query = query.chars();
    let Some(last) = query.next_back() else { return true };
    let mut text = text.chars();
    query.all(|q| text.next() == Some(q)) && {
        let (at, after) = (text.next(), text.next());
        at.is_some_and(|c| c == last || unfinished(last, c, after))
    }
}

/// Syllable `typed`, unfinished, may become `c` (with `after` following it).
fn unfinished(typed: char, c: char, after: Option<char>) -> bool {
    let Some(c) = syllable(c) else { return false };
    let Some(typed) = syllable(typed) else { return c.initial == typed };
    if (typed.initial, typed.vowel) != (c.initial, c.vowel) {
        return false;
    }
    // No final consonant yet: any. One that the next syllable takes, or half of one.
    let Some(last) = typed.last else { return true };
    let (kept, taken) = parts(last).map_or((None, last), |[kept, taken]| (Some(kept), taken));
    c.last == kept && after.and_then(syllable).is_some_and(|a| a.initial == taken)
}

/// Every word typed but the last is a whole word of `name`, the last one begins another, in any
/// order (`kim min` finds `Minsu Kim`).
fn words_in_any_order(name: &str, query: &str) -> bool {
    let mut typed: Vec<&str> = query.split(char::is_whitespace).collect();
    let Some(last) = typed.pop().filter(|_| !typed.is_empty()) else { return false };
    let mut left: Vec<&str> = words(name).map(|(_, w)| w).collect();
    let whole = typed.into_iter().filter(|w| !w.is_empty()).all(|t| {
        let at = left.iter().position(|w| *w == t);
        at.map(|i| left.remove(i)).is_some()
    });
    whole && left.iter().any(|w| begins(w, last))
}

/// `query` is initial consonants only (two typed together may have come as one compound), and
/// those of a word's syllables in a row are the same.
fn starts_with_initials(name: &str, query: &str) -> bool {
    let typed: String = query.chars().flat_map(|c| parts(c).map_or(vec![c], |p| p.to_vec())).collect();
    typed.chars().all(is_initial)
        && words(name).any(|(_, word)| {
            let initials: String = word.chars().map(|c| syllable(c).map_or(c, |s| s.initial)).collect();
            initials.contains(&typed)
        })
}

#[cfg(test)]
mod tests;
