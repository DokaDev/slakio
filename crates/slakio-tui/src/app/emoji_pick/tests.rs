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
