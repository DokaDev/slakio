// Korean text is written with `\u{…}` escapes (no Hangul in source files).

use super::*;

const HELLO: &str = "\u{C548}\u{B155}\u{D558}\u{C138}\u{C694}";

fn typed(s: &str) -> Composer {
    let mut c = Composer::default();
    for ch in s.chars() {
        c.insert(ch.encode_utf8(&mut [0; 4]));
    }
    c
}

#[test]
fn ime_commits_and_typing_build_the_text_and_backspace_takes_whole_graphemes() {
    let mut c = typed(HELLO);
    c.insert(" \u{1F469}\u{200D}\u{1F4BB}");
    assert_eq!(c.text(), format!("{HELLO} \u{1F469}\u{200D}\u{1F4BB}"));
    assert!(c.backspace());
    assert_eq!(c.text(), format!("{HELLO} "), "the emoji sequence goes as one");
    c.left();
    c.left();
    assert!(c.backspace());
    assert_eq!(c.text(), "\u{C548}\u{B155}\u{D558}\u{C694} ");
    assert!(c.delete());
    assert_eq!(c.text(), "\u{C548}\u{B155}\u{D558} ");
}

#[test]
fn pasted_escape_sequences_and_bidi_controls_never_get_in() {
    let mut c = Composer::default();
    c.insert("a\x1b]52;c;ZXZpbA==\x07b\u{202E}c\r\nd");
    assert_eq!(c.text(), "abc\nd");
}

#[test]
fn a_pasted_escape_sequence_or_bidi_control_never_gets_into_the_composer() {
    let mut c = Composer::default();
    c.insert("pay\x1b[2J\x1b]0;t\x07 \u{202E}now\x07\0\x7f\u{9b}31m\u{85}ok\t.\u{2066}\u{E000}");
    assert_eq!(c.text(), "pay now\nok    .", "controls are dropped, not marked");
    // Typed keys go the same way, one at a time.
    let t = typed("a\x1bb\u{200F}c\0\u{9f}");
    assert_eq!(t.text(), "abc");
}

#[test]
fn a_composers_debug_print_holds_no_text() {
    let c = typed("secret 482913");
    let printed = format!("{c:?}");
    assert!(!printed.contains("secret") && !printed.contains("4829"), "{printed}");
    assert!(printed.contains("13"), "its length shows: {printed}");
}

#[test]
fn ctrl_w_deletes_the_word_before_the_cursor() {
    let mut c = typed("deploy the  build");
    assert!(c.delete_word_back());
    assert_eq!(c.text(), "deploy the  ");
    assert!(c.delete_word_back());
    assert_eq!(c.text(), "deploy ");
    let mut c = typed("path/to/file");
    c.delete_word_back();
    assert_eq!(c.text(), "path/to/");
    c.delete_word_back();
    assert_eq!(c.text(), "path/to");
    let mut k = typed(&format!("x {HELLO}"));
    k.delete_word_back();
    assert_eq!(k.text(), "x ", "a Korean word is a word");
    let mut lines = typed("one\n");
    lines.delete_word_back();
    assert_eq!(lines.text(), "one", "at the start of a line it joins the line above");
    assert!(!Composer::default().delete_word_back());
}

#[test]
fn lines_move_and_take_empties_it() {
    let mut c = typed("first\nsecond line");
    c.vertical(-1);
    assert_eq!(c.cursor(), "first".len(), "the column is kept where the line is long enough");
    c.home();
    assert_eq!(c.cursor(), 0);
    c.vertical(1);
    c.end();
    assert_eq!(c.cursor(), c.text().len());
    assert!(c.delete_line_back());
    assert_eq!(c.text(), "first\n");
    assert_eq!(c.take(), "first\n");
    assert!(c.is_empty() && c.cursor() == 0);
}

#[test]
fn the_view_wraps_by_cell_width_and_places_the_cursor() {
    let c = typed("abcdef");
    assert_eq!(c.view(4), View { lines: vec!["abcd".into(), "ef".into()], cursor: (1, 2), mentions: vec![] });
    let c = typed("abcd");
    assert_eq!(c.view(4).cursor, (1, 0), "a full line puts the cursor on the next");
    let wide = typed(&HELLO[..9]);
    assert_eq!(wide.view(5).lines, ["\u{C548}\u{B155}", "\u{D558}"], "a wide character never splits");
    let mut c = typed("ab\ncd");
    c.home();
    assert_eq!(c.view(10), View { lines: vec!["ab".into(), "cd".into()], cursor: (1, 0), mentions: vec![] });
    let c = typed("ab\n");
    assert_eq!(c.view(10), View { lines: vec!["ab".into(), String::new()], cursor: (1, 0), mentions: vec![] });
    assert_eq!(Composer::default().view(10), View { lines: vec![String::new()], cursor: (0, 0), mentions: vec![] });
}

#[test]
fn ctrl_k_deletes_to_the_end_of_the_line() {
    let mut c = Composer::default();
    c.insert("one two\nthree");
    c.vertical(-1);
    c.home();
    c.right();
    c.right();
    c.right();
    assert!(c.delete_to_end());
    assert_eq!(c.text(), "one\nthree");
    assert!(!c.delete_to_end(), "nothing left on the line");
}

fn person(id: &str) -> Mentionable {
    Mentionable::new(&slakio_core::model::UserId::new(id)).expect("a person's id")
}

/// `before`, someone picked as `shown` with `@x` typed, then `after`; the cursor at the end.
fn with_mention(before: &str, shown: &str, after: &str) -> Composer {
    let mut c = typed(before);
    let from = c.cursor();
    c.insert("@x");
    assert!(c.mention(from, person("U77"), shown));
    assert!(c.text().ends_with(' ') && c.backspace(), "a blank after them");
    c.insert(after);
    c
}

/// Who is picked, by the words of the text they stand over.
fn picked(c: &Composer) -> Vec<String> {
    c.typed().mentions().iter().map(|m| c.text()[m.range()].to_string()).collect()
}

const KIM: &str = "@Minsu Kim";

#[test]
fn someone_picked_takes_the_place_of_what_was_typed_and_a_blank_follows() {
    let mut c = typed("cc @mi, thanks");
    (0..8).for_each(|_| c.left());
    assert!(c.mention(3, person("U77"), KIM));
    assert_eq!((c.text(), c.cursor()), ("cc @Minsu Kim, thanks", 13), "no blank before punctuation");
    let mut c = typed("@mi there");
    (0..6).for_each(|_| c.left());
    assert!(c.mention(0, person("U77"), KIM));
    assert_eq!((c.text(), c.cursor()), ("@Minsu Kim there", 10), "nor before a blank");
    let mut c = typed("@mi");
    assert!(c.mention(0, person("U77"), KIM));
    assert_eq!((c.text(), c.cursor()), ("@Minsu Kim ", 11));
    c.insert("and @ann");
    assert!(c.mention(15, person("U78"), "@Ann"));
    assert_eq!((c.text(), picked(&c)), ("@Minsu Kim and @Ann ", vec![KIM.to_string(), "@Ann".to_string()]));
}

#[test]
fn someone_picked_goes_in_whole_or_not_at_all() {
    // Two characters free, and the two typed: `@Ann` and its blank are five.
    let mut c = typed("");
    c.insert(&"a".repeat(BLOCK_MAX_CHARS - 4));
    c.insert("@x");
    let before = c.clone();
    assert!(!c.mention(BLOCK_MAX_CHARS - 4, person("U77"), "@Ann"));
    assert!(c == before, "nothing changed");
    c.insert("");
    assert!(c.mention(BLOCK_MAX_CHARS - 4, person("U77"), "@An"));
    assert_eq!(picked(&c), ["@An"]);
    // A message taken back leaves out whom it has no room for, never a part of them.
    let mut full = typed("");
    full.insert(&"a".repeat(BLOCK_MAX_CHARS - 3));
    full.put_back(&with_mention("", KIM, "").typed());
    assert!(full.text().ends_with("aaa") && picked(&full).is_empty());
    // Words that are no name after an `@`, or a place that is not text typed: nothing.
    for (from, shown) in [(0, "Ann"), (0, ""), (0, "@Ann\nLee"), (1, "@Ann"), (9, "@Ann")] {
        let mut c = typed("\u{BBFC}@x");
        assert!(!c.mention(from, person("U77"), shown), "{from} {shown:?}");
        assert_eq!(c.text(), "\u{BBFC}@x");
    }
    let mut over = with_mention("a ", KIM, " b");
    assert!(!over.mention(4, person("U78"), "@Ann"), "never over someone picked already");
}

#[test]
fn backspace_deletes_a_mention_token_whole() {
    type Edit = fn(&mut Composer) -> bool;
    let mut c = with_mention("hi ", KIM, "");
    assert!(c.backspace());
    assert_eq!((c.text(), picked(&c)), ("hi ", vec![]));
    let mut c = with_mention("hi ", KIM, "");
    c.left();
    assert_eq!(c.cursor(), 3, "one step over it");
    assert!(c.delete());
    assert_eq!((c.text(), picked(&c)), ("hi ", vec![]));
    let mut c = with_mention("", KIM, " ok");
    c.home();
    c.right();
    assert_eq!(c.cursor(), KIM.len());
    // A word of its own, whatever is written against it.
    let mut c = with_mention("hi", KIM, "\u{B2D8}");
    let mut left = Vec::new();
    while c.delete_word_back() {
        left.push(c.text().to_string());
    }
    assert_eq!(left, [format!("hi{KIM}"), "hi".to_string(), String::new()]);
    let edits: [(Edit, &str); 2] = [(Composer::delete_line_back, "\nb"), (Composer::delete_to_end, "a\n\nb")];
    for (edit, want) in edits {
        let mut c = with_mention("a\n", KIM, "\nb");
        c.vertical(-1);
        if want.starts_with('a') {
            c.home()
        } else {
            c.end()
        }
        assert!(edit(&mut c));
        let want = if want.starts_with('a') { want.to_string() } else { format!("a\n{want}") };
        assert_eq!((c.text(), picked(&c)), (want.as_str(), vec![]));
    }
}

#[test]
fn what_is_written_around_someone_picked_moves_them_with_their_words() {
    let mut c = with_mention("one ", KIM, " two");
    c.home();
    c.insert("well, ");
    c.end();
    c.insert("!");
    assert_eq!((c.text(), picked(&c)), ("well, one @Minsu Kim two!", vec![KIM.to_string()]));
    c.home();
    assert!(c.delete());
    assert_eq!(picked(&c), [KIM]);
    assert_eq!(c.typed().mentions()[0].at, 9);
    assert_eq!(c.take(), "ell, one @Minsu Kim two!");
    assert!(c == Composer::EMPTY, "no one is left in an empty composer");
}

#[test]
fn up_and_down_never_stop_inside_someone_picked() {
    let mut c = with_mention("a ", KIM, "\n123456");
    c.vertical(-1);
    assert_eq!(c.cursor(), 2, "their start");
    let mut c = with_mention("a ", KIM, " there\n123456789012345");
    c.vertical(-1);
    assert_eq!(c.cursor(), 15, "past them the column holds");
}

#[test]
fn a_message_taken_back_has_the_people_picked_in_it() {
    let sent = with_mention("ask ", KIM, "\u{B2D8}").typed();
    let mut c = Composer::default();
    c.put_back(&sent);
    assert!(c.typed() == sent && c.cursor() == sent.text().len());
    c.append("\n\n");
    c.put_back(&sent);
    assert_eq!(picked(&c), [KIM, KIM]);
}

#[test]
fn a_combining_mark_typed_after_a_mention_does_not_join_it() {
    let mut c = with_mention("", KIM, "\u{301}");
    assert!(c.backspace());
    assert_eq!((c.text(), picked(&c)), (KIM, vec![KIM.to_string()]), "the mark alone goes");
}

#[test]
fn a_mention_wraps_and_its_cells_are_marked_on_every_line() {
    let c = with_mention("hey ", KIM, " ok");
    let v = c.view(8);
    assert_eq!(v.lines, ["hey @Min", "su Kim o", "k"]);
    assert_eq!(v.mentions, [(0, 4, 8), (1, 0, 6)]);
    // Wide characters by the cells they take; text is never marked.
    let c = with_mention("", "@\u{BBFC}\u{C218}", " @\u{BBFC}\u{C218}");
    assert_eq!(c.view(40).mentions, [(0, 0, 5)]);
    assert!(typed("@Minsu Kim").view(8).mentions.is_empty());
}

proptest::proptest! {
    /// Whatever is typed, deleted and moved over: everyone picked stands over exactly their
    /// words, apart from each other, and the cursor is never inside them.
    #[test]
    fn the_cursor_never_stops_inside_a_mention(
        ops in proptest::collection::vec((0u8..14, "[a \n@\u{301}\u{BBFC}\u{1F469}\u{200D}]{1,3}"), 1..60)
    ) {
        let mut c = Composer::default();
        for (op, s) in ops {
            match op {
                0..=2 => c.insert(&s),
                3 | 4 => {
                    let from = c.cursor();
                    c.insert("@x");
                    c.mention(from, person("U77"), if op == 3 { KIM } else { "@\u{BBFC}\u{C218}" });
                }
                5 => { c.backspace(); }
                6 => { c.delete(); }
                7 => c.left(),
                8 => c.right(),
                9 => c.vertical(-1),
                10 => c.vertical(1),
                11 => { c.delete_word_back(); }
                12 => if s.len() > 1 { c.home() } else { c.end() },
                _ => { if s.len() > 2 { c.delete_line_back(); } }
            }
            let mut end = 0;
            for m in &c.mentions {
                proptest::prop_assert!(m.at >= end, "apart, in order");
                end = m.range().end;
                proptest::prop_assert_eq!(&c.text[m.range()], m.shown.as_str());
                proptest::prop_assert!(c.cursor <= m.at || c.cursor >= end, "the cursor is outside");
            }
            proptest::prop_assert_eq!(c.typed().mentions().len(), c.mentions.len(), "none is dropped as unfit");
            proptest::prop_assert!(c.text.is_char_boundary(c.cursor));
            c.view(7);
        }
    }
}

#[test]
fn a_name_gives_way_to_its_emoji_with_a_blank_unless_one_follows() {
    let heart = "\u{2764}\u{FE0F}";
    for (after, blank, want) in
        [("", true, " "), ("", false, ""), (" x", true, " x"), (", x", true, ", x"), ("x", true, " x")]
    {
        let mut c = typed(&format!("a :heart{after}"));
        (0..after.chars().count()).for_each(|_| c.left());
        assert!(c.complete(2, heart, blank));
        assert_eq!(c.text(), format!("a {heart}{want}"), "before {after:?}");
        assert_eq!(c.cursor(), 2 + heart.len() + usize::from(blank && !after.starts_with([' ', ','])));
    }
    // Not over someone picked, and not where it does not fit whole.
    let mut c = with_mention("a ", KIM, "");
    assert!(!c.complete(0, heart, true) && c.holds_person(0) && c.holds_person(c.cursor() - 1));
    assert!(!c.holds_person(c.cursor()));
    let mut c = typed("");
    c.insert(&"x".repeat(BLOCK_MAX_CHARS - 2));
    c.insert(":x");
    let was = c.clone();
    assert!(!c.complete(BLOCK_MAX_CHARS - 2, ":long:", false) && c == was);
}
