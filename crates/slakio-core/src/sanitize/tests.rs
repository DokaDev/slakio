// Property tests run on the stable toolchain (proptest); the cargo-fuzz target in `fuzz/` checks
// the same invariants on a nightly schedule. Every input a fuzz run finds becomes a case here.

use super::*;
use proptest::prelude::*;

fn line(s: &str) -> String {
    sanitize_line(s).into_string()
}

fn block(s: &str) -> String {
    sanitize_block(s).into_string()
}

/// What may never reach the screen.
fn forbidden(c: char, block: bool) -> bool {
    (is_control(c) && (c != '\n' || !block)) || is_invisible(c) || is_unsafe_glyph(c)
}

/// The invariants of sanitised text (`block` keeps line breaks).
fn check(out: &str, block: bool) {
    let max = if block { BLOCK_MAX_CHARS } else { LINE_MAX_CHARS };
    assert!(out.chars().count() <= max, "too long: {}", out.chars().count());
    let chars: Vec<char> = out.chars().collect();
    let mut marks = 0;
    for (k, &c) in chars.iter().enumerate() {
        assert!(!forbidden(c, block), "{c:?} at {k} in {out:?}");
        if c == '\u{200D}' {
            let prev = k.checked_sub(1).map(|p| chars[p]);
            let next = chars.get(k + 1).copied();
            assert!(prev.is_some_and(is_emoji) && next.is_some_and(is_pictograph), "a lone joiner in {out:?}");
        }
        marks = if is_mark(c) { marks + 1 } else { 0 };
        assert!(marks <= MAX_MARKS, "a mark flood in {out:?}");
    }
}

#[test]
fn plain_text_is_kept_as_it_is() {
    for s in ["", "hello", "Starting deploy :tada:", "a  b", "\u{D55C}\u{AE00} \u{1F469}\u{200D}\u{1F4BB}", "caf\u{E9}"]
    {
        assert_eq!(line(s), s);
        assert_eq!(block(s), s);
    }
    assert_eq!(block("one\ntwo"), "one\ntwo");
}

#[test]
fn escape_sequences_go_whole_and_the_text_around_them_stays() {
    let cases = [
        ("before\x1b[2J\x1b[Hafter", "beforeafter"),
        ("\x1b[31;1mred\x1b[0m", "red"),
        ("\x1b[?1049l\x1b[?25lx", "x"),
        ("\x1b]0;owned\x07visible", "visible"),
        ("\x1b]52;c;Y3VybA==\x1b\\", ""),
        ("\x1b]8;;https://evil.example.invalid/\x1b\\docs\x1b]8;;\x1b\\", "docs"),
        ("\x1bP+q544e\x1b\\after", "after"),
        ("\x1b_Ga=T;AAAA\x1b\\after", "after"),
        ("\x1bX sos \x1b\\a", "a"),
        ("\x1b^ pm \x1b\\a", "a"),
        ("\u{9b}31mc1\u{9b}0m", "c1"),
        ("\u{9d}0;title\u{9c}text", "text"),
        ("\u{90}dcs\u{9c}text", "text"),
        ("x\x1b(By", "xy"),
        ("x\x1bcy", "xy"),
        ("x\x1b7y\x1b8", "xy"),
        ("dangling\x1b", "dangling"),
    ];
    for (input, want) in cases {
        assert_eq!(line(input), want, "{input:?}");
        assert_eq!(block(input), want, "{input:?}");
    }
}

#[test]
fn an_unterminated_string_sequence_loses_only_its_introducer() {
    // A terminal would swallow the rest; here the reader sees it, harmless.
    assert_eq!(line("\x1b]0;title without end"), "0;title without end");
    assert_eq!(line("\x1b[12"), "12");
    assert_eq!(line("\x1b[1;2\u{D55C}"), "1;2\u{D55C}");
}

#[test]
fn control_characters_are_marked_and_line_breaks_kept_in_blocks_only() {
    assert_eq!(line("a\x00b\x07c\x08d\x7fe"), "a\u{FFFD}b\u{FFFD}c\u{FFFD}d\u{FFFD}e");
    assert_eq!(line("innocent\rEVIL"), "innocent EVIL");
    assert_eq!(block("innocent\rEVIL"), "innocent\nEVIL");
    assert_eq!(block("a\r\nb\u{2028}c\u{2029}d\u{85}e"), "a\nb\nc\nd\ne");
    assert_eq!(line("a\r\nb"), "a b");
    assert_eq!(block("c1\tc2"), "c1    c2");
    assert_eq!(line("c1\tc2"), "c1 c2");
    assert_eq!(line("\u{80}\u{9c}"), "\u{FFFD}\u{FFFD}");
}

#[test]
fn bidi_and_invisible_characters_go() {
    assert_eq!(line("invoice_\u{202E}fdp.exe\u{202C}"), "invoice_fdp.exe");
    assert_eq!(line("\u{2067}\u{2066}\u{200F}\u{200E}open"), "open");
    assert_eq!(line(&format!("a{}b", "\u{200B}".repeat(1000))), "ab");
    assert_eq!(line("x\u{200D}\u{200C}\u{FEFF}\u{2060}y"), "xy");
    assert_eq!(line("\u{E0041}\u{E0042}\u{E007F}"), "");
}

#[test]
fn joiners_stay_inside_emoji_and_one_selector_after_a_character() {
    let tech = "\u{1F469}\u{200D}\u{1F4BB}";
    assert_eq!(line(tech), tech);
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    assert_eq!(line(family), family);
    assert_eq!(line("\u{2764}\u{FE0F}\u{FE0E}"), "\u{2764}\u{FE0F}");
    assert_eq!(line("\u{FE0F}x"), "x", "nothing to select");
    assert_eq!(block("\u{FE00}x\n\u{FE0F}y\u{E0100}"), "x\ny", "nothing to select in a block either");
    assert_eq!(block("*\u{FE00}*"), "*\u{FE00}*", "a delimiter is a character here; reading drops it");
    assert_eq!(line("\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}"), "\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}");
}

#[test]
fn private_use_and_noncharacters_cannot_pass_for_icons() {
    assert_eq!(line("\u{E000}\u{F8FF}\u{F02DC}\u{10FFFF}\u{FFFE}\u{FDD0}"), "\u{FFFD}".repeat(6));
}

#[test]
fn combining_mark_floods_are_cut_to_two_marks() {
    let flood = format!("e{}", "\u{0301}\u{0336}".repeat(250));
    assert_eq!(line(&flood), "e\u{0301}\u{0336}");
    assert_eq!(line("e\u{0301}a\u{0301}"), "e\u{0301}a\u{0301}", "two characters, one mark each");
}

#[test]
fn long_text_is_cut_with_an_ellipsis() {
    let long = "x".repeat(100 * 1024);
    let l = line(&long);
    assert_eq!(l.chars().count(), LINE_MAX_CHARS);
    assert!(l.ends_with('…'));
    let b = block(&long);
    assert_eq!(b.chars().count(), BLOCK_MAX_CHARS);
    assert_eq!(block(&b), b, "cut text stays as it is");
    // Exactly the cap is not cut.
    let exact = "y".repeat(LINE_MAX_CHARS);
    assert_eq!(line(&exact), exact);
}

#[test]
fn invisible_and_blank_looking_characters_go() {
    // Soft hyphen, the Hangul fillers (a "blank" name), the object replacement character.
    assert_eq!(line("in\u{AD}voice"), "invoice");
    assert_eq!(line("\u{3164}\u{115F}\u{1160}\u{FFA0}"), "");
    assert_eq!(line("a\u{3164}b\u{FFFC}c"), "abc");
    assert_eq!(block("x\u{FFFC}\ny\u{AD}"), "x\ny");
}

#[test]
fn composer_text_drops_controls_and_bidi_keeps_newlines_and_expands_tabs() {
    let cases = [
        ("a\x1b[31;1mb\x1b[0m", "ab"),
        ("a\x1b]0;title\x07b", "ab"),
        ("a\x1b]52;c;ZXZpbA==\x1b\\b", "ab"),
        ("bell\x07", "bell"),
        ("nul\0l", "null"),
        ("c1\u{80}\u{9c}\u{8d}", "c1"),
        ("del\x7f", "del"),
        ("invoice_\u{202E}fdp.exe", "invoice_fdp.exe"),
        ("\u{2066}isolated\u{2069}", "isolated"),
        ("one\r\ntwo\rthree", "one\ntwo\nthree"),
        ("one\ntwo", "one\ntwo"),
        ("c1\tc2", "c1    c2"),
        ("icon\u{E000}\u{F02DC}\u{FFFE}", "icon"),
        ("\u{D55C}\u{AE00} \u{1F469}\u{200D}\u{1F4BB}", "\u{D55C}\u{AE00} \u{1F469}\u{200D}\u{1F4BB}"),
    ];
    for (typed, kept) in cases {
        assert_eq!(sanitize_composer(typed).as_str(), kept, "{typed:?}");
    }
    // What the composer keeps never holds a mark of something dropped.
    assert!(!sanitize_composer("a\0\x01\x7f\u{85}\u{9f}\u{E000}b").as_str().contains('\u{FFFD}'));
    // Other text is still marked where something was.
    assert_eq!(block("a\0b"), "a\u{FFFD}b");
}

#[test]
fn composer_text_past_its_limit_is_cut_without_a_mark() {
    let long = "a".repeat(BLOCK_MAX_CHARS + 5);
    let kept = sanitize_composer(&long).into_string();
    assert_eq!(kept.chars().count(), BLOCK_MAX_CHARS);
    assert!(kept.chars().all(|c| c == 'a'), "nothing the user did not type");
    // Other text is still marked where it was cut.
    assert!(block(&long).ends_with(CUT), "a mark where remote text was cut");
}

#[test]
fn hebrew_and_arabic_mark_floods_are_cut_to_two_marks() {
    let hebrew = format!("\u{05D0}{}", "\u{05B8}\u{0591}".repeat(200));
    assert_eq!(line(&hebrew), "\u{05D0}\u{05B8}\u{0591}");
    let arabic = format!("\u{0628}{}", "\u{064E}\u{0651}\u{0670}\u{06E1}".repeat(100));
    assert_eq!(line(&arabic), "\u{0628}\u{064E}\u{0651}");
    // Ordinary pointed text keeps its marks.
    assert_eq!(line("\u{0628}\u{064E}\u{0651}\u{0627}"), "\u{0628}\u{064E}\u{0651}\u{0627}");
}

/// Texts made to be slow: every introducer unterminated, sequences that almost end, floods.
fn adversarial(n: usize) -> Vec<String> {
    vec![
        "\x1b]x".repeat(n),
        "\x1b]".repeat(n),
        "\x1bP".repeat(n),
        "\x1b_\x1b".repeat(n),
        "\u{9d}x".repeat(n),
        "\u{90}\u{98}\u{9e}\u{9f}".repeat(n),
        "\x1b[".repeat(n),
        format!("\x1b[{}", "1;".repeat(n)),
        "\x1b ".repeat(n),
        format!("\x1b({}", " ".repeat(n)),
        "\x1b".repeat(n),
        "\u{9b}".repeat(n),
        format!("{}{}", "\x1b]0;t\x07".repeat(n / 4), "\x1b]x".repeat(n)),
        "\u{200B}".repeat(n),
        format!("e{}", "\u{0301}".repeat(n)),
    ]
}

#[test]
fn the_work_is_linear_in_the_input_however_hostile() {
    // The characters looked at, not the time taken: deterministic on every machine.
    for s in adversarial(40_000) {
        for block in [false, true] {
            let max_bytes = if block { BLOCK_MAX_INPUT_BYTES } else { LINE_MAX_INPUT_BYTES };
            let read = s.len().min(max_bytes);
            let steps = sanitize_steps(&s, block);
            assert!(steps <= 4 * read + 16, "{steps} steps for {read} bytes ({:?}…)", &s[..8.min(s.len())]);
        }
    }
    // Twice the input, about twice the work.
    for (small, big) in adversarial(10_000).iter().zip(adversarial(20_000).iter()) {
        let (a, b) = (sanitize_steps(small, true), sanitize_steps(big, true));
        assert!(b <= 2 * a + 16, "{a} then {b} steps ({:?}…)", &small[..4.min(small.len())]);
    }
}

#[test]
fn only_the_first_bytes_of_a_huge_input_are_read() {
    let huge = format!("{}tail", "\u{200B}".repeat(BLOCK_MAX_INPUT_BYTES));
    assert_eq!(block(&huge), "…", "nothing visible within the bytes read, and the cut is marked");
    let name = format!("ok{}", "\u{200B}".repeat(LINE_MAX_INPUT_BYTES));
    assert_eq!(line(&name), "ok…");
    assert_eq!(line(&line(&name)), "ok…", "stable once cut");
    // A cut in the middle of a character stays on a boundary.
    let multi = "\u{D55C}".repeat(LINE_MAX_INPUT_BYTES);
    assert_eq!(line(&multi).chars().count(), LINE_MAX_CHARS);
}

#[test]
fn remote_text_is_reached_only_through_the_sanitiser() {
    let r = Remote::new("a\x1b[2Jb\nc");
    assert_eq!(r.line().as_str(), "ab c");
    assert_eq!(r.block().as_str(), "ab\nc");
    assert_eq!(r.unsanitized(), "a\x1b[2Jb\nc");
    assert!(format!("{r:?}").contains("\\u{1b}"), "Debug escapes it: {r:?}");
    assert_eq!(Remote::from("x"), "x");
}

/// Characters that make escape sequences, controls and the other hard cases likely.
fn hostile_char() -> impl Strategy<Value = char> {
    prop_oneof![
        3 => prop::sample::select(vec![
            '\x1b', '[', ']', 'P', '_', '^', 'X', '\\', ';', '?', '0', '1', '2', 'm', 'H', 'J', '\x07',
            '\u{9b}', '\u{9c}', '\u{9d}', '\u{90}', '\u{9f}', '\r', '\n', '\t', '\0', '\x7f', '\u{85}',
            '\u{202E}', '\u{2066}', '\u{200B}', '\u{200D}', '\u{FEFF}', '\u{0301}', '\u{FE0F}', '\u{FE0E}',
            '\u{E0041}', '\u{E000}', '\u{FFFE}', '\u{2028}', '\u{1F469}', '\u{1F4BB}', '\u{2764}', '\u{D55C}', 'a', ' ',
            '\u{AD}', '\u{3164}', '\u{115F}', '\u{FFFC}', '\u{05B8}', '\u{0591}', '\u{064E}', '\u{0651}',
        ]),
        1 => any::<char>(),
    ]
}

fn hostile_text() -> impl Strategy<Value = String> {
    prop::collection::vec(hostile_char(), 0..300).prop_map(|v| v.into_iter().collect())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn sanitised_text_holds_the_invariants(s in hostile_text()) {
        check(&line(&s), false);
        check(&block(&s), true);
    }

    #[test]
    fn sanitising_twice_changes_nothing(s in hostile_text()) {
        let l = line(&s);
        prop_assert_eq!(line(&l), l.clone());
        let b = block(&s);
        prop_assert_eq!(block(&b), b);
    }

    #[test]
    fn composer_text_holds_the_invariants_and_marks_nothing(s in hostile_text()) {
        let out = sanitize_composer(&s).into_string();
        check(&out, true);
        prop_assert!(out.matches('\u{FFFD}').count() <= s.matches('\u{FFFD}').count(), "{:?}", out);
        prop_assert_eq!(sanitize_composer(&out).into_string(), out.clone());
    }

    #[test]
    fn printable_text_around_a_sequence_survives(
        a in "[a-zA-Z0-9 .,!]{0,40}",
        b in "[a-zA-Z0-9 .,!]{0,40}",
        seq in prop::sample::select(vec![
            "\x1b[2J", "\x1b[38;2;1;2;3m", "\x1b]0;t\x07", "\x1b]52;c;QUFB\x1b\\", "\x1bP1$r\x1b\\",
            "\x1b_Gf=1\x1b\\", "\u{9b}1m", "\u{9d}2;x\u{9c}", "\x1b(0", "\x1bc",
        ]),
    ) {
        let input = format!("{a}{seq}{b}");
        prop_assert_eq!(line(&input), format!("{a}{b}"));
    }

}

/// Text built from repeated pieces that open sequences and seldom close them: the inputs that
/// would make a rescanning sanitiser quadratic.
fn timing_text() -> impl Strategy<Value = String> {
    let piece = prop::sample::select(vec![
        "\x1b]", "\x1bP", "\x1b_", "\x1b^", "\x1bX", "\u{9d}", "\u{90}", "\x1b[", "\u{9b}", "\x1b", "\x1b(", "1;", " ",
        "x", "\x07", "\x1b\\", "\u{9c}", "\u{200B}", "\u{0301}",
    ]);
    (prop::collection::vec(piece, 1..8), 100..3000usize).prop_map(|(pieces, n)| pieces.concat().repeat(n))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    #[test]
    fn hostile_repetitions_stay_linear(s in timing_text()) {
        for block in [false, true] {
            let max_bytes = if block { BLOCK_MAX_INPUT_BYTES } else { LINE_MAX_INPUT_BYTES };
            let steps = sanitize_steps(&s, block);
            prop_assert!(steps <= 4 * s.len().min(max_bytes) + 16, "{} steps for {} bytes", steps, s.len());
        }
        check(&block(&s), true);
    }

    #[test]
    fn long_lines_respect_the_caps(s in prop::collection::vec(hostile_char(), 200..2000)) {
        let s: String = s.into_iter().collect();
        check(&line(&s), false);
    }
}
