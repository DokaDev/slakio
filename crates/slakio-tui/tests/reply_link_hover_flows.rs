//! A message's "N replies" row reads as one to click under the pointer: a pill hugging its words
//! takes the colour a reaction chip takes under it (never an underline), a faint "View thread ›"
//! right after them where it fits, whether its message is selected or not. Moving from the
//! message's text onto the row draws the screen again (it is drawn apart), and off it again; a
//! click anywhere on the row opens the thread.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/looks.rs"]
mod looks;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;

use demo::Demo;
use looks::{contrast, truecolor_themes};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{MouseButton, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use slakio_core::i18n::Lang;
use slakio_tui::app::PaneKind;
use slakio_tui::theme::{Kind, Theme};

/// The least contrast of the row under the pointer from the plain and the selection background.
const APART: f64 = 1.5;

/// The least contrast of the faint hint on the row under the pointer.
const HINT_APART: f64 = 2.0;

/// The demo at `w` × 40 in `lang` with `long-threads` open at its oldest messages (its
/// threads), drawn in `theme` (the demo's own where `None`).
fn open_in(w: u16, lang: Lang, theme: Option<Theme>) -> Demo {
    let mut d = Demo::with(w, 40, lang, slakio_tui::app::Settings::default());
    if let Some(theme) = theme {
        d.app.theme = theme;
    }
    d.open("long-threads");
    d.keys("g g");
    d.screen();
    d
}

fn open() -> Demo {
    open_in(120, Lang::En, None)
}

/// The first "N replies" row on screen: where its text starts, the column past its end, the
/// row and the message it is of.
fn link(d: &Demo) -> (u16, u16, u16, usize) {
    let screen = d.screen();
    let mut lines = screen.lines().enumerate();
    let english = lines.clone().find(|(_, l)| l.contains(" replies · last "));
    // Another language: the first row with the link's mark.
    let (y, line) = english.or_else(|| lines.find(|(_, l)| l.contains('⤷'))).expect(&screen);
    let chars: Vec<char> = line.chars().collect();
    let first = chars.iter().position(|&c| c == '⤷').expect("its mark");
    // The link's words end where the blanks to the pane's border start.
    let end = (first..chars.len()).find(|&x| chars[x] == ' ' && chars.get(x + 1) == Some(&' ')).expect("its end");
    let (first, end) = (first as u16, end as u16);
    let y = y as u16;
    let p = d.pane(PaneKind::Conversation).unwrap();
    let (m, _) = p.drawn_rows().into_iter().find(|(_, r)| *r == y).expect("drawn");
    (first, end, y, m)
}

/// A row of message `m` that is not its link at `y`.
fn body(d: &Demo, m: usize, y: u16) -> u16 {
    let rows = d.pane(PaneKind::Conversation).unwrap().drawn_rows();
    rows.into_iter().filter(|&(i, r)| i == m && r != y).map(|(_, r)| r).next().expect("its text")
}

fn underlined(d: &Demo, (a, b, y): (u16, u16, u16)) -> bool {
    let buf = d.buffer();
    (a..b).any(|x| buf[(x, y)].modifier.contains(Modifier::UNDERLINED))
}

/// The messages area of the conversation panel: within its borders.
fn inner(d: &Demo) -> Rect {
    let a = d.pane_area(PaneKind::Conversation).unwrap();
    Rect { x: a.x + 1, width: a.width - 2, ..a }
}

/// The text of row `y` of the conversation panel, within its borders.
fn row_text(d: &Demo, y: u16) -> String {
    let screen = d.screen();
    let line = screen.lines().nth(usize::from(y)).expect("the row");
    line.trim_end().trim_end_matches('│').trim_end().to_string()
}

/// The cells of row `y` of `area`, from its gutter to its last, that have `bg`.
fn with_bg(buf: &Buffer, area: Rect, y: u16, bg: ratatui::style::Color) -> Vec<u16> {
    (area.left()..area.right()).filter(|&x| buf[(x, y)].bg == bg).collect()
}

/// The cells " · View thread ›" takes after the words.
const HINT: u16 = 16;

#[test]
fn moving_from_the_text_onto_the_reply_row_tints_it_never_underlined() {
    let theme = slakio_tui::theme::resolve("dark", true, slakio_tui::theme::Background::Dark);
    let mut d = open_in(120, Lang::En, Some(theme.clone()));
    let (a, b, y, m) = link(&d);
    let text = body(&d, m, y);
    let area = inner(&d);
    assert!(d.mouse(MouseEventKind::Moved, a + 2, text), "onto the message draws");
    assert!(!underlined(&d, (a, b, y)), "not under the pointer: plain");
    assert!(!row_text(&d, y).contains("View thread"), "not under the pointer: no hint");
    let hovered = d.buffer()[(a, y)].bg;
    // Within the same message, onto its link: drawn again, a pill hugging its words tinted.
    assert!(d.mouse(MouseEventKind::Moved, a + 2, y), "onto the link draws");
    let buf = d.buffer();
    assert!(!underlined(&d, (a, b, y)), "under the pointer: never underlined");
    let tint = buf[(a, y)].bg;
    assert_ne!(tint, hovered, "apart from the message's hover");
    assert_eq!(Some(tint), theme.chip_hover(theme.reaction, hovered), "the chip's hover colour");
    let pill: Vec<u16> = (a - 1..=b + HINT).collect();
    assert_eq!(with_bg(&buf, area, y, tint), pill, "the pill alone: a pad, the words, the hint, a pad");
    assert!(row_text(&d, y).ends_with("View thread ›"), "{}", row_text(&d, y));
    // It sits right after the words.
    let x = b + 3;
    assert_eq!(buf[(x, y)].symbol(), "V");
    assert_eq!(buf[(area.right() - 1, y)].symbol(), " ", "the padding stays blank");
    assert!((b..b + HINT).all(|c| Some(buf[(c, y)].fg) == theme.replies_hint(tint).fg), "the hint's colour");
    assert!(d.mouse(MouseEventKind::Moved, a + 2, text), "off the link draws");
    assert!(!row_text(&d, y).contains("View thread"), "off it: no hint");
    assert_ne!(d.buffer()[(a, y)].bg, tint, "off it: the tint is gone");
}

#[test]
fn the_reply_row_of_the_selected_message_is_tinted_under_the_pointer() {
    let theme = slakio_tui::theme::resolve("dark", true, slakio_tui::theme::Background::Dark);
    let mut d = open_in(120, Lang::En, Some(theme.clone()));
    let (_, _, _, m) = link(&d);
    d.app.select_message(m);
    d.screen();
    let (a, b, y, _) = link(&d);
    assert_eq!(d.pane(PaneKind::Conversation).unwrap().selected(), Some(m));
    assert!(!underlined(&d, (a, b, y)), "selected, not hovered: plain");
    assert_eq!(d.buffer()[(a, y)].bg, theme.selection, "selected, not hovered: the bar");
    assert!(d.mouse(MouseEventKind::Moved, a + 2, y), "onto the link draws");
    assert!(!underlined(&d, (a, b, y)), "selected and under the pointer: never underlined");
    let tint = d.buffer()[(a, y)].bg;
    assert_eq!(Some(tint), theme.chip_hover(theme.reaction, theme.selection), "the chip's hover colour on the bar");
    assert!(row_text(&d, y).ends_with("View thread ›"));
}

/// In every theme of 24-bit colours the row under the pointer stands [`APART`] from the plain
/// background and from the selection, selected or not; without colours it is reversed.
#[test]
fn the_reply_row_under_the_pointer_stands_apart_in_every_theme() {
    let terminal = slakio_tui::theme::resolve("terminal", false, slakio_tui::theme::Background::Dark);
    for theme in truecolor_themes().into_iter().chain([terminal, Theme::no_color()]) {
        for select in [false, true] {
            let n = format!("{} selected={select}", theme.name);
            let mut d = open_in(120, Lang::En, Some(theme.clone()));
            let (_, _, _, m) = link(&d);
            if select {
                d.app.select_message(m);
            }
            d.screen();
            let (a, b, y, _) = link(&d);
            let reversed = |d: &Demo| d.buffer()[(a, y)].modifier.contains(Modifier::REVERSED);
            let was = reversed(&d);
            d.mouse(MouseEventKind::Moved, a + 2, y);
            let cell = d.buffer()[(a, y)].clone();
            if theme.kind != Kind::Truecolor {
                // Without colour the row turns the other way round, whatever the selection did.
                assert_ne!(reversed(&d), was, "{n}: reversed the other way");
                // With colours of the terminal's own, the hint is never in its row's colour.
                if theme.kind == Kind::Ansi {
                    let x = b + 3;
                    let hint = d.buffer()[(x, y)].clone();
                    assert_eq!(hint.symbol(), "V", "{n}: the hint shows");
                    assert_ne!(hint.fg, hint.bg, "{n}: the hint {:?} on {:?}", hint.fg, hint.bg);
                }
                continue;
            }
            let ons = if select { vec![theme.selection, theme.bg] } else { vec![theme.bg, theme.hover] };
            for on in ons {
                let k = contrast(cell.bg, on);
                assert!(k >= APART, "{n}: the row {:?} on {on:?} {k:.2}", cell.bg);
            }
            // The hint is read on the row.
            let x = b + 3;
            let hint = d.buffer()[(x, y)].clone();
            let k = contrast(hint.fg, hint.bg);
            assert!(k >= HINT_APART, "{n}: the hint {:?} on {:?} {k:.2}", hint.fg, hint.bg);
        }
    }
}

#[test]
fn a_narrow_reply_row_drops_the_hint_and_keeps_the_tint() {
    let theme = slakio_tui::theme::resolve("dark", true, slakio_tui::theme::Background::Dark);
    // Wide enough for the row's words, not for the hint after them too.
    let mut d = open_in(76, Lang::En, Some(theme.clone()));
    let (a, b, y, m) = link(&d);
    let area = inner(&d);
    assert!(area.right() - 1 - b < 15, "too narrow for the hint: {area:?} ends at {b}");
    let before = row_text(&d, y);
    let text = body(&d, m, y);
    d.mouse(MouseEventKind::Moved, a + 2, text);
    let hovered = d.buffer()[(a, y)].bg;
    d.mouse(MouseEventKind::Moved, a + 2, y);
    assert_eq!(row_text(&d, y), before, "the words as they were, no hint");
    let buf = d.buffer();
    let tint = buf[(a, y)].bg;
    assert_ne!(tint, hovered, "apart from the message's hover");
    assert_eq!(Some(tint), theme.chip_hover(theme.reaction, hovered), "still tinted");
    assert_eq!(with_bg(&buf, area, y, tint), (a - 1..=b).collect::<Vec<_>>(), "the words' pill alone");
}

/// Without any colour a selected message's row is drawn reversed: under the pointer its replies
/// row is no longer, narrow (no hint) or not.
#[test]
fn without_colour_the_selected_reply_row_still_changes_under_the_pointer() {
    for w in [76, 120] {
        let mut d = open_in(w, Lang::En, Some(Theme::no_color()));
        let (_, _, _, m) = link(&d);
        d.app.select_message(m);
        d.screen();
        let (a, b, y, _) = link(&d);
        let area = inner(&d);
        let before = d.buffer();
        assert!((a..b).all(|x| before[(x, y)].modifier.contains(Modifier::REVERSED)), "{w}: selected, reversed");
        d.mouse(MouseEventKind::Moved, a + 2, y);
        let after = d.buffer();
        assert!((a..b).all(|x| !after[(x, y)].modifier.contains(Modifier::REVERSED)), "{w}: hovered, turned back");
        let row = |buf: &Buffer| (area.left()..area.right()).map(|x| buf[(x, y)].clone()).collect::<Vec<_>>();
        assert_ne!(row(&before), row(&after), "{w}: the row changes");
    }
}

#[test]
fn the_hint_is_in_the_language_of_the_app() {
    let theme = slakio_tui::theme::resolve("dark", true, slakio_tui::theme::Background::Dark);
    let mut d = open_in(120, Lang::Ko, Some(theme));
    let (a, _, y, _) = link(&d);
    d.mouse(MouseEventKind::Moved, a + 2, y);
    let hint = d.app.i18n.label(slakio_core::i18n::Label::MessageViewThread).to_string();
    assert_ne!(hint, "View thread ›", "not the English one");
    assert!(row_text(&d, y).replace(' ', "").ends_with(&hint.replace(' ', "")), "{}", row_text(&d, y));
}

#[test]
fn a_click_anywhere_on_the_reply_row_opens_the_thread() {
    for at in [0u16, 1] {
        let mut d = open();
        let (a, _, y, _) = link(&d);
        let area = inner(&d);
        // On its words, or far right of them.
        let x = if at == 0 { a + 2 } else { area.right() - 3 };
        d.mouse(MouseEventKind::Moved, x, y);
        assert!(d.pane_area(PaneKind::Thread).is_none(), "no thread yet");
        d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
        d.screen();
        assert!(d.pane_area(PaneKind::Thread).is_some(), "the thread opens from column {x}");
    }
}

/// A picture's cell on the row is never repainted, in colour or without.
#[test]
fn the_reply_row_tint_never_repaints_a_picture_cell() {
    let place = "\u{10EEEE}";
    assert!(slakio_tui::images::graphics::is_placeholder(place));
    let dark = slakio_tui::theme::resolve("dark", true, slakio_tui::theme::Background::Dark);
    let terminal = slakio_tui::theme::resolve("terminal", false, slakio_tui::theme::Background::Dark);
    for theme in [dark, terminal] {
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 1));
        buf[(4, 0)].set_symbol(place).set_fg(ratatui::style::Color::Rgb(0, 0, 7));
        let before = buf[(4, 0)].clone();
        theme.paint_replies_hover(&mut buf, Rect::new(0, 0, 10, 1));
        assert_eq!(buf[(4, 0)], before, "{}: the picture's cell as it was", theme.name);
        assert_ne!(buf[(3, 0)], Buffer::empty(Rect::new(0, 0, 10, 1))[(3, 0)], "{}: the rest painted", theme.name);
    }
}

/// The demo at `w` × 40 in English, icons on or off, with `long-threads` open at its threads,
/// drawn in `theme`.
fn open_with(w: u16, icons: bool, theme: Theme) -> Demo {
    let settings = slakio_tui::app::Settings { icons, ..Default::default() };
    let mut d = Demo::with(w, 40, Lang::En, settings);
    d.app.theme = theme;
    d.open("long-threads");
    d.keys("g g");
    d.screen();
    d
}

fn dark() -> Theme {
    slakio_tui::theme::resolve("dark", true, slakio_tui::theme::Background::Dark)
}

/// On a wide pane the pill is its words and the hint, with a cap (icons on) or a pad at each
/// end, no wider: the rest of the row keeps its colour.
#[test]
fn on_a_wide_pane_the_pill_is_as_wide_as_its_words_and_hint_and_its_two_ends() {
    for icons in [false, true] {
        let mut d = open_with(200, icons, dark());
        let (a, b, y, _) = link(&d);
        d.mouse(MouseEventKind::Moved, a + 2, y);
        let buf = d.buffer();
        let tint = buf[(a, y)].bg;
        let area = inner(&d);
        let pill: Vec<u16> =
            (area.left()..area.right()).filter(|&x| buf[(x, y)].bg == tint || buf[(x, y)].fg == tint).collect();
        let content = b + HINT - a;
        assert_eq!(pill.len(), usize::from(content) + 2, "icons={icons}: the words, the hint and two ends");
        assert_eq!(pill, (a - 1..=b + HINT).collect::<Vec<_>>(), "icons={icons}: one run around the words");
        let (left, right) = (&buf[(a - 1, y)], &buf[(b + HINT, y)]);
        if icons {
            assert_eq!((left.symbol(), right.symbol()), ("\u{E0B6}", "\u{E0B4}"), "the chip's caps");
            assert_eq!((left.fg, right.fg), (tint, tint), "in the pill's colour");
            assert_ne!(left.bg, tint, "on the row");
        } else {
            assert_eq!((left.symbol(), right.symbol()), (" ", " "), "a pad");
            assert_eq!((left.bg, right.bg), (tint, tint), "of the pill's colour");
        }
    }
}

#[test]
fn the_hint_sits_right_after_the_words_not_at_the_border() {
    let mut d = open_with(200, false, dark());
    let (a, _, y, _) = link(&d);
    let before = row_text(&d, y);
    d.mouse(MouseEventKind::Moved, a + 2, y);
    assert_eq!(row_text(&d, y), format!("{before} · View thread ›"));
}

/// Narrower, the hint goes first (the words whole), then the words are cut; the pill hugs what
/// is left.
#[test]
fn a_narrow_reply_row_drops_the_hint_first_then_clips_its_words() {
    for (w, cut) in [(76, false), (50, true)] {
        let mut d = open_with(w, false, dark());
        let area = inner(&d);
        let y = (area.top()..area.bottom()).find(|&y| row_text(&d, y).contains('⤷')).expect("a replies row");
        let before = row_text(&d, y);
        assert_eq!(before.ends_with('…'), cut, "{w}: {before}");
        let buf = d.buffer();
        let drawn: Vec<u16> = (area.left() + 1..area.right()).filter(|&x| buf[(x, y)].symbol() != " ").collect();
        let (a, b) = (drawn[0], drawn[drawn.len() - 1] + 1);
        d.mouse(MouseEventKind::Moved, a + 2, y);
        assert_eq!(row_text(&d, y), before, "{w}: no hint");
        let buf = d.buffer();
        let tint = buf[(a, y)].bg;
        let pill = with_bg(&buf, area, y, tint);
        // A pad before the words where there is a blank cell for it past the gutter.
        let from = if a - 1 > area.left() { a - 1 } else { a };
        assert_eq!(pill.first(), Some(&from), "{w}: from the words' pad");
        assert!(pill.last().is_some_and(|&x| x <= b), "{w}: never past the words' pad: {pill:?} {b}");
        assert!(pill.windows(2).all(|p| p[1] == p[0] + 1), "{w}: one run");
    }
}

/// Without colour only the pill's text (its words, " · ", the hint) is reversed: no other cell
/// of the row changes from the message's own hover.
#[test]
fn without_colour_only_the_pill_text_is_reversed() {
    let mut d = open_with(120, false, Theme::no_color());
    // Another message selected: this one is drawn plain.
    let (_, _, _, m) = link(&d);
    d.app.select_message(m + 1);
    d.screen();
    let (a, b, y, _) = link(&d);
    d.mouse(MouseEventKind::Moved, a + 2, body(&d, m, y));
    let before = d.buffer();
    d.mouse(MouseEventKind::Moved, a + 2, y);
    let after = d.buffer();
    let area = inner(&d);
    for x in area.left()..area.right() {
        let (was, is) = (&before[(x, y)], &after[(x, y)]);
        if (a..b + HINT).contains(&x) {
            assert!(is.modifier.contains(Modifier::REVERSED), "{x}: the pill's text reversed");
        } else {
            assert_eq!(was, is, "{x}: as it was");
        }
    }
    assert!(!before[(a, y)].modifier.contains(Modifier::REVERSED), "not hovered: plain");
}

#[test]
fn a_click_far_right_of_the_pill_still_opens_the_thread() {
    let mut d = open_with(200, false, dark());
    let (a, _, y, _) = link(&d);
    let x = inner(&d).right() - 3;
    d.mouse(MouseEventKind::Moved, x, y);
    let buf = d.buffer();
    assert_ne!(buf[(x, y)].bg, buf[(a, y)].bg, "past the pill: not tinted");
    assert!(d.pane_area(PaneKind::Thread).is_none(), "no thread yet");
    d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    d.screen();
    assert!(d.pane_area(PaneKind::Thread).is_some(), "the thread opens from column {x}");
}
