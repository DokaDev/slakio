//! The locale checks of `build.rs` (`build/catalog.rs`), fed with fixtures: each problem the
//! build must reject is reported with its file, key and kind.

#[path = "../build/catalog.rs"]
mod catalog;
#[path = "../build/emoji_names.rs"]
mod emoji_names;

use catalog::{ArgType, Locale, Piece, Policy, Problem, ProblemKind};

fn locale(code: &str, policy: Policy, src: &str) -> Locale {
    let file = format!("{code}.toml");
    let (entries, one) = catalog::parse(&file, src).unwrap_or_else(|e| panic!("{e:?}"));
    Locale { code: code.to_string(), file, policy, entries, one }
}

// The translated fixtures below are in any language other than English: the checks look at
// keys, placeholders and plural forms, not at the words.
const EN: &str = r#"
"pane.title" = "Explorer"
"conn.failed" = "Connection failed: {error}"
"query.done" = { one = "{count} row · {elapsed}", other = "{count} rows · {elapsed}" }
"#;

fn en() -> Locale {
    locale("en", Policy::Source, EN)
}

fn problem(file: &str, key: &str, kind: ProblemKind) -> Problem {
    Problem { file: file.to_string(), key: key.to_string(), kind }
}

#[test]
fn complete_translation_passes() {
    let ko = locale(
        "ko",
        Policy::Required,
        r#"
"pane.title" = "探索機"
"conn.failed" = "接続失敗: {error}"
"query.done" = "{count}行 · {elapsed}"
"#,
    );
    assert_eq!(catalog::check(&[en(), ko]), (vec![], vec![]));
}

#[test]
fn missing_key_fails_a_required_locale() {
    let ko = locale(
        "ko",
        Policy::Required,
        r#""conn.failed" = "接続失敗: {error}"
"query.done" = "{count}行 · {elapsed}""#,
    );
    let (errors, warnings) = catalog::check(&[en(), ko]);
    assert_eq!(errors, vec![problem("ko.toml", "pane.title", ProblemKind::Missing)]);
    assert!(warnings.is_empty());
    assert_eq!(
        errors[0].to_string(),
        "ko.toml: key `pane.title`: missing (every key of the source catalog must be translated)"
    );
}

#[test]
fn extra_key_fails() {
    let ko = locale(
        "ko",
        Policy::Optional,
        r#""pane.title" = "探索機"
"conn.failed" = "接続失敗: {error}"
"query.done" = "{count}行 · {elapsed}"
"pane.titel" = "誤字""#,
    );
    let (errors, _) = catalog::check(&[en(), ko]);
    assert_eq!(errors, vec![problem("ko.toml", "pane.titel", ProblemKind::Extra)]);
    assert!(errors[0].to_string().contains("not in the source catalog"), "{}", errors[0]);
}

#[test]
fn placeholder_mismatch_fails() {
    let ko = locale(
        "ko",
        Policy::Required,
        r#""pane.title" = "探索機"
"conn.failed" = "接続失敗: {err}"
"query.done" = "{count}行""#,
    );
    let (errors, _) = catalog::check(&[en(), ko]);
    let strings = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        errors,
        vec![
            problem(
                "ko.toml",
                "conn.failed",
                ProblemKind::Placeholders { expected: strings(&["error"]), found: strings(&["err"]) }
            ),
            problem(
                "ko.toml",
                "query.done",
                ProblemKind::Placeholders { expected: strings(&["count", "elapsed"]), found: strings(&["count"]) }
            ),
        ]
    );
    assert_eq!(
        errors[0].to_string(),
        "ko.toml: key `conn.failed`: placeholders differ from the source catalog (expected {error}, found {err})"
    );
}

#[test]
fn optional_locale_warns_and_falls_back_to_the_source() {
    // The policy switch for a partial translation: missing keys warn instead of failing.
    let ja = locale("ja", Policy::Optional, r#""pane.title" = "エクスプローラー""#);
    let (errors, warnings) = catalog::check(&[en(), ja.clone()]);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        warnings,
        vec![
            problem("ja.toml", "conn.failed", ProblemKind::Missing),
            problem("ja.toml", "query.done", ProblemKind::Missing)
        ]
    );
    let code = catalog::generate(&[en(), ja]);
    assert!(code.contains(r#"Lang::Ja => format!("Connection failed: {error}"),"#), "{code}");
    assert!(code.contains(r#"Label::PaneTitle => "エクスプローラー","#), "{code}");
}

#[test]
fn source_catalog_rules() {
    let src = locale(
        "en",
        Policy::Source,
        r#"
"Bad.Key" = "x"
"a.b_c" = "y"
"a.b.c" = "z"
"kw" = "{type}"
"#,
    );
    assert_eq!(
        catalog::check(&[src]).0,
        vec![
            problem("en.toml", "Bad.Key", ProblemKind::BadKey),
            problem("en.toml", "a.b_c", ProblemKind::NameClash { other: "a.b.c".to_string() }),
            problem("en.toml", "kw", ProblemKind::BadPlaceholder("type".to_string())),
        ]
    );
}

#[test]
fn parse_errors_name_the_file() {
    let e = catalog::parse("ko.toml", r#""a" = "#).unwrap_err();
    assert!(matches!(&e[0].kind, ProblemKind::Syntax(_)) && e[0].to_string().starts_with("ko.toml: not valid TOML"));
    let e = catalog::parse("ko.toml", "a = 1\n").unwrap_err();
    assert_eq!(e, vec![problem("ko.toml", "a", ProblemKind::NotAString)]);
    // A table is a plural entry: exactly `one` and `other`, both strings.
    for bad in [
        "[a]\nb = 1\n",
        "a = { one = \"x\" }\n",
        "a = { one = \"x\", other = 2 }\n",
        "a = { one = \"x\", other = \"y\", few = \"z\" }\n",
    ] {
        let e = catalog::parse("ko.toml", bad).unwrap_err();
        assert_eq!(e, vec![problem("ko.toml", "a", ProblemKind::BadPlural)], "{bad}");
    }
}

#[test]
fn plural_rules_of_the_source_catalog() {
    let src = locale(
        "en",
        Policy::Source,
        r#"
"a.count" = "{count} rows"
"b.nocount" = { one = "a row", other = "rows" }
"c.forms" = { one = "{count} row in {schema}", other = "{count} rows" }
"d.pseudo" = "Moved password(s)"
"e.ok" = { one = "its tab", other = "its {count} tabs" }
"#,
    );
    let strings = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let errors = catalog::check(&[src]).0;
    assert_eq!(
        errors,
        vec![
            problem("en.toml", "a.count", ProblemKind::PluralMissing),
            problem("en.toml", "b.nocount", ProblemKind::PluralWithoutCount),
            problem(
                "en.toml",
                "c.forms",
                ProblemKind::PluralForms { one: strings(&["count", "schema"]), other: strings(&["count"]) }
            ),
            problem("en.toml", "d.pseudo", ProblemKind::PseudoPlural),
        ]
    );
    assert_eq!(
        errors[0].to_string(),
        r#"en.toml: key `a.count`: has {count}, so it must be plural: { one = "…", other = "…" }"#
    );
}

#[test]
fn plural_rules_of_a_translation() {
    // A plain string is fine for a plural entry (no plural forms, like Korean); forms for an
    // entry that is not plural in the source are not.
    let ko = locale(
        "ko",
        Policy::Required,
        r#"
"pane.title" = { one = "探索機 {count}", other = "探索機 {count}" }
"conn.failed" = "接続失敗: {error}"
"query.done" = "{count}行 · {elapsed}"
"#,
    );
    let (errors, _) = catalog::check(&[en(), ko]);
    assert_eq!(
        errors,
        vec![
            problem(
                "ko.toml",
                "pane.title",
                ProblemKind::Placeholders { expected: vec![], found: vec!["count".to_string()] }
            ),
            problem("ko.toml", "pane.title", ProblemKind::PluralNotInSource),
        ]
    );
    let ko = locale(
        "ko",
        Policy::Required,
        r#"
"pane.title" = "探索機"
"conn.failed" = "接続失敗: {error}"
"query.done" = { one = "{count}行 · {elapsed}", other = "{count}行 · {elapsed} {error}" }
"#,
    );
    let (errors, _) = catalog::check(&[en(), ko]);
    assert!(errors.iter().any(|p| matches!(p.kind, ProblemKind::Placeholders { .. })), "{errors:?}");
    assert!(errors.iter().any(|p| matches!(p.kind, ProblemKind::PluralForms { .. })), "{errors:?}");
}

#[test]
fn generated_code_picks_the_plural_form_by_count() {
    let ko = locale(
        "ko",
        Policy::Required,
        r#"
"pane.title" = "探索機"
"conn.failed" = "接続失敗: {error}"
"query.done" = "{count}行 · {elapsed}"
"#,
    );
    let code = catalog::generate(&[en(), ko]);
    assert!(code.contains("let plural_one = *count == 1;"), "{code}");
    assert!(
        code.contains(
            r#"Lang::En => if plural_one { format!("{count} row · {elapsed}") } else { format!("{count} rows · {elapsed}") },"#
        ),
        "{code}"
    );
    assert!(code.contains(r#"Lang::Ko => format!("{count}行 · {elapsed}"),"#), "{code}");
    // A `one` form without placeholders is a plain string; identical forms need no branch.
    let src = r#"
"a" = { one = "its tab", other = "its {count} tabs" }
"b" = { one = "{count}+ rows", other = "{count}+ rows" }
"#;
    let code = catalog::generate(&[locale("en", Policy::Source, src)]);
    assert!(
        code.contains(r#"Lang::En => if plural_one { "its tab".to_string() } else { format!("its {count} tabs") },"#),
        "{code}"
    );
    assert!(code.contains(r#"Lang::En => format!("{count}+ rows"),"#), "{code}");
    assert_eq!(code.matches("let plural_one").count(), 1, "{code}");
}

#[test]
fn templates_split_into_text_and_placeholders() {
    let text = |s: &str| Piece::Text(s.to_string());
    let ph = |s: &str| Piece::Placeholder(s.to_string());
    assert_eq!(catalog::pieces("Keys — {context}"), vec![text("Keys — "), ph("context")]);
    assert_eq!(catalog::pieces("{a}{b}"), vec![ph("a"), ph("b")]);
    // Braces that do not wrap a lowercase identifier are text.
    assert_eq!(catalog::pieces("{} {Name} {a-b} {"), vec![text("{} {Name} {a-b} {")]);
    assert_eq!(catalog::placeholders("{b} {a} {b}"), vec!["a", "b"]);
    assert_eq!(catalog::variant_name("conn.disconnected_tx"), "ConnDisconnectedTx");
    assert_eq!(catalog::arg_type("count"), ArgType::Count);
    assert_eq!(catalog::arg_type("latency"), ArgType::Elapsed);
    assert_eq!(catalog::arg_type("name"), ArgType::Text);
}

#[test]
fn generated_code_types_the_arguments() {
    let code = catalog::generate(&[en()]);
    assert!(code.contains("    ConnFailed { error: String },"), "{code}");
    assert!(code.contains("    QueryDone { count: u64, elapsed: std::time::Duration },"), "{code}");
    assert!(code.contains("    PaneTitle,"), "{code}");
    // Literal braces stay literal in the generated `format!`.
    let code = catalog::generate(&[locale("en", Policy::Source, r#""a" = "{} {n}""#)]);
    assert!(code.contains(r#"Lang::En => format!("{{}} {n}"),"#), "{code}");
}

#[test]
fn shipped_catalogs_pass() {
    let mut en = locale("en", Policy::Source, include_str!("../../../locales/en.toml"));
    let mut ko = locale("ko", Policy::Required, include_str!("../../../locales/ko.toml"));
    // As build.rs does: the emoji search names are taken out first.
    assert!(emoji_names::take(&mut en).0.is_empty());
    let (words, bad) = emoji_names::take_words(&mut ko);
    assert!(!words.is_empty() && bad.is_empty(), "{bad:?}");
    let (names, problems) = emoji_names::take(&mut ko);
    assert!(problems.is_empty() && names.len() > 1000, "{problems:?}");
    assert_eq!(catalog::check(&[en, ko]), (vec![], vec![]));
}

/// Keys whose Korean text is rightly the same as the English one. Anything else with the
/// English text in `ko.toml` is an entry nobody translated.
const SAME_IN_KO: &[&str] = &[
    // Vim's mode names, which vim shows in English whatever the language.
    "mode.normal",
    "mode.command",
    "mode.insert",
    "mode.visual",
    // "DM" is what Korean Slack users say too.
    "status.dms",
    // Only placeholders and a dash: the which-key popup's title (the keys, the group's name).
    "guide.title",
    // Only placeholders and punctuation: a workspace's name and why its start failed; a
    // workspace's name and host in the list `slakio logout` prints.
    "fail.workspace",
    "logout.listed",
    // Only placeholders and punctuation: a theme file's path, the line and what is wrong there.
    "theme_file.at_line",
    "theme_file.in_file",
];

#[test]
fn shipped_korean_catalog_translates_every_entry() {
    let en = locale("en", Policy::Source, include_str!("../../../locales/en.toml"));
    let ko = locale("ko", Policy::Required, include_str!("../../../locales/ko.toml"));
    let english = |key: &str| [en.entries.get(key), en.one.get(key)].into_iter().flatten().collect::<Vec<_>>();
    let mut untranslated = vec![];
    let mut same = vec![];
    for (key, text) in &ko.entries {
        let copied = [Some(text), ko.one.get(key)].into_iter().flatten().any(|t| english(key).contains(&t));
        match (copied, SAME_IN_KO.contains(&key.as_str())) {
            (true, false) => untranslated.push(key.as_str()),
            (true, true) => same.push(key.as_str()),
            (false, _) => {}
        }
    }
    assert!(
        untranslated.is_empty(),
        "ko.toml has the English text for {untranslated:?}; translate it, or add the key to SAME_IN_KO with the reason"
    );
    // A key that got a translation leaves the list, so the list stays a list of exceptions.
    let stale: Vec<_> = SAME_IN_KO.iter().filter(|k| !same.contains(k)).collect();
    assert!(stale.is_empty(), "SAME_IN_KO lists keys that are translated or gone: {stale:?}");
}

/// Korean particles, which are written right after the word they follow, a Latin one too
/// (`slakio login` and then the particle, no space). Escaped: Hangul is only in `ko.toml`.
const KO_PARTICLES: &[&str] = &[
    "\u{C73C}\u{B85C}",
    "\u{B85C}",
    "\u{C744}",
    "\u{B97C}",
    "\u{C774}",
    "\u{AC00}",
    "\u{C740}",
    "\u{B294}",
    "\u{C5D0}",
    "\u{C5D0}\u{C11C}",
    "\u{C758}",
    "\u{C640}",
    "\u{ACFC}",
    "\u{B3C4}",
    "\u{B9CC}",
];

fn hangul(c: char) -> bool {
    ('\u{AC00}'..='\u{D7A3}').contains(&c)
}

#[test]
fn shipped_korean_catalog_writes_a_particle_right_after_a_latin_word() {
    let ko = locale("ko", Policy::Required, include_str!("../../../locales/ko.toml"));
    let mut stray = vec![];
    for (key, text) in ko.entries.iter().chain(ko.one.iter()) {
        let chars: Vec<char> = text.chars().collect();
        for i in 1..chars.len().saturating_sub(1) {
            if chars[i] != ' ' || !(chars[i - 1].is_ascii_alphanumeric() || "/)`'\"".contains(chars[i - 1])) {
                continue;
            }
            let rest: String = chars[i + 1..].iter().collect();
            let particle = KO_PARTICLES
                .iter()
                .find(|p| rest.starts_with(**p) && !rest[p.len()..].chars().next().is_some_and(hangul));
            if particle.is_some() {
                stray.push(format!("{key}: {text}"));
            }
        }
    }
    assert!(stray.is_empty(), "a space before a particle: {stray:#?}");
}

// Emoji search names (`emoji_name.<code points>`) live in the Korean catalog only: they are
// taken out before the message checks and become a table, not labels.
#[test]
fn emoji_names_are_taken_out_of_the_korean_catalog_and_kept_sorted() {
    let mut ko = locale(
        "ko",
        Policy::Required,
        r#"
"pane.title" = "探索機"
"conn.failed" = "接続失敗: {error}"
"query.done" = "{count}行 · {elapsed}"
"emoji_name.2764" = "心 | 愛"
"emoji_name.1f44d" = "親指"
"emoji_name.23_20e3" = "番号"
"#,
    );
    let (names, problems) = emoji_names::take(&mut ko);
    assert!(problems.is_empty(), "{problems:?}");
    let keys: Vec<&str> = names.keys().map(String::as_str).collect();
    assert_eq!(keys, ["1f44d", "23_20e3", "2764"]);
    assert!(ko.entries.keys().all(|k| !k.starts_with("emoji_name.")));
    assert_eq!(catalog::check(&[en(), ko.clone()]), (vec![], vec![]));
    let code = catalog::generate(&[en(), ko]);
    assert!(!code.contains("EmojiName"), "{code}");
    let table = emoji_names::generate(&names);
    assert!(
        table.contains(
            "pub static EMOJI_NAMES_KO: &[(&str, &str)] = &[\n    (\"1f44d\", \"親指\"),\n    (\"23_20e3\", \"番号\"),\n    (\"2764\", \"心 | 愛\"),\n];"
        ),
        "{table}"
    );
}

#[test]
fn an_emoji_name_in_the_source_catalog_or_with_a_bad_key_fails() {
    let mut en = locale("en", Policy::Source, "\"emoji_name.1f44d\" = \"thumbs up\"\n\"pane.title\" = \"Explorer\"");
    let (names, problems) = emoji_names::take(&mut en);
    assert!(names.is_empty());
    assert_eq!(problems, vec![problem("en.toml", "emoji_name.1f44d", ProblemKind::EmojiNameElsewhere)]);
    assert_eq!(problems[0].to_string(), "en.toml: key `emoji_name.1f44d`: emoji names belong in locales/ko.toml only");
    assert_eq!(en.entries.keys().collect::<Vec<_>>(), ["pane.title"]);

    let mut ko = locale(
        "ko",
        Policy::Required,
        r#"
"emoji_name.1F44D" = "a"
"emoji_name.thumbsup" = "b"
"emoji_name." = "c"
"emoji_name.1f44d__2764" = "d"
"emoji_name.2764" = { one = "e", other = "f" }
"#,
    );
    let (names, problems) = emoji_names::take(&mut ko);
    assert!(names.is_empty(), "{names:?}");
    let bad: Vec<&str> = problems.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(
        bad,
        ["emoji_name.", "emoji_name.1F44D", "emoji_name.1f44d__2764", "emoji_name.2764", "emoji_name.thumbsup"]
    );
    assert!(problems.iter().all(|p| p.kind == ProblemKind::BadEmojiName));
    assert!(ko.entries.is_empty() && ko.one.is_empty());
}

#[test]
fn an_emoji_name_key_with_a_leading_zero_fails() {
    // The table is looked up by `{:x}` of each code point, which never starts with a zero.
    let mut ko = locale(
        "ko",
        Policy::Required,
        "\"emoji_name.01f44d\" = \"a\"\n\"emoji_name.23_020e3\" = \"b\"\n\"emoji_name.1f44d\" = \"c\"\n",
    );
    let (names, problems) = emoji_names::take(&mut ko);
    assert_eq!(names.keys().collect::<Vec<_>>(), ["1f44d"]);
    let bad: Vec<&str> = problems.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(bad, ["emoji_name.01f44d", "emoji_name.23_020e3"]);
    assert!(problems.iter().all(|p| p.kind == ProblemKind::BadEmojiName));
}

#[test]
fn everyday_words_of_an_emoji_are_taken_out_each_once_and_from_the_korean_catalog_only() {
    let mut ko = locale("ko", Policy::Required, "\"emoji_word.tada\" = \"b | a\"\n\"pane.title\" = \"t\"\n");
    let (words, problems) = emoji_names::take_words(&mut ko);
    assert!(problems.is_empty() && ko.entries.len() == 1);
    let table = emoji_names::generate_words(&words);
    assert!(table.contains("    (\"a\", \"tada\"),\n    (\"b\", \"tada\"),\n"), "{table}");
    let twice = "\"emoji_word.eyes\" = \"a\"\n\"emoji_word.tada\" = \"a\"\n";
    for (code, src) in [
        ("ko", twice),
        ("ko", "\"emoji_word.\" = \"a\"\n"),
        ("ko", "\"emoji_word.x\" = \"a | \"\n"),
        ("ko", "\"emoji_word.x\" = \"a  | b\"\n"),
        ("ko", "\"emoji_word.x\" = \"a |  b\"\n"),
        ("ko", "\"emoji_word.x\" = \"a | b \"\n"),
        ("ko", "\"emoji_word.x\" = \"a b\"\n"),
        ("ko", "\"emoji_word.x\" = \"a |b\"\n"),
        ("ko", "\"emoji_word.x\" = \"a|b\"\n"),
        ("en", "\"emoji_word.x\" = \"a\"\n"),
    ] {
        let (_, problems) = emoji_names::take_words(&mut locale(code, Policy::Required, src));
        assert_eq!(problems.len(), 1, "{code}: {src}");
        assert_eq!(problems[0].kind, ProblemKind::BadEmojiWord);
    }
}
