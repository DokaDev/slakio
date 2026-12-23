//! The strip of a message's actions: drawn only into the blank cells at the right end of the
//! message's first row, on the message under the pointer else the selected one; its items go from
//! the left where they do not fit, the menu last; a workspace's own quick reaction is its picture
//! only once the terminal holds it, never fetched for the strip. A release over the item pressed
//! runs it (a quick reaction with the chip's guards), never a double click, never within 150 ms of
//! the strip coming; a right-click opens the menu. Each item has a tip naming it and its key.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "the shared harness has more than these tests use")]
mod scripted;

use pictures::{booted, cells, drawn, frame, reactions, text_at};
use ratatui::crossterm::event::{Event as Term, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::{Command, Event, Request};
use slakio_core::emoji_name::EmojiName;
use slakio_core::i18n::{I18n, Label, Lang};
use slakio_core::model::{Message, Reaction, Target, Ts, WorkspaceId};
use slakio_core::sanitize::Remote;
use slakio_tui::action::{Action, PaneAction};
use slakio_tui::app::WHICH_KEY_DELAY;
use slakio_tui::app::pane::{Tip, TipSpot};
use slakio_tui::app::query::PaneKind;
use slakio_tui::app::tips::TIP_DELAY;
use std::time::Duration;

/// Longer than every settle time (a double click, the strip's items moving).
const LATER: Duration = Duration::from_millis(600);

const Q1: Action = Action::Pane(PaneAction::QuickReact(1));
const Q2: Action = Action::Pane(PaneAction::QuickReact(2));
const Q3: Action = Action::Pane(PaneAction::QuickReact(3));
const ADD: Action = Action::Pane(PaneAction::EmojiPick);
const THREAD: Action = Action::Pane(PaneAction::OpenThread);
const MORE: Action = Action::Pane(PaneAction::MessageMenu);
const ALL: [Action; 6] = [Q1, Q2, Q3, ADD, THREAD, MORE];

/// `deploys` opened with `messages` (text, reactions), oldest first, all by one person, `gap`
/// seconds apart; its workspace.
fn open(s: &mut Scripted, messages: Vec<(&str, Vec<Reaction>)>, gap: u64) -> WorkspaceId {
    s.d.list_cursor_on("deploys");
    s.keys("enter");
    let mut e = s.b.reply(0);
    let Event::History(page) = &mut e.event else { panic!("a page") };
    let ws = page.target.workspace().clone();
    let author = page.messages[0].user.clone();
    page.messages = (messages.into_iter().enumerate())
        .map(|(k, (text, reactions))| Message {
            ts: Ts(1_767_603_600_000_000 + k as u64 * gap * 1_000_000),
            user: author.clone(),
            text: Remote::new(text),
            thread: None,
            reactions,
            edited: false,
            emoji_pictures: Vec::new(),
            client_msg_id: None,
            parent: None,
            system: None,
            files: Vec::new(),
        })
        .collect();
    page.complete = true;
    s.b.push(e);
    s.pump();
    ws
}

/// Booted at `w`×40 with reactions on, `deploys` open with `messages` an hour apart, message
/// `selected` selected; drawn and settled.
fn ready_with(w: u16, messages: Vec<(&str, Vec<Reaction>)>, selected: usize) -> Scripted {
    let mut s = booted(w, 40, false);
    s.b.caps.reactions = true;
    s.d.app.backend = Some(s.b.caps);
    open(&mut s, messages, 3600);
    s.d.app.select_message(selected);
    settle(&mut s);
    s
}

/// "first" and "hello" (reacted `tada` by others), "hello" selected.
fn ready() -> Scripted {
    ready_with(120, vec![("first", Vec::new()), ("hello", reactions(&["tada"]))], 1)
}

/// Draw, let every settle time pass, draw again.
fn settle(s: &mut Scripted) {
    s.d.screen();
    s.d.now += LATER;
    s.d.screen();
}

fn spots(s: &Scripted, kind: PaneKind) -> Vec<TipSpot> {
    s.d.pane(kind).expect("a pane").strip_spots()
}

/// The strip's items in the conversation, left to right.
fn strip(s: &Scripted) -> Vec<TipSpot> {
    spots(s, PaneKind::Conversation)
}

fn actions(s: &Scripted) -> Vec<Action> {
    strip(s).into_iter().map(|t| if let Tip::Action(a) = t.tip { a } else { unreachable!() }).collect()
}

fn item(s: &Scripted, action: Action) -> TipSpot {
    strip(s).into_iter().find(|t| t.tip == Tip::Action(action)).unwrap_or_else(|| panic!("{action:?} in the strip"))
}

/// The timestamp of message `i` of the conversation.
fn ts(s: &Scripted, i: usize) -> Ts {
    s.d.pane(PaneKind::Conversation).expect("a pane").messages()[i].ts
}

/// The first row drawn of message `i` that is not a date separator (its header row).
fn rows_of(s: &Scripted, i: usize) -> Vec<u16> {
    let rows = s.d.pane(PaneKind::Conversation).expect("a pane").drawn_rows();
    rows.into_iter().filter(|r| r.0 == i).map(|r| r.1).collect()
}

/// A column inside the conversation's messages, left of any strip.
fn pane_x(s: &Scripted) -> u16 {
    s.d.pane_area(PaneKind::Conversation).expect("a pane").x + 6
}

fn selected(s: &Scripted) -> Option<usize> {
    s.d.pane(PaneKind::Conversation).expect("a pane").selected()
}

fn mouse(s: &mut Scripted, kind: MouseEventKind, (x, y): (u16, u16)) -> bool {
    let redraw = s.d.mouse(kind, x, y);
    s.pump();
    redraw
}

/// A left press and release at `at`.
fn click(s: &mut Scripted, at: (u16, u16)) {
    mouse(s, MouseEventKind::Down(MouseButton::Left), at);
    mouse(s, MouseEventKind::Up(MouseButton::Left), at);
}

/// Every reaction request the backend got: (name, add).
fn writes(s: &Scripted) -> Vec<(String, bool)> {
    let of = |r: &Request| match &r.command {
        Command::React { name, add, .. } => Some((name.as_str().to_string(), *add)),
        _ => None,
    };
    s.b.log.iter().chain(&s.b.held).filter_map(of).collect()
}

/// The terminal loses (`false`) or gets the focus.
fn focus(s: &mut Scripted, gained: bool) {
    let e = if gained { Term::FocusGained } else { Term::FocusLost };
    s.d.app.handle_event(e, s.d.now);
}

/// Every cell the strip changed, comparing the screen with the strip and without it (the
/// terminal away): each was blank without it, on the strip's row, inside the strip's cells.
fn only_blank_cells_changed(s: &mut Scripted, case: &str) {
    let with = s.d.buffer();
    let items = strip(s);
    assert!(!items.is_empty(), "{case}: a strip\n{}", s.d.screen());
    focus(s, false);
    let without = s.d.buffer();
    assert!(strip(s).is_empty(), "{case}: none while the terminal is away");
    focus(s, true);
    let (y, x0, x1) = (items[0].y, items[0].x0, items[items.len() - 1].x1);
    assert!(items.iter().all(|t| t.y == y), "{case}: one row");
    // At least two blank cells after what the row shows.
    assert!((x0 - 2..x0).all(|x| without[(x, y)].symbol() == " "), "{case}: two blanks before it");
    let area = with.area;
    for (yy, xx) in (0..area.height).flat_map(|y| (0..area.width).map(move |x| (y, x))) {
        if with[(xx, yy)].symbol() != without[(xx, yy)].symbol() {
            assert!(yy == y && (x0..x1).contains(&xx), "{case}: ({xx}, {yy}) changed outside the strip");
            assert_eq!(without[(xx, yy)].symbol(), " ", "{case}: ({xx}, {yy}) was not blank");
        }
    }
}

#[test]
fn is_drawn_only_in_blank_cells_of_the_header_row_never_over_body_text() {
    // Comfortable: on the header row, not the text.
    let mut s = ready();
    assert_eq!(actions(&s), ALL);
    let screen = s.d.screen();
    let line = |y: u16| screen.lines().nth(usize::from(y)).unwrap_or_default().to_string();
    let header = rows_of(&s, 1).into_iter().find(|&y| !line(y).contains("hello"));
    assert_eq!(Some(strip(&s)[0].y), header, "{screen}");
    only_blank_cells_changed(&mut s, "comfortable");
    // Compact, wide: in the blank before the time of the first row.
    s.d.app.settings.compact = true;
    s.d.screen();
    let last = strip(&s).pop().expect("a strip");
    let line = s.d.screen().lines().nth(usize::from(last.y)).unwrap().to_string();
    let after = text_at(&s.d.buffer(), last.y, last.x1, last.x1 + 6);
    assert!(line.contains("hello") && after.starts_with(' ') && after.contains(':'), "the time after it: {line}");
    only_blank_cells_changed(&mut s, "compact");
    // Compact, narrow: the stacked header row.
    s.d.app.resize(60, 40);
    s.d.screen();
    only_blank_cells_changed(&mut s, "compact stacked");
    // A grouped message: its first text row's free end.
    let mut s = booted(120, 40, false);
    open(&mut s, vec![("first", Vec::new()), ("second, right after", Vec::new())], 60);
    s.d.app.select_message(1);
    settle(&mut s);
    assert_eq!(strip(&s)[0].y, rows_of(&s, 1)[0]);
    only_blank_cells_changed(&mut s, "grouped");
}

#[test]
fn follows_the_pointer_in_the_pane_else_the_selected_message() {
    let mut s = ready();
    assert!(strip(&s).iter().all(|t| t.ts == ts(&s, 1)), "on the selected message");
    let y = rows_of(&s, 0)[rows_of(&s, 0).len() - 1];
    let x = pane_x(&s);
    mouse(&mut s, MouseEventKind::Moved, (x, y));
    s.d.screen();
    assert!(!strip(&s).is_empty() && strip(&s).iter().all(|t| t.ts == ts(&s, 0)), "under the pointer");
    assert_eq!(selected(&s), Some(1), "a motion selects nothing");
    // Off the pane (on the list): back on the selected message.
    mouse(&mut s, MouseEventKind::Moved, (2, 5));
    s.d.screen();
    assert!(!strip(&s).is_empty() && strip(&s).iter().all(|t| t.ts == ts(&s, 1)));
    // None while a popup is up.
    s.keys("m m");
    let screen = s.d.screen();
    assert!(strip(&s).is_empty(), "{screen}");
}

#[test]
fn narrow_space_drops_items_from_the_left_and_keeps_more_last() {
    let mut s = ready();
    let mut seen = Vec::new();
    for w in (60..=120).rev() {
        s.d.app.resize(w, 40);
        s.d.screen();
        let shown = actions(&s);
        assert!(ALL.ends_with(&shown), "{w}: {shown:?} is the table's end");
        if !shown.is_empty() {
            assert_eq!(shown.last(), Some(&MORE), "{w}");
        }
        seen.push(shown.len());
    }
    assert!(seen.contains(&6) && seen.iter().any(|n| (1..6).contains(n)), "{seen:?}");
}

#[test]
fn no_free_cell_no_strip() {
    // A grouped message whose first row is text to the end: nowhere to go.
    let mut s = booted(80, 40, false);
    let long = "x".repeat(400);
    open(&mut s, vec![("first", Vec::new()), (&long, Vec::new())], 60);
    s.d.app.select_message(1);
    settle(&mut s);
    assert!(strip(&s).is_empty(), "{}", s.d.screen());
    // Its header-less neighbour still gets one.
    s.d.app.select_message(0);
    s.d.screen();
    assert!(!strip(&s).is_empty());
}

#[test]
fn a_move_within_the_same_message_draws_nothing() {
    let mut s = ready();
    let y = rows_of(&s, 0)[rows_of(&s, 0).len() - 1];
    let x = pane_x(&s);
    assert!(mouse(&mut s, MouseEventKind::Moved, (x, y)), "onto another message");
    s.d.screen();
    let x = pane_x(&s);
    assert!(!mouse(&mut s, MouseEventKind::Moved, (x + 4, y)), "along it");
    let more = item(&s, MORE);
    assert!(mouse(&mut s, MouseEventKind::Moved, (more.x0, more.y)), "onto an item");
    s.d.screen();
    let first = strip(&s);
    assert!(!mouse(&mut s, MouseEventKind::Moved, (more.x0, more.y)), "the same cell");
    let add = item(&s, ADD);
    assert!(mouse(&mut s, MouseEventKind::Moved, (add.x0, add.y)), "onto another item");
    assert!(!mouse(&mut s, MouseEventKind::Moved, (add.x0 + 1, add.y)), "within it");
    s.d.screen();
    assert_eq!(strip(&s), first, "the strip stays put");
}

#[test]
fn writes_off_shows_only_thread_and_more() {
    let mut s = ready();
    let mut caps = s.b.caps;
    caps.reactions = false;
    s.d.app.backend = Some(caps);
    s.d.screen();
    assert_eq!(actions(&s), [THREAD, MORE]);
    let line = s.d.screen().lines().nth(usize::from(item(&s, MORE).y)).unwrap().to_string();
    let drawn = if s.d.app.settings.icons { "\u{21B3} \u{22EF}" } else { "> ..." };
    assert!(line.contains(drawn), "{line}");
    s.d.app.settings.icons = !s.d.app.settings.icons;
    let line = s.d.screen().lines().nth(usize::from(item(&s, MORE).y)).unwrap().to_string();
    let drawn = if s.d.app.settings.icons { "\u{21B3} \u{22EF}" } else { "> ..." };
    assert!(line.contains(drawn), "icons the other way: {line}");
}

/// The user reacts most with `party-blob` (the demo workspace's own) in `ws`.
fn party_first(s: &mut Scripted, ws: &WorkspaceId) {
    let name = EmojiName::parse("party-blob").unwrap();
    let now = s.d.app.now_ts().secs();
    for _ in 0..5 {
        s.d.app.emoji_use.sent(ws, &name, now);
    }
}

fn emoji_asked(asked: &[Request]) -> usize {
    asked.iter().filter(|r| matches!(r.command, Command::Image { .. })).count()
}

#[test]
fn custom_quick_reaction_is_a_cached_picture_or_clipped_text_and_never_fetches() {
    for (on, in_text) in [(false, false), (true, false), (true, true)] {
        let case = format!("pictures {on}, in the text {in_text}");
        let mut s = booted(120, 40, on);
        s.b.caps.reactions = true;
        s.d.app.backend = Some(s.b.caps);
        let text = if in_text { "ship it :party-blob:" } else { "ship it" };
        let ws = open(&mut s, vec![("first", Vec::new()), (text, Vec::new())], 3600);
        party_first(&mut s, &ws);
        s.d.app.select_message(1);
        drawn(&mut s);
        let asked = frame(&mut s);
        assert_eq!(emoji_asked(&asked), 0, "{case}: nothing asked after: {asked:?}");
        let q = item(&s, Q1);
        assert_eq!(q.name, "party-blob", "{case}");
        let buf = s.d.buffer();
        let placeholders = cells(&buf).into_iter().find(|(y, _)| *y == q.y).map(|(_, xs)| xs).unwrap_or_default();
        let shown = (q.x0..q.x1).all(|x| placeholders.contains(&x));
        if on && in_text {
            assert!(shown && q.x1 - q.x0 == 2, "{case}: its picture, held already");
        } else {
            assert!(!shown, "{case}");
            assert_eq!(text_at(&buf, q.y, q.x0, q.x1), ":part\u{2026}", "{case}: its name, cut");
        }
    }
}

#[test]
fn the_menu_names_a_custom_quick_reaction_once() {
    let mut s = booted(120, 40, false);
    s.b.caps.reactions = true;
    s.d.app.backend = Some(s.b.caps);
    let ws = open(&mut s, vec![("first", Vec::new()), ("ship it", Vec::new())], 3600);
    party_first(&mut s, &ws);
    s.d.app.select_message(1);
    s.keys("m m");
    let rows = s.d.app.menu_rows();
    assert_eq!(rows[0].1, ":party-blob:", "{rows:?}");
    assert_eq!(rows[1].1, "\u{1F440}  :eyes:", "an emoji with a glyph keeps its name after it: {rows:?}");
}

#[test]
fn a_wide_glyph_that_does_not_fit_is_dropped_not_cut() {
    let mut s = ready();
    let mut partial = false;
    for w in (60..=120).rev() {
        s.d.app.resize(w, 40);
        let buf = s.d.buffer();
        let items = strip(&s);
        for t in items.iter().filter(|t| matches!(t.tip, Tip::Action(Action::Pane(PaneAction::QuickReact(_))))) {
            assert_eq!(t.x1 - t.x0, 2, "{w}: an emoji is two cells");
            let glyph = buf[(t.x0, t.y)].symbol();
            assert_eq!(slakio_tui::text::width(glyph), 2, "{w}: {glyph:?} whole");
        }
        let quick = items.iter().filter(|t| t.name.len() > 1).count();
        partial |= (1..3).contains(&quick);
    }
    assert!(partial, "some width shows only part of the quick reactions");
}

#[test]
fn a_release_over_the_pressed_item_runs_it_and_moving_off_cancels() {
    let mut s = ready();
    // Moving off between the press and the release: nothing.
    let q2 = item(&s, Q2);
    mouse(&mut s, MouseEventKind::Down(MouseButton::Left), (q2.x0, q2.y));
    mouse(&mut s, MouseEventKind::Moved, (q2.x0 - 6, q2.y));
    mouse(&mut s, MouseEventKind::Moved, (q2.x0, q2.y));
    mouse(&mut s, MouseEventKind::Up(MouseButton::Left), (q2.x0, q2.y));
    // Pressed on one item, let go on another: nothing.
    let q3 = item(&s, Q3);
    mouse(&mut s, MouseEventKind::Down(MouseButton::Left), (q2.x0, q2.y));
    mouse(&mut s, MouseEventKind::Up(MouseButton::Left), (q3.x0, q3.y));
    assert!(writes(&s).is_empty(), "{:?}", writes(&s));
    s.d.now += LATER;
    let q1 = item(&s, Q1);
    click(&mut s, (q1.x0, q1.y));
    assert_eq!(writes(&s), [("eyes".to_string(), true)]);
    // Add reaction: the picker; more: the menu.
    s.d.now += LATER;
    let add = item(&s, ADD);
    click(&mut s, (add.x0 + 1, add.y));
    assert!(s.d.screen().lines().any(|l| l.contains("\u{256D} React ")), "{}", s.d.screen());
    s.keys("esc");
    s.d.screen();
    s.d.now += LATER;
    let more = item(&s, MORE);
    click(&mut s, (more.x0, more.y));
    assert!(s.d.app.message_menu().is_some());
}

#[test]
fn a_release_selects_the_message_and_never_starts_a_double_click() {
    let mut s = ready();
    let y = rows_of(&s, 0)[rows_of(&s, 0).len() - 1];
    let x = pane_x(&s);
    mouse(&mut s, MouseEventKind::Moved, (x, y));
    settle(&mut s);
    let q1 = item(&s, Q1);
    assert_eq!(q1.ts, ts(&s, 0));
    click(&mut s, (q1.x0, q1.y));
    assert_eq!(selected(&s), Some(0), "the release selected its message");
    assert_eq!(writes(&s), [("eyes".to_string(), true)]);
    // The second click of a double click on the same item: no thread, no second write.
    click(&mut s, (q1.x0, q1.y));
    assert_eq!(writes(&s).len(), 1);
    assert!(s.d.pane(PaneKind::Thread).is_none(), "no thread opened");
}

#[test]
fn right_click_opens_the_menu_and_never_writes() {
    let mut s = ready();
    for a in [Q1, ADD, MORE] {
        let t = item(&s, a);
        mouse(&mut s, MouseEventKind::Down(MouseButton::Right), (t.x0, t.y));
        mouse(&mut s, MouseEventKind::Up(MouseButton::Right), (t.x0, t.y));
        assert!(s.d.app.message_menu().is_some(), "{a:?}");
        s.keys("esc");
        settle(&mut s);
    }
    assert!(writes(&s).is_empty(), "{:?}", writes(&s));
    assert!(!s.d.screen().lines().any(|l| l.contains("\u{256D} React ")));
}

#[test]
fn a_release_within_150ms_of_the_strip_appearing_only_selects() {
    let mut s = ready();
    let y = rows_of(&s, 0)[rows_of(&s, 0).len() - 1];
    let x = pane_x(&s);
    mouse(&mut s, MouseEventKind::Moved, (x, y));
    s.d.screen();
    s.d.now += Duration::from_millis(100);
    let more = item(&s, MORE);
    assert_eq!(more.ts, ts(&s, 0));
    click(&mut s, (more.x0, more.y));
    assert_eq!(selected(&s), Some(0), "it selects");
    assert!(s.d.app.message_menu().is_none(), "and runs nothing");
    s.d.now += Duration::from_millis(100);
    s.d.screen();
    click(&mut s, (more.x0, more.y));
    assert!(s.d.app.message_menu().is_some(), "past 150 ms it runs");
}

#[test]
fn a_press_within_150ms_of_the_strip_appearing_only_selects_however_late_the_release() {
    for action in [ADD, THREAD] {
        let mut s = ready();
        let y = rows_of(&s, 0)[rows_of(&s, 0).len() - 1];
        let x = pane_x(&s);
        mouse(&mut s, MouseEventKind::Moved, (x, y));
        s.d.screen();
        let spot = item(&s, action);
        s.d.now += Duration::from_millis(10);
        mouse(&mut s, MouseEventKind::Down(MouseButton::Left), (spot.x0, spot.y));
        s.d.now += Duration::from_millis(150);
        mouse(&mut s, MouseEventKind::Up(MouseButton::Left), (spot.x0, spot.y));
        assert_eq!(selected(&s), Some(0), "{action:?}: it selects");
        assert!(!s.d.screen().lines().any(|l| l.contains("\u{256D} React ")), "{action:?}: no picker");
        assert!(s.d.pane(PaneKind::Thread).is_none(), "{action:?}: no thread");
    }
}

#[test]
fn a_click_on_a_popup_over_a_quick_reaction_only_closes_it() {
    let mut s = ready();
    let q1 = item(&s, Q1);
    let drawn = |s: &Scripted| text_at(&s.d.buffer(), q1.y, q1.x0, q1.x1);
    let was = drawn(&s);
    // `Space` held past the which-key popup's wait: the popup is up, over the item.
    s.keys("space");
    s.d.now += WHICH_KEY_DELAY;
    assert!(s.d.app.which_key_visible(s.d.now));
    assert_ne!(drawn(&s), was, "the popup over the item\n{}", s.d.screen());
    click(&mut s, (q1.x0, q1.y));
    s.d.screen();
    assert!(writes(&s).is_empty(), "a click on the popup");
    assert!(!s.d.app.which_key_visible(s.d.now), "the popup gone");
    // The second click of a double click on it lands on the item just shown again: nothing.
    s.d.now += Duration::from_millis(200);
    click(&mut s, (q1.x0, q1.y));
    assert!(writes(&s).is_empty(), "the second click of a double click");
    settle(&mut s);
    click(&mut s, (q1.x0, q1.y));
    assert_eq!(writes(&s), [("eyes".to_string(), true)], "then a click on it writes");
}

#[test]
fn a_strip_back_after_the_terminal_was_too_small_counts_as_just_come() {
    // Too small for the panes and drawn so, then the size it had: the strip is where it was,
    // but it was not on screen in between. 100 ms after: nothing; 500 ms after: it writes.
    for (after, wrote) in [(100, 0), (500, 1)] {
        let mut s = ready();
        let q1 = item(&s, Q1);
        s.d.app.resize(40, 10);
        s.d.screen();
        s.d.app.resize(120, 40);
        s.d.screen();
        assert_eq!(item(&s, Q1), q1, "where it was");
        s.d.now += Duration::from_millis(after);
        click(&mut s, (q1.x0, q1.y));
        assert_eq!(writes(&s).len(), wrote, "{after} ms after it came back");
    }
}

#[test]
fn a_press_on_a_quick_reaction_right_after_focus_gained_writes_nothing_however_late_the_release() {
    let mut s = ready();
    let q1 = item(&s, Q1);
    focus(&mut s, true);
    s.d.now += Duration::from_millis(10);
    mouse(&mut s, MouseEventKind::Down(MouseButton::Left), (q1.x0, q1.y));
    s.d.now += Duration::from_millis(200);
    mouse(&mut s, MouseEventKind::Up(MouseButton::Left), (q1.x0, q1.y));
    assert!(writes(&s).is_empty(), "pressed 10 ms after the focus came back, let go 200 ms after");
    settle(&mut s);
    click(&mut s, (q1.x0, q1.y));
    assert_eq!(writes(&s), [("eyes".to_string(), true)], "a click well after the focus came back writes");
}

/// A click no hand makes: what it is, the read with its press, and the read with its release when
/// it comes apart.
type Case = (&'static str, Vec<Term>, Option<Vec<Term>>);

/// `events` read in one burst, run as the binary's loop runs them: taken whole, then an event a
/// turn, the backend's turn and a frame between, all at the time they were read.
fn read_together(s: &mut Scripted, events: Vec<Term>) {
    s.d.app.take_events(events, s.d.now);
    while s.d.app.next_event(s.d.now).is_some() {
        s.pump();
        s.d.screen();
    }
}

#[test]
fn a_quick_reaction_pressed_and_let_go_in_one_read_or_with_a_paste_writes_nothing() {
    let q1 = item(&ready(), Q1);
    let left = |kind| Term::Mouse(MouseEvent { kind, column: q1.x0, row: q1.y, modifiers: KeyModifiers::NONE });
    let (down, up) = (left(MouseEventKind::Down(MouseButton::Left)), left(MouseEventKind::Up(MouseButton::Left)));
    let paste = Term::Paste(" pasted".into());
    // What a hand never does: typed or pasted bytes, read together; the press, then the release
    // in a read of its own 300 ms later, where there is one.
    let cases: [Case; 3] = [
        ("a press and its release read together", vec![down.clone(), up.clone()], None),
        ("a bracketed paste and a click", vec![paste.clone(), down.clone(), up.clone()], None),
        ("a press read with a bracketed paste", vec![paste, down], Some(vec![up])),
    ];
    for (case, press, release) in cases {
        let mut s = ready();
        read_together(&mut s, press);
        if let Some(release) = release {
            s.d.now += Duration::from_millis(300);
            read_together(&mut s, release);
        }
        assert!(writes(&s).is_empty(), "{case}: {:?}", writes(&s));
        settle(&mut s);
        click(&mut s, (q1.x0, q1.y));
        assert_eq!(writes(&s), [("eyes".to_string(), true)], "{case}: then a click writes");
    }
}

#[test]
fn thread_pane_strip_has_no_thread_item() {
    let mut s = ready();
    let target = s.d.pane(PaneKind::Conversation).unwrap().target().clone();
    let root = ts(&s, 1);
    let thread = Target::Thread {
        workspace: target.workspace().clone(),
        conversation: target.conversation().clone(),
        thread: root,
    };
    s.d.app.open_beside(thread.clone());
    s.pump();
    let i = s.b.held.iter().position(|r| matches!(&r.command, Command::History { target, .. } if *target == thread));
    let mut e = s.b.reply(i.expect("the thread asked for"));
    let Event::History(page) = &mut e.event else { panic!("a page") };
    let author = s.d.pane(PaneKind::Conversation).unwrap().messages()[1].user.clone();
    page.messages = [(root, "hello"), (Ts(root.0 + 60_000_000), "a reply")]
        .into_iter()
        .map(|(ts, text)| Message {
            ts,
            user: author.clone(),
            text: Remote::new(text),
            thread: None,
            reactions: Vec::new(),
            edited: false,
            emoji_pictures: Vec::new(),
            client_msg_id: None,
            parent: None,
            system: None,
            files: Vec::new(),
        })
        .collect();
    page.complete = true;
    s.b.push(e);
    s.pump();
    s.d.app.select_message(1);
    settle(&mut s);
    let items: Vec<Tip> = spots(&s, PaneKind::Thread).into_iter().map(|t| t.tip).collect();
    assert!(items.contains(&Tip::Action(MORE)) && items.contains(&Tip::Action(ADD)), "{items:?}");
    assert!(!items.contains(&Tip::Action(THREAD)), "{items:?}");
}

/// Rest on `spot` until its tip shows; the screen then.
fn rest(s: &mut Scripted, spot: &TipSpot) -> String {
    mouse(s, MouseEventKind::Moved, (spot.x0, spot.y));
    s.d.screen();
    s.d.now += TIP_DELAY;
    assert!(s.d.app.on_tick(s.d.now), "the tip shows");
    s.d.screen()
}

#[test]
fn a_strip_item_tip_names_the_action_and_its_key_in_en_and_ko() {
    let mut s = ready();
    let add = item(&s, ADD);
    let screen = rest(&mut s, &add);
    assert!(screen.contains("Add reaction \u{B7} e"), "{screen}");
    let q1 = item(&s, Q1);
    let screen = rest(&mut s, &q1);
    assert!(screen.contains("React with :eyes: \u{B7} m 1"), "{screen}");
    s.d.app.i18n = I18n::new(Lang::Ko);
    let ko = I18n::new(Lang::Ko);
    let screen = rest(&mut s, &add);
    let want = format!("{} \u{B7} e", ko.label(Label::StripAddReaction));
    assert!(screen.contains(&want), "{screen}");
    let more = item(&s, MORE);
    let screen = rest(&mut s, &more);
    let want = format!("{} \u{B7} m m", ko.label(Label::StripMore));
    assert!(screen.contains(&want), "{screen}");
}

#[test]
fn one_tip_at_a_time_between_chips_and_strip() {
    let mut s = ready();
    let chip = s.d.pane(PaneKind::Conversation).unwrap().tip_spots().into_iter().find(|t| t.tip == Tip::Reaction(0));
    let screen = rest(&mut s, &chip.expect("the chip"));
    assert!(screen.contains("reacted with :tada:"), "{screen}");
    let add = item(&s, ADD);
    let screen = rest(&mut s, &add);
    assert!(screen.contains("Add reaction"), "{screen}");
    assert!(!screen.contains("reacted with :tada:"), "the chip's tip went: {screen}");
}

#[test]
fn a_chip_click_is_not_delayed_by_the_strip_moving() {
    let mut s = ready();
    let chip = s.d.pane(PaneKind::Conversation).unwrap().tip_spots().into_iter().find(|t| t.tip == Tip::Reaction(0));
    let chip = chip.expect("the chip");
    // The strip comes onto "first" and back onto "hello" (the pointer over its chip), at once.
    let before = strip(&s);
    let y = rows_of(&s, 0)[rows_of(&s, 0).len() - 1];
    let x = pane_x(&s);
    mouse(&mut s, MouseEventKind::Moved, (x, y));
    s.d.screen();
    assert_ne!(strip(&s), before, "the strip moved");
    mouse(&mut s, MouseEventKind::Moved, (chip.x0 + 1, chip.y));
    s.d.screen();
    assert_eq!(strip(&s), before, "and came back");
    click(&mut s, (chip.x0 + 1, chip.y));
    assert_eq!(writes(&s), [("tada".to_string(), true)], "the chip still writes at once");
}

#[test]
fn the_strip_the_guide_and_the_menu_ask_for_nothing() {
    for on in [false, true] {
        let mut s = booted(120, 40, on);
        s.b.caps.reactions = true;
        s.d.app.backend = Some(s.b.caps);
        open(&mut s, vec![("first", Vec::new()), ("hello", reactions(&["tada"]))], 3600);
        s.d.app.select_message(1);
        frame(&mut s);
        let before = s.b.log.len() + s.b.held.len();
        let mut asked = frame(&mut s);
        assert!(!strip(&s).is_empty(), "the strip is drawn");
        let y = rows_of(&s, 0)[0];
        let x = pane_x(&s);
        mouse(&mut s, MouseEventKind::Moved, (x, y));
        asked.extend(frame(&mut s));
        s.keys("m");
        s.d.now += slakio_tui::app::WHICH_KEY_DELAY;
        asked.extend(frame(&mut s));
        assert!(s.d.screen().contains("Copy the selected messages"), "the guide shows");
        s.keys("esc");
        s.keys("m m");
        assert!(s.d.app.message_menu().is_some());
        asked.extend(frame(&mut s));
        s.keys("esc");
        asked.extend(frame(&mut s));
        assert!(asked.is_empty(), "pictures {on}: {asked:?}");
        assert_eq!(s.b.log.len() + s.b.held.len(), before, "pictures {on}: {:?}", s.b.held);
    }
}
