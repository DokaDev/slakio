use super::*;
use crate::emoji_name::{ALIASES, SPELLED};

fn parsed(raw: &str) -> EmojiName {
    EmojiName::parse(raw).unwrap_or_else(|| panic!("{raw:?} is a name"))
}

#[test]
fn look_alikes_of_standard_names_are_never_sendable_even_when_listed() {
    // Each passes for `tada`, `+1` or `eyes`, and is a name a reaction frame could carry.
    for raw in [
        "t\u{0430}da",          // Cyrillic a
        "t\u{03B1}da",          // Greek alpha
        "\u{FF54}\u{FF41}da",   // fullwidth t, a
        "t\u{00E0}da",          // Latin-1 a with grave
        "t\u{1EA1}da",          // Latin Extended Additional a with dot below
        "ta\u{0257}a",          // IPA d with hook
        "tad\u{0335}a",         // a combining stroke left uncomposed
        "\u{FF0B}1",            // fullwidth plus
        "\u{FE62}1",            // small plus
        "\u{207A}1",            // superscript plus
        "\u{0435}yes",          // Cyrillic ie
        "eye\u{0455}",          // Cyrillic dze
        "\u{212F}yes",          // script small e (Letterlike Symbols)
        "\u{1D41E}yes",         // mathematical bold e
        "\u{24D4}yes",          // circled e (Enclosed Alphanumerics)
        "\u{13AC}YES",          // Cherokee E
        "\u{0565}yes",          // Armenian ech
        "man\u{2010}shrugging", // a hyphen that is not `-`
    ] {
        // Some (fullwidth letters, say) are no name at all already; the others are refused here.
        let Some(name) = EmojiName::parse(raw) else { continue };
        assert!(!name.write_safe(), "{raw:?}");
        assert!(!sendable(&name, |_| true), "{raw:?}: listed, still not sendable");
    }
    // The scripts a name may hold: these are names, refused for writes only.
    for raw in ["t\u{0430}da", "t\u{03B1}da", "\u{0435}yes", "\u{13AC}YES", "\u{FE62}1"] {
        assert!(EmojiName::parse(raw).is_some_and(|n| !n.write_safe()), "{raw:?}");
    }
    // A skin tone does not make a look-alike base safe.
    let toned = parsed("\u{FE62}1::skin-tone-3");
    assert!(!sendable(&toned, |_| true));
}

#[test]
fn standard_names_are_sendable_without_a_list() {
    for raw in
        ["tada", "+1", "eyes", "thumbsup", "+1::skin-tone-3", "wave::skin-tone-6", "man-shrugging", "simple_smile"]
    {
        let name = parsed(raw);
        assert!(sendable(&name, |_| false), "{raw:?}");
    }
    // Every standard name the core knows passes the script rule.
    let names = emojis::iter().flat_map(|e| e.shortcodes()).chain(SPELLED.iter().map(|(s, _)| *s));
    for raw in names.chain(ALIASES.iter().map(|(a, _)| *a)) {
        if let Some(name) = EmojiName::parse(raw) {
            assert!(name.write_safe(), "{raw:?}");
            assert!(sendable(&name, |_| false), "{raw:?}");
        }
    }
}

#[test]
fn a_workspace_name_is_sendable_only_when_its_list_holds_it() {
    for raw in ["\u{CD95}\u{D558}", "\u{304A}\u{795D}\u{3044}", "\u{795D}", "party-parrot", "it's_fine", "ship_it_2"] {
        let name = parsed(raw);
        assert!(name.write_safe(), "{raw:?}");
        assert!(sendable(&name, |b| b == raw), "{raw:?}: listed");
        assert!(!sendable(&name, |_| false), "{raw:?}: neither standard nor listed");
    }
    // The list is asked with the base, the skin tone left out.
    let toned = parsed("party-parrot::skin-tone-2");
    assert!(sendable(&toned, |b| b == "party-parrot"));
}

#[test]
fn a_character_outside_the_allowed_set_is_never_written_even_when_listed() {
    // Look-alikes of no listed block, marks, blanks and fillers. Some are no name at all already;
    // `names` are names: Lisu A, Canadian Syllabics A, Tifinagh O, a Hebrew point, an ASCII
    // capital (Slack's names are lowercase), Thai (no look-alike, but not in the set either).
    let names = ["t\u{A4EE}da", "\u{15C5}ok", "\u{2D54}k", "tad\u{0591}a", "Tada", "\u{0E01}\u{0E02}"];
    for raw in names.into_iter().chain([
        "tada\u{E0100}", // a variation selector of the supplement
        "ta\u{3164}da",  // Hangul filler
        "\u{115F}tada",  // Hangul choseong filler
        "ta\u{1160}da",  // Hangul jungseong filler
        "ta\u{FFA0}da",  // halfwidth Hangul filler
        "ta\u{2800}da",  // braille blank
        "tada\u{E000}",  // private use
    ]) {
        let Some(name) = EmojiName::parse(raw) else {
            assert!(!names.contains(&raw), "{raw:?} is a name");
            continue;
        };
        assert!(!name.write_safe(), "{raw:?}");
        assert!(!sendable(&name, |_| true), "{raw:?}: listed, still not sendable");
    }
    // What the set holds besides ASCII: Hangul letters and syllables, kana, ideographs.
    for raw in ["\u{314B}\u{314B}", "\u{B77C}\u{BA74}", "\u{30E9}\u{30FC}\u{30E1}\u{30F3}", "\u{4EBA}\u{3005}"] {
        assert!(parsed(raw).write_safe(), "{raw:?}");
    }
}
