//! A thread pane's close button: a `×` on its top border before the corner (`─ × ╮`), tinted
//! under the pointer. A click on it closes the pane as `Ctrl+W` does from it, the keyboard going
//! where `Ctrl+W` sends it; the title is cut before it and a click on the title closes nothing.
//! A conversation pane has none, nor a pane too narrow for it.

#[path = "support/demo.rs"]
mod demo;

use demo::Demo;
use ratatui::crossterm::event::{MouseButton, MouseEventKind};
use ratatui::layout::Rect;
use slakio_tui::app::PaneKind;
use slakio_tui::screen;

const SIZES: [(u16, u16); 2] = [(80, 24), (120, 40)];

/// The demo at `w` × `h`, `long-threads` open and its oldest thread in the thread panel.
fn threaded((w, h): (u16, u16)) -> Demo {
    let mut d = Demo::new(w, h);
    d.open("long-threads");
    d.keys("g g enter");
    d.screen();
    assert!(d.pane(PaneKind::Thread).is_some(), "the thread panel");
    d
}

fn thread(d: &Demo) -> Rect {
    d.pane_area(PaneKind::Thread).expect("the thread panel on screen")
}

fn click(d: &mut Demo, x: u16, y: u16) {
    d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    d.screen();
}

/// The text of row `y` from column `a` to `b`.
fn cells(d: &Demo, y: u16, a: u16, b: u16) -> String {
    let buf = d.buffer();
    (a..b).map(|x| buf[(x, y)].symbol().to_string()).collect()
}

#[test]
fn the_thread_pane_has_a_close_button_before_its_corner_and_the_title_stops_short_of_it() {
    for size in SIZES {
        let d = threaded(size);
        let r = thread(&d);
        assert_eq!(cells(&d, r.y, r.right() - 5, r.right()), "─ × ╮", "{size:?}");
        // The title is on the border, cut before the button: the rest of the row is dashes.
        let row = cells(&d, r.y, r.x, r.right() - 5);
        assert!(row.contains("⤷"), "{size:?}: the title: {row}");
        let main = d.pane_area(PaneKind::Conversation).expect("the conversation");
        let top = cells(&d, main.y, main.x, main.right());
        assert!(!top.contains('×'), "{size:?}: a conversation pane has none: {top}");
    }
}

#[test]
fn a_long_title_is_cut_before_the_close_button() {
    // At 80 columns the thread panel is narrow; a channel with a long name gives a title that
    // would reach the button whole: it is cut with `…` before it, and the button stays whole.
    let mut d = Demo::new(80, 30);
    d.open("feed-customer-161");
    d.screen();
    // A message of it with replies, on screen as the wheel goes up.
    let a = d.pane_area(PaneKind::Conversation).unwrap();
    let mut at = None;
    for _ in 0..40 {
        at = d.screen().lines().enumerate().find_map(|(y, l)| {
            let x = l.chars().position(|c| c == '⤷')?;
            (y > 0 && l.contains(" repl")).then_some((x as u16, y as u16))
        });
        if at.is_some() {
            break;
        }
        d.mouse(MouseEventKind::ScrollUp, a.x + 5, a.y + 5);
    }
    let (x, y) = at.expect("a thread");
    click(&mut d, x + 2, y);
    let r = thread(&d);
    assert!(r.width >= screen::CLOSE_MIN_WIDTH, "{r:?}");
    assert_eq!(cells(&d, r.y, r.right() - 5, r.right()), "─ × ╮", "{}", d.screen());
    let title = cells(&d, r.y, r.x, r.right() - 5);
    assert!(title.contains("#feed-") && title.contains('…'), "cut: {title}");
}

#[test]
fn a_narrow_pane_has_no_close_button() {
    assert_eq!(screen::close_button(Rect::new(0, 0, screen::CLOSE_MIN_WIDTH - 1, 10)), None);
    assert_eq!(screen::close_button(Rect::new(4, 2, 30, 1)), None, "too low");
    let at = screen::close_button(Rect::new(4, 2, screen::CLOSE_MIN_WIDTH, 10));
    assert_eq!(at, Some(Rect::new(4 + screen::CLOSE_MIN_WIDTH - 3, 2, 1, 1)));
}

#[test]
fn the_close_button_is_tinted_under_the_pointer_and_not_once_it_leaves() {
    for size in SIZES {
        let mut d = threaded(size);
        let r = thread(&d);
        let (x, y) = (r.right() - 3, r.y);
        let focused = d.focused_kind() == Some(PaneKind::Thread);
        let plain = d.app.theme.pane_close(focused, false);
        let tinted = d.app.theme.pane_close(focused, true);
        assert_ne!(plain, tinted);
        let style = |d: &Demo| d.buffer()[(x, y)].style();
        assert_eq!(style(&d).fg, plain.fg, "{size:?}: not hovered");
        assert!(d.mouse(MouseEventKind::Moved, x, y), "{size:?}: onto it draws");
        assert_eq!(style(&d).fg, tinted.fg, "{size:?}: hovered");
        assert_eq!(style(&d).add_modifier, tinted.add_modifier, "{size:?}");
        // The blank beside it is not the button.
        assert!(d.mouse(MouseEventKind::Moved, x - 1, y), "{size:?}: off it draws");
        assert_eq!(style(&d).fg, plain.fg, "{size:?}: left: plain again");
    }
}

#[test]
fn a_click_on_the_close_button_closes_the_thread_pane_as_ctrl_w_does() {
    for size in SIZES {
        // Ctrl+W from the thread pane.
        let mut keys = threaded(size);
        let r = thread(&keys);
        click(&mut keys, r.x + 3, r.y + 2);
        assert_eq!(keys.focused_kind(), Some(PaneKind::Thread));
        keys.keys("ctrl+w");
        keys.screen();
        // The button, with the keyboard on the conversation, then on the thread.
        for on_thread in [false, true] {
            let mut d = threaded(size);
            let r = thread(&d);
            if on_thread {
                click(&mut d, r.x + 3, r.y + 2);
                assert_eq!(d.focused_kind(), Some(PaneKind::Thread));
            } else {
                let main = d.pane_area(PaneKind::Conversation).unwrap();
                click(&mut d, main.x + 3, main.y + 2);
                assert_eq!(d.focused_kind(), Some(PaneKind::Conversation));
            }
            click(&mut d, r.right() - 3, r.y);
            assert!(d.pane(PaneKind::Thread).is_none(), "{size:?}: closed");
            assert_eq!(d.focused_kind(), keys.focused_kind(), "{size:?}: where Ctrl+W sends the keyboard");
            assert_eq!(d.app.open_panes().len(), keys.app.open_panes().len(), "{size:?}");
            assert!(d.pane(PaneKind::Conversation).is_some(), "{size:?}: the conversation stays");
        }
    }
}

#[test]
fn a_click_on_the_title_or_beside_the_button_closes_nothing() {
    for size in SIZES {
        let mut d = threaded(size);
        let r = thread(&d);
        for x in [r.x + 3, r.right() - 4, r.right() - 2] {
            d.now += std::time::Duration::from_secs(2);
            click(&mut d, x, r.y);
            assert!(d.pane(PaneKind::Thread).is_some(), "{size:?}: column {x} closes nothing");
        }
    }
}
