//! A click that closes what it was on, an answer of a question before a send or a row of a list over
//! the composer, ends there: the second click of a double click does nothing to what was behind, and
//! one types on in the composer as after a single click.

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

use pictures::{booted, open, reactions};
use posting::posts;
use ratatui::crossterm::event::{Event as Term, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::Command;
use slakio_core::model::Target;
use slakio_tui::app::PaneKind;
use slakio_tui::text::width;
use std::time::Duration;

const LEFT: MouseButton = MouseButton::Left;
/// Longer than a question's hold and every settle time.
const LATER: Duration = Duration::from_millis(1000);
const GAPS: [u64; 7] = [40, 90, 150, 300, 420, 600, 900];

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// `deploys` written in at `w`x`h`, full of messages with chips.
fn writing(w: u16, h: u16) -> Scripted {
    let mut s = booted(w, h, false);
    (s.b.caps.reactions, s.b.caps.messages) = (true, true);
    s.d.app.backend = Some(s.b.caps);
    s.accept_first_sends();
    let texts: Vec<String> = (0..20).map(|i| format!("message {i}")).collect();
    open(&mut s, texts.iter().map(|t| (t.as_str(), reactions(&["tada", "eyes"]))).collect());
    s.keys("i");
    s.d.screen();
    s
}

fn mouse(s: &mut Scripted, kind: MouseEventKind, at: (u16, u16)) {
    s.burst(vec![Term::Mouse(MouseEvent { kind, column: at.0, row: at.1, modifiers: KeyModifiers::NONE })]);
    s.d.screen();
}

fn click(s: &mut Scripted, at: (u16, u16)) {
    mouse(s, MouseEventKind::Down(LEFT), at);
    s.d.now += ms(30);
    mouse(s, MouseEventKind::Up(LEFT), at);
}

/// The middle of `words` on the screen.
fn place(s: &Scripted, words: &str) -> (u16, u16) {
    let screen = s.d.screen();
    let (y, line) = screen.lines().enumerate().find(|(_, l)| l.contains(words)).expect(words);
    ((width(&line[..line.find(words).unwrap()]) + width(words) / 2) as u16, y as u16)
}

/// What opens something with a click on `words` in it, by typing `text` (`asks`: and `Enter`).
struct Case {
    text: &'static str,
    asks: bool,
    words: &'static str,
}

const CASES: [Case; 4] = [
    Case { text: "hi @channel", asks: true, words: "[ Back to editing ]" },
    Case { text: "hi @channel", asks: true, words: "[ Send and notify ]" },
    Case { text: "hi :he", asks: false, words: ":heart:" },
    Case { text: "hi @", asks: false, words: "@" },
];

/// `case` open, and where to click: in the list of people, its second row.
fn opened(case: &Case, w: u16, h: u16) -> (Scripted, (u16, u16)) {
    let mut s = writing(w, h);
    for c in case.text.chars() {
        s.type_text(c.encode_utf8(&mut [0; 4]));
        s.d.screen();
    }
    s.d.now += LATER;
    if case.asks {
        s.keys("enter");
    }
    s.d.screen();
    let at = match case.words {
        "@" => s.d.app.mention_rect().map(|r| (r.x + 6, r.y + 2)).expect("the list of people"),
        words => place(&s, words),
    };
    s.d.now += LATER;
    (s, at)
}

/// Where the keyboard is, what is open and written, and what was sent.
#[derive(Debug, PartialEq)]
struct State {
    typing: bool,
    open: Vec<(PaneKind, Target)>,
    selected: Option<usize>,
    text: String,
    posts: usize,
    reactions: usize,
}

fn state(s: &Scripted) -> State {
    let panes = s.d.app.open_panes();
    State {
        typing: s.d.app.typing_text(),
        open: panes.iter().map(|p| (p.kind(), p.target().clone())).collect(),
        selected: s.d.pane(PaneKind::Conversation).expect("a pane").selected(),
        text: s.d.app.focused_pane().expect("a pane").composer_text().to_string(),
        posts: posts(s).len(),
        reactions: s.b.log.iter().chain(&s.b.held).filter(|r| matches!(r.command, Command::React { .. })).count(),
    }
}

#[test]
fn more_clicks_on_an_answer_or_a_row_change_nothing_and_one_types_on() {
    for (w, h) in [(80, 24), (120, 40)] {
        for case in &CASES {
            let once = {
                let (mut s, at) = opened(case, w, h);
                click(&mut s, at);
                let state = state(&s);
                assert!(state.typing, "{}: in the composer", case.words);
                assert_eq!((state.posts, state.reactions), (usize::from(case.words.contains("Send")), 0));
                state
            };
            for (gap, more) in GAPS.iter().flat_map(|g| [(*g, 1), (*g, 2)]) {
                let (mut s, at) = opened(case, w, h);
                let what = format!("{} at {w}x{h}, {more} more, {gap} ms apart", case.words);
                click(&mut s, at);
                for i in 0..more {
                    s.d.now += ms(gap);
                    // A hand is not still: the last lands a cell beside.
                    click(&mut s, (at.0 + i, at.1));
                }
                assert_eq!(state(&s), once, "{what}\n{}", s.d.screen());
                s.type_text("me too, thanks 1 2 3");
                let after = state(&s);
                assert_eq!(after, State { text: format!("{}me too, thanks 1 2 3", once.text), ..state(&s) }, "{what}");
                assert_eq!((after.posts, after.reactions), (once.posts, 0), "{what}");
            }
        }
    }
}

#[test]
fn a_click_meant_for_something_else_works_after_half_a_second() {
    for case in &CASES {
        // Anywhere: nothing within half a second.
        let (mut s, at) = opened(case, 120, 40);
        click(&mut s, at);
        let before = state(&s);
        let message = place(&s, "message 17");
        assert_ne!(message.1, at.1);
        s.d.now += ms(460);
        click(&mut s, message);
        assert_eq!(state(&s), before, "{}: too soon", case.words);
        // Then elsewhere, with no move reported.
        s.d.now += ms(20);
        click(&mut s, message);
        assert!(!s.d.app.typing_text() && state(&s).selected.is_some(), "{}: elsewhere", case.words);
        // On the same place once the pointer was off it.
        let (mut s, at) = opened(case, 120, 40);
        click(&mut s, at);
        s.d.now += ms(600);
        mouse(&mut s, MouseEventKind::Moved, (at.0, at.1 - 3));
        mouse(&mut s, MouseEventKind::Moved, at);
        click(&mut s, at);
        assert!(!s.d.app.typing_text(), "{}: back on it", case.words);
    }
}

/// The place of a row clicked counts for a moment only: a menu opens there again, the pointer still.
#[test]
fn a_menu_opens_again_on_the_place_of_the_row_clicked_last() {
    let mut s = writing(120, 40);
    s.keys("esc");
    let menu = |s: &mut Scripted, at| {
        mouse(s, MouseEventKind::Down(MouseButton::Right), at);
        mouse(s, MouseEventKind::Up(MouseButton::Right), at);
        s.d.app.message_menu().is_some()
    };
    let from = place(&s, "message 14");
    assert!(menu(&mut s, from));
    let row = place(&s, "Copy the selected");
    s.d.now += LATER;
    click(&mut s, row);
    assert!(s.d.app.message_menu().is_none(), "copied");
    s.d.now += ms(600);
    mouse(&mut s, MouseEventKind::ScrollUp, row);
    s.d.now += ms(600);
    assert!(menu(&mut s, row), "{}", s.d.screen());
}

/// Nor is a row of a list dead: the same one is picked again after a second, the pointer still.
#[test]
fn a_row_is_picked_again_on_the_same_place_a_second_later() {
    // BUL, fire.
    let bul = "\u{BD88}";
    let mut s = writing(120, 40);
    let mut last = None;
    for text in [format!(":{bul}"), format!(" :{bul}")] {
        for c in text.chars() {
            s.type_text(c.encode_utf8(&mut [0; 4]));
            s.d.screen();
        }
        s.d.now += LATER;
        let r = s.d.app.mention_rect().expect("the list");
        let at = last.unwrap_or((r.x + 4, r.y + 1));
        assert!(r.contains(at.into()), "the same place");
        click(&mut s, at);
        assert!(s.d.app.mention_rect().is_none(), "picked");
        last = Some(at);
    }
    assert_eq!(state(&s).text.matches("\u{1F525}").count(), 2, "{}", state(&s).text);
}
