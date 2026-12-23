use super::*;

/// The Korean catalog's names for `key`, read from `locales/ko.toml` when the test runs: the
/// tests hold no Korean text of their own.
fn ko_text(key: &str) -> String {
    let table: toml::Table = include_str!("../../../../../locales/ko.toml").parse().expect("ko.toml");
    table[key].as_str().expect("a string").to_string()
}

#[test]
fn every_emoji_name_key_is_a_known_emoji() {
    assert!(EMOJI_NAMES_KO.len() > 1000, "{} names", EMOJI_NAMES_KO.len());
    assert!(EMOJI_NAMES_KO.windows(2).all(|w| w[0].0 < w[1].0), "sorted by key, once each");
    for &(key, names) in EMOJI_NAMES_KO {
        let glyph = glyph_of(key).unwrap_or_else(|| panic!("{key}: not code points"));
        let e = emojis::get(&glyph).unwrap_or_else(|| panic!("{key}: not an emoji the crate knows"));
        assert!(e.shortcode().is_some(), "{key}: no shortcode");
        assert!(e.skin_tone().is_none_or(|t| t == emojis::SkinTone::Default), "{key}: a skin tone variant");
        assert_eq!(name_key(e.as_str()), key);
        assert!(!names.is_empty() && names.split(" | ").all(|n| !n.trim().is_empty()), "{key}: {names:?}");
    }
}

#[test]
fn ko_names_finds_an_emoji_with_or_without_its_variation_selector() {
    // U+1F44D thumbs up; U+2764 U+FE0F red heart (CLDR keys leave U+FE0F out).
    assert_eq!(name_key("\u{1F44D}"), "1f44d");
    assert_eq!(name_key("\u{2764}\u{FE0F}"), "2764");
    assert_eq!(ko_names("\u{1F44D}"), Some(ko_text("emoji_name.1f44d").as_str()));
    assert_eq!(ko_names("\u{2764}\u{FE0F}"), Some(ko_text("emoji_name.2764").as_str()));
    assert_eq!(ko_names("\u{2764}"), ko_names("\u{2764}\u{FE0F}"));
    assert_eq!(ko_names("x"), None);
    assert_eq!(ko_names(""), None);
    let thumbs = ko_named().find(|(e, _)| e.shortcode() == Some("+1")).expect("+1 has Korean names");
    assert_eq!(thumbs.1, ko_text("emoji_name.1f44d"));
    assert_eq!(ko_named().count(), EMOJI_NAMES_KO.len());
}

/// A word that is some emoji's own name too goes to the emoji of the list, so there are few: U+B208
/// (the single eye's), U+D3ED U+C8FD (the firecracker's) and U+D558 U+D2B8 (the heart suit's). Add
/// one here only on purpose.
#[test]
fn every_word_names_a_standard_emoji_and_takes_only_three_own_names() {
    let words: Vec<_> = ko_words().collect();
    assert_eq!(words.len(), EMOJI_WORDS_KO.len());
    assert!((40..=100).contains(&words.len()), "{}", words.len());
    for (word, name) in &words {
        assert!(crate::emoji_name::standard(name.as_str()).is_some(), "{word}: {name}");
    }
    let own = |w: &str| EMOJI_NAMES_KO.iter().any(|(_, names)| names.split(" | ").next() == Some(w));
    let taken: Vec<&str> = words.iter().map(|(w, _)| *w).filter(|w| own(w)).collect();
    assert_eq!(taken, ["\u{B208}", "\u{D3ED}\u{C8FD}", "\u{D558}\u{D2B8}"]);
}
