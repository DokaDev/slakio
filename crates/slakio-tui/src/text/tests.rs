use super::*;

#[test]
fn widths_count_wide_and_zero_width_graphemes() {
    assert_eq!(width("abc"), 3);
    assert_eq!(width("\u{D55C}\u{AE00}"), 4);
    assert_eq!(width("\u{1F469}\u{200D}\u{1F4BB}"), 2);
    assert_eq!(width("e\u{0301}"), 1);
}

#[test]
fn clip_ends_with_an_ellipsis_and_never_splits_a_wide_character() {
    assert_eq!(clip("hello", 10), "hello");
    assert_eq!(clip("hello world", 6), "hello…");
    assert_eq!(clip("\u{D55C}\u{AE00}\u{D55C}", 4), "\u{D55C}…");
    assert_eq!(clip("abc", 0), "");
}

#[test]
fn wrap_keeps_words_and_line_breaks() {
    assert_eq!(wrap("one two three", 7, 9), (vec!["one two".into(), "three".into()], false));
    assert_eq!(wrap("a\nb", 10, 9), (vec!["a".into(), "b".into()], false));
    assert_eq!(wrap("", 10, 9), (vec![String::new()], false));
    let (lines, more) = wrap(&"x".repeat(25), 10, 9);
    assert_eq!(lines, ["x".repeat(10), "x".repeat(10), "x".repeat(5)]);
    assert!(!more);
}

#[test]
fn wrap_stops_at_the_line_limit_and_says_so() {
    let (lines, more) = wrap(&"word ".repeat(100), 10, 3);
    assert_eq!(lines.len(), 3);
    assert!(more);
    let (lines, more) = wrap("a\nb\nc\nd", 10, 2);
    assert_eq!((lines.len(), more), (2, true));
    let (lines, more) = wrap("a\nb", 10, 2);
    assert_eq!((lines.len(), more), (2, false));
}

#[test]
fn wrapped_lines_never_exceed_the_width() {
    let text = "\u{D55C}\u{AE00} wide \u{1F469}\u{200D}\u{1F4BB} text, with a verylongwordthatbreaks and more";
    for w in 2..30 {
        let (lines, _) = wrap(text, w, 100);
        for l in &lines {
            assert!(width(l) <= w.max(2), "{w}: {l:?}");
        }
    }
}

#[test]
fn punctuation_never_starts_a_line_on_its_own() {
    // The period stays with its word, also where that word must move down.
    let trimmed = |t: &str, w: usize| wrap(t, w, 9).0.iter().map(|l| l.trim_end().to_string()).collect::<Vec<_>>();
    assert_eq!(trimmed("quitting loses it.", 17), ["quitting loses", "it."]);
    assert_eq!(trimmed("abc def.", 7), ["abc", "def."]);
    for (text, w) in [("one, two, three!", 9), ("(see above).", 6), ("\u{C548}\u{B155}\u{D558}\u{C138}\u{C694}.", 10)] {
        let (lines, _) = wrap(text, w, 9);
        for l in &lines {
            assert!(!l.starts_with(['.', ',', '!', ')']), "{text:?} at {w}: {lines:?}");
            assert!(width(l) <= w, "{text:?} at {w}: {lines:?}");
        }
    }
}

#[test]
fn wrap_styled_keeps_each_run_s_style_across_lines() {
    use ratatui::style::{Modifier, Style};
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let runs =
        vec![("one ".to_string(), Style::new()), ("two three".to_string(), bold), (" four".to_string(), Style::new())];
    let (lines, more) = wrap_styled(&runs, 9, 10, Style::new());
    assert!(!more);
    let shown: Vec<Vec<(String, Style)>> =
        lines.iter().map(|l| l.iter().map(|s| (s.content.to_string(), s.style)).collect()).collect();
    assert_eq!(
        shown,
        [
            vec![("one ".to_string(), Style::new()), ("two ".to_string(), bold)],
            vec![("three".to_string(), bold), (" ".to_string(), Style::new())],
            vec![("four".to_string(), Style::new())],
        ]
    );
}

/// A combining mark in a run of its own joins the grapheme before it (another run's): each line
/// still finds its styles at once, not by searching the rest of the text.
#[test]
fn wrap_styled_is_linear_when_graphemes_span_runs() {
    use ratatui::style::{Modifier, Style};
    let code = Style::new().add_modifier(Modifier::BOLD);
    let mut runs = Vec::new();
    for _ in 0..100_000 {
        runs.push(("c".to_string(), code));
        runs.push(("\u{0301}".to_string(), Style::new()));
    }
    let started = std::time::Instant::now();
    let (lines, more) = wrap_styled(&runs, 100, 40, Style::new());
    let took = started.elapsed();
    assert!(more);
    assert_eq!(lines.len(), 40);
    assert!(lines.iter().flatten().all(|s| s.style == code), "each ć in the style of its c");
    assert!(took < std::time::Duration::from_secs(2), "{took:?}");
}

proptest::proptest! {
    /// Styled or not, the lines hold the same text.
    #[test]
    fn wrap_styled_gives_wrap_s_lines(parts in proptest::collection::vec("[a-z \u{D55C}\u{0301}.]{0,12}", 0..8), w in 2usize..30) {
        use ratatui::style::{Modifier, Style};
        let runs: Vec<(String, Style)> = parts
            .iter()
            .enumerate()
            .map(|(i, p)| (p.clone(), if i % 2 == 0 { Style::new() } else { Style::new().add_modifier(Modifier::BOLD) }))
            .collect();
        let plain: String = parts.concat();
        let (want, _) = wrap(&plain, w, 50);
        let (got, _) = wrap_styled(&runs, w, 50, Style::new());
        let got: Vec<String> = got.iter().map(|l| l.iter().map(|s| s.content.to_string()).collect()).collect();
        proptest::prop_assert_eq!(got, want);
    }
}

#[test]
fn an_arrow_wraps_with_what_it_points_to() {
    let s = "sign in at docs.example.com → evil.example before noon";
    let (lines, _) = wrap(s, 30, 9);
    let trimmed: Vec<&str> = lines.iter().map(|l| l.trim_end()).collect();
    assert_eq!(trimmed, ["sign in at docs.example.com", "→ evil.example before noon"]);
    assert!(lines.iter().all(|l| !l.trim_end().ends_with('→')), "{lines:?}");
    // In styled runs too: the arrow and its host keep their faint run on the next line.
    let faint = Style::new().add_modifier(ratatui::style::Modifier::DIM);
    let runs = [("sign in at docs.example.com".to_string(), Style::new()), (" → evil.example".to_string(), faint)];
    let (lines, _) = wrap_styled(&runs, 30, 9, Style::new());
    assert_eq!(lines[1].iter().map(|s| s.content.as_ref()).collect::<String>(), "→ evil.example");
    assert!(lines[1].iter().all(|s| s.style == faint));
    // Nothing else is joined: an arrow alone, or before more blanks, wraps as before.
    let (lines, _) = wrap("a →  b", 3, 9);
    assert_eq!(lines.iter().map(|l| l.trim()).collect::<Vec<_>>(), ["a →", "b"]);
}

#[test]
fn an_arrow_and_a_long_hyphenated_host_stay_on_one_row_whenever_they_fit() {
    let s = "L5 click me and docs.example.com → very-long-subdomain.attacker.example:8443 tail";
    let unit = "→ very-long-subdomain.attacker.example:8443";
    // From the unit's own width on, it is one row: never split at the hyphen.
    for w in width(unit)..=60 {
        let (lines, _) = wrap(s, w, 9);
        assert!(lines.iter().any(|l| l.trim_end() == unit || l.trim_end().starts_with(unit)), "{w}: {lines:?}");
    }
    // Narrower than the unit, the host breaks inside, its registrable part and port kept whole.
    let (lines, _) = wrap(s, width(unit) - 1, 9);
    assert!(lines.iter().any(|l| l.contains("attacker.example:8443")), "{lines:?}");
    assert!(lines.iter().all(|l| !l.trim_end().ends_with('→')), "{lines:?}");
}

#[test]
fn wrap_tagged_says_where_each_tagged_run_is_on_its_lines() {
    let runs = vec![
        ("see ".to_string(), Style::new()),
        ("the runbook".to_string(), Style::new()),
        (" or ".to_string(), Style::new()),
        ("\u{D55C}\u{AE00} link".to_string(), Style::new()),
    ];
    let (lines, spots, more) = wrap_tagged(&runs, &[None, Some(0), None, Some(1)], 12, 10, Style::new());
    assert!(!more);
    assert_eq!(lines.len(), spots.len());
    // `see the` / `runbook or` / the Hangul and `link`: a run wrapped is on two lines (the
    // blank that ends the first is the run's).
    assert_eq!(spots, [vec![(4, 8, 0)], vec![(0, 7, 0)], vec![(0, 9, 1)]]);
}

#[test]
fn a_file_name_is_cut_in_its_middle_and_keeps_its_extension() {
    assert_eq!(clip_name("Q3-report.pdf", 20), "Q3-report.pdf");
    assert_eq!(clip_name("very-long-file-name-for-the-cards.pdf", 18), "very-lon…cards.pdf");
    let ko = "2026\u{B144} 3\u{BD84}\u{AE30} \u{B514}\u{C790}\u{C778} \u{B9AC}\u{BDF0} \u{D68C}\u{C758}\u{B85D}.pdf";
    let cut = clip_name(ko, 20);
    assert!(cut.ends_with("\u{D68C}\u{C758}\u{B85D}.pdf") && cut.contains('…') && width(&cut) <= 20, "{cut}");
    // No extension, or no room for it: cut at its end.
    assert_eq!(clip_name("very-long-file-name", 10), "very-long…");
    assert_eq!(clip_name("a.verylongextension", 8), "a.veryl…");
    assert_eq!(clip_name("abc.pdf", 5), "abc.…");
    assert_eq!(clip_middle("#feed-customer-16", 10), "#fee…er-16");
}

#[test]
fn wrap_kept_breaks_between_the_phrases_it_keeps() {
    let keep = ["Minsu Kim".to_string(), "Jiho Park".to_string(), "and 2 others".to_string()];
    let text = "You, Minsu Kim, Jiho Park and 2 others reacted";
    assert_eq!(wrap(text, 30, 9).0, ["You, Minsu Kim, Jiho Park and ", "2 others reacted"]);
    assert_eq!(wrap_kept(text, &keep, 30, 9).0, ["You, Minsu Kim, Jiho Park ", "and 2 others reacted"]);
    let lines = ["You, ", "Minsu Kim, ", "Jiho Park ", "and 2 others", "reacted"];
    assert_eq!(wrap_kept(text, &keep, 12, 9).0, lines);
    // A phrase wider than a line breaks as a word does, its spaces kept.
    assert_eq!(wrap_kept("a Minsu Kim", &keep, 5, 9).0, ["a ", "Minsu", "Kim"]);
    // Text that has the stand-in already wraps as it is.
    assert_eq!(wrap_kept("a\u{e000}b c", &keep, 3, 9), wrap("a\u{e000}b c", 3, 9));
}
