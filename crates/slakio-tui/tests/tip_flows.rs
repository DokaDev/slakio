//! A tip over a reaction chip or a workspace's own emoji picture: it waits for the pointer to
//! rest (one deadline, no polling; nothing due once it shows), says who reacted in exact words
//! (the user first, unknown people only counted, never "nobody"), sits in the pane's messages
//! (never over the composer, inside the pane's edges), leaves every cell outside it as it was
//! and keeps no picture cell inside it, and goes on leave, the wheel, a key, a resize, the
//! focus lost and under a popup.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "the shared harness has more than these tests use")]
mod scripted;

use pictures::{booted, drawn, open, reactions};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{Event, MouseButton, MouseEventKind};
use ratatui::layout::Rect;
use scripted::Scripted;
use slakio_core::i18n::{I18n, Lang};
use slakio_core::model::{Org, Presence, Reaction, User, UserId, WorkspaceId};
use slakio_core::sanitize::Remote;
use slakio_tui::app::PaneKind;
use slakio_tui::app::pane::{Tip, TipSpot};
use slakio_tui::app::tips::{StatusSpot, TIP_DELAY};
use slakio_tui::images::graphics::is_placeholder;
use std::time::Duration;

/// The reactions of a message, made of the user's id.
type Make = Box<dyn Fn(&UserId) -> Vec<Reaction>>;

/// People the cache knows, by id and name.
const PEOPLE: [(&str, &str); 3] = [("UADA00001", "Ada Lee"), ("UBOK00002", "Bo Kim"), ("UCYP00003", "Cy Park")];

/// Person `k` of [`PEOPLE`].
fn person(k: usize) -> UserId {
    UserId::new(PEOPLE[k].0)
}

/// The cache knows [`PEOPLE`] in `ws`; the user's id.
fn know_people(s: &mut Scripted, ws: &WorkspaceId) -> UserId {
    let users: Vec<User> = (PEOPLE.iter())
        .map(|(id, name)| User {
            id: UserId::new(*id),
            workspace: ws.clone(),
            name: Remote::new(name.to_lowercase().replace(' ', ".")),
            display_name: Remote::new(*name),
            org: Org::Own,
            bot: false,
            presence: Presence::Unknown,
            avatar: None,
            no_photo: false,
            avatar_guessed: false,
            status: None,
            no_status: false,
        })
        .collect();
    s.d.app.model.add_users(ws, &users);
    s.d.app.model.me(ws).cloned().expect("signed in")
}

/// A reaction `name` by `count` people, naming `users`.
fn reaction(name: &str, count: u32, mine: bool, users: Vec<UserId>) -> Reaction {
    Reaction { name: Remote::new(name), count, mine, users }
}

/// One message "hello" with `make(me)` as its reactions (`me`: the user's id), at 120×40,
/// pictures off; the cache knows [`PEOPLE`].
fn one(make: impl Fn(&UserId) -> Vec<Reaction>) -> Scripted {
    // The user's id, from a first run of the same world.
    let mut first = booted(120, 40, false);
    let ws = open(&mut first, vec![("hello", Vec::new())]);
    let me = know_people(&mut first, &ws);
    let mut s = booted(120, 40, false);
    assert_eq!(open(&mut s, vec![("hello", make(&me))]), ws, "the same world");
    know_people(&mut s, &ws);
    s.d.screen();
    s
}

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

/// The tip drawn in `after` that `before` did not have: its box (nothing changed outside it but
/// the first cell of a wide character its edge cut, now a blank) and its text, its lines joined.
fn tip_box(before: &Buffer, after: &Buffer) -> Option<(Rect, String)> {
    let cells = (0..after.area.height).flat_map(|y| (0..after.area.width).map(move |x| (x, y)));
    let changed: Vec<(u16, u16)> = cells.filter(|&(x, y)| before[(x, y)] != after[(x, y)]).collect();
    let &(x0, y0) = changed.iter().find(|&&(x, y)| after[(x, y)].symbol() == "╭")?;
    let x1 = (x0 + 1..after.area.width).find(|&x| after[(x, y0)].symbol() == "╮")?;
    let y1 = (y0 + 1..after.area.height).find(|&y| after[(x0, y)].symbol() == "╰")?;
    assert_eq!(after[(x1, y1)].symbol(), "╯", "a box");
    let rect = Rect { x: x0, y: y0, width: x1 - x0 + 1, height: y1 - y0 + 1 };
    for &(x, y) in changed.iter().filter(|&&(x, y)| !rect.contains((x, y).into())) {
        let (mut blank, first) = (before[(x, y)].clone(), if x < x0 { x } else { x1 });
        blank.set_symbol(" ");
        let cut = (x + 1 == x0 || x == x1 + 1) && slakio_tui::text::width(before[(first, y)].symbol()) == 2;
        let kept = (y0..=y1).contains(&y) && !is_placeholder(before[(x, y)].symbol()) && after[(x, y)] == blank;
        assert!(cut && kept, "a box, and nothing changed outside it but a wide character it cut: ({x}, {y})");
    }
    let text: Vec<String> = (y0 + 1..y1).map(|y| pictures::text_at(after, y, x0 + 1, x1).trim().to_string()).collect();
    Some((rect, text.join(" ")))
}

/// Rest the pointer on `spot` until its tip shows: the tip's box and text.
fn rest_on(s: &mut Scripted, spot: &TipSpot) -> (Rect, String) {
    rest_at(s, spot.x0, spot.y)
}

/// Rest the pointer at `(x, y)` until a tip shows: the tip's box and text.
fn rest_at(s: &mut Scripted, x: u16, y: u16) -> (Rect, String) {
    moved(s, x, y);
    let before = s.d.buffer();
    s.d.now += TIP_DELAY;
    assert!(s.d.app.on_tick(s.d.now), "the tip shows");
    tip_box(&before, &s.d.buffer()).expect("a tip")
}

/// The words of the tip over reaction `i` of the one message `make` gives.
fn words_of(lang: Lang, i: usize, make: impl Fn(&UserId) -> Vec<Reaction>) -> String {
    let mut s = one(make);
    if lang == Lang::Ko {
        s.d.app.i18n = I18n::new(Lang::Ko);
        s.d.screen();
    }
    let spot = chip(&s, i);
    rest_on(&mut s, &spot).1
}

#[test]
fn a_tip_waits_for_the_pointer_to_rest_then_shows_once() {
    let mut s = one(|_| vec![reaction("tada", 2, false, vec![person(0), person(1)])]);
    let spot = chip(&s, 0);
    let base = s.d.app.deadline();
    let start = s.d.now;
    moved(&mut s, spot.x0, spot.y);
    let before = s.d.buffer();
    assert_eq!(s.d.app.deadline(), Some(start + TIP_DELAY), "one deadline, the tip's");
    assert!(!s.d.app.on_tick(start + TIP_DELAY - Duration::from_millis(1)), "not yet");
    assert!(tip_box(&before, &s.d.buffer()).is_none());
    s.d.now = start + TIP_DELAY;
    assert!(s.d.app.on_tick(s.d.now), "drawn once");
    let (_, text) = tip_box(&before, &s.d.buffer()).expect("a tip");
    assert_eq!(text, "\u{1f389} Ada Lee and Bo Kim reacted with :tada:");
    assert_eq!(s.d.app.deadline(), base, "nothing due once it shows");
    s.d.now += Duration::from_secs(5);
    assert!(!s.d.app.on_tick(s.d.now), "nothing more to draw");
}

#[test]
fn moving_within_one_chip_draws_nothing_and_keeps_the_wait() {
    let mut s = one(|_| vec![reaction("tada", 2, false, vec![person(0), person(1)])]);
    let spot = chip(&s, 0);
    let start = s.d.now;
    moved(&mut s, spot.x0, spot.y);
    s.d.now += Duration::from_millis(300);
    assert!(!moved(&mut s, spot.x0 + 1, spot.y), "nothing to draw");
    assert_eq!(s.d.app.deadline(), Some(start + TIP_DELAY), "the wait goes on");
    assert!(spot.x1 > spot.x0 + 2);
    assert!(!moved(&mut s, spot.x1 - 1, spot.y));
    assert_eq!(s.d.app.deadline(), Some(start + TIP_DELAY));
}

#[test]
fn en_reaction_tip_names_you_first_then_others_in_exact_words() {
    let cases: [(Make, &str); 5] = [
        (
            Box::new(|me: &UserId| vec![reaction("tada", 6, true, vec![person(0), me.clone(), person(1), person(2)])]),
            "\u{1f389} You, Ada Lee, Bo Kim and 3 others reacted with :tada:",
        ),
        (
            Box::new(|me: &UserId| vec![reaction("tada", 1, true, vec![me.clone()])]),
            "\u{1f389} You reacted with :tada:",
        ),
        (
            Box::new(|_: &UserId| vec![reaction("eyes", 1, false, vec![person(2)])]),
            "\u{1f440} Cy Park reacted with :eyes:",
        ),
        (
            Box::new(|_: &UserId| vec![reaction("eyes", 3, false, vec![person(0), UserId::new("UNOBODY99")])]),
            "\u{1f440} Ada Lee and 2 others reacted with :eyes:",
        ),
        // A row kept before reactors were named: the user is known from `mine`.
        (
            Box::new(|_: &UserId| vec![reaction("eyes", 3, true, Vec::new())]),
            "\u{1f440} You and 2 others reacted with :eyes:",
        ),
    ];
    for (make, want) in cases {
        assert_eq!(words_of(Lang::En, 0, make), want);
    }
}

#[test]
fn ko_reaction_tip_in_exact_words() {
    let two = words_of(Lang::Ko, 0, |me| vec![reaction("tada", 2, true, vec![me.clone(), person(0)])]);
    assert_eq!(
        two,
        "\u{1f389} \u{b098}, Ada Lee \u{b2d8}\u{c774} :tada: \u{c774}\u{baa8}\u{c9c0}\u{b85c} \u{bc18}\u{c751}\u{d588}\u{c2b5}\u{b2c8}\u{b2e4}"
    );
    let you = words_of(Lang::Ko, 0, |me| vec![reaction("tada", 1, true, vec![me.clone()])]);
    assert_eq!(
        you,
        "\u{1f389} \u{b0b4}\u{ac00} :tada: \u{c774}\u{baa8}\u{c9c0}\u{b85c} \u{bc18}\u{c751}\u{d588}\u{c2b5}\u{b2c8}\u{b2e4}"
    );
    let others = words_of(Lang::Ko, 0, |_| vec![reaction("eyes", 3, false, vec![person(0)])]);
    assert_eq!(
        others,
        "\u{1f440} Ada Lee \u{b2d8} \u{c678} 2\u{ba85}\u{c774} :eyes: \u{c774}\u{baa8}\u{c9c0}\u{b85c} \u{bc18}\u{c751}\u{d588}\u{c2b5}\u{b2c8}\u{b2e4}"
    );
    let people = words_of(Lang::Ko, 0, |_| vec![reaction("eyes", 3, false, Vec::new())]);
    assert_eq!(
        people,
        "\u{1f440} 3\u{ba85}\u{c774} :eyes: \u{c774}\u{baa8}\u{c9c0}\u{b85c} \u{bc18}\u{c751}\u{d588}\u{c2b5}\u{b2c8}\u{b2e4}"
    );
}

#[test]
fn a_reaction_without_reactors_says_how_many_people_never_nobody() {
    assert_eq!(words_of(Lang::En, 0, |_| reactions(&["eyes"])), "\u{1f440} 2 people reacted with :eyes:");
    // Ids the cache does not know are counted, never shown.
    let unknown = words_of(Lang::En, 0, |_| vec![reaction("eyes", 1, false, vec![UserId::new("UNOBODY99")])]);
    assert_eq!(unknown, "\u{1f440} 1 person reacted with :eyes:");
}

#[test]
fn inline_custom_emoji_tip_is_its_name() {
    let mut s = booted(120, 40, true);
    open(&mut s, vec![("ship it :party-blob: now", Vec::new())]);
    drawn(&mut s);
    s.d.screen();
    let spot = spots(&s).into_iter().find(|t| matches!(t.tip, Tip::Emoji(_))).expect("the picture's spot");
    assert_eq!(rest_on(&mut s, &spot).1, ":party-blob:");
    // Pictures off: the name is its own text, and nothing rests.
    let mut s = booted(120, 40, false);
    open(&mut s, vec![("ship it :party-blob: now", Vec::new())]);
    drawn(&mut s);
    let screen = s.d.screen();
    let (y, line) = screen.lines().enumerate().find(|(_, l)| l.contains(":party-blob:")).expect("the text");
    let x = line.find(":party-blob:").map(|b| slakio_tui::text::width(&line[..b])).unwrap() as u16;
    let base = s.d.app.deadline();
    moved(&mut s, x + 1, y as u16);
    assert_eq!(s.d.app.deadline(), base, "no rest");
}

#[test]
fn the_tip_restyles_no_picture_cell() {
    let mut s = booted(120, 40, true);
    let ws = open(&mut s, vec![(":party-blob: shipped", reactions(&["party-blob", "tada"]))]);
    know_people(&mut s, &ws);
    drawn(&mut s);
    s.d.screen();
    // The chip of the picture, right under the text's: the tip goes over the text's picture and
    // leaves the chip's.
    let spot = chip(&s, 0);
    moved(&mut s, spot.x0, spot.y);
    let before = s.d.buffer();
    let pictured: Vec<(u16, u16)> =
        pictures::cells(&before).into_iter().flat_map(|(y, xs)| xs.into_iter().map(move |x| (x, y))).collect();
    assert_eq!(pictured.len(), 4, "the text's picture and the chip's");
    s.d.now += TIP_DELAY;
    assert!(s.d.app.on_tick(s.d.now));
    let after = s.d.buffer();
    let (rect, _) = tip_box(&before, &after).expect("a tip");
    let mut covered = 0;
    for &(x, y) in &pictured {
        let cell = &after[(x, y)];
        if rect.contains((x, y).into()) {
            covered += 1;
            assert!(!is_placeholder(cell.symbol()), "({x}, {y})");
            assert_ne!(cell.fg, before[(x, y)].fg, "({x}, {y}) keeps no picture's colour");
        } else {
            assert_eq!(cell, &before[(x, y)], "({x}, {y}) outside the tip stays");
        }
    }
    assert!(covered > 0, "the tip goes over the text's picture: {rect:?} {pictured:?}");
    for y in rect.top()..rect.bottom() {
        for x in rect.left()..rect.right() {
            assert!(!is_placeholder(after[(x, y)].symbol()), "({x}, {y})");
        }
    }
}

#[test]
fn never_over_the_input_line() {
    let mut s = one(|_| vec![reaction("tada", 2, false, vec![person(0), person(1)])]);
    let parts = s.d.app.frame().panes[0].parts;
    let spot = chip(&s, 0);
    assert_eq!(spot.y, parts.messages.bottom() - 1, "the newest's chips on the last row");
    let (rect, _) = rest_on(&mut s, &spot);
    assert!(rect.bottom() <= spot.y, "above the chip: {rect:?}");
    assert!(parts.messages.contains(rect.as_position()) && rect.bottom() <= parts.messages.bottom());
    assert!(!rect.intersects(parts.input), "{rect:?} {:?}", parts.input);
    assert!(parts.divider.is_none_or(|d| d >= rect.bottom()), "{rect:?}");
}

#[test]
fn clipped_at_the_pane_edge() {
    let names = ["+1", "eyes", "tada", "rocket", "heart", "fire", "clap", "pray", "wave", "smile", "joy", "100"];
    let mut s = booted(64, 40, false);
    open(&mut s, vec![("hello", reactions(&names))]);
    s.d.screen();
    let bounds = s.d.app.frame().panes[0].parts.messages;
    let first_row = spots(&s)[0].y;
    let spot = spots(&s).into_iter().filter(|t| t.y == first_row).max_by_key(|t| t.x1).expect("a chip");
    let Tip::Reaction(i) = spot.tip else { panic!("a chip") };
    let (rect, text) = rest_on(&mut s, &spot);
    let face = slakio_tui::emoji::get(names[i]).expect("a standard emoji");
    assert_eq!(text, format!("{face} 2 people reacted with :{}:", names[i]));
    assert!(rect.x >= bounds.x && rect.right() <= bounds.right(), "{rect:?} in {bounds:?}");
    assert!(rect.x < spot.x0.saturating_sub(1), "moved left to fit: {rect:?} {spot:?}");
}

#[test]
fn a_drag_neither_rests_nor_shows_a_tip() {
    let make = |_: &UserId| vec![reaction("tada", 2, false, vec![person(0), person(1)])];
    let gone = |s: &Scripted| !s.d.screen().contains("reacted with");
    let mut s = one(make);
    let spot = chip(&s, 0);
    let base = s.d.app.deadline();
    // A press beside the chip, then dragged onto it and held still there.
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), spot.x0, spot.y - 2);
    s.d.mouse(MouseEventKind::Drag(MouseButton::Left), spot.x0, spot.y);
    s.d.mouse(MouseEventKind::Drag(MouseButton::Left), spot.x0 + 1, spot.y);
    assert_eq!(s.d.app.deadline(), base, "no rest while the button is held");
    s.d.now += TIP_DELAY;
    s.d.app.on_tick(s.d.now);
    assert!(gone(&s), "no tip under a drag");
    // A rest that began before the drag ends with it.
    let mut s = one(make);
    moved(&mut s, spot.x0, spot.y);
    s.d.mouse(MouseEventKind::Drag(MouseButton::Left), spot.x0 + 1, spot.y);
    assert_eq!(s.d.app.deadline(), base, "the rest ended");
    s.d.now += TIP_DELAY;
    s.d.app.on_tick(s.d.now);
    assert!(gone(&s), "no tip under a drag");
}

#[test]
fn goes_on_leave_wheel_key_resize_focus_loss_and_under_a_popup() {
    let make = |_: &UserId| vec![reaction("tada", 2, false, vec![person(0), person(1)])];
    let gone = |s: &Scripted| !s.d.screen().contains("reacted with");
    // Leave.
    let mut s = one(make);
    let spot = chip(&s, 0);
    rest_on(&mut s, &spot);
    assert!(moved(&mut s, spot.x0, spot.y - 2), "drawn away");
    assert!(gone(&s));
    // The wheel; a new rest shows it again.
    let mut s = one(make);
    rest_on(&mut s, &spot);
    s.d.mouse(MouseEventKind::ScrollUp, spot.x0, spot.y);
    assert!(gone(&s));
    let again = chip(&s, 0);
    rest_on(&mut s, &TipSpot { x0: again.x0 + 1, ..again });
    // A key.
    let mut s = one(make);
    rest_on(&mut s, &spot);
    s.keys("esc");
    assert!(gone(&s));
    // A resize.
    let mut s = one(make);
    let base = s.d.app.deadline();
    rest_on(&mut s, &spot);
    s.d.app.handle_event(Event::Resize(120, 40), s.d.now);
    assert!(gone(&s));
    assert_eq!(s.d.app.deadline(), base, "nothing due");
    // The focus lost.
    let mut s = one(make);
    rest_on(&mut s, &spot);
    assert!(s.d.app.handle_event(Event::FocusLost, s.d.now));
    assert!(gone(&s));
    // Under a popup: the help over it, then away again with the pointer still there.
    let mut s = one(make);
    rest_on(&mut s, &spot);
    s.keys("?");
    assert!(gone(&s));
    s.keys("esc");
    s.d.now += TIP_DELAY;
    assert!(!s.d.app.on_tick(s.d.now));
    assert!(gone(&s), "only a new motion rests again");
}

/// The demo in the DMs view at 120×40, pictures `on` or off, in `lang`.
fn dms(lang: Lang, on: bool) -> Scripted {
    let mut s = booted(120, 40, on);
    s.d.app.i18n = I18n::new(lang);
    s.keys("space d");
    s.d.screen();
    s
}

/// The status spot of `user` of workspace A.
fn status_of(s: &Scripted, user: &str) -> StatusSpot {
    s.d.app.status_spots().into_iter().find(|t| t.user.as_str() == user).expect("its status")
}

/// The demo's Minsu Kim (a standard emoji, ending), Jiho Park (one of the workspace's own, no end).
const MINSU: &str = "UDEMOA001";
const JIHO: &str = "UDEMOA002";

/// Rest on `spot` until its tip shows, in the list panel: the tip's text, checked below the row.
fn rest_on_status(s: &mut Scripted, spot: &StatusSpot) -> String {
    let (rect, text) = rest_at(s, spot.x0, spot.y);
    let list = s.d.app.areas().list.expect("the list panel");
    assert_eq!(rect.y, spot.y + 1, "below the row: {rect:?}");
    assert!(rect.x > list.x && rect.right() < list.right(), "inside the list panel: {rect:?} {list:?}");
    text
}

#[test]
fn status_tip_en_with_end() {
    let mut s = dms(Lang::En, false);
    let spot = status_of(&s, MINSU);
    assert_eq!(pictures::text_at(&s.d.buffer(), spot.y, spot.x0, spot.x1), "\u{1f334}");
    assert_eq!(rest_on_status(&mut s, &spot), "\u{1f334} On holiday \u{b7} Until Tue 20 January, 23:30");
}

#[test]
fn status_tip_ko_with_end() {
    let mut s = dms(Lang::Ko, false);
    let spot = status_of(&s, MINSU);
    assert_eq!(
        rest_on_status(&mut s, &spot),
        "\u{1f334} On holiday \u{b7} 1\u{c6d4} 20\u{c77c} (\u{d654}) 23:30\u{ae4c}\u{c9c0}"
    );
}

#[test]
fn status_without_end_has_no_until() {
    let mut s = dms(Lang::En, false);
    let spot = status_of(&s, JIHO);
    assert_eq!(rest_on_status(&mut s, &spot), ":party-blob: Celebrating");
}

/// Long after the demo's statuses that end have ended.
fn much_later() -> slakio_core::model::Ts {
    slakio_core::model::Ts(4_102_444_800_000_000)
}

#[test]
fn an_expired_status_has_no_tip() {
    let mut s = dms(Lang::En, false);
    let spot = status_of(&s, MINSU);
    s.d.app.clock = Some(much_later);
    let screen = s.d.screen();
    assert!(s.d.app.status_spots().iter().all(|t| t.user.as_str() != MINSU), "no spot");
    assert!(!screen.contains('\u{1f334}'), "no emoji");
    let base = s.d.app.deadline();
    moved(&mut s, spot.x0, spot.y);
    assert_eq!(s.d.app.deadline(), base, "no rest");
    s.d.now += TIP_DELAY;
    assert!(!s.d.app.on_tick(s.d.now));
    assert!(!s.d.screen().contains("On holiday"), "no tip");
}

/// The demo as `--demo` builds it for a run long after its snapshot, judged by that run's
/// clock: Minsu Kim's status still holds, and its tip says until when.
#[test]
fn the_demo_run_long_after_its_snapshot_shows_a_status_with_an_end() {
    let world = slakio_tui::demo::world(much_later());
    let mut s = Scripted::booted(true, Some(world.snapshot().clone()));
    s.d.app.clock = Some(much_later);
    s.keys("space d");
    s.d.screen();
    let spot = status_of(&s, MINSU);
    let tip = rest_on_status(&mut s, &spot);
    assert!(tip.starts_with("\u{1f334} On holiday \u{b7} Until "), "{tip}");
}

#[test]
fn status_tip_keeps_the_custom_status_picture_cells() {
    let mut s = dms(Lang::En, true);
    drawn(&mut s);
    s.d.screen();
    let spot = status_of(&s, JIHO);
    let before = s.d.buffer();
    let row: Vec<u16> =
        pictures::cells(&before).into_iter().find(|(y, _)| *y == spot.y).map(|(_, xs)| xs).expect("his picture");
    assert_eq!(row, [spot.x0, spot.x0 + 1], "the spot is the picture's two cells");
    assert_eq!(spot.x1, spot.x0 + 2);
    assert_eq!(rest_on_status(&mut s, &spot), ":party-blob: Celebrating");
    let after = s.d.buffer();
    for x in row {
        assert_eq!(after[(x, spot.y)], before[(x, spot.y)], "({x}, {}) keeps its picture", spot.y);
    }
}

/// WCAG 2 relative luminance of an RGB colour.
fn luminance(c: ratatui::style::Color) -> f64 {
    let ratatui::style::Color::Rgb(r, g, b) = c else { panic!("{c:?} is not RGB") };
    let lin = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn contrast(a: ratatui::style::Color, b: ratatui::style::Color) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// Every built-in theme that draws with 24-bit colours, and a theme file of the user's own
/// (`dark` with a background of its own).
fn truecolor_themes() -> Vec<slakio_tui::theme::Theme> {
    use slakio_tui::theme::{BUILTINS, Background, Kind, Look};
    let mut themes: Vec<_> = BUILTINS.iter().filter(|t| t.kind == Kind::Truecolor).map(|t| (*t).clone()).collect();
    let dir = std::env::temp_dir().join(format!("slakio-tip-look-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("own.toml"), "extends = \"dark\"\n\n[colors]\nbg = \"#3A3F4B\"\n").unwrap();
    let look = Look { truecolor: true, background: Background::Dark, no_color: false };
    let own = slakio_tui::theme::load("own", look, Some(&dir));
    std::fs::remove_dir_all(&dir).unwrap();
    themes.push(own.expect("the theme file"));
    themes
}

/// The tip is a popup as the others are: their border (the accent, which every built-in theme
/// keeps at 3:1 at least on its background) on their surface. So its border stands 3:1 at
/// least apart from the timeline under it, and its text reads 4.5:1 on its surface, in every
/// theme and in a theme file of the user's own.
#[test]
fn the_tip_stands_apart_from_the_timeline_in_every_theme() {
    let themes = truecolor_themes();
    assert!(themes.len() >= 12, "the built-ins and the user's own");
    for theme in themes {
        let mut s = one(|_| vec![reaction("eyes", 1, false, vec![person(2)])]);
        s.d.app.theme = theme.clone();
        let before = s.d.buffer();
        let spot = chip(&s, 0);
        let (rect, _) = rest_on(&mut s, &spot);
        let after = s.d.buffer();
        let n = &theme.name;
        let border = after[(rect.x, rect.y)].fg;
        let under = before[(rect.x, rect.y)].bg;
        let under = if matches!(under, ratatui::style::Color::Rgb(..)) { under } else { theme.bg };
        assert!(contrast(border, under) >= 3.0, "{n}: border on the timeline {:.2}", contrast(border, under));
        assert_eq!(Some(border), theme.border(true).fg, "{n}: the popups' border");
        let text = &after[(rect.x + 5, rect.y + 1)];
        assert!(contrast(text.fg, text.bg) >= 4.5, "{n}: text on the tip {:.2}", contrast(text.fg, text.bg));
    }
}

/// The lines of the tip over chip `i`, at every width from 50 to 120 columns (24 rows), in
/// `lang`.
fn tip_lines_at_every_width(lang: Lang, make: impl Fn(&UserId) -> Vec<Reaction>) -> Vec<(u16, Vec<String>)> {
    let mut s = one(make);
    s.d.app.i18n = I18n::new(lang);
    (50..=120)
        .map(|w| {
            s.d.app.resize(w, 24);
            s.d.screen();
            let spot = chip(&s, 0);
            let (rect, _) = rest_on(&mut s, &spot);
            let buf = s.d.buffer();
            let lines = (rect.y + 1..rect.bottom() - 1)
                .map(|y| pictures::text_at(&buf, y, rect.x + 1, rect.right() - 1).trim().to_string())
                .collect();
            moved(&mut s, 0, 0);
            (w, lines)
        })
        .collect()
}

/// A tip's lines break between the names and "and 2 others", never inside one, at any width.
#[test]
fn the_tip_never_breaks_inside_a_name_or_how_many_more() {
    let five = |me: &UserId| vec![reaction("tada", 5, true, vec![me.clone(), person(0), person(1), person(2)])];
    let en = ["Ada Lee", "Bo Kim", "and 2 others"];
    let ko = ["Ada Lee \u{b2d8}", "Bo Kim \u{b2d8}", "\u{c678} 2\u{ba85}\u{c774}"];
    for (lang, kept) in [(Lang::En, en), (Lang::Ko, ko)] {
        let mut broke = 0;
        for (w, lines) in tip_lines_at_every_width(lang, five) {
            broke += usize::from(lines.len() > 1);
            if w == 120 {
                let all = lines.join(" ");
                assert!(kept.iter().all(|k| all.contains(k)), "{lang:?}: every phrase is said: {lines:?}");
            }
            for (k, pair) in kept.iter().flat_map(|k| lines.windows(2).map(move |p| (k, p))) {
                let across = format!("{} {}", pair[0].trim_end(), pair[1]);
                let split = across.contains(k) && !pair[0].contains(k) && !pair[1].contains(k);
                assert!(!split, "{lang:?} at {w}: {k:?} broken in {lines:?}");
            }
        }
        assert!(broke > 0, "{lang:?}: some width wraps the tip");
    }
}
