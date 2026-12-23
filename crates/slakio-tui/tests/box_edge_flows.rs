//! A box drawn over the screen (a hover tip, the reactions popup) keeps its border on every row
//! when its left or right edge cuts a wide character: the character is blanked, since a terminal
//! draws it whole over the border's cell. Inside the box the text is the same, no picture cell is
//! restyled, and once the box closes the screen is the same as before it opened.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "the shared harness has more than these tests use")]
mod scripted;

use pictures::{booted, drawn, open, reactions};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::{Buffer, Cell};
use ratatui::crossterm::event::MouseEventKind;
use ratatui::layout::Rect;
use scripted::Scripted;
use slakio_tui::app::PaneKind;
use slakio_tui::app::pane::Tip;
use slakio_tui::app::tips::TIP_DELAY;
use slakio_tui::images::graphics::is_placeholder;
use slakio_tui::text::width;

/// A wide character (two columns).
const WIDE: &str = "\u{d55c}";

/// What the terminal shows of `buf`: per row, each character drawn and its column. A wide
/// character covers the cell after it, as a terminal draws it.
fn shown(buf: &Buffer) -> Vec<Vec<(u16, Cell)>> {
    (0..buf.area.height)
        .map(|y| {
            let mut row = Vec::new();
            let mut x = 0;
            while x < buf.area.width {
                let cell = buf[(x, y)].clone();
                let w = (width(cell.symbol()) as u16).max(1);
                row.push((x, cell));
                x += w;
            }
            row
        })
        .collect()
}

/// The character the terminal shows starting at `(x, y)`; `None` where a wide one before it
/// covers it.
fn at(view: &[Vec<(u16, Cell)>], x: u16, y: u16) -> Option<&str> {
    view[usize::from(y)].iter().find(|(c, _)| *c == x).map(|(_, cell)| cell.symbol())
}

/// A frame drawn on `term`: what the app drew and what the terminal shows.
fn draw(term: &mut Terminal<TestBackend>, s: &Scripted) -> (Buffer, Vec<Vec<(u16, Cell)>>) {
    let frame = term.draw(|f| slakio_tui::ui::draw(f, &s.d.app, s.d.now)).unwrap().buffer.clone();
    (frame, shown(term.backend().buffer()))
}

/// The box `after` has that `before` has not: from its new top left corner.
fn new_box(before: &Buffer, after: &Buffer) -> Rect {
    let area = after.area;
    let (x0, y0) = (0..area.height)
        .flat_map(|y| (0..area.width).map(move |x| (x, y)))
        .find(|&(x, y)| after[(x, y)].symbol() == "\u{256d}" && before[(x, y)].symbol() != "\u{256d}")
        .expect("a new box");
    let x1 = (x0 + 1..area.width).find(|&x| after[(x, y0)].symbol() == "\u{256e}").expect("its right corner");
    let y1 = (y0 + 1..area.height).find(|&y| after[(x0, y)].symbol() == "\u{2570}").expect("its bottom corner");
    Rect { x: x0, y: y0, width: x1 - x0 + 1, height: y1 - y0 + 1 }
}

/// The rows the box's inside shows, trimmed.
fn inside(view: &[Vec<(u16, Cell)>], rect: Rect) -> Vec<String> {
    (rect.top() + 1..rect.bottom() - 1)
        .map(|y| {
            let row = view[usize::from(y)].iter().filter(|(x, _)| *x > rect.left() && *x < rect.right() - 1);
            row.map(|(_, c)| c.symbol()).collect::<String>().trim().to_string()
        })
        .collect()
}

/// A message of `lines` rows, each `lead` columns of `a` then wide characters (with two
/// custom emoji among them when `pictured`), with reactions.
fn message(s: &mut Scripted, lead: usize, pictured: bool, lines: usize) {
    let row = match pictured {
        true => format!(
            "{}{}:party-blob:{}:party-blob:{}",
            "a".repeat(lead),
            WIDE.repeat(4),
            WIDE.repeat(12),
            WIDE.repeat(18)
        ),
        false => format!("{}{}", "a".repeat(lead), WIDE.repeat(39)),
    };
    open(s, vec![(vec![row; lines].join("\n").as_str(), reactions(&["tada", "eyes", "rocket", "fire"]))]);
    drawn(s);
}

/// Open a box with `show` and close it with `hide`, drawing on one terminal: on every row of the
/// box the terminal shows its border on both edges, nothing outside it changes, no picture cell
/// is inside it, and once closed the terminal shows what it did before. Whether a wide character
/// crossed its left edge and its right edge, and the rows its inside shows.
fn open_and_close(
    s: &mut Scripted,
    show: impl FnOnce(&mut Scripted),
    hide: impl FnOnce(&mut Scripted),
) -> (bool, bool, Vec<String>) {
    let (w, h) = (s.d.app.size.width, s.d.app.size.height);
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    let (before, before_view) = draw(&mut term, s);
    show(s);
    let (after, after_view) = draw(&mut term, s);
    let rect = new_box(&before, &after);
    let wide = |x: u16, y: u16| width(before[(x, y)].symbol()) == 2;
    let rows = rect.top()..rect.bottom();
    let left = rect.left() > 0 && rows.clone().any(|y| wide(rect.left() - 1, y));
    let right = rows.clone().any(|y| wide(rect.right() - 1, y));
    for y in rows {
        for x in [rect.left(), rect.right() - 1] {
            let border = after[(x, y)].symbol();
            assert!("\u{2502}\u{256d}\u{256e}\u{2570}\u{256f}".contains(border), "({x}, {y}) {border:?}");
            assert_eq!(at(&after_view, x, y), Some(border), "({x}, {y}): the terminal shows the border");
        }
    }
    for (y, xs) in pictures::cells(&before) {
        for x in xs {
            match rect.contains((x, y).into()) {
                true => assert!(!is_placeholder(after[(x, y)].symbol()), "({x}, {y}) under the box"),
                false => assert_eq!(after[(x, y)], before[(x, y)], "({x}, {y}) outside the box"),
            }
        }
    }
    let text = inside(&after_view, rect);
    hide(s);
    let (closed, closed_view) = draw(&mut term, s);
    assert!(closed == before, "the frame after the box is the one before it");
    assert!(closed_view == before_view, "the terminal shows what it did before the box");
    (left, right, text)
}

/// A wide character across either edge of a reaction's tip, pictures off and on: the tip keeps
/// its border and its words, and the screen is the same once it goes.
#[test]
fn a_tip_keeps_its_border_over_wide_characters_at_its_edges() {
    for on in [false, true] {
        let mut cut = (false, false);
        for lead in [0, 1] {
            let mut s = booted(120, 40, on);
            message(&mut s, lead, on, 4);
            let spot = (s.d.pane(PaneKind::Conversation).expect("a pane").tip_spots().into_iter())
                .find(|t| t.tip == Tip::Reaction(3))
                .expect("the last chip");
            if on {
                assert_eq!(pictures::cells(&s.d.buffer()).len(), 4, "two pictures on each of the 4 rows");
            }
            let away = (0, 39);
            s.d.mouse(MouseEventKind::Moved, away.0, away.1);
            let (left, right, text) = open_and_close(
                &mut s,
                |s| {
                    s.d.mouse(MouseEventKind::Moved, spot.x0, spot.y);
                    s.d.now += TIP_DELAY;
                    assert!(s.d.app.on_tick(s.d.now), "the tip shows");
                },
                |s| {
                    s.d.mouse(MouseEventKind::Moved, away.0, away.1);
                },
            );
            assert_eq!(text, ["\u{1f525} 2 people reacted with :fire:"], "pictures {on}, lead {lead}");
            cut = (cut.0 || left, cut.1 || right);
        }
        assert_eq!(cut, (true, true), "pictures {on}: a wide character crossed each edge");
    }
}

/// A wide character across either edge of the tip of a workspace's own emoji drawn with its
/// picture large (read from the disk while it first showed): the tip keeps its border, its
/// picture's rows and its words, and the screen is the same once it goes.
#[test]
fn a_tip_with_its_large_picture_keeps_its_border_over_wide_characters_at_its_edges() {
    let mut cut = (false, false);
    for lead in [0, 1] {
        let mut s = booted(120, 40, true);
        let row = format!("{}{}", "a".repeat(lead), WIDE.repeat(39));
        let names = ["tada", "eyes", "rocket", "party-blob"];
        let ws = open(&mut s, vec![(vec![row; 8].join("\n").as_str(), reactions(&names))]);
        drawn(&mut s);
        let dir = pictures::kept(&mut s, &ws, &["party-blob"], &format!("box-edge-large-{lead}"));
        s.d.screen();
        let spot = (s.d.pane(PaneKind::Conversation).expect("a pane").tip_spots().into_iter())
            .find(|t| t.tip == Tip::Reaction(3))
            .expect("the last chip");
        let away = (0, 39);
        let rest = |s: &mut Scripted| {
            s.d.mouse(MouseEventKind::Moved, spot.x0, spot.y);
            s.d.now += TIP_DELAY;
            assert!(s.d.app.on_tick(s.d.now), "the tip shows");
        };
        rest(&mut s);
        pictures::read_kept(&mut s);
        s.d.mouse(MouseEventKind::Moved, away.0, away.1);
        let (left, right, text) = open_and_close(&mut s, rest, |s| {
            s.d.mouse(MouseEventKind::Moved, away.0, away.1);
        });
        assert_eq!(text.len(), 4, "{text:?}");
        assert!(text[..3].iter().all(|r| r.chars().count() == 18), "three rows of the picture: {text:?}");
        assert_eq!(text[3], "2 people reacted with :party-blob:", "lead {lead}");
        cut = (cut.0 || left, cut.1 || right);
        let _ = std::fs::remove_dir_all(dir);
    }
    assert_eq!(cut, (true, true), "a wide character crossed each edge");
}

/// A wide character across either edge of the reactions popup (the box every popup is drawn
/// in): the popup keeps its border and its rows, and the screen is the same once it closes.
#[test]
fn a_popup_keeps_its_border_over_wide_characters_at_its_edges() {
    let mut cut = (false, false);
    for lead in [0, 1] {
        let mut s = booted(120, 40, false);
        message(&mut s, lead, false, 30);
        s.keys("G");
        let (left, right, text) = open_and_close(&mut s, |s| s.keys("K"), |s| s.keys("esc"));
        assert_eq!(
            text,
            [
                "\u{1f389} :tada: 2",
                "2 people",
                "\u{1f440} :eyes: 2",
                "2 people",
                "\u{1f680} :rocket: 2",
                "2 people",
                "\u{1f525} :fire: 2",
                "2 people"
            ],
            "lead {lead}"
        );
        cut = (cut.0 || left, cut.1 || right);
    }
    assert_eq!(cut, (true, true), "a wide character crossed each edge");
}

/// The gate's case: in the demo's DMs at 120×40, Minsu Kim's status tip has its left edge on the
/// second half of the initial of the person below. The initial is blanked while the tip shows
/// and comes back once it goes.
#[test]
fn the_status_tip_over_an_initial_keeps_its_border_and_gives_the_initial_back() {
    let mut s = booted(120, 40, false);
    s.keys("space d");
    s.d.screen();
    let spot = (s.d.app.status_spots().into_iter()).find(|t| t.user.as_str() == "UDEMOA001").expect("its status");
    s.d.mouse(MouseEventKind::Moved, 0, 39);
    let (left, _, text) = open_and_close(
        &mut s,
        |s| {
            s.d.mouse(MouseEventKind::Moved, spot.x0, spot.y);
            s.d.now += TIP_DELAY;
            assert!(s.d.app.on_tick(s.d.now), "the tip shows");
        },
        |s| {
            s.d.mouse(MouseEventKind::Moved, 0, 39);
        },
    );
    assert!(left, "a wide initial crosses the tip's left edge");
    assert!(text[0].starts_with("\u{1f334} On holiday"), "{text:?}");
}
