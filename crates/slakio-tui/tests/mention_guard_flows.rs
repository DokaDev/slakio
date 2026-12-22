//! What may not be a hand's picks no one from the list of people to mention, and opens none:
//! pasted text, however it is read, and pasted mouse bytes. A hand's keys and clicks do, once
//! the list has been on screen a moment; a press beside the list only closes it.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/mentions.rs"]
mod mentions;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use demo::KEY;
use mentions::{composer, enter, names, on, person, picked, press, said, typed, with_people, writing};
use posting::posts;
use ratatui::crossterm::event::{Event as Term, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use scripted::Scripted;
use slakio_core::i18n::Label;
use slakio_core::model::User;
use slakio_tui::keymap::parse_keys;
use std::time::Duration;

const LATER: Duration = Duration::from_secs(1);
const DOWN: MouseEventKind = MouseEventKind::Down(MouseButton::Left);
const UP: MouseEventKind = MouseEventKind::Up(MouseButton::Left);

/// The keys `text` is as a paste without bracketed paste: a tab and a line end as their keys.
fn keys(text: &str) -> Vec<Term> {
    let key = |c: char| match c {
        '\t' => Term::Key(parse_keys("tab").unwrap()[0].to_event()),
        '\n' => Term::Key(parse_keys("enter").unwrap()[0].to_event()),
        c => posting::ch(c),
    };
    text.chars().map(key).collect()
}

/// `events` read `at_once` a time, `gap` ms apart, a frame after every event.
fn read(s: &mut Scripted, events: Vec<Term>, at_once: usize, gap: u64) {
    for some in events.chunks(at_once) {
        s.d.now += Duration::from_millis(gap);
        s.d.app.take_events(some.to_vec(), s.d.now);
        while s.d.app.next_event(s.d.now).is_some() {
            s.pump();
            s.d.screen();
        }
    }
}

fn at(kind: MouseEventKind, (column, row): (u16, u16)) -> Term {
    Term::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE })
}

/// A mouse event of a hand's, 80 ms after what came before it, and a frame.
fn mouse(s: &mut Scripted, kind: MouseEventKind, to: (u16, u16)) {
    read(s, vec![at(kind, to)], 1, 80);
}

/// A cell of row `i` of the list.
fn row(s: &Scripted, i: u16) -> (u16, u16) {
    let r = s.d.app.mention_rect().expect("the list shows");
    (r.x + 8, r.y + 1 + i)
}

/// `@` typed and the list settled.
fn listed() -> Scripted {
    let mut s = writing("backend");
    typed(&mut s, "@");
    s.d.now += LATER;
    s
}

#[test]
fn a_pasted_at_opens_nothing_and_pasted_enter_or_tab_picks_nothing() {
    for text in ["cc @minsu\t", "@minsu\t", "hey @Minsu Kim\n", "@m\t", "@m\n"] {
        let short = text.chars().count() <= 3;
        for (at_once, gap) in [(100, 0), (1, 0), (1, 2), (1, 10), (1, 30), (2, 2), (2, 30), (3, 2), (3, 10), (3, 30)] {
            let mut s = writing("backend");
            s.d.now += LATER;
            read(&mut s, keys(text), at_once, gap);
            mentions::idle(&mut s, 300);
            assert!(picked(&s).is_empty(), "{text:?}, {at_once} a read, {gap} ms apart: {}", composer(&s));
            assert!(short || at_once < 100 || s.d.app.mention_names().is_none(), "{text:?} opened the list");
        }
        // Typed by hand, the same keys pick.
        let mut s = writing("backend");
        typed(&mut s, text.trim_end());
        press(&mut s, if text.ends_with('\t') { "tab" } else { "enter" });
        assert!(short || picked(&s) == ["@Minsu Kim"], "{text:?} typed: {}", composer(&s));
        assert_eq!(picked(&s).len(), 1, "{text:?} typed");
    }
    // Bracketed: text, whatever is typed next.
    let mut s = writing("backend");
    s.burst(vec![Term::Paste("cc @minsu".to_string())]);
    s.d.screen();
    assert!(s.d.app.mention_names().is_none());
    press(&mut s, "tab");
    assert!(picked(&s).is_empty());
    // A paste cut short that goes on as keys, over a list opened by hand.
    let mut s = writing("backend");
    typed(&mut s, "@");
    read(&mut s, vec![Term::Paste("mi".to_string())], 1, 50);
    read(&mut s, keys("@minsu\t\n"), 2, 2);
    assert!(picked(&s).is_empty() && posts(&s).is_empty(), "{}", composer(&s));
}

/// The one way left, as for every key that writes: text handed over in short pieces, each slower
/// than a hand's fastest keys, reads as typed. It can pick someone; it posts nothing by that.
#[test]
fn text_pasted_in_pieces_120_ms_apart_still_reads_as_typed() {
    let mut s = writing("backend");
    s.d.now += LATER;
    read(&mut s, keys("@minsu\n"), 2, 120);
    assert_eq!((picked(&s), posts(&s).len()), (vec!["@Minsu Kim".to_string()], 0));
}

#[test]
fn an_enter_read_with_many_letters_after_a_lag_is_swallowed_and_the_list_stays() {
    let mut s = writing("backend");
    typed(&mut s, "cc @");
    s.d.now += LATER;
    read(&mut s, keys("minsu\n"), 100, 0);
    assert_eq!((composer(&s).as_str(), on(&s).as_deref()), ("cc @minsu", Some("@Minsu Kim")));
    assert!(said(&s, Label::MentionHeld), "{}", s.d.status_line());
    // The Enter pressed next picks; it sends nothing.
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!((picked(&s).len(), posts(&s).len()), (1, 0));
    // With no one found it is a pasted new line, and an Enter pressed at once sends nothing.
    let mut s = writing("backend");
    typed(&mut s, "cc @");
    s.d.now += LATER;
    read(&mut s, keys("nobody\n"), 100, 0);
    assert_eq!(composer(&s), "cc @nobody\n");
    s.d.now += Duration::from_millis(300);
    enter(&mut s);
    assert!(posts(&s).is_empty() && said(&s, Label::MentionNoOne), "{}", s.d.status_line());
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(posts(&s).len(), 1);
}

#[test]
fn an_at_read_right_after_an_arrow_or_a_click_opens_nothing() {
    for before in ["left", "esc i"] {
        let mut s = writing("backend");
        typed(&mut s, "a ");
        s.d.now += LATER;
        let mut together: Vec<Term> =
            parse_keys(before).unwrap().into_iter().map(|k| Term::Key(k.to_event())).collect();
        together.extend(keys("@"));
        read(&mut s, together, 100, 0);
        assert!(composer(&s).contains('@') && s.d.app.mention_names().is_none(), "{before}: {}", composer(&s));
    }
}

#[test]
fn a_click_picks_whom_it_is_pressed_and_let_go_on() {
    let mut s = listed();
    let third = names(&s)[2].clone();
    let to = row(&s, 2);
    mouse(&mut s, DOWN, to);
    assert_eq!(on(&s), Some(format!("@{third}")), "highlighted at the press");
    assert!(picked(&s).is_empty());
    mouse(&mut s, UP, to);
    assert_eq!((picked(&s), posts(&s).len()), (vec![format!("@{third}")], 0));
    assert!(s.d.app.typing_text(), "and the composer is written in still");
    // A tap on a trackpad lets go within a few milliseconds.
    let mut s = listed();
    let to = row(&s, 2);
    read(&mut s, vec![at(DOWN, to), at(UP, to)], 1, 8);
    assert_eq!(picked(&s), [format!("@{third}")]);
    // Dragged off and back, or let go on someone else: no one.
    for (drag, up) in [(3, 2), (2, 3)] {
        let mut s = listed();
        let (down, drag, up) = (row(&s, 2), row(&s, drag), row(&s, up));
        mouse(&mut s, DOWN, down);
        mouse(&mut s, MouseEventKind::Drag(MouseButton::Left), drag);
        mouse(&mut s, UP, up);
        assert!(picked(&s).is_empty() && s.d.app.mention_names().is_some());
    }
}

/// The highlight moved by a key while the button is down: letting go picks neither the one now
/// highlighted nor the one pressed.
#[test]
fn an_arrow_between_a_press_and_its_release_picks_no_one() {
    for by in ["down", "up", "x"] {
        let mut s = listed();
        let to = row(&s, 2);
        mouse(&mut s, DOWN, to);
        press(&mut s, by);
        mouse(&mut s, UP, to);
        assert!(picked(&s).is_empty(), "{by}: {}", composer(&s));
    }
}

/// A key kept for whom its syllable found is given up for a press or the wheel, too.
#[test]
fn a_press_or_the_wheel_right_after_a_kept_enter_picks_no_one_by_it() {
    for kind in [DOWN, MouseEventKind::ScrollDown] {
        let mut s = writing("backend");
        typed(&mut s, "@");
        // I: two people in the demo.
        mentions::read_after(&mut s, 80, vec![posting::ch('\u{C774}'), keys("\n").remove(0)]);
        let to = row(&s, 0);
        mentions::read_after(&mut s, 10, vec![at(kind, to)]);
        mentions::idle(&mut s, 200);
        assert!(picked(&s).is_empty(), "{kind:?}");
    }
}

#[test]
fn a_press_before_the_rows_settled_only_highlights() {
    for (wait, picks) in [(100, false), (300, false), (400, true)] {
        let mut s = writing("backend");
        typed(&mut s, "@");
        let (first, to) = (names(&s)[0].clone(), row(&s, 0));
        read(&mut s, vec![at(DOWN, to)], 1, wait);
        assert_eq!(on(&s), Some(format!("@{first}")));
        mouse(&mut s, UP, to);
        assert_eq!(!picked(&s).is_empty(), picks, "{wait} ms after it opened");
    }
}

#[test]
fn a_pasted_click_picks_no_one() {
    // The press and the release in one read, as pasted bytes come, alone or with more.
    for (before, at_once, gap) in [("", 2, 0), ("", 100, 0), ("xxxx", 100, 0), ("xxxx", 4, 2), ("xxxx", 1, 2)] {
        let mut s = listed();
        let to = row(&s, 1);
        let mut events = keys(before);
        events.extend([at(DOWN, to), at(UP, to)]);
        read(&mut s, events, at_once, gap);
        assert!(picked(&s).is_empty(), "{before:?}, {at_once} a read, {gap} ms apart");
    }
    // After a bracketed paste cut short.
    let mut s = listed();
    let to = row(&s, 1);
    read(&mut s, vec![Term::Paste("x".to_string())], 1, 50);
    for kind in [DOWN, UP] {
        read(&mut s, vec![at(kind, to)], 1, 20);
    }
    assert!(picked(&s).is_empty());
}

#[test]
fn a_press_outside_only_closes_the_list_and_sends_nothing() {
    let mut s = writing("backend");
    typed(&mut s, "hello @");
    s.d.now += LATER;
    let button = s.d.app.send_button(s.d.app.focused_pane().unwrap().handle()).expect("a Send button");
    let to = (button.x + 1, button.y);
    mouse(&mut s, DOWN, to);
    assert!(s.d.app.mention_names().is_none(), "closed");
    assert!(said(&s, Label::MentionNoOneClick), "and says so: {}", s.d.status_line());
    mouse(&mut s, UP, to);
    assert_eq!((composer(&s).as_str(), posts(&s).len()), ("hello @", 0));
    assert!(s.d.app.typing_text());
    // The button works again once it has shown a moment.
    s.d.now += LATER;
    mouse(&mut s, DOWN, to);
    mouse(&mut s, UP, to);
    assert_eq!(posts(&s).len(), 1);
    // Another conversation of the list panel: not opened by the press that closes the list.
    let mut s = listed();
    let was = s.d.app.focused_pane().unwrap().target().clone();
    mouse(&mut s, DOWN, (5, 12));
    mouse(&mut s, UP, (5, 12));
    assert_eq!(s.d.app.focused_pane().unwrap().target(), &was);
}

#[test]
fn the_wheel_scrolls_the_list_and_highlights_no_one_else() {
    let many = |people: &[User]| {
        (0..20).map(|i| person(people, &format!("U0ZQ{i:02}"), &format!("zq{i:02}"), &format!("Zq {i:02}"))).collect()
    };
    let mut s = with_people(many, "backend");
    typed(&mut s, "@zq");
    s.d.now += LATER;
    let (first, to) = (names(&s), row(&s, 3));
    assert_eq!((first.len(), on(&s).as_deref()), (8, Some("@Zq 00")));
    for _ in 0..3 {
        mouse(&mut s, MouseEventKind::ScrollDown, to);
    }
    assert_eq!((names(&s)[0].as_str(), on(&s)), ("Zq 03", None), "scrolled off, no one else is highlighted");
    // Whoever is not on screen is not picked: Enter brings them back first.
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!((picked(&s).len(), on(&s).as_deref()), (0, Some("@Zq 00")));
    s.d.now += LATER;
    enter(&mut s);
    assert_eq!(picked(&s), ["@Zq 00"]);
    // The wheel stops at both ends, and the arrows keep who is highlighted in view.
    let mut s = with_people(many, "backend");
    typed(&mut s, "@zq");
    (0..40).for_each(|_| mouse(&mut s, MouseEventKind::ScrollDown, to));
    assert_eq!(names(&s).last().map(String::as_str), Some("Zq 19"));
    (0..40).for_each(|_| mouse(&mut s, MouseEventKind::ScrollUp, to));
    assert_eq!(names(&s), first);
    (0..12).for_each(|_| press(&mut s, "down"));
    assert_eq!(on(&s).as_deref(), Some("@Zq 12"));
}

/// The keyboard went to another pane without a key (an answer closed or opened one): the next
/// key is that pane's, and nothing is picked into its draft.
#[test]
fn a_list_whose_pane_lost_the_keyboard_takes_no_key() {
    for next in ["tab", "enter", "down"] {
        let mut s = writing("backend");
        typed(&mut s, "@minsu");
        s.d.now += KEY;
        let other = posting::here(&writing("deploys"));
        s.d.app.open_beside(other.clone());
        assert!(s.d.app.mention_names().is_none(), "not shown over the other pane");
        press(&mut s, next);
        s.keys("i");
        assert!(s.d.app.open_panes().iter().all(|p| p.composer_mentions().is_empty()), "{next}");
        assert!(posts(&s).is_empty(), "{next}");
    }
}
