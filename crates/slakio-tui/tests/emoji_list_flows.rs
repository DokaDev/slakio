//! Writing an emoji in a message: the list that `:` opens over a composer, what opens it and what
//! never does, what it finds in English, Korean and the workspace's own names and in what order,
//! picking by key and by click, the closing `:`, and how the emoji looks in the composer, in the
//! message on its way and in the one sent. Ordinary text with a colon needs no key more.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/mentions.rs"]
mod mentions;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;
#[path = "support/terminal.rs"]
mod terminal;

use mentions::{composer, enter, idle, person, picked, press, read_after, said, typed, with_people, writing};
use posting::{answer_post, ch, key, posts, sent_texts};
use ratatui::crossterm::event::{Event as Term, KeyCode, MouseButton, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::{Command, Event, WriteOutcome};
use slakio_core::i18n::Label;
use slakio_core::images::emoji::Custom;
use std::time::Duration;
use terminal::{drawn, terminal_differs};

/// Longer than a held key.
const LATER: Duration = Duration::from_secs(1);
/// U+BD88 BUL: fire.
const BUL: &str = "\u{BD88}";
const TADA: &str = "\u{1F389}";
const HEART: &str = "\u{2764}\u{FE0F}";
/// U+D558 HA, U+D2B8 TEU: heart.
const HA_TEU: &str = "\u{D558}\u{D2B8}";
/// U+B098 NA U+BB34 MU U+B298 NEUL BO: a workspace's own, sloth.
const NEULBO: &str = "\u{B298}\u{BCF4}";

/// What the list shows: its names top down, and the one highlighted.
fn listed(s: &Scripted) -> Option<(Vec<String>, Option<String>)> {
    s.d.app.emoji_listed()
}

fn on(s: &Scripted) -> Option<String> {
    listed(s)?.1
}

/// The requests for the workspace's own emoji still open, after a frame, as the loop asks.
fn asked(s: &mut Scripted) -> usize {
    s.d.screen();
    s.d.app.ask_images(s.d.now);
    s.pump();
    s.b.held.iter().filter(|r| matches!(r.command, Command::Emoji)).count()
}

/// The workspace's own emoji come: `names`, each a picture.
fn own(s: &mut Scripted, names: &[&str]) {
    let i = s.b.held.iter().position(|r| matches!(r.command, Command::Emoji)).expect("asked for");
    let mut e = s.b.reply(i);
    let picture = |n: &&str| (n.to_string(), Custom::Picture(slakio_world::emoji::picture("T1", n)));
    e.event = Event::Emoji { emoji: names.iter().map(picture).collect(), truncated: false };
    s.b.push(e);
    s.pump();
    s.d.screen();
}

#[test]
fn it_opens_at_a_word_s_start_after_two_characters_or_one_syllable() {
    for before in ["", "ok ", "(", "a\n", "`a` ", "\u{D655}\u{C778} ", TADA] {
        let mut s = writing("backend");
        typed(&mut s, before);
        typed(&mut s, ":t");
        assert_eq!(listed(&s), None, "one letter, after {before:?}");
        typed(&mut s, "a");
        assert!(on(&s).is_some_and(|n| n.starts_with("ta")), "after {before:?}: {:?}", listed(&s));
        press(&mut s, "backspace backspace");
        typed(&mut s, "\u{D558}");
        assert_eq!(listed(&s), None, "a syllable that only begins names");
        press(&mut s, "backspace");
        typed(&mut s, BUL);
        assert_eq!(on(&s).as_deref(), Some("fire"), "one that is a name, after {before:?}");
    }
    for before in ["a", "1", "\u{D655}\u{C778}", ":", "\"", ")", "/", "`", "``` ", "x_"] {
        let mut s = writing("backend");
        typed(&mut s, before);
        typed(&mut s, ":tada");
        assert_eq!(listed(&s), None, "after {before:?}");
    }
}

/// Every one of these is sent as typed by the first `Enter`, read at once or after a pause.
#[test]
fn a_colon_that_means_no_emoji_needs_no_key_more() {
    let texts = [
        "10:30",
        "at :30",
        "10:30:15",
        "https://example.com:8080/a",
        "std::vec",
        "::",
        ":)",
        ":-)",
        ":D",
        ":-D",
        ":3",
        ":P",
        ": ok",
        "a : b",
        "\u{CC38}\u{ACE0}: \u{B0B4}\u{C6A9}",
        "\u{CC38}\u{ACE0} : \u{B0B4}\u{C6A9}",
        "{\"key\":true}",
        "f(x):int",
        ":zzqx",
        ":\u{314B}\u{314B}",
        ":tada is a name",
        "`:tada`",
        ":ada",
    ];
    for text in texts {
        for pause in [0, 500] {
            let mut s = writing("backend");
            typed(&mut s, text);
            s.d.now += Duration::from_millis(pause);
            enter(&mut s);
            let want = text.replace('>', "&gt;");
            assert_eq!(sent_texts(&s), [want], "{pause} ms after");
        }
    }
}

#[test]
fn enter_tab_or_a_click_puts_the_character_in_and_sends_nothing() {
    for how in ["enter", "tab", "click"] {
        let mut s = writing("backend");
        typed(&mut s, "done :tada");
        assert_eq!(on(&s).as_deref(), Some("tada"));
        if how == "click" {
            s.d.now += LATER;
            let r = s.d.app.mention_rect().expect("drawn");
            s.d.mouse(MouseEventKind::Down(MouseButton::Left), r.x + 4, r.y + 1);
            s.d.now += Duration::from_millis(60);
            s.d.mouse(MouseEventKind::Up(MouseButton::Left), r.x + 4, r.y + 1);
            s.d.screen();
        } else {
            press(&mut s, how);
        }
        assert_eq!((composer(&s), listed(&s)), (format!("done {TADA} "), None), "{how}");
        assert!(posts(&s).is_empty() && picked(&s).is_empty());
        // The blank typed after it is the one already there.
        typed(&mut s, " ok");
        s.d.now += LATER;
        enter(&mut s);
        assert_eq!(sent_texts(&s), [format!("done {TADA} ok")]);
    }
}

#[test]
fn a_held_enter_picks_once_and_never_sends() {
    let mut s = writing("backend");
    typed(&mut s, ":tada");
    enter(&mut s);
    for _ in 0..60 {
        s.d.now += Duration::from_millis(30);
        s.burst(vec![key(KeyCode::Enter)]);
        s.d.screen();
    }
    assert_eq!((composer(&s), posts(&s).len()), (format!("{TADA} "), 0));
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(sent_texts(&s), [TADA]);
}

/// An input method hands over the last syllable with its `Enter`, in either order, or just before
/// it. A whole name or an everyday word is picked; a word that only begins one, or is a keyword, was
/// never seen as an emoji and goes out as the text it is.
#[test]
fn an_enter_that_comes_with_the_last_syllable_picks_only_a_whole_name() {
    // (typed before, the last syllable, what it becomes): BUL fire, BYEOL star, HA TEU heart, HWAG IN
    // check mark, KEO PI coffee, PA I TING muscle; then NA and JEON CHE, of a label, UL NEUN.
    let cases = [
        ("ok :", '\u{BD88}', Some("\u{1F525}")),
        (":", '\u{BCC4}', Some("\u{2B50}")),
        (":\u{D558}", '\u{D2B8}', Some(HEART)),
        (":\u{D655}", '\u{C778}', Some("\u{2705}")),
        (":\u{CEE4}", '\u{D53C}', Some("\u{2615}")),
        (":\u{D30C}\u{C774}", '\u{D305}', Some("\u{1F4AA}")),
        ("\u{B2F4}\u{B2F9} :", '\u{B098}', None),
        ("\u{B2F4}\u{B2F9} :\u{C804}", '\u{CCB4}', None),
        (":\u{C6B0}", '\u{B294}', None),
    ];
    for (before, last, want) in cases {
        for gap in [None, Some(0), Some(5), Some(20), Some(45)] {
            let mut s = writing("backend");
            typed(&mut s, before);
            match gap {
                None => read_after(&mut s, 200, vec![key(KeyCode::Enter), ch(last)]),
                Some(0) => read_after(&mut s, 200, vec![ch(last), key(KeyCode::Enter)]),
                Some(ms) => {
                    read_after(&mut s, 200, vec![ch(last)]);
                    read_after(&mut s, ms, vec![key(KeyCode::Enter)]);
                }
            }
            idle(&mut s, 300);
            let what = format!("{before}{last}, {gap:?} ms apart");
            let start = &before[..before.find(':').unwrap()];
            match want {
                Some(emoji) => {
                    assert_eq!((composer(&s), posts(&s).len()), (format!("{start}{emoji} "), 0), "{what}");
                }
                None => assert_eq!(sent_texts(&s), [format!("{before}{last}")], "{what}"),
            }
        }
    }
}

/// Seen on screen, also under another letter, an emoji is picked by the `Enter` as it was.
#[test]
fn an_enter_on_an_emoji_seen_picks_it() {
    let mut s = writing("backend");
    typed(&mut s, "\u{B2F4}\u{B2F9} :\u{C804}\u{CCB4}");
    let top = on(&s).expect("highlighted");
    s.d.now += Duration::from_millis(80);
    enter(&mut s);
    assert!(posts(&s).is_empty() && composer(&s).contains(slakio_tui::emoji::get(&top).unwrap()));
    // On top before the last letter too: it need not wait again.
    let mut s = writing("backend");
    typed(&mut s, ":hea");
    let top = on(&s);
    s.d.now += Duration::from_millis(100);
    read_after(&mut s, 5, vec![ch('r'), key(KeyCode::Enter)]);
    assert_eq!(top.as_deref(), Some("heart"));
    assert_eq!((composer(&s), posts(&s).len()), (format!("{HEART} "), 0));
    // One a hand chose is meant, however soon the `Enter` comes.
    let mut s = writing("backend");
    typed(&mut s, ":hea");
    read_after(&mut s, 100, vec![key(KeyCode::Down)]);
    read_after(&mut s, 5, vec![key(KeyCode::Enter)]);
    assert!(posts(&s).is_empty() && composer(&s).ends_with(' '));
}

#[test]
fn a_closing_colon_completes_a_whole_name() {
    let cases = [
        (":tada:", TADA),
        (":+1:", "\u{1F44D}"),
        (":thumbsup:", "\u{1F44D}"),
        (":x:", "\u{274C}"),
        (":100:", "\u{1F4AF}"),
        (":heart:", HEART),
        (":tad:", ":tad:"),
        (":30:", ":30:"),
        ("a:tada:", "a:tada:"),
        (":tada::fire:", "\u{1F389}\u{1F525}"),
        (":england:", ":england:"),
    ];
    for (text, want) in cases {
        let mut s = writing("backend");
        typed(&mut s, text);
        assert_eq!((composer(&s).as_str(), listed(&s)), (want, None), "{text}");
        // No hold: the `Enter` after it sends.
        enter(&mut s);
        assert_eq!(sent_texts(&s), [want]);
    }
    // A tone goes with the emoji before it, where that takes one.
    for (text, want) in [(":+1::skin-tone-3:", "\u{1F44D}\u{1F3FC}"), (":tada::skin-tone-3:", "\u{1F389}:skin-tone-3:")]
    {
        let mut s = writing("backend");
        typed(&mut s, text);
        assert_eq!(composer(&s), want);
    }
    // A Korean name whole gives the emoji on top, or the one chosen.
    let mut s = writing("backend");
    typed(&mut s, &format!(":{HA_TEU}"));
    let top = on(&s);
    typed(&mut s, ":");
    assert_eq!((top.as_deref(), composer(&s).as_str()), (Some("heart"), HEART));
    let mut s = writing("backend");
    typed(&mut s, &format!(":{HA_TEU}"));
    press(&mut s, "down");
    let chosen = on(&s).and_then(|n| slakio_tui::emoji::get(&n)).expect("a standard one");
    typed(&mut s, ":");
    assert!(chosen != HEART && composer(&s) == chosen, "{chosen}: {}", composer(&s));
}

/// A tone goes over the emoji before it, but not over the end of a person's name: it stays text,
/// and nothing is said of a lack of room.
#[test]
fn a_tone_after_a_name_that_ends_in_an_emoji_stays_text() {
    let mut s = with_people(|all| vec![person(all, "U9TONE", "tone", "Tone\u{1F44D}")], "backend");
    typed(&mut s, "@Tone");
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(composer(&s), "@Tone\u{1F44D} ");
    press(&mut s, "backspace");
    typed(&mut s, ":skin-tone-3:");
    assert_eq!(composer(&s), "@Tone\u{1F44D}:skin-tone-3:");
    assert!(!said(&s, Label::SendNoRoom), "{}", s.d.status_line());
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(sent_texts(&s), ["<@U9TONE>:skin-tone-3:"]);
}

#[test]
fn the_workspace_s_own_are_found_and_go_in_by_name() {
    let mut s = writing("backend");
    typed(&mut s, ":ta");
    assert_eq!(asked(&mut s), 1, "asked for once the list opens");
    own(&mut s, &["tada-dance", NEULBO, "party_tango"]);
    typed(&mut s, "da-");
    assert_eq!(listed(&s), Some((vec!["tada-dance".into()], Some("tada-dance".into()))));
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(composer(&s), ":tada-dance: ");
    typed(&mut s, ":tango");
    assert_eq!(on(&s).as_deref(), Some("party_tango"), "by a word of it");
    press(&mut s, "tab");
    typed(&mut s, &format!(":{NEULBO}"));
    assert_eq!(on(&s).as_deref(), Some(NEULBO));
    typed(&mut s, ":");
    assert_eq!((composer(&s), listed(&s)), (format!(":tada-dance: :party_tango: :{NEULBO}:"), None));
    enter(&mut s);
    assert_eq!(sent_texts(&s), [format!(":tada-dance: :party_tango: :{NEULBO}:")]);
    assert_eq!(asked(&mut s), 0, "nothing more is asked for");
}

/// Typed before the workspace's own emoji came, a name only they have is listed once they do; a list
/// with rows keeps them until the next letter.
#[test]
fn the_workspace_s_own_join_a_list_that_found_nothing_when_they_come() {
    let mut s = writing("backend");
    typed(&mut s, ":zq");
    assert_eq!((listed(&s), asked(&mut s)), (None, 1));
    own(&mut s, &["zq-party"]);
    assert_eq!(on(&s).as_deref(), Some("zq-party"));
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!((composer(&s).as_str(), posts(&s).len()), (":zq-party: ", 0));
    // An `Enter` meant to send the text, just as they come, sends it.
    let mut s = writing("backend");
    typed(&mut s, "ok :zq");
    asked(&mut s);
    own(&mut s, &["zq-party"]);
    read_after(&mut s, 3, vec![key(KeyCode::Enter)]);
    assert_eq!(sent_texts(&s), ["ok :zq"]);
    let mut s = writing("backend");
    typed(&mut s, ":tad");
    let before = listed(&s);
    assert_eq!(asked(&mut s), 1);
    own(&mut s, &["tad", "tada-dance"]);
    assert_eq!(listed(&s), before, "no row moves");
    typed(&mut s, "a");
    assert!(listed(&s).is_some_and(|(names, _)| names.contains(&"tada-dance".to_string())));
    // Not once the word is left.
    let mut s = writing("backend");
    typed(&mut s, ":zq ok");
    asked(&mut s);
    own(&mut s, &["zq-party"]);
    assert_eq!(listed(&s), None);
}

/// A name gemoji gives a standard emoji Slack calls otherwise is free for a workspace's own.
#[test]
fn the_workspace_s_own_goes_in_by_name_though_a_standard_emoji_has_it_elsewhere() {
    for name in ["facepalm", "robot", "metal", "pen", "gb"] {
        for how in ["enter", ":"] {
            let mut s = writing("backend");
            typed(&mut s, ":zq ");
            asked(&mut s);
            own(&mut s, &[name]);
            press(&mut s, "ctrl+u");
            typed(&mut s, &format!(":{name}"));
            if how == ":" {
                typed(&mut s, ":")
            } else {
                press(&mut s, how)
            }
            assert_eq!(composer(&s).trim_end(), format!(":{name}:"), "{how}");
        }
    }
}

#[test]
fn text_that_names_no_emoji_asks_slack_for_nothing() {
    let mut s = writing("backend");
    asked(&mut s);
    let before = s.b.held.len();
    typed(&mut s, "10:30 :30 :) : a :D ");
    assert_eq!((asked(&mut s), s.b.held.len()), (0, before));
    typed(&mut s, ":fir");
    assert_eq!((asked(&mut s), s.b.held.len()), (1, before + 1), "the list, as it opens");
    for c in "e ok :rocket ".chars() {
        typed(&mut s, c.encode_utf8(&mut [0; 4]));
        assert_eq!((asked(&mut s), s.b.held.len()), (1, before + 1), "and nothing else");
    }
}

#[test]
fn letters_inside_a_name_highlight_none_and_enter_sends_them() {
    let mut s = writing("backend");
    typed(&mut s, ":ada");
    let (names, on_none) = listed(&s).expect("it shows");
    assert!(names.contains(&"tada".to_string()) && on_none.is_none(), "{names:?}");
    press(&mut s, "tab");
    assert_eq!(on(&s).as_ref(), names.first(), "Tab highlights the first");
    press(&mut s, "esc");
    assert_eq!((composer(&s).as_str(), listed(&s)), (":ada", None));
    typed(&mut s, "m");
    assert_eq!(listed(&s), None, "closed for this colon");
    enter(&mut s);
    assert_eq!(sent_texts(&s), [":adam"]);
}

#[test]
fn one_chosen_by_hand_stays_so_while_found_and_the_list_comes_back() {
    let mut s = writing("backend");
    typed(&mut s, ":he");
    press(&mut s, "down down");
    let chosen = on(&s).expect("highlighted");
    typed(&mut s, "a");
    assert!(chosen.contains("hea") == (on(&s).as_ref() == Some(&chosen)), "{chosen} {:?}", listed(&s));
    typed(&mut s, "zz");
    assert_eq!(listed(&s), None, "no box says that nothing is found");
    press(&mut s, "backspace backspace");
    assert!(on(&s).is_some());
    // Out of the word it is gone for good.
    press(&mut s, "left right");
    typed(&mut s, "r");
    assert_eq!(listed(&s), None);
}

#[test]
fn pasted_text_opens_none_and_its_enter_is_a_new_line() {
    let mut s = writing("backend");
    s.burst(vec![Term::Paste("x :tada".into())]);
    s.d.screen();
    assert_eq!(listed(&s), None);
    // Without bracketed paste, in one read or a letter a read.
    for gap in [None, Some(20)] {
        let mut s = writing("backend");
        match gap {
            None => s.burst("ok :tada".chars().map(ch).collect()),
            Some(ms) => "ok :tada".chars().for_each(|c| read_after(&mut s, ms, vec![ch(c)])),
        }
        s.d.screen();
        assert_eq!((listed(&s), composer(&s).as_str()), (None, "ok :tada"), "{gap:?}");
        s.d.now += LATER;
        enter(&mut s);
        assert_eq!(sent_texts(&s), ["ok :tada"], "nothing was picked for");
    }
    let mut s = writing("backend");
    s.burst(" :tada\n".chars().map(|c| if c == '\n' { key(KeyCode::Enter) } else { ch(c) }).collect());
    s.d.screen();
    assert_eq!((composer(&s).as_str(), posts(&s).len()), (" :tada\n", 0));
}

/// Another emoji is on the row by the time it is pressed: the press only highlights it.
#[test]
fn a_click_just_after_the_rows_changed_picks_none() {
    let mut s = writing("backend");
    typed(&mut s, ":he");
    s.d.now += LATER;
    s.d.screen();
    let (r, before) = (s.d.app.mention_rect().expect("drawn"), listed(&s).unwrap().0);
    typed(&mut s, "a");
    let after = listed(&s).unwrap().0;
    assert!(before[2] != after[2] && s.d.app.mention_rect() == Some(r), "{before:?} {after:?}");
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), r.x + 4, r.y + 3);
    s.d.now += Duration::from_millis(60);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), r.x + 4, r.y + 3);
    assert_eq!((composer(&s).as_str(), on(&s).as_ref()), (":hea", Some(&after[2])));
}

/// A press outside does what it does there: no second click for a colon.
#[test]
fn a_press_outside_closes_it_and_is_not_swallowed() {
    let mut s = writing("backend");
    typed(&mut s, "ok :tada");
    let pane = s.d.app.focused_pane().expect("a pane").handle();
    let at = s.d.app.send_button(pane).expect("a Send button");
    s.d.now += LATER;
    s.d.screen();
    s.d.mouse(MouseEventKind::Moved, at.x + 1, at.y);
    assert!(listed(&s).is_some());
    s.d.now += Duration::from_millis(80);
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), at.x + 1, at.y);
    assert_eq!(listed(&s), None);
    s.d.now += Duration::from_millis(60);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), at.x + 1, at.y);
    s.pump();
    assert_eq!(sent_texts(&s), ["ok :tada"], "{}", s.d.status_line());
}

/// The list of people keeps its rules around a colon.
#[test]
fn a_list_of_people_waits_under_it() {
    let mut s = writing("backend");
    typed(&mut s, "@minsu ");
    let people = s.d.app.mention_names();
    assert!(people.is_some());
    typed(&mut s, ":");
    // As ever, an `Enter` just after they went was meant for them.
    enter(&mut s);
    assert!(posts(&s).is_empty() && said(&s, Label::MentionNoOne), "{}", s.d.status_line());
    let mut s = writing("backend");
    typed(&mut s, "@minsu :ta");
    assert!(s.d.app.mention_names().is_none() && on(&s).is_some());
    press(&mut s, "backspace backspace backspace");
    assert_eq!(s.d.app.mention_names(), people, "back with the text it was for");
    typed(&mut s, ":tada");
    press(&mut s, "tab");
    assert_eq!(composer(&s), format!("@minsu {TADA} "));
}

/// The message on its way shows what the one in place will: emoji, but for code.
#[test]
fn an_emoji_looks_the_same_on_its_way_and_once_sent() {
    let mut s = writing("backend");
    typed(&mut s, "go :tada");
    press(&mut s, "esc");
    typed(&mut s, ": `:fire:` ");
    typed(&mut s, ":heart");
    press(&mut s, "tab");
    let row = |s: &Scripted| s.d.screen().lines().find(|l| l.contains("go ")).map(str::to_string);
    assert!(row(&s).is_some_and(|l| l.contains(":tada:") && l.contains(HEART)), "{:?}", row(&s));
    enter(&mut s);
    s.d.screen();
    let sending = row(&s).expect("on its way");
    assert!(sending.contains(TADA) && sending.contains(":fire:") && sending.contains(HEART), "{sending}");
    let ts = posting::newest_ts(&s);
    answer_post(&mut s, WriteOutcome::Applied, Some(slakio_core::model::Ts(ts.0 + 1_000_000)));
    s.d.screen();
    let sent = row(&s).expect("sent");
    assert!(sent.contains(TADA) && sent.contains(":fire:") && sent.contains(HEART), "{sent}");
}

/// A heart is a character and a selector that makes it wide: what is typed after it, and what was
/// there before, stand where they should in the terminal.
#[test]
fn a_wide_emoji_moves_nothing_after_it() {
    let mut s = writing("backend");
    let mut frames = vec![drawn(&s)];
    let step = |s: &mut Scripted, keys: &str, frames: &mut Vec<_>| {
        for c in keys.chars() {
            typed(s, c.encode_utf8(&mut [0; 4]));
            frames.push(drawn(s));
        }
    };
    step(&mut s, "abc :heart", &mut frames);
    press(&mut s, "tab");
    frames.push(drawn(&s));
    step(&mut s, "and more", &mut frames);
    press(&mut s, "home");
    // It moves by more cells than it has, onto letters.
    s.burst(vec![Term::Paste("xyz".into())]);
    frames.push(drawn(&s));
    let differs = terminal_differs(&frames);
    assert!(differs.is_empty(), "in the composer: {differs:?}");
    enter(&mut s);
    frames.push(drawn(&s));
    assert!(s.d.screen().contains(HEART));
    let differs = terminal_differs(&frames);
    assert!(differs.is_empty(), "{differs:?}");
}

/// A long message on its way is cut with `\u{2026}` in its last row's own room.
#[test]
fn a_long_message_on_its_way_is_cut_after_its_emoji() {
    let mut s = writing("backend");
    s.d.app.handle_event(Term::Resize(60, 30), s.d.now);
    s.burst(vec![Term::Paste(":tada: word ".repeat(60))]);
    s.d.now += LATER;
    enter(&mut s);
    let screen = s.d.screen();
    let cut = screen.lines().find(|l| l.contains('\u{2026}') && l.contains(TADA)).expect("cut");
    assert!(!screen.contains(":tada:"), "{cut}");
}
