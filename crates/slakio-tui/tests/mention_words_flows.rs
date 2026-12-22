//! What slakio says while someone is picked to mention: the row of someone who is not in the DM
//! always says so, the status line says what the next `Enter` does (and why the last one did
//! nothing) until the message has gone, and one about a pick leaves the place its room. A key
//! kept for whom it found is given up for whatever comes first.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/mentions.rs"]
mod mentions;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use mentions::{
    composer, enter, idle, person, picked, press, read_after, said, typed, with_people, with_snapshot, writing,
};
use posting::{ch, key, posts};
use ratatui::crossterm::event::{Event as Term, KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::Snapshot;
use slakio_core::i18n::{I18n, Label, Lang, Msg};
use slakio_core::model::{Org, User};
use slakio_core::sanitize::Remote;
use slakio_tui::text::width;
use std::time::Duration;

/// Longer than a held key.
const LATER: Duration = Duration::from_secs(1);
/// The screens the words are looked at on: 80 and 120 columns, Korean at 80.
const SCREENS: [(Lang, u16, u16); 3] = [(Lang::En, 80, 24), (Lang::En, 120, 40), (Lang::Ko, 80, 24)];

/// `s` in `lang`, on a screen of `w` by `h`.
fn on_screen(mut s: Scripted, (lang, w, h): (Lang, u16, u16)) -> Scripted {
    s.d.app.i18n = I18n::new(lang);
    s.d.app.resize(w, h);
    s.d.screen();
    s
}

fn text(s: &Scripted, label: Label) -> String {
    s.d.app.i18n.label(label).to_string()
}

/// `Enter` pressed `gap` ms after what came before, a frame drawn, the loop woken as it asked.
fn tap(s: &mut Scripted, gap: u64) {
    idle(s, gap);
    read_after(s, 0, vec![key(KeyCode::Enter)]);
}

fn mouse(s: &mut Scripted, gap: u64, kind: MouseEventKind, (column, row): (u16, u16)) {
    read_after(s, gap, vec![Term::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE })]);
}

/// A click on the Send button by a hand that came to it.
fn click_send(s: &mut Scripted) {
    let b = s.d.app.send_button(s.d.app.focused_pane().unwrap().handle()).expect("a Send button");
    s.d.now += LATER;
    let left = MouseButton::Left;
    for kind in [MouseEventKind::Moved, MouseEventKind::Down(left), MouseEventKind::Up(left)] {
        mouse(s, 80, kind, (b.x + 1, b.y));
    }
}

/// The longer a handle, the less else its row says: the real name goes, the name is cut to 8
/// cells, `not in DM` gets shorter, the name goes; the handle is cut last. That the person is
/// not in the DM is said by every row.
#[test]
fn a_row_of_someone_not_in_the_dm_always_says_so() {
    const NAME: &str = "Zq Bartholomew";
    for screen in SCREENS.into_iter().chain([(Lang::En, 50, 14), (Lang::Ko, 50, 14)]) {
        let mut forms = [0, 0];
        for (n, external) in (6..=60).step_by(3).flat_map(|n| [(n, false), (n, true)]) {
            let handle = format!("zq{}", "x".repeat(n - 2));
            let one = |people: &[User]| {
                let org = if external { Org::External(Remote::new("T9")) } else { people[1].org.clone() };
                let real_name = Some(Remote::new("Quentin Zed"));
                vec![User { org, real_name, ..person(people, "U0ZQ", &handle, NAME) }]
            };
            let mut s = on_screen(with_people(one, "Minsu Kim"), screen);
            typed(&mut s, "@zq");
            let rect = s.d.app.mention_rect().expect("the list");
            let row = s.d.screen().lines().nth(usize::from(rect.y) + 1).expect("its row").to_string();
            let what = format!("{screen:?}, a handle of {n}, ext {external}: {row}");
            let (long, short) = (text(&s, Label::MentionOutsider), text(&s, Label::MentionOutsiderShort));
            // What the row says after the initials, up to the box's border.
            let row = row.split("ZB ").nth(1).and_then(|r| r.split('\u{2502}').next()).expect("a row").trim_end();
            let says_long = row.ends_with(&format!("  {long}"));
            assert!(says_long || row.ends_with(&format!("  {short}")), "{what}");
            forms[usize::from(!says_long)] += 1;
            let (names, rest) = row.split_at(row.find('@').expect("a handle"));
            let (name, real) = names.trim_end().split_once("  ").unwrap_or((names.trim_end(), ""));
            let whole = rest.contains(&format!("@{handle}"));
            assert_eq!(rest.contains(&format!("  {}", text(&s, Label::ListExternal))), external, "{what}");
            assert!(real.is_empty() || (name == NAME && says_long && whole), "the real name goes first: {what}");
            let cut = |to: usize| name != NAME && width(name) <= to;
            if !says_long {
                assert!(cut(8 + width(&long) - width(&short)), "the name gives way before the mark: {what}");
            }
            if says_long && name != NAME {
                assert!(width(name) >= 7 && !cut(6), "down to 8 cells: {what}");
            }
            assert!(whole || (name.is_empty() && !says_long), "the handle last: {what}");
        }
        assert!(forms.iter().all(|n| *n > 0), "{screen:?}: both forms were seen: {forms:?}");
    }
}

/// A hand tapping `Enter`: after each one the status line says what the next one does. That no
/// one is mentioned, or chosen, stays said. Once the message has gone nothing is asked for.
#[test]
fn while_enter_is_tapped_the_words_say_what_the_next_one_does() {
    use Label::{MentionChoose, MentionNoOne, MentionNoOneTap, MentionTapSend};
    for screen in SCREENS {
        for gap in [300, 650] {
            for (written, says) in [
                ("cc @nobodyatall", vec![MentionNoOne, MentionNoOneTap]),
                ("cc @Minsu Kin", vec![MentionNoOne, MentionNoOneTap]),
                ("cc @", vec![MentionChoose, MentionChoose, MentionNoOne, MentionNoOneTap]),
                ("thanks @minsu", vec![MentionTapSend]),
            ] {
                let mut s = on_screen(writing("backend"), screen);
                typed(&mut s, written);
                if says == [MentionTapSend] {
                    tap(&mut s, gap);
                    assert_eq!(picked(&s).len(), 1);
                }
                for label in says {
                    tap(&mut s, gap);
                    let what = format!("{screen:?}, {written:?} every {gap} ms, {label:?}: {}", s.d.status_line());
                    assert!(said(&s, label) && posts(&s).is_empty(), "{what}");
                }
                tap(&mut s, gap);
                assert_eq!(posts(&s).len(), 1, "{screen:?}, {written:?}: sent, as it said");
                assert_eq!(s.d.app.notice(s.d.now), None, "{screen:?}, {written:?}");
            }
            // Someone highlighted that the `Enter` was too early for: the next one picks them.
            let mut s = on_screen(writing("backend"), screen);
            typed(&mut s, "cc @");
            read_after(&mut s, 1000, "minsu".chars().map(ch).chain([key(KeyCode::Enter)]).collect());
            assert!(said(&s, Label::MentionHeld), "{}", s.d.status_line());
            tap(&mut s, gap);
            assert!(said(&s, Label::MentionTapPick) && picked(&s).is_empty(), "{}", s.d.status_line());
            tap(&mut s, gap);
            assert_eq!((picked(&s).len(), posts(&s).len()), (1, 0));
        }
    }
}

/// `Enter` held down: it is told to let go at every repeat, never that it sends, and no one being
/// mentioned stays said.
#[test]
fn an_enter_held_down_is_told_to_let_go() {
    use Label::{MentionHeld, MentionNoOneHeld, MentionNoOneTap, MentionTapSend};
    for screen in SCREENS {
        for first in [225, 400, 650] {
            for repeat in [30, 90, 180] {
                for (written, held, tapped) in [
                    ("cc @nobodyatall", MentionNoOneHeld, MentionNoOneTap),
                    ("thanks @minsu", MentionHeld, MentionTapSend),
                ] {
                    let mut s = on_screen(writing("backend"), screen);
                    typed(&mut s, written);
                    tap(&mut s, 80);
                    tap(&mut s, first);
                    let what =
                        |s: &Scripted| format!("{screen:?}, {written:?}, {first}, {repeat}: {}", s.d.status_line());
                    // The first repeat may be a hand's second tap; to let go is right for both.
                    assert!(said(&s, if first > 250 { tapped } else { held }), "{}", what(&s));
                    for _ in 0..5 {
                        tap(&mut s, repeat);
                        assert!(said(&s, held) && posts(&s).is_empty(), "{}", what(&s));
                    }
                }
            }
        }
        let s = on_screen(writing("backend"), screen);
        let lets_go = |l| {
            let words = text(&s, l).to_lowercase();
            words.contains("let go") || words.contains("\u{B5BC}\u{ACE0}")
        };
        assert!([MentionHeld, MentionNoOneHeld, MentionNoOneTap, MentionTapSend].into_iter().all(lets_go));
    }
}

/// On a narrower screen a tap is still told what to do now.
#[test]
fn at_50_columns_a_tap_is_told_what_to_do() {
    for screen in [(Lang::En, 60, 14), (Lang::Ko, 60, 14), (Lang::En, 50, 14), (Lang::Ko, 50, 14)] {
        for written in ["cc @nobodyatall", "cc @minsu"] {
            let mut s = on_screen(writing("backend"), screen);
            typed(&mut s, written);
            (0..2).for_each(|_| tap(&mut s, 300));
            assert!(said(&s, Label::MentionTapShort), "{screen:?}, {written:?}: {}", s.d.status_line());
        }
    }
}

/// While nothing may be sent, no tap is told that the next one sends.
#[test]
fn with_sending_off_a_tap_is_not_told_that_the_next_one_sends() {
    for (written, says) in [("cc @nobodyatall", Label::MentionNoOneOff), ("thanks @minsu", Label::MentionHeld)] {
        let mut s = writing("backend");
        s.d.app.prefs.config.messages = "off".to_string();
        typed(&mut s, written);
        (0..2).for_each(|_| tap(&mut s, 300));
        assert!(said(&s, says) && !s.d.status_line().contains("send"), "{written:?}: {}", s.d.status_line());
    }
}

/// What was said of an `Enter` or a click goes with the message, however it went.
#[test]
fn nothing_said_of_an_enter_stays_once_the_message_has_gone() {
    for screen in SCREENS {
        for (written, taps, says) in [
            ("thanks @minsu", 4, Label::MentionHeld),
            ("cc @nobodyatall", 1, Label::MentionNoOne),
            ("cc @nobodyatall", 4, Label::MentionNoOneHeld),
            ("see you @", 1, Label::MentionChoose),
        ] {
            let mut s = on_screen(writing("backend"), screen);
            typed(&mut s, written);
            (0..taps).for_each(|_| tap(&mut s, 200));
            assert!(said(&s, says) && posts(&s).is_empty(), "{screen:?}, {written:?}: {}", s.d.status_line());
            if says == Label::MentionChoose {
                press(&mut s, "esc");
            }
            tap(&mut s, 750);
            assert_eq!((posts(&s).len(), s.d.app.notice(s.d.now)), (1, None), "{screen:?}, {written:?}, {says:?}");
        }
        // A click that only closed the list, and the next one.
        let mut s = on_screen(writing("backend"), screen);
        typed(&mut s, "see you @");
        click_send(&mut s);
        assert!(said(&s, Label::MentionNoOneClick) && posts(&s).is_empty(), "{}", s.d.status_line());
        click_send(&mut s);
        assert_eq!((posts(&s).len(), s.d.app.notice(s.d.now)), (1, None), "{screen:?}, clicked");
    }
}

/// The list says that `Tab` needs no wait where its box has room for it, at 80 columns too, and
/// only while someone is highlighted; it is so: an `Enter` right after it sends.
#[test]
fn the_list_says_that_tab_needs_no_wait_at_80_columns() {
    use Label::{MentionKeys, MentionKeysChoose, MentionKeysNone, MentionKeysTab, MentionKeysTabShort};
    let bottom = |s: &Scripted| {
        let rect = s.d.app.mention_rect().expect("the list");
        (rect.width, s.d.screen().lines().nth(usize::from(rect.bottom()) - 1).expect("its last row").to_string())
    };
    for lang in [Lang::En, Lang::Ko] {
        for w in [80, 120] {
            let mut s = on_screen(writing("backend"), (lang, w, 24));
            let no_wait = [text(&s, MentionKeysTab), text(&s, MentionKeysTabShort)];
            for (more, keys) in [("@", MentionKeysChoose), ("mi", MentionKeysTab), ("zz", MentionKeysNone)] {
                typed(&mut s, more);
                let footer = bottom(&s).1;
                let says = no_wait.iter().any(|k| footer.contains(k));
                assert_eq!(says, keys == MentionKeysTab, "{lang:?} {w}: {footer}");
                assert!(says || footer.contains(&text(&s, keys)), "{lang:?} {w}: {footer}");
            }
            press(&mut s, "backspace backspace tab enter");
            assert_eq!(posts(&s).len(), 1, "no wait");
        }
        // Whole at every width: with less room the keys, then the first of them.
        let mut s = on_screen(writing("backend"), (lang, 50, 24));
        typed(&mut s, "@mi");
        for w in 50..=120 {
            s.d.app.resize(w, 24);
            let (wide, footer) = bottom(&s);
            let least = text(&s, MentionKeys).split(" \u{B7} ").next().expect("a key").to_string();
            let fits = [MentionKeysTab, MentionKeysTabShort, MentionKeys].map(|l| text(&s, l));
            let whole = fits.iter().find(|k| width(k) + 6 <= usize::from(wide)).unwrap_or(&least);
            assert!(footer.contains(&format!(" {whole} ")), "{lang:?} {w}: {footer}");
        }
    }
}

/// The line that says who was picked: their name and handle first, then how to take them out,
/// said nowhere else, then the place, which the pane says too. What room is left is the place's.
#[test]
fn who_was_picked_and_how_to_undo_it_go_before_the_place() {
    let more = |s: &mut Snapshot| {
        let long = "Zq Minsu Kim of the Product Development Team and More";
        let people = s.users.clone();
        s.users.extend([person(&people, "U0MINSUX", "minsu.x", "Minsu Kim"), person(&people, "U0LONG", "zq", long)]);
        let c = s.conversations.iter_mut().find(|c| c.name == "deploys").expect("listed");
        c.name = Remote::new("release-planning-2026-q4");
    };
    let picked_in = |screen: (Lang, u16, u16), name: &str, query: &str| {
        let mut s = on_screen(with_snapshot(more, name), screen);
        typed(&mut s, query);
        press(&mut s, "tab");
        s
    };
    let places = [
        ("backend", "#backend"),
        ("long-threads", "#long-threads"),
        ("release-planning-2026-q4", "#release-planning-2026-q4"),
        ("Minsu Kim", "@Minsu Kim"),
    ];
    for (lang, w, h) in SCREENS.into_iter().chain([(Lang::En, 100, 30), (Lang::En, 60, 20), (Lang::Ko, 60, 20)]) {
        for (name, place) in places {
            for (query, who) in [("@minsu.x", "Minsu Kim (minsu.x)"), ("@ryan", "Ryan Oh"), ("@zq", "Zq Minsu Kim of ")]
            {
                let s = picked_in((lang, w, h), name, query);
                let line = s.d.status_line();
                assert!(line.contains(who), "{lang:?} {w}: {line}");
                let parts: Vec<&str> = line.split(" \u{2502} ").collect();
                let (shown, words) = (parts[0], parts[1]);
                let whole = shown.ends_with(place);
                // The words, up to what is on the right, fill their room when the place is cut.
                let spare = width(words) - width(words.trim_end());
                assert!(whole || spare <= 1, "{spare} cells to spare: {line}");
                // How is missing only where the place at its least, four cells, leaves no room for it.
                let all = s.d.app.i18n.msg(&Msg::MentionPicked { name: "Ryan Oh".to_string() }).to_string();
                let mode = shown.find('\u{258C}').expect("the workspace's stripe") + '\u{258C}'.len_utf8();
                let room = width(words) + width(&shown[mode..]).saturating_sub(4);
                if who == "Ryan Oh" && !line.contains("Backspace") {
                    assert!(room < width(&all), "{room} cells hold {all:?}: {line}");
                }
            }
        }
    }
    // As it reads: at 80 columns also beside a long name, and in a thread.
    for (screen, name, query, reads) in [
        (SCREENS[0], "backend", "@minsu.x", "#backend \u{2502} Mentioning Minsu Kim (minsu.x) "),
        (SCREENS[0], "backend", "@ryan", "#backend \u{2502} Mentioning Ryan Oh \u{B7} Backspace twice to remove "),
        (SCREENS[0], "long-threads", "@minsu.x", "#long-threads \u{2502} Mentioning Minsu Kim (minsu.x) "),
        (
            SCREENS[1],
            "long-threads",
            "@minsu.x",
            "A company \u{203A} #long-threads \u{2502} Mentioning Minsu Kim (minsu.x) \u{B7} Backspace twice to remove ",
        ),
        (SCREENS[2], "backend", "@minsu.x", "#backend \u{2502} Minsu Kim (minsu.x) \u{BA58}\u{C158} "),
    ] {
        let s = picked_in(screen, name, query);
        assert!(s.d.status_line().contains(reads), "{reads:?} in {}", s.d.status_line());
    }
    for name in ["long-threads", "release-planning-2026-q4"] {
        let line = picked_in(SCREENS[0], name, "@ryan").d.status_line();
        assert!(
            line.contains("\u{2026}") && line.contains("Mentioning Ryan Oh \u{B7} Backspace twice to remove "),
            "{line}"
        );
    }
    let mut s = on_screen(with_snapshot(more, "long-threads"), SCREENS[0]);
    s.keys("esc g g enter");
    s.answer_reads();
    s.keys("i");
    typed(&mut s, "@ryan");
    press(&mut s, "tab");
    let line = s.d.status_line();
    assert!(line.contains("\u{2937} Thread \u{2502} Mentioning Ryan Oh \u{B7} Backspace twice to remove "), "{line}");
}

/// The workspace's name is cut before the place is, at every width: with someone just picked, and
/// with none of it, while reading or writing.
#[test]
fn the_workspace_gives_way_before_the_place() {
    let long_name = |s: &mut Snapshot| {
        s.workspaces[0].name = Remote::new("Zq Company of Many Words");
        s.users.push(person(&s.users.clone(), "U0MINSUX", "minsu.x", "Minsu Kim"));
    };
    let mut s = with_snapshot(long_name, "long-threads");
    for keys in ["esc", "i", "@ m i n s u . x tab"] {
        press(&mut s, keys);
        for w in 50..=160 {
            s.d.app.resize(w, 30);
            let line = s.d.status_line();
            // Eight cells of the name are kept before the place is cut.
            assert!(line.contains("#long-threads ") || !line.contains("Zq Compa"), "{w}, {keys:?}: {line}");
        }
    }
}

/// A key kept for whom its syllable found picks no one once anything but a move of the pointer
/// came first, though the list still shows them.
#[test]
fn whatever_comes_right_after_a_kept_enter_gives_it_up() {
    let kept = || {
        let mut s = writing("backend");
        typed(&mut s, "@");
        // I: two people in the demo.
        read_after(&mut s, 80, vec![ch('\u{C774}'), key(KeyCode::Enter)]);
        assert!(picked(&s).is_empty() && s.d.app.mention_highlighted().is_some());
        s
    };
    let r = kept().d.app.mention_rect().expect("the list");
    let at = |kind, column, row| Term::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
    let (row, note, outside) = (r.y + 1, r.bottom() - 2, r.y - 3);
    for (what, event, picks) in [
        ("the pointer moves", at(MouseEventKind::Moved, r.x + 8, row), true),
        ("the terminal gets the focus", Term::FocusGained, true),
        ("resize", Term::Resize(119, 40), false),
        ("focus lost", Term::FocusLost, false),
        ("a press on the note", at(MouseEventKind::Down(MouseButton::Left), r.x + 8, note), false),
        ("a right press on a row", at(MouseEventKind::Down(MouseButton::Right), r.x + 8, row), false),
        ("the wheel down outside", at(MouseEventKind::ScrollDown, r.x + 8, outside), false),
        ("the wheel up outside", at(MouseEventKind::ScrollUp, r.x + 8, outside), false),
    ] {
        let mut s = kept();
        read_after(&mut s, 10, vec![event]);
        assert!(s.d.app.mention_highlighted().is_some(), "{what}: the list stays");
        idle(&mut s, 200);
        assert_eq!((picked(&s).len(), posts(&s).len()), (usize::from(picks), 0), "{what}");
        // The word it was meant for is not forgotten.
        if !picks {
            press(&mut s, "end");
            s.d.now += LATER;
            enter(&mut s);
            assert!(posts(&s).is_empty() && said(&s, Label::MentionNoOne), "{what}: {}", composer(&s));
        }
    }
}
