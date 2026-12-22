use super::view::lines;
use super::*;

fn names<'a>(found: &'a [(String, Option<&'static str>)]) -> Vec<&'a str> {
    found.iter().map(|(n, _)| n.as_str()).collect()
}

#[test]
fn a_prefix_comes_before_a_name_that_only_holds_the_words() {
    let found = search("tada", &["ok-tada", "tada-blob"]);
    let names = names(&found);
    let at = |n: &str| names.iter().position(|x| *x == n).unwrap();
    assert_eq!(names[0], "tada");
    assert!(at("tada-blob") < at("ok-tada"), "{names:?}");
}

#[test]
fn aliases_and_spellings_find_the_name_slack_keeps() {
    assert_eq!(names(&search("thumbsup", &[]))[0], "+1");
    assert_eq!(names(&search("simple_smile", &[]))[0], "slightly_smiling_face");
    assert!(names(&search("THINKING", &[])).contains(&"thinking_face"), "any case, Slack's spelling");
}

#[test]
fn a_korean_name_finds_its_emoji_and_says_which_name() {
    // The sloth's Korean name.
    let found = search("\u{B098}\u{BB34}\u{B298}\u{BCF4}", &[]);
    assert_eq!(found[0], ("sloth".to_string(), Some("\u{B098}\u{BB34}\u{B298}\u{BCF4}")));
    assert_eq!(search("sloth", &[])[0].1, None, "found by its own name, no Korean one is said");
}

#[test]
fn results_stop_at_the_cap() {
    assert_eq!(search("a", &[]).len(), RESULTS_MAX);
}

#[test]
fn emoji_go_side_by_side_and_wrap_at_the_room() {
    let item = |name: &str| Item { name: name.to_string(), count: 0, mine: false, korean: None, typed: false };
    let blocks = [
        Block { section: Section::Frequent, items: vec![item("a"), item("b"), item("c")], note: None },
        Block { section: Section::Results, items: vec![item("d")], note: None },
    ];
    let got = lines(&blocks, 7, |_| 2);
    let cell = |item, x| Cell { item, x, w: 2 };
    assert_eq!(
        got,
        [
            Line::Head(Section::Frequent),
            Line::Cells(vec![cell(0, 0), cell(1, 4)]),
            Line::Cells(vec![cell(2, 0)]),
            Line::Head(Section::Results),
            Line::Item(3),
        ]
    );
}
/// The names [`complete`] finds, with those used often first.
fn completed(query: &str, custom: &[&str], frequent: &[&str]) -> Vec<String> {
    let frequent: Vec<String> = frequent.iter().map(|n| n.to_string()).collect();
    super::complete(query, custom, &frequent).into_iter().map(|h| h.1).collect()
}

#[test]
fn a_whole_name_comes_first_then_those_used_often_then_the_closer_fit() {
    let often = ["heart_eyes", "white_check_mark", "+1"];
    let first = |q: &str| completed(q, &[], &often).into_iter().take(2).collect::<Vec<_>>();
    assert_eq!(first("heart"), ["heart", "heart_eyes"], "whole");
    assert_eq!(first("hear"), ["heart_eyes", "heart"], "used often");
    assert_eq!(first("check")[0], "white_check_mark", "by a word of it");
    assert_eq!(completed("hear", &[], &[])[0], "heart", "the shorter");
    // Letters only inside a word come last, however often they are used.
    let found = completed("eart", &[], &often);
    let at = |name: &str| found.iter().position(|n| n == name);
    assert!(at("earth_asia") < at("heart_eyes") && at("heart_eyes") < at("heart"), "{found:?}");
}

/// U+C5C4 EOM, U+C9C0 JI is a keyword of the thumb down and a word of the name of the thumb up;
/// U+D558 HA, U+D2B8 TEU one of the heart suit and a word of the name of the red heart.
#[test]
fn a_korean_word_finds_the_one_used_often_before_one_it_is_a_keyword_of() {
    assert_eq!(completed("\u{C5C4}\u{C9C0}", &[], &["+1"])[0], "+1");
    assert_eq!(completed("\u{D558}\u{D2B8}", &[], &["heart"])[0], "heart");
    assert_eq!(
        completed("\u{C5C4}\u{C9C0}", &["\u{C5C4}\u{C9C0}"], &["+1"])[0],
        "\u{C5C4}\u{C9C0}",
        "a name of its own"
    );
}

#[test]
fn text_that_only_looks_like_a_name_completes_to_nothing() {
    for q in ["", "a", "30", "00", "-D", "-", "+", "_a", "\u{314B}"] {
        assert_eq!(completed(q, &[], &[]), [""; 0], "{q}");
    }
    assert!(!completed("da", &[], &[]).contains(&"tada".to_string()), "two letters inside a word");
    assert_eq!(completed("+1", &[], &[]), ["+1"]);
    assert_eq!(completed("100", &[], &[]), ["100"]);
}
