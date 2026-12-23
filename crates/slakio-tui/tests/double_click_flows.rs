//! A double click on a row of a list that closes at the first click: the second lands on what was
//! under it, a reaction chip or the strip of actions, and does nothing there. In the lists over the
//! composer (`:`, `@`), a message's menu, the reaction picker and a question before a send.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[expect(dead_code, reason = "this file answers every request")]
#[path = "support/scripted.rs"]
mod scripted;

use pictures::{booted, open, reactions};
use ratatui::crossterm::event::{Event as Term, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use scripted::Scripted;
use slakio_core::backend::Command;
use slakio_tui::app::PaneKind;
use std::time::Duration;

/// Longer than every settle time.
const LATER: Duration = Duration::from_millis(600);

fn mouse(s: &mut Scripted, kind: MouseEventKind, at: (u16, u16)) {
    s.d.app.handle_event(
        Term::Mouse(MouseEvent { kind, column: at.0, row: at.1, modifiers: KeyModifiers::NONE }),
        s.d.now,
    );
    s.pump();
    s.d.screen();
}

/// `deploys` on a screen `h` high, `hello` reacted to and selected; and where its chips and its strip
/// can be clicked. With `all`, every message is reacted to with each emoji the menu offers, so that
/// one more reaction moves no chip; and where the first chips of each can be clicked.
fn ready(h: u16, all: bool) -> (Scripted, Vec<(u16, u16)>) {
    let mut s = booted(120, h, false);
    (s.b.caps.reactions, s.b.caps.messages) = (true, true);
    s.d.app.backend = Some(s.b.caps);
    let offered: &[&str] = if all { &["+1", "white_check_mark", "pray", "eyes", "tada"] } else { &[] };
    let line = |i: usize| (["one", "two", "three", "four", "five", "six"][i], reactions(offered));
    let mut lines: Vec<_> = (0..6).map(line).collect();
    lines.insert(3, ("hello", reactions(if all { offered } else { &["tada", "eyes", "fire"] })));
    open(&mut s, lines);
    s.d.app.select_message(3);
    s.d.screen();
    s.d.now += LATER;
    s.d.screen();
    let pane = s.d.pane(PaneKind::Conversation).expect("a pane");
    let spots = pane.tip_spots().into_iter().chain(pane.strip_spots().into_iter().filter(|_| !all));
    let mut at: Vec<_> = spots.map(|t| (t.x0 + 1, t.y)).collect();
    if all {
        at.retain(|(x, _)| *x < 50);
    }
    (s, at)
}

/// The reactions sent.
fn sent(s: &Scripted) -> usize {
    s.b.log.iter().chain(&s.b.held).filter(|r| matches!(r.command, Command::React { .. })).count()
}

/// The popup under the title `title`, by its border on the screen.
fn popup(s: &Scripted, title: &str) -> Option<Rect> {
    let screen = s.d.screen();
    let (y, line) = screen.lines().enumerate().find(|(_, l)| l.contains(title))?;
    let x = line[..line.find(title)?].chars().count() as u16;
    let w = line[line.find(title)?..].chars().position(|c| c == '\u{256E}')? as u16 + 1;
    let bottom = screen.lines().skip(y).position(|l| l.chars().nth(usize::from(x)) == Some('\u{2570}'))? as u16;
    Some(Rect::new(x, y as u16, w, bottom + 1))
}

/// Open a list with `open`, on screens of every height, and double click each place of a chip or the
/// strip that it covers. How many places those were; the first click may send `own` reactions, the
/// second none. `all` as [`ready`] takes it.
fn double_clicks(open: impl Fn(&mut Scripted) -> Option<Rect>, own: usize, all: bool) -> usize {
    let mut tried = 0;
    for h in (14..40).step_by(3) {
        let places = ready(h, all).1.len();
        for i in 0..places {
            let (mut s, at) = ready(h, all);
            let at = at[i];
            let Some(rect) = open(&mut s).filter(|r| r.contains(Position::new(at.0, at.1))) else { continue };
            s.d.now += LATER;
            s.d.screen();
            mouse(&mut s, MouseEventKind::Moved, at);
            let [first, both] = [50, 80].map(|gap| {
                s.d.now += Duration::from_millis(gap);
                mouse(&mut s, MouseEventKind::Down(MouseButton::Left), at);
                s.d.now += Duration::from_millis(40);
                mouse(&mut s, MouseEventKind::Up(MouseButton::Left), at);
                // What it sent, and what is selected and written in.
                let selected = s.d.pane(PaneKind::Conversation).expect("a pane").selected();
                (sent(&s), selected, s.d.app.typing_text())
            });
            let place = format!("at {at:?} in {rect:?}, {h} high");
            assert!(first.0 <= own, "{} sent by the first click {place}\n{}", first.0, s.d.screen());
            assert_eq!(both, first, "the second click did something {place}\n{}", s.d.screen());
            tried += 1;
        }
    }
    tried
}

#[test]
fn a_double_click_on_a_list_over_the_composer_reaches_nothing_behind_it() {
    for text in [":he", "@"] {
        let tried = double_clicks(
            |s| {
                s.keys("i");
                for c in text.chars() {
                    s.d.type_text(c.encode_utf8(&mut [0; 4]));
                    s.d.now += Duration::from_millis(100);
                    s.d.screen();
                }
                s.d.app.mention_rect()
            },
            0,
            false,
        );
        assert!(tried > 10, "{text}: {tried}");
    }
}

/// Its own row may react: once.
#[test]
fn a_double_click_on_the_reaction_picker_reaches_nothing_behind_it() {
    let tried = double_clicks(
        |s| {
            s.keys("e");
            popup(s, "\u{256D} React ")
        },
        1,
        true,
    );
    assert!(tried > 3, "{tried}");
}

/// Opened from every message. Its rows may react, once.
#[test]
fn a_double_click_on_a_message_s_menu_reaches_nothing_behind_it() {
    let from = |message: usize| {
        double_clicks(
            |s| {
                let pane = s.d.pane(PaneKind::Conversation).expect("a pane");
                let y = pane.drawn_rows().into_iter().find(|(m, _)| *m == message)?.1;
                let x = pane.tip_spots()[0].x0;
                mouse(s, MouseEventKind::Down(MouseButton::Right), (x, y));
                mouse(s, MouseEventKind::Up(MouseButton::Right), (x, y));
                // Its rows: from the key before the first label in letters, down to the last.
                let rows = s.d.app.menu_rows();
                let (above, (_, label)) = rows.iter().enumerate().find(|(_, (_, l))| l.is_ascii())?;
                let screen = s.d.screen();
                let (y, line) = screen.lines().enumerate().find(|(_, l)| l.contains(label.as_str()))?;
                let x = line[..line.find(label.as_str())?].chars().count();
                Some(Rect::new(x as u16 - 6, (y - above) as u16, 20, rows.len() as u16))
            },
            1,
            true,
        )
    };
    let tried: Vec<usize> = (0..7).map(from).collect();
    assert!(tried.iter().sum::<usize>() > 30 && tried.iter().filter(|n| **n > 0).count() > 3, "{tried:?}");
}

#[test]
fn a_double_click_on_the_way_back_from_a_send_question_reaches_nothing_behind_it() {
    let words = "[ Back to editing ]";
    let tried = double_clicks(
        |s| {
            s.keys("i");
            s.d.type_text("all @channel");
            s.d.now += LATER;
            s.keys("enter");
            let screen = s.d.screen();
            let (y, line) = screen.lines().enumerate().find(|(_, l)| l.contains(words)).expect("asked");
            let x = line[..line.find(words)?].chars().count() as u16;
            Some(Rect::new(x, y as u16, words.len() as u16, 1))
        },
        0,
        true,
    );
    assert!(tried > 1, "{tried}");
}
