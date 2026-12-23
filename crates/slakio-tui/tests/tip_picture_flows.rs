//! The tip over a workspace's own emoji (a reaction chip, a picture in the text) draws it large
//! above its words once its picture is in the terminal: six cells by three, made from the
//! picture kept on disk, never fetched again. Its cells carry the picture's id and nothing
//! restyles them; once the tip goes the screen is as it was. With pictures off, the picture not
//! read yet or no room for it, the tip is its words alone.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "the shared harness has more than these tests use")]
mod scripted;

use pictures::{booted, drawn, kept, open, reactions, read_kept};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::MouseEventKind;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use scripted::Scripted;
use slakio_tui::app::PaneKind;
use slakio_tui::app::pane::{Tip, TipSpot};
use slakio_tui::app::tips::TIP_DELAY;
use slakio_tui::images::decode::{BIG_EMOJI_COLS, BIG_EMOJI_ROWS};
use slakio_tui::images::graphics::{self, is_placeholder};

fn spots(s: &Scripted) -> Vec<TipSpot> {
    s.d.pane(PaneKind::Conversation).expect("a pane").tip_spots()
}

/// The spot of reaction `i`.
fn chip(s: &Scripted, i: usize) -> TipSpot {
    spots(s).into_iter().find(|t| t.tip == Tip::Reaction(i)).expect("the chip")
}

fn moved(s: &mut Scripted, x: u16, y: u16) -> bool {
    s.d.mouse(MouseEventKind::Moved, x, y)
}

/// The box `after` has that `before` has not; nothing changed outside it but the first cell of a
/// wide character its edge cut, now a blank.
fn tip_box(before: &Buffer, after: &Buffer) -> Option<Rect> {
    let cells = (0..after.area.height).flat_map(|y| (0..after.area.width).map(move |x| (x, y)));
    let changed: Vec<(u16, u16)> = cells.filter(|&(x, y)| before[(x, y)] != after[(x, y)]).collect();
    let &(x0, y0) = changed.iter().find(|&&(x, y)| after[(x, y)].symbol() == "\u{256d}")?;
    let x1 = (x0 + 1..after.area.width).find(|&x| after[(x, y0)].symbol() == "\u{256e}")?;
    let y1 = (y0 + 1..after.area.height).find(|&y| after[(x0, y)].symbol() == "\u{2570}")?;
    let rect = Rect { x: x0, y: y0, width: x1 - x0 + 1, height: y1 - y0 + 1 };
    for &(x, y) in changed.iter().filter(|&&(x, y)| !rect.contains((x, y).into())) {
        let (mut blank, first) = (before[(x, y)].clone(), if x < x0 { x } else { x1 });
        blank.set_symbol(" ");
        let cut = (x + 1 == x0 || x == x1 + 1) && slakio_tui::text::width(before[(first, y)].symbol()) == 2;
        let kept = (y0..=y1).contains(&y) && !is_placeholder(before[(x, y)].symbol()) && after[(x, y)] == blank;
        assert!(cut && kept, "nothing changed outside the box but a wide character it cut: ({x}, {y})");
    }
    Some(rect)
}

/// The placeholder cells inside `rect`: (column, row).
fn pictured(buf: &Buffer, rect: Rect) -> Vec<(u16, u16)> {
    let cells = (rect.top()..rect.bottom()).flat_map(|y| (rect.left()..rect.right()).map(move |x| (x, y)));
    cells.filter(|&(x, y)| is_placeholder(buf[(x, y)].symbol())).collect()
}

/// The words inside `rect` past its first `skip` rows, its lines joined.
fn words(buf: &Buffer, rect: Rect, skip: u16) -> String {
    let rows = rect.top() + 1 + skip..rect.bottom() - 1;
    let lines: Vec<String> =
        rows.map(|y| pictures::text_at(buf, y, rect.left() + 1, rect.right() - 1).trim().to_string()).collect();
    lines.join(" ")
}

/// Rest the pointer on `spot` until its tip shows; then, with a cache, what the frame wanted read
/// from it (nothing fetched) and the screen drawn again. The screen before the tip and the box.
fn rest(s: &mut Scripted, spot: &TipSpot) -> (Buffer, Rect) {
    moved(s, spot.x0, spot.y);
    let before = s.d.buffer();
    s.d.now += TIP_DELAY;
    assert!(s.d.app.on_tick(s.d.now), "the tip shows");
    read_kept(s);
    let rect = tip_box(&before, &s.d.buffer()).expect("a tip");
    (before, rect)
}

/// The six by three cells of the large picture at the top left of `rect`'s inside: each the
/// placeholder of its row and column, all in one picture's colour (`id`'s, not `other`'s), on the
/// box's surface, with no modifier.
fn the_large_picture(s: &Scripted, buf: &Buffer, rect: Rect, other: Option<ratatui::style::Color>) {
    let cells = pictured(buf, rect);
    assert_eq!(cells.len(), usize::from(BIG_EMOJI_COLS * BIG_EMOJI_ROWS), "{cells:?}");
    let fg = buf[(rect.x + 2, rect.y + 1)].fg;
    assert_ne!(Some(fg), other, "a picture of its own, not the two cells'");
    for r in 0..BIG_EMOJI_ROWS {
        for c in 0..BIG_EMOJI_COLS {
            let cell = &buf[(rect.x + 2 + c, rect.y + 1 + r)];
            assert_eq!(cell.symbol(), graphics::cell(r, c), "({c}, {r})");
            assert_eq!((cell.fg, cell.bg, cell.modifier), (fg, s.d.app.theme.surface().bg.unwrap(), Modifier::empty()));
        }
    }
}

/// One message with `party-blob` in its text and as its first reaction, at `w`×`h`, pictures
/// `on` and drawn, their bytes kept on disk (`disk`) as the binary keeps them once fetched.
fn shown(w: u16, h: u16, on: bool, disk: bool, tag: &str) -> (Scripted, Option<std::path::PathBuf>) {
    let mut s = booted(w, h, on);
    let ws = open(&mut s, vec![(":party-blob: shipped", reactions(&["party-blob", "tada"]))]);
    drawn(&mut s);
    let dir = disk.then(|| kept(&mut s, &ws, &["party-blob"], tag));
    s.d.screen();
    (s, dir)
}

/// The colour of the chip's own picture (its two cells).
fn chip_picture(s: &Scripted) -> Option<ratatui::style::Color> {
    let spot = chip(s, 0);
    let buf = s.d.buffer();
    (spot.x0..spot.x1).map(|x| &buf[(x, spot.y)]).find(|c| is_placeholder(c.symbol())).map(|c| c.fg)
}

#[test]
fn a_custom_reaction_s_tip_shows_its_picture_large_above_its_words() {
    let (mut s, dir) = shown(120, 40, true, true, "tip-picture-large");
    let other = chip_picture(&s);
    assert!(other.is_some(), "the chip shows the picture in two cells");
    let spot = chip(&s, 0);
    let (_, rect) = rest(&mut s, &spot);
    let buf = s.d.buffer();
    the_large_picture(&s, &buf, rect, other);
    assert_eq!(words(&buf, rect, BIG_EMOJI_ROWS), "2 people reacted with :party-blob:");
    assert_eq!(rect.height, BIG_EMOJI_ROWS + 3, "the picture's rows, the words' one, the border");
    // The picture in the text: the same large picture, its name under it.
    moved(&mut s, 0, 0);
    let spot = spots(&s).into_iter().find(|t| matches!(t.tip, Tip::Emoji(_))).expect("the text's picture");
    let (_, rect) = rest(&mut s, &spot);
    let buf = s.d.buffer();
    the_large_picture(&s, &buf, rect, other);
    assert_eq!(words(&buf, rect, BIG_EMOJI_ROWS), ":party-blob:");
    let _ = std::fs::remove_dir_all(dir.unwrap());
}

#[test]
fn a_standard_emoji_s_tip_keeps_its_glyph() {
    let (mut s, dir) = shown(120, 40, true, true, "tip-picture-glyph");
    let spot = chip(&s, 1);
    let (_, rect) = rest(&mut s, &spot);
    let buf = s.d.buffer();
    assert_eq!(pictured(&buf, rect), Vec::new());
    assert_eq!(words(&buf, rect, 0), "\u{1f389} 2 people reacted with :tada:");
    let _ = std::fs::remove_dir_all(dir.unwrap());
}

#[test]
fn the_tip_is_its_words_with_pictures_off_or_the_picture_not_read() {
    // Pictures off: the chip is `:party-blob:`, the tip its words, even with the picture on disk.
    let (mut s, dir) = shown(120, 40, false, true, "tip-picture-off");
    let spot = chip(&s, 0);
    let (_, rect) = rest(&mut s, &spot);
    let buf = s.d.buffer();
    assert_eq!(pictured(&buf, rect), Vec::new());
    assert_eq!(words(&buf, rect, 0), "2 people reacted with :party-blob:");
    let _ = std::fs::remove_dir_all(dir.unwrap());
    // Pictures on, nothing kept on disk: its words, and the picture is never fetched again (no
    // request in any frame, `read_kept`).
    let (mut s, _) = shown(120, 40, true, false, "");
    let spot = chip(&s, 0);
    let (_, rect) = rest(&mut s, &spot);
    for _ in 0..3 {
        read_kept(&mut s);
    }
    let buf = s.d.buffer();
    assert_eq!(pictured(&buf, rect), Vec::new());
    assert_eq!(words(&buf, rect, 0), "2 people reacted with :party-blob:");
    // A cache that does not hold it: looked for there once, then its words, nothing fetched.
    let (mut s, dir) = shown(120, 40, true, true, "tip-picture-missed");
    let ws = s.d.pane(PaneKind::Conversation).expect("a pane").target().workspace().clone();
    let source = slakio_core::images::Source::Emoji(slakio_world::emoji::picture(ws.as_str(), "party-blob"));
    s.d.app.images.cache.as_ref().unwrap().forget(&source, slakio_tui::images::cached::KEPT_AS);
    let spot = chip(&s, 0);
    let (_, rect) = rest(&mut s, &spot);
    for _ in 0..3 {
        read_kept(&mut s);
    }
    assert_eq!(pictured(&s.d.buffer(), rect), Vec::new());
    let _ = std::fs::remove_dir_all(dir.unwrap());
}

#[test]
fn nothing_restyles_the_large_picture_and_the_screen_is_as_it_was_once_it_goes() {
    for select in [false, true] {
        let (mut s, dir) = shown(120, 40, true, true, &format!("tip-picture-kept-{select}"));
        if select {
            s.d.app.select_message(0);
        }
        let spot = chip(&s, 0);
        // The pointer on the chip, the tip not shown: what the screen is without it.
        moved(&mut s, spot.x0, spot.y);
        let without = s.d.buffer();
        let (_, rect) = rest(&mut s, &spot);
        let buf = s.d.buffer();
        // The message hovered (selected or not) and its chip apart: the picture's cells as drawn.
        the_large_picture(&s, &buf, rect, chip_picture(&s));
        let id = buf[(rect.x + 2, rect.y + 1)].fg;
        // Off the chip and back onto the same cells: as without the tip.
        moved(&mut s, 0, 0);
        moved(&mut s, spot.x0, spot.y);
        assert_eq!(s.d.buffer(), without, "selected {select}: the screen as it was");
        // The reactions popup over it: the tip goes, no cell of its picture is left restyled.
        s.d.now += TIP_DELAY;
        assert!(s.d.app.on_tick(s.d.now));
        s.d.app.select_message(0);
        s.keys("K");
        let buf = s.d.buffer();
        let left = pictured(&buf, buf.area).into_iter().filter(|&(x, y)| buf[(x, y)].fg == id).count();
        assert_eq!(left, 0, "selected {select}: no cell of the large picture under the popup");
        let _ = std::fs::remove_dir_all(dir.unwrap());
    }
}

#[test]
fn a_pane_too_short_for_the_picture_has_the_tip_in_words() {
    // At 120×10 (the smallest screen) the pane's messages leave four rows above the chip: the
    // words' box fits there, the picture's does not (below the chip is the composer).
    let (mut s, dir) = shown(120, 10, true, true, "tip-picture-short");
    let spot = chip(&s, 0);
    let messages = s.d.app.frame().panes[0].parts.messages;
    let room = spot.y - messages.y;
    assert_eq!(room, 4, "{messages:?}");
    let (_, rect) = rest(&mut s, &spot);
    let buf = s.d.buffer();
    assert_eq!(pictured(&buf, rect), Vec::new());
    assert_eq!(words(&buf, rect, 0), "2 people reacted with :party-blob:");
    let _ = std::fs::remove_dir_all(dir.unwrap());
}
