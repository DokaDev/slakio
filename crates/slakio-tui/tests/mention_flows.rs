//! Picking whom to mention, over a scripted backend: a typed `@` lists the people slakio knows,
//! what is typed after it searches, and the one picked goes out as Slack's mention of their id,
//! once, whatever is typed besides. A name only typed mentions no one, and an `Enter` meant for
//! the list never sends.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/mentions.rs"]
mod mentions;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use demo::KEY;
use mentions::{
    composer, enter, id_of, idle, names, on, person, picked, press, read_after, said, typed, with_people,
    with_snapshot, writing,
};
use posting::{answer_post, ch, key, posts, push_live, refused, sent_texts, slack_message};
use ratatui::crossterm::event::{Event as Term, KeyCode, KeyModifiers, MouseButton, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::{FailKind, Snapshot, WriteOutcome};
use slakio_core::i18n::Label;
use slakio_core::model::{Conversation, ConversationKind, Org, Ts, User, UserId};
use slakio_core::sanitize::Remote;
use slakio_tui::app::dialog::Question;
use slakio_tui::app::{Mode, PaneKind};
use std::time::Duration;

/// Longer than a held key, or than anything a list that went keeps an `Enter` from.
const LATER: Duration = Duration::from_secs(1);
/// U+C774 I, U+C11C SEO, U+C5F0 YEON: `seoyeon.lee` in the demo.
const LEE_SEOYEON: &str = "\u{C774}\u{C11C}\u{C5F0}";

#[test]
fn at_opens_the_list_after_a_blank_and_never_in_a_word_an_address_or_code() {
    for before in ["", "cc ", "(", "a\n", "\u{D655}\u{C778} ", "`a` ", "/"] {
        let mut s = writing("backend");
        typed(&mut s, before);
        typed(&mut s, "@");
        assert!(!names(&s).is_empty(), "after {before:?}");
        assert_eq!(on(&s), None, "no one is highlighted with nothing typed");
    }
    for before in ["minsu", "a1", "x_", "\u{D655}\u{C778}", "`", "``` ", "`a` and `b "] {
        let mut s = writing("backend");
        typed(&mut s, before);
        typed(&mut s, "@");
        assert!(s.d.app.mention_names().is_none(), "after {before:?}");
        typed(&mut s, "minsu");
        assert!(s.d.app.mention_names().is_none(), "nor as it is typed on");
    }
    // Nor for an `@` typed before, when the cursor comes back to it.
    let mut s = writing("backend");
    typed(&mut s, "@mi");
    press(&mut s, "esc left left right right");
    assert!(s.d.app.mention_names().is_none());
    // Right after someone picked it does.
    typed(&mut s, " @minsu");
    press(&mut s, "tab backspace");
    typed(&mut s, "@");
    assert!(s.d.app.mention_names().is_some());
}

#[test]
fn enter_picks_and_does_not_send_and_the_next_enter_sends_once() {
    let mut s = writing("backend");
    typed(&mut s, "cc @minsu");
    assert_eq!(on(&s).as_deref(), Some("@Minsu Kim"));
    enter(&mut s);
    assert_eq!((composer(&s).as_str(), picked(&s)), ("cc @Minsu Kim ", vec!["@Minsu Kim".to_string()]));
    assert!(posts(&s).is_empty() && s.d.app.mention_names().is_none());
    typed(&mut s, "ok <@U123> @jiho");
    // No one is picked by a name typed, nor by an id.
    press(&mut s, "esc");
    s.d.now += LATER;
    enter(&mut s);
    let want = format!("cc <@{}> ok &lt;@U123&gt; @jiho", id_of(&s, "Minsu Kim"));
    assert_eq!(sent_texts(&s), [want]);
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(posts(&s).len(), 1);
}

#[test]
fn a_held_enter_picks_once_and_never_sends() {
    for first in [225, 310, 500, 650] {
        let mut s = writing("backend");
        typed(&mut s, "@minsu");
        let pressed = s.d.now + KEY;
        s.d.now = pressed;
        s.burst(vec![key(KeyCode::Enter)]);
        for ms in (0..).map(|n| first + 30 * n).take_while(|ms| *ms <= 3000) {
            s.d.now = pressed + Duration::from_millis(ms);
            s.burst(vec![key(KeyCode::Enter)]);
            s.d.screen();
        }
        assert_eq!((composer(&s).as_str(), posts(&s).len()), ("@Minsu Kim ", 0), "first repeat at {first} ms");
        assert!(said(&s, Label::MentionHeld), "{}", s.d.status_line());
        s.d.now += LATER;
        enter(&mut s);
        assert_eq!(posts(&s).len(), 1, "let go and pressed again, it sends");
    }
}

/// A key repeat that starts later than a held key is told by: the same `Enter` picks, then sends.
/// Known, as for every other key (a longer hold would slow everyone's second `Enter`).
#[test]
fn an_enter_whose_repeat_starts_after_a_second_still_sends() {
    let mut s = writing("backend");
    typed(&mut s, "@minsu");
    enter(&mut s);
    s.d.now += Duration::from_millis(1000);
    s.burst(vec![key(KeyCode::Enter)]);
    assert_eq!(posts(&s).len(), 1);
}

#[test]
fn tab_picks_and_enter_right_after_sends() {
    let mut s = writing("backend");
    typed(&mut s, "@minsu");
    press(&mut s, "tab");
    assert_eq!(composer(&s), "@Minsu Kim ");
    enter(&mut s);
    assert_eq!(sent_texts(&s), [format!("<@{}>", id_of(&s, "Minsu Kim"))]);
}

#[test]
fn a_lone_at_highlights_no_one_and_picks_only_whom_an_arrow_chose() {
    let mut s = writing("backend");
    typed(&mut s, "@");
    let first = names(&s);
    enter(&mut s);
    assert!(said(&s, Label::MentionChoose), "{}", s.d.status_line());
    s.d.now += Duration::from_secs(20);
    s.d.app.on_tick(s.d.now);
    press(&mut s, "tab");
    assert!(said(&s, Label::MentionChoose), "Tab too: {}", s.d.status_line());
    assert_eq!((composer(&s).as_str(), posts(&s).len()), ("@", 0));
    assert_eq!(names(&s), first, "the list stays");
    press(&mut s, "down");
    assert_eq!(on(&s), Some(format!("@{}", first[0])));
    press(&mut s, "down down up");
    assert_eq!(on(&s), Some(format!("@{}", first[1])));
    enter(&mut s);
    assert_eq!(picked(&s), [format!("@{}", first[1])]);
}

#[test]
fn letters_inside_a_name_highlight_no_one() {
    // A word meant as text never becomes whoever's name holds it.
    let mut s = with_people(|people| vec![person(people, "U0SALLY", "sally", "Sally Yoo")], "backend");
    typed(&mut s, "thanks @ally");
    assert_eq!((names(&s), on(&s)), (vec!["Sally Yoo".to_string()], None));
    enter(&mut s);
    assert_eq!((composer(&s).as_str(), posts(&s).len()), ("thanks @ally", 0));
    assert_eq!((names(&s), on(&s)), (vec!["Sally Yoo".to_string()], None), "the list stays to choose from");
}

#[test]
fn one_highlighted_by_hand_stays_so_while_they_are_found() {
    let two = |people: &[User]| {
        vec![person(people, "U0MINSUA", "minsu.a", "Minsu Ahn"), person(people, "U0MINSUB", "minsu.b", "Minsu Bae")]
    };
    let mut s = with_people(two, "backend");
    typed(&mut s, "@min");
    while on(&s).as_deref() != Some("@Minsu Bae") {
        press(&mut s, "down");
    }
    typed(&mut s, "su");
    assert_eq!(on(&s).as_deref(), Some("@Minsu Bae"));
    typed(&mut s, " a");
    assert_eq!(on(&s).as_deref(), Some("@Minsu Ahn"), "no longer found: the first one");
}

#[test]
fn esc_keeps_the_text_and_the_list_stays_closed_for_that_at() {
    for close in ["esc", "ctrl+c"] {
        let mut s = writing("backend");
        typed(&mut s, "@minsu");
        press(&mut s, close);
        assert_eq!((composer(&s).as_str(), s.d.app.mode()), ("@minsu", Mode::Insert), "{close}");
        typed(&mut s, "s");
        press(&mut s, "backspace");
        assert!(s.d.app.mention_names().is_none(), "{close}: closed for that @");
        enter(&mut s);
        assert_eq!(sent_texts(&s), ["@minsu"], "{close}: Enter sends at once");
        typed(&mut s, "@");
        assert!(s.d.app.mention_names().is_some(), "the next one opens it");
    }
}

#[test]
fn moving_out_of_the_word_a_new_line_or_a_paste_closes_the_list_for_good() {
    for by in ["left", "right", "home", "end", "ctrl+j"] {
        let mut s = writing("backend");
        typed(&mut s, "@minsu");
        press(&mut s, by);
        press(&mut s, "end");
        assert!(s.d.app.mention_names().is_none(), "{by}");
    }
    let mut s = writing("backend");
    typed(&mut s, "@minsu");
    s.burst(vec![Term::Paste("k".to_string())]);
    assert_eq!((composer(&s).as_str(), s.d.app.mention_names()), ("@minsuk", None));
}

#[test]
fn enter_with_no_one_found_says_so_and_the_next_one_sends_the_text() {
    let mut s = writing("backend");
    typed(&mut s, "cc @nobodyatall");
    assert_eq!(s.d.app.mention_names(), Some(vec![]));
    let screen = s.d.screen();
    assert!(screen.contains("No one found") && screen.contains("only people slakio has seen"), "{screen}");
    press(&mut s, "tab");
    enter(&mut s);
    assert_eq!((composer(&s).as_str(), posts(&s).len()), ("cc @nobodyatall", 0));
    assert!(said(&s, Label::MentionNoOne) && s.d.app.mention_names().is_none(), "{}", s.d.status_line());
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(sent_texts(&s), ["cc @nobodyatall"]);
}

/// The last letter ends the matches (or a surname's typo closes the list) and `Enter` comes as
/// soon as a hand's: nothing half written is sent.
#[test]
fn an_enter_just_after_the_matches_ended_sends_nothing() {
    for text in ["cc @jihoo", "cc @Minsu Kin", "hi @jiho parx"] {
        for after in [0, 60, 150, 300, 650] {
            for drawn in [true, false] {
                let mut s = writing("backend");
                let last = text.chars().last().expect("a letter");
                typed(&mut s, &text[..text.len() - last.len_utf8()]);
                s.d.now += KEY;
                s.burst(vec![ch(last)]);
                if drawn {
                    s.d.screen();
                }
                s.d.now += Duration::from_millis(after);
                s.burst(vec![key(KeyCode::Enter)]);
                assert_eq!((composer(&s).as_str(), posts(&s).len()), (text, 0), "{after} ms, drawn: {drawn}");
                assert!(said(&s, Label::MentionNoOne), "{}", s.d.status_line());
                s.d.now += LATER;
                enter(&mut s);
                assert_eq!(sent_texts(&s), [text]);
            }
        }
        // Read together with the letter, too.
        let mut s = writing("backend");
        let (rest, last) = text.split_at(text.len() - 1);
        typed(&mut s, rest);
        s.d.now += KEY;
        s.burst(vec![ch(last.chars().next().expect("a letter")), key(KeyCode::Enter)]);
        assert_eq!((composer(&s).as_str(), posts(&s).len()), (text, 0));
    }
    // Later than that the text was typed on: `Enter` sends.
    let mut s = writing("backend");
    typed(&mut s, "cc @Minsu Kin thanks for this");
    enter(&mut s);
    assert_eq!(posts(&s).len(), 1);
}

#[test]
fn a_lone_at_and_a_blank_cost_no_enter() {
    for text in ["meet @ 5", "@ ", "a @ b"] {
        let mut s = writing("backend");
        typed(&mut s, text);
        assert!(s.d.app.mention_names().is_none(), "{text:?}");
        enter(&mut s);
        assert_eq!(sent_texts(&s), [text.trim_end()], "{text:?}");
    }
}

#[test]
fn a_typo_put_right_brings_the_list_back_and_enter_picks() {
    let mut s = writing("backend");
    typed(&mut s, "@Minsu Kin");
    assert!(s.d.app.mention_names().is_none(), "no one, and a blank typed: hidden");
    press(&mut s, "backspace");
    assert_eq!(on(&s).as_deref(), Some("@Minsu Kim"));
    typed(&mut s, "m");
    enter(&mut s);
    assert_eq!((picked(&s), posts(&s).len()), (vec!["@Minsu Kim".to_string()], 0));
}

#[test]
fn an_enter_held_on_no_one_found_for_3_s_sends_nothing() {
    for text in ["@nobodyatall", "@Minsu Kin", "@"] {
        for first in [225, 500, 650] {
            let mut s = writing("backend");
            typed(&mut s, text);
            let pressed = s.d.now + KEY;
            for ms in std::iter::once(0).chain((0..).map(|n| first + 30 * n).take_while(|ms| *ms <= 3000)) {
                s.d.now = pressed + Duration::from_millis(ms);
                s.burst(vec![key(KeyCode::Enter)]);
                s.d.screen();
            }
            assert_eq!((composer(&s).as_str(), posts(&s).len()), (text, 0), "{first} ms");
        }
    }
}

/// A click in the composer meanwhile lets no held `Enter` send, after a pick neither.
#[test]
fn an_enter_held_while_the_mouse_clicks_sends_nothing() {
    for (text, after) in [("@nobodyatall", "@nobodyatall"), ("@minsu", "@Minsu Kim ")] {
        let mut s = writing("backend");
        typed(&mut s, text);
        let screen = s.d.screen();
        let y = screen.lines().position(|l| l.contains(&format!("\u{203A} {text}"))).expect("the composer") as u16;
        let pressed = s.d.now + KEY;
        for ms in std::iter::once(0).chain((500..3000).step_by(30)) {
            s.d.now = pressed + Duration::from_millis(ms);
            s.burst(vec![key(KeyCode::Enter)]);
            if ms % 200 == 0 {
                for (k, kind) in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)]
                    .into_iter()
                    .enumerate()
                {
                    s.d.now += Duration::from_millis(10 * (k as u64 + 1));
                    s.d.mouse(kind, 60, y);
                }
            }
            s.d.screen();
        }
        assert!(s.d.app.typing_text(), "the clicks stay in the composer");
        assert_eq!((composer(&s).as_str(), posts(&s).len()), (after, 0), "{text}");
    }
}

#[test]
fn at_here_typed_whole_still_asks_its_question() {
    // Someone whose name holds the word would be found by it.
    let theresa = |people: &[User]| vec![person(people, "U0THERESA", "theresa", "Theresa Go")];
    for text in ["@here", "@channel", "all @EVERYONE", "@here look"] {
        let mut s = with_people(theresa, "backend");
        typed(&mut s, text);
        assert!(s.d.app.mention_names().is_none(), "{text}");
        enter(&mut s);
        assert_eq!(s.d.app.question(), Some(Question::Broadcast), "{text}: at the first Enter");
        s.d.now += LATER;
        enter(&mut s);
        assert!(sent_texts(&s)[0].contains("<!"), "{text}");
    }
    // Typed on, it is a name again.
    let mut s = with_people(|people| vec![person(people, "U0HEREFORD", "h.ford", "Hereford")], "backend");
    typed(&mut s, "@hereford");
    enter(&mut s);
    assert_eq!(picked(&s), ["@Hereford"]);
}

#[test]
fn a_person_named_channel_is_picked_with_their_handle_and_asks_nothing() {
    let mut s = with_people(|people| vec![person(people, "U0CHANNEL", "c.han", "channel")], "backend");
    typed(&mut s, "@c.han");
    enter(&mut s);
    assert_eq!(composer(&s), "@channel (c.han) ");
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!((s.d.app.question(), sent_texts(&s)), (None, vec!["<@U0CHANNEL>".to_string()]));
    // A word of the user's own beside them still asks.
    typed(&mut s, "@c.han");
    press(&mut s, "tab");
    typed(&mut s, "and @channel");
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(s.d.app.question(), Some(Question::Broadcast));
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(sent_texts(&s)[1], "<@U0CHANNEL> and <!channel>");
}

/// Two more of the family name KIM, beside the demo's KIM MIN JI.
fn more_kims(people: &[User]) -> Vec<User> {
    vec![
        person(people, "U0KIMMINSU", "minsu.k", "\u{AE40}\u{BBFC}\u{C218}"),
        person(people, "U0KIMNARI", "nari.k", "\u{AE40}\u{B098}\u{B9AC}"),
    ]
}

/// An input method hands the last syllable over with the `Enter` (in either order), or just
/// before it, so the `Enter` comes before the list shows whom that syllable found: they are
/// picked all the same, once shown a moment, and nothing is sent, however the `Enter` is held.
#[test]
fn an_enter_that_comes_with_the_last_syllable_picks_whom_it_found() {
    // KIM; KIM MIN, KIM NA, I SEO, I EUN; KIM MIN JI, KIM MIN SU, I SEO YEON.
    let words = [
        "\u{AE40}",
        "\u{AE40}\u{BBFC}",
        "\u{AE40}\u{B098}",
        "\u{C774}\u{C11C}",
        "\u{C774}\u{C740}",
        "\u{AE40}\u{BBFC}\u{C9C0}",
        "\u{AE40}\u{BBFC}\u{C218}",
        LEE_SEOYEON,
    ];
    let mut tops: std::collections::HashSet<(usize, bool)> = std::collections::HashSet::new();
    for word in words {
        let last = word.chars().last().expect("a syllable");
        let (before, count) = (&word[..word.len() - last.len_utf8()], word.chars().count());
        // One syllable is on top before it comes only when chosen by hand.
        for by_hand in if count == 1 { vec![false, true] } else { vec![false] } {
            // One read (the syllable first, or the Enter), or the Enter some time after.
            for (gap, enter_first) in [(0, false), (0, true), (5, false), (20, false), (45, false)] {
                let what = format!("{} by hand: {by_hand}, {gap} ms, {enter_first}", word.escape_unicode());
                let mut s = with_people(more_kims, "backend");
                typed(&mut s, "@");
                if by_hand {
                    // Someone the whole word finds, chosen before its last syllable.
                    let mut found = with_people(more_kims, "backend");
                    typed(&mut found, &format!("@{word}"));
                    let one = names(&found).pop().expect("someone");
                    while on(&s) != Some(format!("@{one}")) {
                        press(&mut s, "down");
                    }
                }
                typed(&mut s, before);
                let top = on(&s);
                let enter = key(KeyCode::Enter);
                match (gap, enter_first) {
                    (0, false) => read_after(&mut s, 80, vec![ch(last), enter.clone()]),
                    (0, true) => read_after(&mut s, 80, vec![enter.clone(), ch(last)]),
                    _ => {
                        read_after(&mut s, 80, vec![ch(last)]);
                        read_after(&mut s, gap, vec![enter.clone()]);
                    }
                }
                let after = on(&s);
                // Shown long enough already, whoever was on top is picked at once.
                tops.insert((count, after.as_ref().is_some_and(|after| Some(after) != top.as_ref())));
                idle(&mut s, 60);
                assert_eq!((picked(&s).len(), posts(&s).len()), (1, 0), "{what}: {}", composer(&s));
                assert!(after.is_none() || picked(&s) == [after.expect("highlighted")], "{what}: whoever was shown");
                assert!(s.d.app.mention_names().is_none(), "{what}: the list is gone");
                // Held on, it sends nothing; the words typed next go with the mention.
                for _ in 0..40 {
                    read_after(&mut s, 30, vec![enter.clone()]);
                }
                assert!(posts(&s).is_empty(), "{what}: held on");
                typed(&mut s, "ok");
                press(&mut s, "enter");
                let wire = sent_texts(&s).pop().unwrap_or_else(|| panic!("{what}: the next Enter sends"));
                assert!(wire.starts_with("<@U") && wire.ends_with("> ok"), "{what}: {wire}");
            }
        }
    }
    let all = [1, 2, 3].into_iter().flat_map(|n| [(n, true), (n, false)]).collect();
    assert_eq!(tops, all, "each length, with the one on top changed by the last syllable and not");
}

/// `Tab` comes with a syllable too, and picks the same way.
#[test]
fn a_tab_that_comes_with_the_last_syllable_picks_whom_it_found() {
    let mut s = with_people(more_kims, "backend");
    typed(&mut s, "@");
    let tab = Term::Key(slakio_tui::keymap::parse_keys("tab").unwrap()[0].to_event());
    read_after(&mut s, 80, vec![ch('\u{AE40}'), tab]);
    assert!(picked(&s).is_empty(), "not before they were shown");
    idle(&mut s, 60);
    assert_eq!((picked(&s).len(), posts(&s).len()), (1, 0));
    enter(&mut s);
    assert_eq!(posts(&s).len(), 1, "and Enter sends at once");
}

/// Another key before they were shown long enough: no one is picked, and what is typed on does
/// not go out as if someone was.
#[test]
fn another_key_right_after_a_kept_enter_picks_no_one_and_the_next_send_says_so() {
    for next in ["x", "backspace", "left", "down"] {
        let mut s = with_people(more_kims, "backend");
        typed(&mut s, "cc @\u{AE40}\u{BBFC}");
        read_after(&mut s, 80, vec![ch('\u{C218}'), key(KeyCode::Enter)]);
        let k = slakio_tui::keymap::parse_keys(next).unwrap()[0].to_event();
        read_after(&mut s, 10, vec![Term::Key(k)]);
        idle(&mut s, 200);
        assert!(picked(&s).is_empty(), "{next}");
    }
    // Later than that, whoever was shown is picked before the key acts, whichever comes first.
    let mut s = with_people(more_kims, "backend");
    typed(&mut s, "cc @\u{AE40}\u{BBFC}");
    read_after(&mut s, 80, vec![ch('\u{C218}'), key(KeyCode::Enter)]);
    read_after(&mut s, 45, vec![ch('x')]);
    assert_eq!(composer(&s), "cc @\u{AE40}\u{BBFC}\u{C218} x");
    assert_eq!(picked(&s).len(), 1);
}

/// An `Enter` was meant to pick and did not, and more is typed: however much later, the next one
/// says that no one is mentioned, once, and the one after it sends.
#[test]
fn a_word_an_enter_was_swallowed_for_stops_the_next_send_once() {
    let swallowed = |more: &str| {
        let mut s = with_people(more_kims, "backend");
        typed(&mut s, "cc @\u{AE40}\u{BBFC}");
        read_after(&mut s, 80, vec![ch('\u{C218}'), key(KeyCode::Enter)]);
        read_after(&mut s, 10, vec![ch('x')]);
        typed(&mut s, more);
        s.d.now += Duration::from_secs(5);
        s.d.app.on_tick(s.d.now);
        s
    };
    let mut s = swallowed(" please look");
    let text = composer(&s);
    enter(&mut s);
    assert_eq!((composer(&s), posts(&s).len()), (text.clone(), 0));
    assert!(said(&s, Label::MentionNoOne), "{}", s.d.status_line());
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(sent_texts(&s), [text], "said once");
    // The next message, with a name typed that no Enter was meant for, goes at once.
    typed(&mut s, "@\u{AE40}\u{BBFC}\u{C218}x and more words here");
    enter(&mut s);
    assert_eq!(posts(&s).len(), 2);
    // A click on Send is stopped the same way.
    let mut s = swallowed(" please look");
    let click = |s: &mut Scripted| {
        let b = s.d.app.send_button(s.d.app.focused_pane().unwrap().handle()).expect("a Send button");
        s.d.now += LATER;
        // The pointer comes first: a press alone after a long idle presses nothing.
        let moves = MouseEventKind::Moved;
        for kind in [moves, MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
            s.d.now += Duration::from_millis(80);
            s.d.mouse(kind, b.x + 1, b.y);
        }
        s.pump();
        s.d.screen();
    };
    click(&mut s);
    assert!(posts(&s).is_empty() && said(&s, Label::MentionNoOneClick), "{}", s.d.status_line());
    click(&mut s);
    assert_eq!(posts(&s).len(), 1);
    // Over the list, closing it says so: once too.
    let mut s = writing("backend");
    typed(&mut s, "see you @");
    enter(&mut s);
    click(&mut s);
    assert!(posts(&s).is_empty() && said(&s, Label::MentionNoOneClick), "{}", s.d.status_line());
    click(&mut s);
    assert_eq!(sent_texts(&s), ["see you @"]);
    // Deleted since, or picked after all: nothing to say.
    let mut s = swallowed(" ok");
    press(&mut s, "ctrl+u");
    typed(&mut s, "never mind");
    enter(&mut s);
    assert_eq!(sent_texts(&s), ["never mind"]);
    let mut s = swallowed("");
    press(&mut s, "backspace");
    press(&mut s, "tab");
    typed(&mut s, "thanks");
    enter(&mut s);
    assert!(sent_texts(&s)[0].starts_with("cc <@U0KIMMINSU> thanks"), "{:?}", sent_texts(&s));
}

/// The list ran out of matches as an arrow or `End` was pressed for it: the `Enter` after it was
/// meant for the list too.
#[test]
fn an_arrow_then_enter_after_the_matches_ended_sends_nothing() {
    for text in ["cc @jihoz", "@Minsu Kin", "cc @nobodyatall", "cc @minsu"] {
        for by in ["up", "down", "left", "right", "home", "end"] {
            // With someone found, up and down choose.
            if text == "cc @minsu" && ["up", "down"].contains(&by) {
                continue;
            }
            for gap in [60, 150, 300] {
                let mut s = writing("backend");
                typed(&mut s, text);
                let arrow = Term::Key(slakio_tui::keymap::parse_keys(by).unwrap()[0].to_event());
                read_after(&mut s, gap, vec![arrow]);
                read_after(&mut s, gap, vec![key(KeyCode::Enter)]);
                let what = format!("{text:?}, {by}, {gap} ms");
                assert_eq!((composer(&s).as_str(), posts(&s).len()), (text, 0), "{what}");
                assert!(said(&s, Label::MentionNoOne), "{what}: {}", s.d.status_line());
                s.d.now += LATER;
                enter(&mut s);
                assert_eq!(posts(&s).len(), 1, "{what}: the next one sends");
            }
        }
    }
}

/// Whatever ends a message, `Enter` sends it in the end, done as the status line says.
#[test]
fn no_word_after_an_at_keeps_a_message_from_being_sent() {
    let sally = |people: &[User]| vec![person(people, "U0SALLY", "sally", "Sally Yoo")];
    for (text, says) in [
        ("see you @", vec![Label::MentionChoose, Label::MentionNoOne]),
        ("thanks @ally", vec![Label::MentionChoose, Label::MentionNoOne]),
        ("lunch @noon?", vec![Label::MentionNoOne]),
        ("npm i @types/node", vec![Label::MentionNoOne]),
    ] {
        let mut s = with_people(sally, "backend");
        typed(&mut s, text);
        for label in says {
            enter(&mut s);
            assert!(said(&s, label), "{text:?}, {label:?}: {}", s.d.status_line());
            assert!(posts(&s).is_empty(), "{text:?}");
            s.d.now += LATER;
        }
        enter(&mut s);
        assert_eq!(sent_texts(&s), [text], "{text:?}");
        // `Esc` says that it is text, as the words say: no wait then.
        let mut s = with_people(sally, "backend");
        typed(&mut s, text);
        if s.d.app.mention_names().is_some_and(|n| !n.is_empty()) {
            enter(&mut s);
            press(&mut s, "esc");
            enter(&mut s);
            assert_eq!(sent_texts(&s), [text], "{text:?}, Esc");
        }
    }
}

/// What `Enter` ends in, and how many of its presses that count it takes to send: someone chosen
/// first, no one found, a name that hid the list, letters inside a name only, a pick.
const ENDINGS: [(&str, usize); 5] =
    [("cc @", 3), ("thanks @ally", 3), ("cc @nobodyatall", 2), ("cc @Minsu Kin", 2), ("thanks @minsu", 2)];

fn with_sally() -> Scripted {
    with_people(|people| vec![person(people, "U0SALLY", "sally", "Sally Yoo")], "backend")
}

/// `Enter` pressed `gap` ms after what came before, a frame drawn, the loop woken as it asked.
fn tap(s: &mut Scripted, gap: u64) {
    idle(s, gap);
    read_after(s, 0, vec![key(KeyCode::Enter)]);
}

/// A hand that taps `Enter`, up to four times a second, gets the message out: every second press
/// counts.
#[test]
fn tapping_enter_sends_in_the_end_and_once() {
    for (text, counts) in ENDINGS {
        for gap in [300, 400, 650] {
            let mut s = with_sally();
            typed(&mut s, text);
            let mut sent_at = None;
            for press in 0..12 {
                tap(&mut s, gap);
                if sent_at.is_none() && !posts(&s).is_empty() {
                    sent_at = Some(press);
                }
            }
            assert_eq!(sent_at, Some(2 * (counts - 1)), "{text:?}, every {gap} ms");
            assert_eq!(posts(&s).len(), 1, "{text:?}, every {gap} ms: once");
            assert!(composer(&s).is_empty(), "{text:?}");
        }
    }
}

/// Tapped faster than that it may be a held key: it sends once the hand has paused, as the status
/// line says.
#[test]
fn enter_tapped_faster_than_four_times_a_second_sends_after_a_pause() {
    let mut s = with_sally();
    typed(&mut s, "thanks @minsu");
    (0..12).for_each(|_| tap(&mut s, 200));
    assert_eq!((picked(&s).len(), posts(&s).len()), (1, 0));
    assert!(said(&s, Label::MentionHeld), "{}", s.d.status_line());
    tap(&mut s, 750);
    assert_eq!(posts(&s).len(), 1);
}

/// A key held down has one long gap, before its first repeat, then short ones: it never sends,
/// and once let go, tapping does. One of the short ones may come late, the first of them too.
#[test]
fn a_held_enter_never_reads_as_tapping() {
    for (text, _) in ENDINGS {
        for first in [225, 400, 650] {
            for (repeat, late) in [(15, 0), (30, 0), (90, 0), (180, 0), (15, 100), (30, 100), (90, 100)] {
                let what = format!("{text:?}, first repeat at {first} ms, then every {repeat} ms, {late} ms late");
                let mut s = with_sally();
                typed(&mut s, text);
                tap(&mut s, 80);
                tap(&mut s, first);
                tap(&mut s, repeat + late);
                for n in 0..(1500 / repeat) {
                    // Now and then a slow connection holds a repeat back.
                    tap(&mut s, if n % 8 == 5 { 300 } else { repeat });
                }
                assert!(posts(&s).is_empty(), "{what}");
                (0..6).for_each(|_| tap(&mut s, 300));
                assert_eq!(posts(&s).len(), 1, "{what}: let go and tapped");
            }
        }
    }
}

/// Known: a system that repeats a held key slower than four times a second reads as a hand.
#[test]
fn an_enter_held_where_keys_repeat_every_450_ms_still_sends() {
    let mut s = with_sally();
    typed(&mut s, "thanks @minsu");
    tap(&mut s, 80);
    tap(&mut s, 400);
    assert!(posts(&s).is_empty());
    tap(&mut s, 450);
    assert_eq!(posts(&s).len(), 1);
}

/// The question before a message to everyone keeps its own hold: tapping opens it, and never
/// answers it.
#[test]
fn tapping_enter_never_answers_the_question_before_a_send() {
    for gap in [300, 400, 650] {
        let mut s = writing("backend");
        typed(&mut s, "@here look @minsu");
        (0..16).for_each(|_| tap(&mut s, gap));
        assert_eq!((s.d.app.question(), posts(&s).len()), (Some(Question::Broadcast), 0), "every {gap} ms");
        idle(&mut s, 1000);
        read_after(&mut s, 0, vec![key(KeyCode::Enter)]);
        assert_eq!(posts(&s).len(), 1);
    }
}

/// No one found, said, and written on without a look at it: said once more before it goes. Not
/// when nothing was added, and not a third time.
#[test]
fn a_name_no_one_has_written_on_after_enter_is_said_once_more() {
    // CHOE: no one of that name here.
    for (text, shown) in [("cc @\u{CD5C}\u{BBFC}\u{D638}", true), ("cc @Minsu Kin", false)] {
        let start = || {
            let mut s = writing("backend");
            typed(&mut s, text);
            assert_eq!(s.d.app.mention_names().is_some(), shown);
            enter(&mut s);
            assert!(said(&s, Label::MentionNoOne) && posts(&s).is_empty());
            s
        };
        let mut s = start();
        typed(&mut s, " \u{D655}\u{C778} please");
        s.d.now += Duration::from_secs(5);
        s.d.app.on_tick(s.d.now);
        enter(&mut s);
        assert!(said(&s, Label::MentionNoOne) && posts(&s).is_empty(), "{text:?}: {}", s.d.status_line());
        s.d.now += LATER;
        enter(&mut s);
        assert_eq!(sent_texts(&s), [format!("{text} \u{D655}\u{C778} please")]);
        // More added after that: not said again.
        let mut s = start();
        typed(&mut s, " a");
        enter(&mut s);
        typed(&mut s, "b");
        enter(&mut s);
        assert_eq!(sent_texts(&s), [format!("{text} ab")]);
        // Nothing added (a letter typed and taken back is nothing): the next one sends.
        let mut s = start();
        typed(&mut s, "x");
        press(&mut s, "backspace");
        enter(&mut s);
        assert_eq!(sent_texts(&s), [text]);
    }
}

/// A pick says whom it mentions and what takes them out, as it is from where the cursor is; then
/// only whom, and nothing once they are gone.
#[test]
fn a_pick_says_whom_it_mentions_and_how_to_take_them_out() {
    let picked = |by: &str| {
        let mut s = writing("backend");
        typed(&mut s, "cc @minsu");
        press(&mut s, by);
        s
    };
    let line = |s: &Scripted| s.d.status_line();
    for by in ["enter", "tab"] {
        let mut s = picked(by);
        assert!(line(&s).contains("Mentioning Minsu Kim \u{B7} Backspace twice to remove"), "{by}: {}", line(&s));
        press(&mut s, "backspace");
        assert!(line(&s).contains("Mentioning Minsu Kim \u{B7} Backspace to remove"), "{by}: {}", line(&s));
        press(&mut s, "backspace");
        assert_eq!(composer(&s), "cc ", "as it said");
        assert!(!line(&s).contains("Mentioning"), "{by}: {}", line(&s));
    }
    // Written on: only whom.
    let mut s = picked("tab");
    typed(&mut s, "ok");
    assert!(line(&s).contains("Mentioning Minsu Kim") && !line(&s).contains("Backspace"), "{}", line(&s));
    // Sent, or another conversation: nothing.
    enter(&mut s);
    assert!(posts(&s).len() == 1 && !line(&s).contains("Mentioning"), "{}", line(&s));
    let mut s = picked("tab");
    s.writing("deploys");
    assert!(!line(&s).contains("Mentioning"), "{}", line(&s));
    // A name someone else has too, with the handle; one that came with its last syllable too.
    let mut s = with_people(more_kims, "backend");
    typed(&mut s, "@");
    read_after(&mut s, 80, vec![ch('\u{AE40}'), key(KeyCode::Enter)]);
    idle(&mut s, 60);
    let name = composer(&s).trim_start_matches('@').trim_end().to_string();
    assert!(!name.is_empty() && line(&s).contains(&format!("Mentioning {name} \u{B7}")), "{}", line(&s));
    let twin = |people: &[User]| vec![person(people, "U0MINSUX", "minsu.x", "Minsu Kim")];
    let mut s = with_people(twin, "backend");
    typed(&mut s, "@minsu.x");
    press(&mut s, "tab");
    assert!(line(&s).contains("Mentioning Minsu Kim (minsu.x) \u{B7} Backspace twice"), "{}", line(&s));
    // Short of room it says who, handle and all, rather than how; a name too long is cut.
    let two = |people: &[User]| {
        let long = "Zq Minsu Kim of the Product Development Team and More";
        vec![person(people, "U0MINSUX", "minsu.x", "Minsu Kim"), person(people, "U0LONG", "zq", long)]
    };
    for (query, name) in [("@minsu.x", "Mentioning Minsu Kim (minsu.x) "), ("@zq", "Mentioning Zq Minsu Kim of the ")] {
        let mut s = with_people(two, "backend");
        s.d.app.resize(80, 24);
        typed(&mut s, query);
        press(&mut s, "tab");
        assert!(line(&s).contains(name) && !line(&s).contains("Backspace"), "{}", line(&s));
    }
    // In Korean, whole at 80 columns.
    let mut s = picked("tab");
    s.d.app.i18n = slakio_core::i18n::I18n::new(slakio_core::i18n::Lang::Ko);
    s.d.app.resize(80, 24);
    assert!(line(&s).contains("Minsu Kim \u{BA58}\u{C158} \u{B7} Backspace"), "{}", line(&s));
    let words = s.d.app.i18n.msg(&slakio_core::i18n::Msg::MentionPicked { name: "Minsu Kim".to_string() });
    assert!(line(&s).contains(&words.to_string()), "{}", line(&s));
}

/// A letter whose accent, or a syllable whose last jamo, is typed apart after a blank finds whom
/// the whole one does.
#[test]
fn a_letter_typed_in_parts_after_a_blank_finds_the_same_people() {
    // GANG as jamo; the name in syllables.
    let two = |people: &[User]| {
        vec![person(people, "U0ELAN", "z.elan", "Zkim \u{E9}lan"), person(people, "U0GANG", "z.gang", "Zkim \u{AC15}")]
    };
    for (query, who) in [("@zkim e\u{301}", "Zkim \u{E9}lan"), ("@zkim \u{1100}\u{1161}\u{11BC}", "Zkim \u{AC15}")] {
        let mut s = with_people(two, "backend");
        typed(&mut s, query);
        assert_eq!(names(&s), [who], "{}", query.escape_unicode());
    }
}

/// While nothing may be sent, the words do not promise that `Enter` sends.
#[test]
fn with_sending_off_no_one_found_does_not_say_that_enter_sends() {
    let mut s = writing("backend");
    s.d.app.prefs.config.messages = "off".to_string();
    typed(&mut s, "cc @nobodyatall");
    enter(&mut s);
    assert!(said(&s, Label::MentionNoOneOff) && !said(&s, Label::MentionNoOne), "{}", s.d.status_line());
}

/// Hidden, or past the most characters that search, the list looks through no one however long
/// the text gets.
#[test]
fn a_hidden_list_searches_no_more() {
    let mut s = writing("backend");
    typed(&mut s, "@minsu k");
    let before = s.d.app.mention_searches();
    assert_eq!(before, 7, "once a letter while it finds someone");
    typed(&mut s, "x and then a long line of text that goes on for a while after the name");
    assert_eq!(s.d.app.mention_searches(), before + 1, "the letter that ended the matches");
    let mut s = writing("backend");
    typed(&mut s, &format!("@{}", "z".repeat(80)));
    assert_eq!(s.d.app.mention_searches(), 40);
    // Back in reach, it finds them again.
    let mut s = writing("backend");
    typed(&mut s, "@minsu kx and");
    press(&mut s, "backspace backspace backspace backspace backspace");
    assert_eq!(on(&s).as_deref(), Some("@Minsu Kim"));
}

/// The blank put after someone picked is the one typed next.
#[test]
fn a_blank_typed_right_after_a_pick_makes_no_second_one() {
    for by in ["tab", "enter"] {
        let mut s = writing("backend");
        typed(&mut s, "@minsu");
        press(&mut s, by);
        typed(&mut s, " lgtm  ok");
        assert_eq!(composer(&s), "@Minsu Kim lgtm  ok", "{by}: only the first");
    }
    // Not after another key, nor in another conversation.
    let mut s = writing("backend");
    typed(&mut s, "@minsu");
    press(&mut s, "tab left right");
    typed(&mut s, " x");
    assert_eq!(composer(&s), "@Minsu Kim  x");
    let mut s = writing("backend");
    typed(&mut s, "@minsu");
    press(&mut s, "tab");
    s.writing("deploys");
    typed(&mut s, " x");
    assert_eq!(composer(&s), " x");
}

#[test]
fn a_korean_name_is_found_by_its_given_name_and_its_initials() {
    // SEO, YEON; then IEUNG, SIOS, IEUNG.
    for query in ["\u{C11C}\u{C5F0}", "\u{3147}\u{3145}\u{3147}"] {
        let mut s = writing("backend");
        typed(&mut s, &format!("@{query}"));
        enter(&mut s);
        assert_eq!(picked(&s), [format!("@{LEE_SEOYEON}")], "{}", query.escape_unicode());
        // A particle goes right against the name.
        press(&mut s, "backspace");
        typed(&mut s, "\u{B2D8}");
        s.d.now += LATER;
        enter(&mut s);
        assert_eq!(sent_texts(&s), [format!("<@{}>\u{B2D8}", id_of(&s, LEE_SEOYEON))]);
    }
}

#[test]
fn a_live_message_moves_no_row_while_the_list_is_open() {
    let mut s = writing("backend");
    typed(&mut s, "@");
    let before = names(&s);
    let (at, last) = (posting::here(&s), before.last().expect("people").clone());
    let who = UserId::new(id_of(&s, &last));
    push_live(&mut s, &at, slack_message(Ts(4_000_000_000_000_000), &who, "me!", None));
    assert_eq!(names(&s), before);
    press(&mut s, "backspace");
    typed(&mut s, "@");
    assert_eq!(names(&s)[0], last, "the next one starts with who spoke last");
}

#[test]
fn who_spoke_last_here_comes_first_then_dms_then_others_then_apps() {
    let more = |s: &mut Snapshot| {
        let people = s.users.clone();
        let who = |id: &str, name: &str| person(&people, id, &name.to_lowercase().replace(' ', "."), name);
        s.users.extend([
            who("U0ZA", "Zq Alone"),
            who("U0ZB", "Zq Before"),
            who("U0ZD", "Zq Dm"),
            who("U0ZE", "Zq Earlier Dm"),
            who("U0ZL", "Zq Last"),
            User { bot: true, ..who("U0ZP", "Zq App") },
        ]);
        // Two DMs, the later one second in the list; one of them closed.
        let dm = |c: &Conversation| matches!(c.kind, ConversationKind::Dm { .. }) && c.workspace == people[0].workspace;
        let like = s.conversations.iter().find(|c| dm(c)).expect("a DM").clone();
        for (id, user, at, closed) in [("D0ZE", "U0ZE", 5, false), ("D0ZD", "U0ZD", 9, true)] {
            let kind = ConversationKind::Dm { user: UserId::new(user) };
            let id = slakio_core::model::ConversationId::new(id);
            s.conversations.push(Conversation { id, kind, latest: Some(Ts(at)), closed, ..like.clone() });
        }
    };
    let mut s = with_snapshot(more, "backend");
    let at = posting::here(&s);
    for (k, id) in ["U0ZL", "U0ZB", "U0ZL", "U0ZP"].into_iter().enumerate() {
        let ts = Ts(posting::newest_ts(&s).0 + 1_000_000 * (k as u64 + 1));
        push_live(&mut s, &at, slack_message(ts, &UserId::new(id), "hi", None));
    }
    typed(&mut s, "@zq");
    assert_eq!(names(&s), ["Zq Last", "Zq Before", "Zq Dm", "Zq Earlier Dm", "Zq Alone", "Zq App"]);
    // A name that begins so before one that only holds it, whoever wrote last.
    press(&mut s, "backspace backspace");
    typed(&mut s, "la");
    let found = names(&s);
    let place = |name: &str| found.iter().position(|n| n == name).unwrap_or_else(|| panic!("{name} in {found:?}"));
    assert_eq!(place("Zq Last"), 0);
}

#[test]
fn edit_and_send_again_keep_who_is_mentioned_and_copy_gives_the_words() {
    let gone = || refused(FailKind::Api { code: "not_in_channel".to_string() });
    let mut s = writing("backend");
    typed(&mut s, "@minsu");
    press(&mut s, "tab");
    typed(&mut s, "look");
    enter(&mut s);
    let want = format!("<@{}> look", id_of(&s, "Minsu Kim"));
    answer_post(&mut s, gone(), None);
    press(&mut s, "esc G j j");
    s.d.now += LATER;
    press(&mut s, "m s");
    assert_eq!(sent_texts(&s), [want.clone(), want.clone()], "sent again as it was");
    answer_post(&mut s, gone(), None);
    s.d.app.take_effects();
    s.d.now += LATER;
    press(&mut s, "m y");
    let copied: Vec<String> = (s.d.app.take_effects().into_iter())
        .filter_map(|e| match e {
            slakio_tui::app::Effect::Copy(text) => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(copied, ["@Minsu Kim look"]);
    s.d.now += LATER;
    press(&mut s, "m i");
    assert_eq!((composer(&s).as_str(), picked(&s)), ("@Minsu Kim look", vec!["@Minsu Kim".to_string()]));
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(sent_texts(&s).last(), Some(&want), "and still theirs once edited");
    // The words copied, pasted back, are text.
    s.burst(vec![Term::Paste(copied[0].clone())]);
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(sent_texts(&s).last().map(String::as_str), Some("@Minsu Kim look"));
}

/// What a question asked about is what goes: not the same words with someone else in them.
#[test]
fn a_text_taken_back_asks_again_only_with_the_same_people() {
    let mut s = writing("backend");
    typed(&mut s, "@minsu");
    press(&mut s, "tab");
    typed(&mut s, "look");
    enter(&mut s);
    answer_post(&mut s, posting::unknown(), None);
    press(&mut s, "esc G j j");
    s.d.now += LATER;
    press(&mut s, "m i");
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(s.d.app.question(), Some(Question::SendAgain), "it may be in Slack already");
    press(&mut s, "esc");
    // The same words, no one picked in them.
    press(&mut s, "ctrl+u");
    s.burst(vec![Term::Paste("@Minsu Kim look".to_string())]);
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!((s.d.app.question(), sent_texts(&s).len()), (None, 2), "another message");
}

#[test]
fn the_list_goes_with_its_pane_its_conversation_or_a_popup() {
    let mut s = writing("backend");
    typed(&mut s, "@minsu");
    press(&mut s, "ctrl+p");
    press(&mut s, "ctrl+p");
    assert!(s.d.app.mention_names().is_none(), "a popup over it");
    enter(&mut s);
    assert_eq!((picked(&s).len(), posts(&s).len()), (0, 1), "Enter is the composer's again");
    // The pane goes on to another conversation.
    let mut s = writing("backend");
    typed(&mut s, "@minsu");
    s.writing("deploys");
    assert!(s.d.app.mention_names().is_none());
    typed(&mut s, "x");
    assert_eq!(composer(&s), "x");
    // The screen gets too small to draw it.
    let mut s = writing("backend");
    typed(&mut s, "@minsu");
    s.d.app.handle_event(Term::Resize(40, 8), s.d.now);
    s.d.app.handle_event(Term::Resize(120, 40), s.d.now);
    assert!(s.d.app.mention_names().is_none());
}

#[test]
fn the_hints_say_pick_while_a_match_shows() {
    let mut s = writing("backend");
    assert!(s.d.status_line().contains("send"));
    typed(&mut s, "@");
    let line = s.d.status_line();
    assert!(line.contains("\u{2191}/\u{2193} choose") && !line.contains("send"), "{line}");
    typed(&mut s, "min");
    let line = s.d.status_line();
    assert!(line.contains("Enter pick \u{B7} Esc keep text") && !line.contains("send"), "{line}");
    typed(&mut s, "zzz");
    let line = s.d.status_line();
    assert!(line.contains("Enter keep text \u{B7} Esc stop typing"), "{line}");
    press(&mut s, "backspace backspace backspace");
    enter(&mut s);
    s.d.now += Duration::from_secs(20);
    s.d.app.on_tick(s.d.now);
    assert!(s.d.status_line().contains("send"), "{}", s.d.status_line());
    // With no one found, Esc stops typing as ever.
    typed(&mut s, "@nobodyatall");
    press(&mut s, "esc");
    assert_eq!(s.d.app.mode(), Mode::Normal);
}

#[test]
fn outsiders_are_marked_in_a_dm_and_never_in_a_channel() {
    let mut s = writing("Minsu Kim");
    typed(&mut s, "@");
    assert_eq!(names(&s)[0], "Minsu Kim", "who the DM is with comes first");
    let screen = s.d.screen();
    let row = |name: &str| screen.lines().find(|l| l.contains(name) && l.contains("not in DM")).map(str::to_string);
    assert!(row("@minsu.kim").is_none() && screen.matches("not in DM").count() == names(&s).len() - 1, "{screen}");
    assert!(!screen.contains("only people slakio has seen"), "everyone in a DM is known: {screen}");
    let mut s = writing("backend");
    typed(&mut s, "@");
    let screen = s.d.screen();
    assert!(!screen.contains("not in DM"), "{screen}");
    assert!(screen.contains("only people slakio has seen"), "said with people listed too: {screen}");
}

#[test]
fn a_mention_in_a_thread_reply_goes_with_the_reply() {
    let mut s = Scripted::posting();
    s.writing("long-threads");
    s.keys("esc g g enter");
    s.answer_reads();
    s.keys("i");
    assert_eq!(s.d.focused_kind(), Some(PaneKind::Thread));
    typed(&mut s, "@");
    let writers: Vec<UserId> =
        s.d.app.focused_pane().expect("the thread").messages().iter().map(|m| m.user.clone()).collect();
    let me = posting::me(&s, &posting::here(&s));
    let first = id_of(&s, &names(&s)[0]);
    let last = writers.iter().rev().find(|u| **u != me).expect("someone wrote");
    assert_eq!(first, last.as_str(), "who wrote last in the thread comes first");
    press(&mut s, "down tab");
    typed(&mut s, "here");
    enter(&mut s);
    assert_eq!(sent_texts(&s), [format!("<@{first}> here")]);
}

#[test]
fn a_mention_reads_as_one_in_the_composer_on_its_way_and_in_place() {
    let mut s = writing("backend");
    typed(&mut s, "@minsu");
    press(&mut s, "tab");
    typed(&mut s, "x @minsu");
    press(&mut s, "esc");
    let style = |s: &Scripted, words: &str, from_bottom: usize| {
        let screen = s.d.screen();
        let rows: Vec<usize> = screen.lines().enumerate().filter(|(_, l)| l.contains(words)).map(|(y, _)| y).collect();
        let y = rows[rows.len() - 1 - from_bottom];
        let line = screen.lines().nth(y).expect("the row");
        let x = slakio_tui::text::width(line.split(words).next().expect("before it"));
        let buffer = s.d.buffer();
        let cell = &buffer[(x as u16, y as u16)];
        (cell.fg, cell.modifier)
    };
    let picked = style(&s, "@Minsu Kim x", 0);
    assert_ne!(picked, style(&s, "@minsu ", 0), "told apart from an @name typed");
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(style(&s, "@Minsu Kim x", 0), picked, "on its way");
    let ts = Ts(posting::newest_ts(&s).0 + 60_000_000);
    answer_post(&mut s, WriteOutcome::Applied, Some(ts));
    let (at, client, me) = (posting::here(&s), posting::last_client(&s), posting::me(&s, &posting::here(&s)));
    let wire = sent_texts(&s)[0].clone();
    push_live(&mut s, &at, slack_message(ts, &me, &wire, Some(client)));
    assert!(s.d.app.echoes(&at).is_empty(), "in place");
    assert_eq!(style(&s, "@Minsu Kim x", 0), picked, "in place");
}

#[test]
fn only_people_a_message_can_mention_are_listed_and_marks_say_what_they_are() {
    let several = |people: &[User]| {
        vec![
            User { deactivated: Some(true), ..person(people, "U0GONE", "zq.gone", "Zq Gone") },
            person(people, "USLACKBOT", "zq.slackbot", "Zq Slackbot"),
            person(people, "B0BOT", "zq.bot", "Zq Bot"),
            person(people, "U0NONAME", "zq.blank", " \u{200B}\u{3164} "),
            User { bot: true, ..person(people, "U0APP", "zq.app", "Zq App") },
            User { org: Org::External(Remote::new("T9")), ..person(people, "W0EXT", "zq.ext", "Zq Ext") },
            User { real_name: Some(Remote::new("Quentin Zed")), ..person(people, "U0REAL", "zq.real", "Zq Real") },
            User { deactivated: Some(false), ..person(people, "U0STAYS", "zq.stays", "Zq Stays") },
        ]
    };
    let mut s = with_people(several, "backend");
    typed(&mut s, "@zq");
    assert_eq!(names(&s), ["Zq Ext", "Zq Real", "Zq Stays", "Zq App"], "apps after people");
    let screen = s.d.screen();
    let row = |name: &str| screen.lines().find(|l| l.contains(name)).unwrap_or_else(|| panic!("{screen}")).to_string();
    assert!(row("Zq Ext").contains("@zq.ext  ext") && row("Zq App").contains("@zq.app  app"), "{screen}");
    assert!(row("Zq Real").contains("Zq Real  Quentin Zed"), "{screen}");
    // By the real name too; the user is not offered to themself.
    press(&mut s, "backspace backspace");
    typed(&mut s, "zed");
    assert_eq!(names(&s), ["Zq Real"]);
    press(&mut s, "backspace backspace backspace");
    typed(&mut s, "me");
    assert!(!names(&s).contains(&"Me".to_string()));
}

#[test]
fn two_people_of_one_name_are_picked_with_their_handles() {
    // The second one's name in decomposed form, and in capitals.
    let twins = |people: &[User]| {
        vec![
            person(people, "U0TWINA", "minseo.a", "\u{BBFC}\u{C11C}"),
            person(people, "U0TWINB", "minseo.b", "\u{1106}\u{1175}\u{11AB}\u{1109}\u{1165}"),
            person(people, "U0MINSUX", "minsu.x", "MINSU KIM"),
        ]
    };
    let mut s = with_people(twins, "backend");
    for (query, words) in [
        ("minseo.a", "@\u{BBFC}\u{C11C} (minseo.a)"),
        ("minseo.b", "(minseo.b)"),
        ("minsu.kim", "@Minsu Kim (minsu.kim)"),
        ("minsu.x", "@MINSU KIM (minsu.x)"),
    ] {
        typed(&mut s, &format!("@{query}"));
        let shown = on(&s).expect("highlighted");
        assert!(shown.contains(words), "{shown}");
        press(&mut s, "tab");
        s.d.now += LATER;
        enter(&mut s);
    }
    let want: Vec<String> =
        ["U0TWINA", "U0TWINB", &id_of(&s, "Minsu Kim"), "U0MINSUX"].iter().map(|id| format!("<@{id}>")).collect();
    assert_eq!(sent_texts(&s), want);
}

#[test]
fn a_hostile_name_draws_nothing_harmful_and_sends_only_the_id() {
    let mut s = writing("backend");
    typed(&mut s, "@mallory");
    demo::assert_harmless(&s.d.screen());
    enter(&mut s);
    demo::assert_harmless(&s.d.screen());
    s.d.now += LATER;
    enter(&mut s);
    let wire = sent_texts(&s).pop().expect("sent");
    assert!(wire.starts_with("<@U") && wire.ends_with("666>"), "{wire}");
    // A name that begins with a combining mark does not join the `@`.
    let mut s = with_people(|people| vec![person(people, "U0MARK", "zmark", "\u{301}\u{301}Zoe")], "backend");
    typed(&mut s, "@zmark");
    enter(&mut s);
    assert_eq!(picked(&s), ["@Zoe"]);
}

/// The narrowest box and a name far wider than it: the handle that tells who it is stays whole.
#[test]
fn the_handle_is_never_cut_in_a_narrow_box() {
    let long = |people: &[User]| {
        let team = "Zq Minsu Kim of the Product Development Team and Everything Beyond";
        vec![
            person(people, "U0LONGA", "zq.minsu.kim", team),
            person(people, "U0LONGB", "zq.minsu.kim2", team),
            person(people, "U0LONGC", "zq.abcdefghijklmnopqr", "Zq"),
        ]
    };
    for (w, h) in [(50, 14), (80, 24), (120, 40)] {
        let mut s = with_people(long, "backend");
        s.d.app.resize(w, h);
        typed(&mut s, "@zq");
        let screen = s.d.screen();
        for handle in ["@zq.minsu.kim ", "@zq.minsu.kim2", "@zq.abcdefghijklmnopqr"] {
            assert!(screen.contains(handle), "{w}x{h}: {handle} in\n{screen}");
        }
        assert!(screen.contains("only people slakio has seen"), "{w}x{h}:\n{screen}");
        let rect = s.d.app.mention_rect().expect("the list");
        assert!(rect.right() <= w && rect.width >= 30, "{rect:?}");
        assert!(screen.lines().any(|l| l.contains("Tab pick")), "{w}x{h}:\n{screen}");
    }
}

/// On the lowest screen a composer of four lines leaves a row for the list, but not for who is
/// found and that only people seen are listed: it does not open, and `Enter` sends the text.
#[test]
fn a_list_that_has_no_room_does_not_open() {
    for (lines, opens) in [(0, true), (2, true), (3, false)] {
        let mut s = writing("backend");
        s.d.app.resize(50, 10);
        for _ in 0..lines {
            typed(&mut s, "x");
            press(&mut s, "ctrl+j");
        }
        typed(&mut s, "@minsu");
        assert_eq!(s.d.app.mention_names().is_some(), opens, "{lines} lines above:\n{}", s.d.screen());
        let shown = s.d.screen().contains("only people slakio has seen");
        assert_eq!(shown, opens, "{lines} lines above: never without that line");
        s.d.now += LATER;
        enter(&mut s);
        let text = format!("{}@minsu", "x\n".repeat(lines));
        match opens {
            true => assert_eq!((picked(&s).len(), posts(&s).len()), (1, 0)),
            false => assert_eq!(sent_texts(&s), [text], "plain text, as if there were no list"),
        }
    }
}

/// In a DM the marks take more of a row: two people of one name are told apart all the same, in
/// the smallest box, and the name is there too.
#[test]
fn the_handles_of_two_people_of_one_name_are_whole_in_a_narrow_dm() {
    let twins = |people: &[User]| {
        let twin = |id: &str, handle: &str| User {
            org: Org::External(Remote::new("T9")),
            ..person(people, id, handle, "Zq Kim")
        };
        vec![twin("U0ZQA", "zq.minsu.kim.the.1st"), twin("U0ZQB", "zq.minsu.kim.the.2nd")]
    };
    for (w, h) in [(50, 14), (60, 20), (80, 24)] {
        let mut s = with_people(twins, "Minsu Kim");
        s.d.app.resize(w, h);
        typed(&mut s, "@zq");
        let screen = s.d.screen();
        for handle in ["@zq.minsu.kim.the.1st", "@zq.minsu.kim.the.2nd"] {
            let row =
                screen.lines().find(|l| l.contains(handle)).unwrap_or_else(|| panic!("{w}x{h}: {handle}\n{screen}"));
            assert!(row.contains("Zq Kim") && row.contains("  ext"), "{w}x{h}: {row}");
        }
    }
}

/// Where one long row leaves no column for the handles, all of them end at the right.
#[test]
fn the_handles_stand_in_one_column_or_all_at_the_right() {
    let long = "Zq Minsu Kim of the Product Development Team and More";
    for (name, column) in [("Zq Bae", true), (long, false)] {
        let people = |people: &[User]| {
            vec![person(people, "U0ZQA", "zq.a", name), person(people, "U0ZQB", "zq.longer", "Zq Bae")]
        };
        let mut s = with_people(people, "backend");
        typed(&mut s, "@zq");
        let screen = s.d.screen();
        let place = |handle: &str| {
            let line = screen.lines().find(|l| l.contains(handle)).unwrap_or_else(|| panic!("{screen}"));
            let from = slakio_tui::text::width(line.split(handle).next().expect("before it"));
            if column { from } else { from + handle.len() }
        };
        assert_eq!(place("@zq.a"), place("@zq.longer"), "{screen}");
    }
}

/// What the status line says of an `Enter` the list took is whole at 80 columns, in both
/// languages.
#[test]
fn what_an_enter_the_list_took_says_fits_at_80_columns() {
    use slakio_core::i18n::{I18n, Lang};
    for lang in [Lang::En, Lang::Ko] {
        for (text, presses, label) in [
            ("cc @nobodyatall", 1, Label::MentionNoOne),
            ("cc @nobodyatall", 2, Label::MentionNoOneHeld),
            ("cc @", 1, Label::MentionChoose),
        ] {
            let mut s = writing("backend");
            s.d.app.i18n = I18n::new(lang);
            s.d.app.resize(80, 24);
            typed(&mut s, text);
            for _ in 0..presses {
                enter(&mut s);
            }
            assert!(said(&s, label), "{lang:?} {label:?}: {}", s.d.status_line());
            assert!(posts(&s).is_empty());
        }
        let mut s = writing("backend");
        s.d.app.i18n = I18n::new(lang);
        s.d.app.resize(80, 24);
        for (text, label) in
            [("@", Label::MentionKeysChoose), ("mi", Label::MentionKeysTabShort), ("zz", Label::MentionKeysNone)]
        {
            typed(&mut s, text);
            let keys = s.d.app.i18n.label(label).to_string();
            assert!(s.d.screen().contains(&keys), "{lang:?}: {keys} in\n{}", s.d.screen());
        }
    }
}

/// On a narrower screen they say at least what to do.
#[test]
fn what_an_enter_the_list_took_says_what_to_do_at_50_columns() {
    use slakio_core::i18n::{I18n, Lang};
    for (w, lang) in [(60, Lang::En), (60, Lang::Ko), (50, Lang::En), (50, Lang::Ko)] {
        for (text, presses, label) in [
            ("cc @nobodyatall", 1, Label::MentionWaitShort),
            ("cc @nobodyatall", 2, Label::MentionWaitShort),
            ("cc @", 1, Label::MentionChooseShort),
        ] {
            let mut s = writing("backend");
            s.d.app.i18n = I18n::new(lang);
            s.d.app.resize(w, 14);
            typed(&mut s, text);
            for _ in 0..presses {
                enter(&mut s);
            }
            assert!(said(&s, label), "{w} {lang:?} {label:?}: {}", s.d.status_line());
        }
    }
}

/// `Ctrl`, `Alt` and a chord's keys never pick: only a plain `Enter` or `Tab`.
#[test]
fn a_modified_key_never_picks() {
    for (code, mods) in [
        (KeyCode::Enter, KeyModifiers::CONTROL),
        (KeyCode::Enter, KeyModifiers::ALT),
        (KeyCode::Tab, KeyModifiers::ALT),
        (KeyCode::BackTab, KeyModifiers::SHIFT),
    ] {
        let mut s = writing("backend");
        typed(&mut s, "@minsu");
        s.d.now += KEY;
        s.burst(vec![Term::Key(ratatui::crossterm::event::KeyEvent::new(code, mods))]);
        assert!(picked(&s).is_empty() && posts(&s).is_empty(), "{mods:?} {code:?}");
    }
}
