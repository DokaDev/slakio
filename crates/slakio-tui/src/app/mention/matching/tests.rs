// Korean names are written with `\u{…}` escapes (no Hangul in source files).

use super::*;
use crate::text::folded;

/// The first name's syllables: KIM, MIN, SU.
const KIM_MINSU: &str = "\u{AE40}\u{BBFC}\u{C218}";
/// KIM, MI, NA.
const KIM_MINA: &str = "\u{AE40}\u{BBF8}\u{B098}";

fn find(name: &str, query: &str) -> Option<Fit> {
    fit(&folded(name), &folded(query))
}

#[test]
fn a_name_is_found_by_its_start_a_words_start_or_inside_a_word() {
    use Fit::{Inside, Start};
    let cases = [
        ("Minsu Kim", "", Some(Start)),
        ("Minsu Kim", "min", Some(Start)),
        ("Minsu Kim", "MINSU K", Some(Start)),
        ("Minsu Kim", "kim", Some(Start)),
        ("Minsu Kim", "kim min", Some(Start)),
        ("Minsu Kim", "kim minsu", Some(Start)),
        ("Minsu Kim", "minsu ", Some(Start)),
        ("Minsu Kim", "kim ", Some(Start)),
        ("minsu.kim", "minsu.k", Some(Start)),
        ("minsu.kim", "kim", Some(Start)),
        ("Theresa", "here", Some(Inside)),
        ("Sally", "all", Some(Inside)),
        // One letter inside a word is no match, nor is a word that does not come next.
        ("Theresa", "h", None),
        ("Minsu Kim", "mi kim", None),
        ("Minsu Kim", "kim kim", None),
        ("Minsu Kim", "minsu kim ", None),
        ("Minsu Kim", "minsu kin", None),
        ("Minsu Kim", "minsu can", None),
        ("", "a", None),
        // One name written in two Unicode forms.
        ("Jos\u{E9}", "jose\u{301}", Some(Start)),
    ];
    for (name, query, want) in cases {
        assert_eq!(find(name, query), want, "{name:?} by {query:?}");
    }
}

#[test]
fn hangul_is_found_by_initials_and_by_an_unfinished_last_syllable() {
    use Fit::{Initials, Inside, Start};
    let team = format!("{KIM_MINSU}/\u{AC1C}\u{BC1C}\u{D300}");
    let cases: &[(&str, &str, Option<Fit>)] = &[
        (KIM_MINSU, KIM_MINSU, Some(Start)),
        // The given name alone; a word after `/`.
        (KIM_MINSU, "\u{BBFC}\u{C218}", Some(Start)),
        (&team, "\u{AC1C}\u{BC1C}", Some(Start)),
        (&team, "\u{BBFC}\u{C218}", Some(Start)),
        // The last syllable of a name of two is its given name's: inside, from two on.
        (KIM_MINSU, "\u{C218}", None),
        // Initials: all three, the given name's, and two that came as one compound.
        (KIM_MINSU, "\u{3131}\u{3141}\u{3145}", Some(Initials)),
        (KIM_MINSU, "\u{3141}\u{3145}", Some(Initials)),
        ("\u{AC15}\u{C18C}", "\u{3133}", Some(Initials)),
        (KIM_MINSU, "\u{3131}\u{3145}", None),
        // Unfinished: a lone consonant, no final consonant yet, one the next syllable takes.
        (KIM_MINSU, "\u{3131}", Some(Start)),
        (KIM_MINSU, "\u{AE30}", Some(Start)),
        (KIM_MINSU, "\u{AE40}\u{3141}", Some(Start)),
        (KIM_MINSU, "\u{AE40}\u{BBF8}", Some(Start)),
        (KIM_MINA, "\u{AE40}\u{BBFC}", Some(Start)),
        (KIM_MINA, "\u{AE40}\u{BBF8}", Some(Start)),
        // DALG before GA: a compound final gives its second half (DAL-GA); a double one goes whole.
        ("\u{B2EC}\u{AC00}", "\u{B2ED}", Some(Start)),
        ("\u{AC00}\u{AE4C}", "\u{AC02}", Some(Start)),
        // Not another vowel, another final consonant, or an earlier syllable unfinished.
        (KIM_MINSU, "\u{AE40}\u{BB34}", None),
        (KIM_MINSU, "\u{AE40}\u{BC0D}", None),
        (KIM_MINSU, "\u{AE40}\u{BBF8}\u{C218}", None),
        ("\u{B0A8}\u{AD81}\u{BBFC}\u{C218}", "\u{BBFC}\u{C218}", Some(Inside)),
    ];
    for (name, query, want) in cases {
        assert_eq!(find(name, query), *want, "{} by {}", name.escape_unicode(), query.escape_unicode());
    }
    // Decomposed jamo, as some systems hand names over, are the same name.
    let decomposed = "\u{1100}\u{1175}\u{11B7}\u{1106}\u{1175}\u{11AB}\u{1109}\u{116E}";
    assert_eq!(find(decomposed, KIM_MINSU), Some(Start));
    assert_eq!(find(KIM_MINSU, decomposed), Some(Start));
}
