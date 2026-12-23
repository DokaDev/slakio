//! Mouse buttons in pasted input, over a scripted backend: a paste without bracketed paste
//! holding clicks (a right-click on a message and a click on its menu's reaction row, or a click
//! on a message) presses nothing, opens no menu, selects nothing and keeps the composer's
//! keyboard, so the bytes after them stay text; and a row of the message menu that writes runs
//! only on a release read apart from its press. A hand's clicks, read as a hand makes them, still
//! do what they do.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "support/posting.rs"]
mod posting;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[path = "support/scripted.rs"]
mod scripted;

use pictures::{open, reactions};
use posting::{answer_post, refused};
use ratatui::crossterm::event::{
    Event as Term, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use scripted::Scripted;
use slakio_core::backend::{Command, FailKind, Request};
use slakio_core::i18n::{I18n, Label, Lang};
use slakio_tui::app::query::PaneKind;
use std::time::Duration;

/// Booted with reactions and messages on, `deploys` open with "first" and "hello" (reacted
/// `tada` by others), "hello" selected, its composer written in.
fn writing() -> Scripted {
    let mut s = Scripted::connected(true);
    (s.b.caps.reactions, s.b.caps.messages) = (true, true);
    s.d.app.connect(s.b.caps);
    s.pump();
    while !s.b.held.is_empty() {
        s.b.answer(0);
        s.pump();
    }
    open(&mut s, vec![("first", Vec::new()), ("hello", reactions(&["tada"]))]);
    s.d.app.select_message(1);
    s.keys("i");
    assert!(s.d.app.typing_text(), "in the composer");
    s.d.screen();
    s
}

/// Every write the backend got (held or carried out): a reaction (its name, added) or a post.
fn writes(s: &Scripted) -> Vec<String> {
    let of = |r: &Request| match &r.command {
        Command::React { name, add, .. } => Some(format!("{} {add}", name.as_str())),
        Command::Post(_) => Some("a post".to_string()),
        _ => None,
    };
    s.b.log.iter().chain(&s.b.held).filter_map(of).collect()
}

/// `events` read in one burst, run as the binary's loop runs them: taken whole, then an event a
/// turn, the backend's turn and a frame between, all at the time they were read.
fn read_together(s: &mut Scripted, events: Vec<Term>) {
    s.d.app.take_events(events, s.d.now);
    while s.d.app.next_event(s.d.now).is_some() {
        s.pump();
        s.d.screen();
    }
}

/// `text` as keys, as a paste without bracketed paste brings it.
fn keys(text: &str) -> Vec<Term> {
    text.chars().map(|c| Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))).collect()
}

fn button(kind: MouseEventKind, (column, row): (u16, u16)) -> Term {
    Term::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE })
}

/// A press of `b` at `at` and its release there.
fn click(b: MouseButton, at: (u16, u16)) -> Vec<Term> {
    vec![button(MouseEventKind::Down(b), at), button(MouseEventKind::Up(b), at)]
}

/// A hand's click of `b` at `at`: the press, and the release in a later read.
fn by_hand(s: &mut Scripted, b: MouseButton, at: (u16, u16)) {
    read_together(s, vec![button(MouseEventKind::Down(b), at)]);
    s.d.now += Duration::from_millis(80);
    read_together(s, vec![button(MouseEventKind::Up(b), at)]);
}

/// A cell of message `i` of the conversation, as drawn.
fn message_at(s: &Scripted, i: usize) -> (u16, u16) {
    let rows = s.d.pane(PaneKind::Conversation).expect("a pane").drawn_rows();
    (60, rows.into_iter().find(|r| r.0 == i).expect("the message drawn").1)
}

/// A cell of the open menu's row that shows `text`.
fn menu_row(s: &mut Scripted, text: &str) -> (u16, u16) {
    let screen = s.d.screen();
    let (y, line) = screen.lines().enumerate().find(|(_, l)| l.contains(text)).expect("the row");
    (line.chars().take_while(|c| *c != ':').count() as u16, y as u16)
}

fn composer(s: &Scripted) -> String {
    s.d.app.focused_pane().expect("a pane").composer_text().to_string()
}

fn selected(s: &Scripted) -> Option<usize> {
    s.d.pane(PaneKind::Conversation).expect("a pane").selected()
}

#[test]
fn a_paste_holding_a_right_click_and_a_click_on_the_menus_reaction_row_writes_nothing() {
    // Where the menu's eyes row comes, the composer as the paste would leave it: found by hand.
    let mut probe = writing();
    for ev in keys("pasted words") {
        probe.d.app.handle_event(ev, probe.d.now);
    }
    let hello = message_at(&probe, 1);
    by_hand(&mut probe, MouseButton::Right, hello);
    assert!(probe.d.app.message_menu().is_some(), "a right-click by hand opens the menu");
    let eyes = menu_row(&mut probe, ":eyes:");
    // All of it in one paste, as keys.
    let mut s = writing();
    assert_eq!(message_at(&s, 1), hello);
    let mut pasted = keys("pasted words");
    pasted.extend(click(MouseButton::Right, hello));
    pasted.extend(click(MouseButton::Left, eyes));
    read_together(&mut s, pasted);
    assert_eq!(writes(&s), Vec::<String>::new());
    assert!(s.d.app.message_menu().is_none(), "no menu opened");
    assert!(s.d.app.typing_text(), "still in the composer");
    assert_eq!((composer(&s), selected(&s)), ("pasted words".to_string(), Some(1)));
}

#[test]
fn a_click_on_the_menus_reaction_row_read_in_one_piece_writes_nothing_and_by_hand_writes() {
    let mut s = writing();
    let hello = message_at(&s, 1);
    by_hand(&mut s, MouseButton::Right, hello);
    assert!(s.d.app.message_menu().is_some(), "a right-click by hand opens the menu");
    let eyes = menu_row(&mut s, ":eyes:");
    // The press and its release read together, as typed or pasted bytes bring them.
    read_together(&mut s, click(MouseButton::Left, eyes));
    assert_eq!(writes(&s), Vec::<String>::new());
    assert!(s.d.app.message_menu().is_some(), "the menu stays");
    // A hand's click on the row runs it.
    s.d.now += Duration::from_millis(600);
    by_hand(&mut s, MouseButton::Left, eyes);
    assert_eq!(writes(&s), ["eyes true"]);
    assert!(s.d.app.message_menu().is_none());
}

#[test]
fn a_paste_holding_a_click_on_a_message_then_m1_types_m1_in_the_composer() {
    for b in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        let mut s = writing();
        let mut pasted = keys("pasted words");
        pasted.extend(click(b, message_at(&s, 0)));
        pasted.extend(keys("m1"));
        read_together(&mut s, pasted);
        assert_eq!(writes(&s), Vec::<String>::new(), "{b:?}");
        assert!(s.d.app.typing_text() && s.d.app.message_menu().is_none(), "{b:?}: still in the composer");
        assert_eq!((composer(&s), selected(&s)), ("pasted wordsm1".to_string(), Some(1)), "{b:?}");
    }
}

#[test]
fn a_click_on_a_message_still_selects_it_and_leaves_the_composer() {
    // Read in one piece (a busy loop reads a hand's click so; no pasted input).
    let mut s = writing();
    let (first, hello) = (message_at(&s, 0), message_at(&s, 1));
    read_together(&mut s, click(MouseButton::Left, first));
    assert_eq!(selected(&s), Some(0));
    assert!(!s.d.app.typing_text(), "out of the composer");
    // The press, and the release in a later read.
    s.d.now += Duration::from_millis(600);
    by_hand(&mut s, MouseButton::Left, hello);
    assert_eq!(selected(&s), Some(1));
    assert_eq!(writes(&s), Vec::<String>::new());
}

/// What a pasted click aims at, and where its presses go.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Aim {
    /// The Send button, the composer holding `hello`.
    Send,
    /// The message's `tada` chip.
    Chip,
    /// The message's menu by a right-click, then its `eyes` row.
    Menu,
    /// An emoji of the open picker.
    Picker,
    /// The menu of a message refused, by a right-click on its row, then its "Send again".
    Again,
}

impl Aim {
    /// It posts a message: its click waits for the pointer to rest after a paste.
    fn posts(self) -> bool {
        matches!(self, Self::Send | Self::Again)
    }
}

/// Ready for a click at `aim`: the app, and the buttons' events.
fn aimed(aim: Aim) -> (Scripted, Vec<Term>) {
    let mut s = writing();
    s.accept_first_sends();
    let hello = message_at(&s, 1);
    let left = |at| click(MouseButton::Left, at);
    let events = match aim {
        Aim::Send => {
            s.type_text("hello");
            left(cell(&s, "\u{21B5} Send"))
        }
        Aim::Chip => left(cell(&s, "\u{1F389}")),
        Aim::Menu => {
            let mut probe = writing();
            by_hand(&mut probe, MouseButton::Right, hello);
            let eyes = menu_row(&mut probe, ":eyes:");
            [click(MouseButton::Right, hello), left(eyes)].concat()
        }
        Aim::Picker => {
            s.keys("esc e");
            left(listed(&s))
        }
        Aim::Again => {
            s.type_text("refused words");
            s.keys("enter");
            answer_post(&mut s, refused(FailKind::Api { code: "not_in_channel".to_string() }), None);
            // The warning that it was refused gone: it outweighs a notice.
            s.d.now += Duration::from_secs(10);
            s.d.screen();
            let (x, y) = cell(&s, "refused words");
            let at = (x + 1, y);
            by_hand(&mut s, MouseButton::Right, at);
            let again = left(menu_row_of(&s, "Send again"));
            s.keys("esc i");
            [click(MouseButton::Right, at), again].concat()
        }
    };
    s.d.screen();
    s.d.now += Duration::from_secs(1);
    (s, events)
}

/// The first cell on screen that shows `text` (the last row it is on).
fn cell(s: &Scripted, text: &str) -> (u16, u16) {
    let screen = s.d.screen();
    let (y, line) = screen.lines().enumerate().filter(|(_, l)| l.contains(text)).last().expect(text);
    (slakio_tui::text::width(line.split(text).next().unwrap()) as u16, y as u16)
}

/// `events` by hand, each in a read of its own.
fn one_by_one(s: &mut Scripted, events: Vec<Term>) {
    for ev in events {
        s.d.now += Duration::from_millis(80);
        read_together(s, vec![ev]);
    }
}

fn moved(to: &Term) -> Term {
    let Term::Mouse(m) = to else { panic!("a mouse event") };
    Term::Mouse(MouseEvent { kind: MouseEventKind::Moved, ..*m })
}

const AIMS: [Aim; 5] = [Aim::Send, Aim::Chip, Aim::Menu, Aim::Picker, Aim::Again];

#[test]
fn a_pasted_click_writes_nothing_whole_split_or_padded() {
    let texts = [
        ("a bracketed paste cut short", vec![Term::Paste("pasted".into())]),
        ("keys", keys("pasted words")),
        ("pointer bytes only", Vec::new()),
    ];
    // Moves in each read, reads of moves only before the buttons, and ms between reads.
    let splits = [
        (0, 0, 2),
        (0, 0, 10),
        (0, 0, 50),
        (2, 0, 10),
        (2, 1, 150),
        (10, 30, 2),
        (10, 30, 10),
        (10, 30, 50),
        (20, 3, 10),
        (20, 30, 50),
    ];
    for aim in AIMS {
        for (what, first) in &texts {
            let (mut s, events) = aimed(aim);
            if !first.is_empty() {
                let before = writes(&s);
                read_together(&mut s, [first.clone(), events.clone()].concat());
                assert_eq!(writes(&s), before, "{aim:?}, {what}, whole");
            }
            for (pad, between, gap) in splits {
                // Pointer bytes alone show a paste only by how many come in a read.
                if first.is_empty() && pad < 17 {
                    continue;
                }
                let (mut s, events) = aimed(aim);
                let before = writes(&s);
                let pads = vec![moved(&events[0]); pad];
                let mut reads = vec![[pads.clone(), first.clone()].concat()];
                reads.extend(vec![pads.clone(); between]);
                reads.extend(events.into_iter().map(|ev| [pads.clone(), vec![ev]].concat()));
                for read in reads {
                    read_once(&mut s, read);
                    s.d.now += Duration::from_millis(gap);
                }
                assert_eq!(writes(&s), before, "{aim:?}, {what}, {pad} moves, {between} reads, {gap} ms");
            }
        }
        // The same buttons by hand write.
        let (mut s, events) = aimed(aim);
        let before = writes(&s).len();
        one_by_one(&mut s, events);
        assert_eq!(writes(&s).len(), before + 1, "{aim:?} by hand");
    }
}

#[test]
fn padding_before_a_pasted_button_read_alone_does_not_free_it() {
    for aim in AIMS {
        for (pad, gap) in [(5, 2), (5, 10), (10, 2), (10, 10), (10, 50), (16, 100)] {
            let (mut s, events) = aimed(aim);
            let before = writes(&s);
            let pads = vec![moved(&events[0]); pad];
            let mut reads = vec![vec![Term::Paste("pasted".into())]];
            reads.extend(vec![pads; 60]);
            reads.extend(events.into_iter().map(|ev| vec![ev]));
            for read in reads {
                read_once(&mut s, read);
                s.d.now += Duration::from_millis(gap);
            }
            assert_eq!(writes(&s), before, "{aim:?}, {pad} moves every {gap} ms");
        }
    }
}

/// Reads no faster than a hand's, for a second after a paste, then the buttons: `(moves a read,
/// ms between reads)`. A hand moving on from a paste makes the same.
const SLOW: [(usize, u64); 9] =
    [(1, 20), (1, 50), (1, 100), (1, 150), (3, 50), (5, 80), (10, 130), (16, 170), (16, 199)];

#[test]
fn a_click_that_posts_waits_for_the_pointer_to_rest_after_a_paste_and_says_so() {
    for lang in [Lang::En, Lang::Ko] {
        for aim in AIMS.into_iter().filter(|a| a.posts()) {
            for (first, what) in [(vec![Term::Paste("pasted".into())], "bracketed"), (keys("pasted"), "keys")] {
                for (pad, gap) in SLOW {
                    let (mut s, events) = aimed(aim);
                    let before = writes(&s).len();
                    s.d.app.i18n = I18n::new(lang);
                    s.d.screen();
                    let mut reads = vec![first.clone()];
                    reads.extend(vec![vec![moved(&events[0]); pad]; 1000 / gap as usize]);
                    reads.extend(events.iter().cloned().map(|ev| vec![ev]));
                    for read in reads {
                        read_once(&mut s, read);
                        s.d.now += Duration::from_millis(gap);
                    }
                    let case = format!("{aim:?} after {what}, {pad} moves every {gap} ms");
                    assert_eq!(writes(&s).len(), before, "{case}");
                    let words = s.d.app.i18n.label(Label::WritePastedClick).to_string();
                    let notice = s.d.app.notice(s.d.now).map(|n| s.d.app.i18n.msg(&n.msg).to_string());
                    assert_eq!(notice, Some(words), "{case}");
                    // Rested, the same click posts (the menu is open already).
                    s.d.now += Duration::from_secs(1);
                    let last = events.len() - 2;
                    one_by_one(&mut s, events[last..].to_vec());
                    assert_eq!(writes(&s).len(), before + 1, "{case}: rested");
                }
            }
        }
    }
}

/// The row of a message refused selected, the palette open with `typed`.
fn palette_over_a_refused_row(typed: &str) -> Scripted {
    let mut s = writing();
    s.accept_first_sends();
    s.type_text("refused words");
    s.keys("enter");
    answer_post(&mut s, refused(FailKind::Api { code: "not_in_channel".to_string() }), None);
    s.keys("esc G j j");
    assert!(s.d.app.selected_echo().is_some(), "the refused row is selected");
    // The warning that it was refused gone: it outweighs a notice.
    s.d.now += Duration::from_secs(10);
    s.keys(":");
    s.type_text(typed);
    s.d.screen();
    s.d.now += Duration::from_secs(1);
    s
}

#[test]
fn a_click_on_the_palettes_send_again_waits_for_the_pointer_to_rest_after_a_paste() {
    // By hand it sends again.
    let mut s = palette_over_a_refused_row("again");
    let entry = click(MouseButton::Left, menu_row_of(&s, "Send again"));
    one_by_one(&mut s, entry);
    assert_eq!(writes(&s), ["a post", "a post"], "by hand");
    // The paste ends the word that finds the entry.
    for (pad, gap) in SLOW {
        let mut s = palette_over_a_refused_row("aga");
        read_once(&mut s, vec![Term::Paste("in".into())]);
        let entry = click(MouseButton::Left, menu_row_of(&s, "Send again"));
        let mut reads = vec![vec![moved(&entry[0]); pad]; 1000 / gap as usize];
        reads.extend(entry.into_iter().map(|ev| vec![ev]));
        for read in reads {
            s.d.now += Duration::from_millis(gap);
            read_once(&mut s, read);
        }
        assert_eq!(writes(&s), ["a post"], "{pad} moves every {gap} ms");
        let notice = s.d.app.notice(s.d.now).map(|n| s.d.app.i18n.msg(&n.msg).to_string());
        assert_eq!(notice.as_deref(), Some("Looked like a paste: click again"), "{pad} moves every {gap} ms");
    }
}

#[test]
fn any_other_click_works_once_the_paste_is_over_while_the_pointer_moves_on() {
    for aim in AIMS.into_iter().filter(|a| !a.posts()) {
        for (first, what) in [(vec![Term::Paste("pasted".into())], "bracketed"), (keys("pasted"), "keys")] {
            for gap in [20, 50, 100, 150] {
                let (mut s, events) = aimed(aim);
                // The picker's search takes the words: ones that find the emoji.
                let first = if aim == Aim::Picker { vec![Term::Paste("tada".into())] } else { first.clone() };
                read_together(&mut s, first);
                for _ in 0..1000 / gap {
                    s.d.now += Duration::from_millis(gap);
                    read_once(&mut s, vec![moved(&events[0])]);
                }
                let events = if aim == Aim::Picker { click(MouseButton::Left, listed(&s)) } else { events };
                one_by_one(&mut s, events);
                assert_eq!(writes(&s).len(), 1, "{aim:?} after {what}, a move every {gap} ms");
            }
        }
    }
}

/// The first `tada` the open picker lists (it hangs over the messages).
fn listed(s: &Scripted) -> (u16, u16) {
    let screen = s.d.screen();
    let (y, line) = screen.lines().enumerate().find(|(_, l)| l.contains("\u{1F389}")).expect("tada listed");
    (slakio_tui::text::width(line.split("\u{1F389}").next().unwrap()) as u16, y as u16)
}

/// A cell of the open menu's row that shows `text`.
fn menu_row_of(s: &Scripted, text: &str) -> (u16, u16) {
    let (x, y) = cell(s, text);
    (x + 1, y)
}

/// [`read_together`] with a frame after the read only.
fn read_once(s: &mut Scripted, events: Vec<Term>) {
    s.d.app.handle_events(events, s.d.now);
    s.pump();
    s.d.screen();
}
