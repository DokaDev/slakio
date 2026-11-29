use super::*;
use crate::images::{EMOJI_HOSTS, Source};

fn pic(name: &str) -> String {
    format!("https://{}/T1/{name}/abc123.png", EMOJI_HOSTS[0])
}

fn list(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn get(resolved: &[(String, Custom)], name: &str) -> Option<Custom> {
    resolved.iter().find(|(n, _)| n == name).map(|(_, c)| c.clone())
}

#[test]
fn a_picture_on_the_emoji_host_is_kept_and_an_alias_chain_leads_to_it() {
    let blob = pic("party-blob");
    let r = resolve(&list(&[
        ("party-blob", &blob),
        ("shipit", "alias:party-blob"),
        ("ship2", "alias:shipit"),
        ("ship3", "alias:ship2"),
        ("ship4", "alias:ship3"),
    ]));
    for name in ["party-blob", "shipit", "ship2", "ship3", "ship4"] {
        assert_eq!(get(&r, name), Some(Custom::Picture(blob.clone())), "{name}");
    }
}

#[test]
fn an_alias_deeper_than_the_cap_draws_nothing_of_its_own() {
    let blob = pic("deep");
    let mut pairs = vec![("deep-0".to_string(), blob.clone())];
    for i in 1..=ALIAS_DEPTH + 1 {
        pairs.push((format!("deep-{i}"), format!("alias:deep-{}", i - 1)));
    }
    let r = resolve(&pairs);
    assert_eq!(get(&r, &format!("deep-{ALIAS_DEPTH}")), Some(Custom::Picture(blob)), "at the cap");
    assert_eq!(get(&r, &format!("deep-{}", ALIAS_DEPTH + 1)), None, "past it");
}

#[test]
fn a_cycle_draws_nothing() {
    let r = resolve(&list(&[("loop-a", "alias:loop-b"), ("loop-b", "alias:loop-a"), ("self", "alias:self")]));
    assert_eq!(r, Vec::new());
}

#[test]
fn an_alias_of_a_standard_emoji_draws_it() {
    let r = resolve(&list(&[("yes", "alias:white_check_mark"), ("yes2", "alias:yes"), ("bad", "alias:a:b")]));
    assert_eq!(get(&r, "yes"), Some(Custom::Standard("white_check_mark".into())));
    assert_eq!(get(&r, "yes2"), Some(Custom::Standard("white_check_mark".into())));
    assert_eq!(get(&r, "bad"), None, "not a shortcode");
}

#[test]
fn a_picture_anywhere_else_draws_nothing() {
    let host = EMOJI_HOSTS[0];
    let bad = [
        "https://evil.example/e.png".to_string(),
        format!("http://{host}/T1/e/a.png"),
        format!("https://{host}.evil.example/e.png"),
        format!("https://{host}@evil.example/e.png"),
        format!("https://evil@{host}/e.png"),
        format!("https://{host}:8443/e.png"),
        format!("https://{host}/e.png#x"),
        format!("https://{}/e.png", crate::images::AVATAR_HOSTS[0]),
        format!("https://{}/e.png", crate::model::FILE_HOST),
        "javascript:alert(1)".to_string(),
        String::new(),
    ];
    let pairs: Vec<(String, String)> = bad.iter().enumerate().map(|(i, u)| (format!("e{i}"), u.clone())).collect();
    let mut with_alias = pairs.clone();
    with_alias.push(("to-bad".into(), "alias:e0".into()));
    assert_eq!(resolve(&with_alias), Vec::new());
    for u in &bad {
        assert_eq!(crate::images::emoji_address(u), None, "{u}");
        assert_eq!(Source::Emoji(u.clone()).checked(), None, "{u}");
    }
}

#[test]
fn names_no_shortcode_may_have_are_not_read() {
    let r = resolve(&list(&[("a b", &pic("x")), ("x\u{1b}[2J", &pic("y")), ("", &pic("z")), ("ok_1+-'", &pic("w"))]));
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].0, "ok_1+-'");
}

#[test]
fn an_emoji_source_is_checked_again_by_its_kind() {
    let e = pic("x");
    assert_eq!(Source::Emoji(e.clone()).checked(), Some(e.clone()));
    assert_eq!(crate::images::host_of(&e), Some(EMOJI_HOSTS[0]));
    // An emoji's address passed off as a photo or a thumbnail, or the other way round: refused.
    assert_eq!(Source::Avatar(e.clone()).checked(), None);
    assert_eq!(Source::Thumb(e).checked(), None);
    let photo = format!("https://{}/x.png", crate::images::AVATAR_HOSTS[0]);
    assert_eq!(Source::Emoji(photo).checked(), None);
}

/// Korean names a workspace gives its own emoji (synthetic).
const KOREAN: &[&str] = &[
    "\u{C9DD}\u{C9DD}-\u{BCD1}\u{C544}\u{B9AC}",
    "\u{CD95}\u{D558}\u{CD95}\u{D558}",
    "\u{C640}\u{C6B0}-",
    "\u{C798}\u{BD80}\u{D0C1}_\u{B4DC}\u{B824}\u{C694}",
    "\u{C9F1}\u{AD6C}_\u{C6B0}\u{C640}",
    "\u{C9F1}\u{AD6C}_wow-2",
];

#[test]
fn a_name_of_any_script_s_letters_is_a_shortcode() {
    for name in KOREAN.iter().copied().chain(["+1", "it's", "party-blob", "caf\u{E9}", "a1", "\u{3042}\u{3044}"]) {
        assert!(shortcode(name), "{name:?}");
    }
}

#[test]
fn a_name_hiding_or_joining_characters_is_no_shortcode() {
    let refused = [
        "abc\u{202E}gpj",
        "a\u{200D}b",
        "a\u{200C}b",
        "a\u{200E}b",
        "a\u{2066}b\u{2069}",
        "a\u{061C}b",
        "a\u{FEFF}b",
        "a\u{E0041}b",
        "a\u{E000}",
        "a\u{F8FF}",
        "a\u{10EEEE}",
        "a\u{F0000}",
        "a b",
        "a\u{3000}b",
        "a\u{A0}b",
        "a\tb",
        "a\u{85}b",
        "a:b",
        "a\u{1b}[2J",
        "e\u{301}",
        "a\u{345}",
        "\u{915}\u{93E}",
        "\u{AC00}\u{20DD}",
        "a\u{FE0F}",
        "",
    ];
    for name in refused {
        assert!(!shortcode(name), "{name:?}");
    }
}

#[test]
fn a_shortcode_holds_at_most_64_characters_and_100_bytes() {
    assert!(shortcode(&"a".repeat(SHORTCODE_CHARS)));
    assert!(!shortcode(&"a".repeat(SHORTCODE_CHARS + 1)), "65 characters");
    // 33 syllables of three bytes each are 99 bytes; 34 are 102.
    assert!(shortcode(&"\u{AC00}".repeat(33)));
    assert!(!shortcode(&"\u{AC00}".repeat(34)), "over 100 bytes");
    assert!(shortcode(&format!("{}a", "\u{AC00}".repeat(33))), "100 bytes");
    assert!(!shortcode(&format!("{}ab", "\u{AC00}".repeat(33))), "101 bytes");
}

#[test]
fn korean_names_and_aliases_are_read_and_followed() {
    let (blob, logo) = (pic("x"), pic("y"));
    let korean_alias = "\u{CD95}\u{D558}\u{CD95}\u{D558}";
    let mut pairs: Vec<(&str, &str)> = KOREAN.iter().map(|n| (*n, blob.as_str())).collect();
    pairs.retain(|(n, _)| *n != korean_alias);
    pairs.push((korean_alias, "alias:party-blob"));
    pairs.push(("party-blob", &logo));
    pairs.push(("to-korean", "alias:\u{C9DD}\u{C9DD}-\u{BCD1}\u{C544}\u{B9AC}"));
    pairs.push(("\u{C88B}\u{C544}", "alias:white_check_mark"));
    let r = resolve(&list(&pairs));
    for name in KOREAN.iter().filter(|n| **n != korean_alias) {
        assert_eq!(get(&r, name), Some(Custom::Picture(blob.clone())), "{name}");
    }
    assert_eq!(get(&r, korean_alias), Some(Custom::Picture(logo)), "a Korean alias of an ASCII name");
    assert_eq!(get(&r, "to-korean"), Some(Custom::Picture(blob)), "an alias of a Korean name");
    assert_eq!(get(&r, "\u{C88B}\u{C544}"), Some(Custom::Standard("white_check_mark".into())));
}

#[test]
fn an_alias_to_a_name_hiding_characters_draws_nothing() {
    let r = resolve(&list(&[("a", "alias:b\u{202E}c"), ("d", "alias:e\u{200D}f"), ("g", "alias:\u{E000}")]));
    assert_eq!(r, Vec::new());
}

#[test]
fn conjoining_jamo_and_hangul_fillers_are_no_shortcode_and_syllables_are() {
    for name in [
        "\u{1100}\u{1161}",
        "\u{1100}",
        "\u{11A8}",
        "a\u{115F}",
        "a\u{1160}",
        "a\u{3164}",
        "a\u{FFA0}",
        "\u{A960}",
        "\u{A97C}",
        "\u{D7B0}",
        "\u{D7FB}",
    ] {
        assert!(!shortcode(name), "{name:?}");
    }
    for name in ["\u{AC00}", "\u{D7A3}", "\u{AC00}\u{D7A3}"] {
        assert!(shortcode(name), "{name:?}");
    }
}

#[test]
fn lookalikes_of_ascii_letters_and_digits_are_no_shortcode() {
    for name in [
        "\u{FF50}arty",
        "\u{FF11}",
        "\u{1D41A}",
        "\u{1D7CE}",
        "\u{2460}",
        "\u{24D0}",
        "\u{1F130}",
        "\u{1F189}",
        "\u{2160}",
        "\u{2170}",
        "\u{00B2}",
        "\u{FF41}",
    ] {
        assert!(!shortcode(name), "{name:?}");
    }
}

#[test]
fn decimal_digits_of_any_script_and_halfwidth_katakana_are_letters_of_a_shortcode() {
    // Arabic-Indic, Devanagari, Myanmar, the last Unicode 15 range (segmented digits).
    for name in ["\u{0660}", "\u{0669}", "a\u{0663}", "\u{0966}", "\u{1040}\u{1049}", "\u{1FBF0}", "\u{1FBF9}"] {
        assert!(shortcode(name), "{name:?}");
    }
    // Halfwidth katakana letters and the prolonged sound mark, U+FF66 to U+FF9D.
    for name in ["\u{FF66}", "\u{FF70}", "\u{FF71}\u{FF72}", "\u{FF9D}"] {
        assert!(shortcode(name), "{name:?}");
    }
    // Fullwidth digits (U+FF10 to U+FF19), the halfwidth comma, middle dot and voiced marks that
    // join, the halfwidth Hangul filler (U+FFA0) and letters, superscripts, subscripts, fractions,
    // and what lies just past a digit range.
    for name in [
        "\u{FF10}",
        "\u{FF19}",
        "\u{FF64}",
        "\u{FF65}",
        "a\u{FF9E}",
        "a\u{FF9F}",
        "\u{FFA0}",
        "\u{FFA1}",
        "\u{FFDC}",
        "\u{00B9}",
        "\u{2080}",
        "\u{00BD}",
        "\u{066A}",
        "\u{065F}",
        "\u{1D7CE}",
    ] {
        assert!(!shortcode(name), "{name:?}");
    }
}

#[test]
fn a_name_listed_in_nfd_jamo_resolves_as_its_syllables_and_the_nfc_one_wins() {
    let (nfc, nfd) = ("\u{AC10}\u{C0AC}", "\u{1100}\u{1161}\u{11B7}\u{1109}\u{1161}");
    let (typed, uploaded) = (pic("typed"), pic("uploaded"));
    let r = resolve(&list(&[(nfd, &uploaded), ("thanks", &format!("alias:{nfd}"))]));
    assert_eq!(get(&r, nfc), Some(Custom::Picture(uploaded.clone())));
    assert_eq!(get(&r, "thanks"), Some(Custom::Picture(uploaded.clone())), "an alias written in jamo");
    assert_eq!(get(&r, nfd), None, "never under the jamo");
    for pairs in [[(nfc, typed.as_str()), (nfd, uploaded.as_str())], [(nfd, uploaded.as_str()), (nfc, typed.as_str())]]
    {
        let r = resolve(&list(&pairs));
        assert_eq!(get(&r, nfc), Some(Custom::Picture(typed.clone())), "{pairs:?}");
        assert_eq!(r.len(), 1);
    }
}

#[test]
fn both_forms_of_one_name_take_one_of_the_names_cap() {
    let (nfc, nfd) = ("\u{AC10}\u{C0AC}", "\u{1100}\u{1161}\u{11B7}\u{1109}\u{1161}");
    let mut all = list(&[(nfd, &pic("uploaded")), (nfc, &pic("typed"))]);
    all.extend((1..NAMES_MAX).map(|k| (format!("e{k}"), "alias:tada".to_string())));
    let r = resolve(&all);
    assert_eq!(r.len(), NAMES_MAX, "the two forms count once: the last name is kept");
    assert_eq!(get(&r, &format!("e{}", NAMES_MAX - 1)), Some(Custom::Standard("tada".to_string())));
    assert_eq!(get(&r, nfc), Some(Custom::Picture(pic("typed"))));
}

fn set_of(pairs: &[(&str, &str)]) -> HashMap<String, Custom> {
    resolve(&list(pairs)).into_iter().collect()
}

#[test]
fn an_emoji_added_live_draws_as_a_listed_one_and_an_alias_follows_the_set() {
    let mut set = set_of(&[("party-blob", &pic("party-blob")), ("yes", "alias:white_check_mark")]);
    let added = |name: &str, value: &str| Change::Added { name: name.into(), value: value.into() };
    assert!(apply(&mut set, &added("sand-cat", &pic("sand-cat"))));
    assert_eq!(set.get("sand-cat"), Some(&Custom::Picture(pic("sand-cat"))));
    apply(&mut set, &added("blob2", "alias:party-blob"));
    assert_eq!(set.get("blob2"), Some(&Custom::Picture(pic("party-blob"))), "an alias of one of its own");
    apply(&mut set, &added("yes2", "alias:yes"));
    assert_eq!(set.get("yes2"), Some(&Custom::Standard("white_check_mark".into())), "an alias of an alias");
    apply(&mut set, &added("ok", "alias:ok_hand"));
    assert_eq!(set.get("ok"), Some(&Custom::Standard("ok_hand".into())), "an alias of a standard one");
    // The same checks as a list's: another host, plain http, an alias of itself draw nothing.
    for value in ["https://evil.example/e.png", &format!("http://{}/T1/x/0.png", EMOJI_HOSTS[0]), "alias:loop"] {
        apply(&mut set, &added("loop", value));
        assert_eq!(set.get("loop"), None, "{value}");
    }
    // Added again with a value that draws nothing: the name it had goes.
    apply(&mut set, &added("sand-cat", "https://evil.example/sand-cat.png"));
    assert_eq!(set.get("sand-cat"), None, "never trusted");
}

#[test]
fn a_removed_emoji_takes_its_aliases_and_a_renamed_one_moves_with_them() {
    let mut set = set_of(&[("party-blob", &pic("party-blob")), ("blob2", "alias:party-blob"), ("cat", &pic("cat"))]);
    assert!(apply(&mut set, &Change::Removed { names: vec!["party-blob".into(), "blob2".into()] }));
    assert_eq!((set.get("party-blob"), set.get("blob2")), (None, None), "its alias went with it");
    assert_eq!(set.get("cat"), Some(&Custom::Picture(pic("cat"))));
    let mut set = set_of(&[("party-blob", &pic("party-blob")), ("blob2", "alias:party-blob")]);
    let renamed = Change::Renamed { from: "party-blob".into(), to: "blob".into(), value: pic("blob") };
    apply(&mut set, &renamed);
    assert_eq!(set.get("party-blob"), None);
    assert_eq!(set.get("blob"), Some(&Custom::Picture(pic("blob"))));
    assert_eq!(set.get("blob2"), Some(&Custom::Picture(pic("blob"))), "its alias follows it");
    let hostile =
        Change::Renamed { from: "blob".into(), to: "far".into(), value: "https://evil.example/far.png".into() };
    apply(&mut set, &hostile);
    assert!(set.is_empty(), "renamed to what draws nothing: it and its alias go: {set:?}");
    assert!(!apply(&mut set, &Change::Unread), "nothing patches what could not be read");
}

#[test]
fn a_live_change_reads_jamo_names_as_syllables_and_keeps_the_names_cap() {
    let (nfc, nfd) = ("\u{AC10}\u{C0AC}", "\u{1100}\u{1161}\u{11B7}\u{1109}\u{1161}");
    let mut set = HashMap::new();
    apply(&mut set, &Change::Added { name: nfd.into(), value: pic("thanks") });
    assert_eq!(set.get(nfc), Some(&Custom::Picture(pic("thanks"))));
    apply(&mut set, &Change::Removed { names: vec![nfd.into()] });
    assert!(set.is_empty());
    let mut full: HashMap<String, Custom> =
        (0..NAMES_MAX).map(|k| (format!("e{k}"), Custom::Standard("tada".into()))).collect();
    apply(&mut full, &Change::Added { name: "one-more".into(), value: pic("one-more") });
    assert_eq!((full.len(), full.get("one-more")), (NAMES_MAX, None), "at the cap: not kept");
    apply(&mut full, &Change::Added { name: "e0".into(), value: pic("e0") });
    assert_eq!(full.get("e0"), Some(&Custom::Picture(pic("e0"))), "a name it has changes in place");
}

#[test]
fn removing_only_an_alias_keeps_the_emoji_it_names_and_its_other_aliases() {
    let mut set =
        set_of(&[("party-blob", &pic("party-blob")), ("blob2", "alias:party-blob"), ("blob3", "alias:party-blob")]);
    assert!(apply(&mut set, &Change::Removed { names: vec!["blob2".into()] }));
    assert_eq!(set.get("blob2"), None);
    assert_eq!(set.get("party-blob"), Some(&Custom::Picture(pic("party-blob"))), "the emoji stays");
    assert_eq!(set.get("blob3"), Some(&Custom::Picture(pic("party-blob"))), "its other alias stays");
}
