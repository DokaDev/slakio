use super::*;

#[test]
fn the_tables_are_sorted_for_their_searches() {
    assert!(DECOMPOSED.windows(2).all(|w| w[0].0 < w[1].0));
    assert!(COMPOSED.windows(2).all(|w| (w[0].0, w[0].1) < (w[1].0, w[1].1)));
    assert!(CLASSES.iter().all(|(from, to, c)| from <= to && *c != 0));
    assert!(CLASSES.windows(2).all(|w| w[0].1 < w[1].0));
}

#[test]
fn ascii_and_text_in_nfc_already_come_back_as_they_are() {
    for s in ["thumbsup", "+1", "\u{E9}", "\u{AC10}\u{C0AC}", "\u{915}\u{93C}"] {
        assert!(matches!(nfc(s), Cow::Borrowed(b) if b == s), "{s:?}");
    }
}

/// Each case and its canonical composition, as Unicode's own data gives it (checked against
/// Python's `unicodedata.normalize("NFC", …)`, Unicode 15.0).
#[test]
fn decomposed_text_composes_as_unicode_says() {
    let cases = [
        // A letter and its accent; the Angstrom and Ohm signs (singletons).
        ("e\u{301}", "\u{E9}"),
        ("\u{212B}", "\u{C5}"),
        ("\u{2126}", "\u{3A9}"),
        // Marks put in canonical order, the one that composes taken in.
        ("\u{1E0B}\u{323}", "\u{1E0D}\u{307}"),
        ("q\u{307}\u{323}", "q\u{323}\u{307}"),
        ("A\u{30A}\u{323}", "\u{1EA0}\u{30A}"),
        ("A\u{327}\u{301}", "\u{C1}\u{327}"),
        ("\u{C5}\u{301}", "\u{1FA}"),
        // A mark blocked by one of the same class stays.
        ("a\u{308}\u{301}", "\u{E4}\u{301}"),
        // Excluded from composition: decomposed for good.
        ("\u{958}", "\u{915}\u{93C}"),
        ("\u{344}", "\u{308}\u{301}"),
        ("\u{1D15E}", "\u{1D157}\u{1D165}"),
        ("\u{1E9B}\u{323}", "\u{1E9B}\u{323}"),
        // A CJK compatibility ideograph is its unified one.
        ("\u{F900}", "\u{8C48}"),
        // Two starters that compose.
        ("\u{B47}\u{B3E}", "\u{B4B}"),
        // Hangul by rule: jamo into a syllable, a syllable and a trailing consonant.
        ("\u{1100}\u{1161}\u{11B7}", "\u{AC10}"),
        ("\u{AC00}\u{11A8}", "\u{AC01}"),
    ];
    for (from, to) in cases {
        assert_eq!(nfc(from), to, "{from:?}");
        assert_eq!(nfc(to), to, "{to:?} is its own composition");
    }
}

#[test]
fn combining_classes_are_read_from_their_runs() {
    assert_eq!(class('a'), 0);
    assert_eq!(class('\u{300}'), 230);
    assert_eq!(class('\u{323}'), 220);
    assert_eq!(class('\u{345}'), 240);
    assert_eq!(class('\u{93C}'), 7);
    assert_eq!(class('\u{1D165}'), 216);
}
