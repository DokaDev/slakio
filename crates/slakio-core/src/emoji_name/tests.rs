use super::*;

fn name(raw: &str) -> Option<String> {
    EmojiName::parse(raw).map(|n| n.as_str().to_string())
}

#[test]
fn emoji_name_parses_the_skin_tone_then_rejects_colons_spaces_cc_cf_and_symbols() {
    for tone in 2..=6 {
        let n = EmojiName::parse(&format!("wave::skin-tone-{tone}")).expect("a toned name");
        assert_eq!((n.base(), n.skin_tone()), ("wave", Some(tone)));
        assert_eq!(n.as_str(), format!("wave::skin-tone-{tone}"));
    }
    let plain = EmojiName::parse("wave").unwrap();
    assert_eq!((plain.base(), plain.skin_tone()), ("wave", None));
    for bad in [
        "",
        "::skin-tone-2",
        "wave::skin-tone-1",
        "wave::skin-tone-7",
        "wave::skin-tone-",
        "wave::skin-tone-22",
        "wave:skin-tone-2",
        "wave::skin-tone-2::skin-tone-3",
        "a:b",
        ":wave:",
        "a::b",
        "wave ",
        "a b",
        "a\tb",
        "a\u{3000}b",
        "a\u{0}b",
        "a\u{7}b",
        "a\u{85}b",
        "a\u{200B}b",
        "a\u{200D}b",
        "a\u{202E}b",
        "a\u{2066}b",
        "a\u{FEFF}b",
        "a\u{AD}b",
        "a\u{E0041}b",
        "a&b",
        "a=b",
        "a%20b",
        "a?b",
        "a#b",
        "a/b",
        "../x",
    ] {
        assert_eq!(name(bad), None, "{bad:?}");
    }
    // A Korean name of syllables (33 of them are 99 bytes), Latin letters with marks, digits,
    // `_ + - ' .` are names.
    for good in ["+1", "-1", "100", "white_check_mark", "o'clock", "a.b", "\u{AC10}\u{C0AC}", "caf\u{E9}", "x_y"] {
        assert_eq!(name(good).as_deref(), Some(good), "{good:?}");
    }
    assert!(name(&"a".repeat(BASE_BYTES)).is_some(), "at the cap");
    assert_eq!(name(&"a".repeat(BASE_BYTES + 1)), None, "past it");
    assert!(name(&format!("{}::skin-tone-2", "a".repeat(BASE_BYTES))).is_some(), "the tone is not counted");
    assert_eq!(name(&"a".repeat(10_000)), None);
}

#[test]
fn emoji_name_refuses_what_draws_nothing_or_looks_like_ascii() {
    for bad in [
        // Private use, a Hangul filler and stray conjoining jamo, lookalikes of ASCII.
        "a\u{E000}b",
        "a\u{F0000}b",
        "a\u{3164}b",
        "\u{3164}",
        "\u{1100}",
        "a\u{11B7}",
        "\u{FF41}\u{FF42}",
        "\u{24D0}",
        "\u{1D41A}",
        "\u{1F130}",
        // The combining grapheme joiner and variation selectors.
        "a\u{034F}b",
        "a\u{FE00}",
        "a\u{FE0F}b",
        "\u{FE0F}",
        // Only marks that join the character before them.
        "\u{301}",
        "\u{301}\u{302}\u{303}",
        "\u{301}::skin-tone-2",
    ] {
        assert_eq!(name(bad), None, "{bad:?}");
    }
    // A mark after a letter, a Korean name of syllables and other scripts' letters stay names.
    for good in ["e\u{301}x", "\u{D55C}\u{AE00}", "\u{3042}", "\u{0434}\u{0430}"] {
        assert!(name(good).is_some(), "{good:?}");
    }
    // Every standard emoji's names stay names.
    for e in emojis::iter() {
        for code in e.shortcodes() {
            assert!(name(code).is_some(), "{code}");
        }
    }
}

#[test]
fn emoji_name_is_nfc_and_canonical_and_keeps_skin_tones_distinct() {
    // Composed: decomposed Hangul jamo, a letter and its accent.
    assert_eq!(name("\u{1100}\u{1161}\u{11B7}\u{1109}\u{1161}").as_deref(), Some("\u{AC10}\u{C0AC}"));
    assert_eq!(name("cafe\u{301}").as_deref(), Some("caf\u{E9}"));
    assert_eq!(EmojiName::parse("cafe\u{301}"), EmojiName::parse("caf\u{E9}"));
    // 33 syllables decomposed are 231 bytes, 99 once composed.
    let jamo = "\u{1100}\u{1161}\u{11B7}".repeat(33);
    assert_eq!(name(&jamo), Some("\u{AC10}".repeat(33)));
    // A standard emoji's other names are the one Slack keeps.
    for (alias, kept) in [
        ("thumbsup", "+1"),
        ("+1", "+1"),
        ("simple_smile", "slightly_smiling_face"),
        ("thinking", "thinking_face"),
        ("thinking_face", "thinking_face"),
        ("us", "flag-us"),
        ("grinning_face_with_star_eyes", "star-struck"),
        ("satisfied", "laughing"),
        ("thumbsup::skin-tone-3", "+1::skin-tone-3"),
    ] {
        assert_eq!(name(alias).as_deref(), Some(kept), "{alias}");
    }
    // A name no standard emoji has (a workspace's own) is kept as it is.
    assert_eq!(name("party-blob").as_deref(), Some("party-blob"));
    // Skin tones stay apart, from each other and from the plain name.
    let plain = EmojiName::parse("+1").unwrap();
    let three = EmojiName::parse("thumbsup::skin-tone-3").unwrap();
    let four = EmojiName::parse("+1::skin-tone-4").unwrap();
    assert!(plain != three && three != four && plain != four);
    assert_eq!(three.base(), "+1");
}

#[test]
fn every_gemoji_name_of_one_emoji_is_one_name_slack_keeps() {
    for e in emojis::iter() {
        let mut kept: Vec<String> = e.shortcodes().filter_map(name).collect();
        kept.sort_unstable();
        kept.dedup();
        assert!(kept.len() <= 1, "{:?}: {kept:?}", e.as_str());
        for k in kept {
            assert_eq!(standard(&k).map(emojis::Emoji::as_str), Some(e.as_str()), "{k}");
            assert_eq!(name(&k), Some(k.clone()), "{k} is its own name");
        }
    }
}

#[test]
fn slack_s_own_names_are_gemoji_s_emoji() {
    for (slack, gemoji) in SPELLED {
        let e = emojis::get_by_shortcode(gemoji).unwrap_or_else(|| panic!("{gemoji} is a gemoji name"));
        // Slack's spelling is no other emoji's gemoji name.
        assert!(emojis::get_by_shortcode(slack).is_none_or(|o| o == e), "{slack}");
        assert_eq!(name(slack).as_deref(), Some(*slack), "{slack} is kept as it is");
        assert_eq!(name(gemoji).as_deref(), Some(*slack), "{gemoji} is kept as {slack}");
    }
    for (alias, kept) in ALIASES {
        assert!(standard(alias).is_some(), "{alias} names a standard emoji");
        assert_eq!(name(alias).as_deref(), Some(*kept), "{alias}");
    }
}
