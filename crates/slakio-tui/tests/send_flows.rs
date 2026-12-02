//! Writing and sending from the composer over a scripted backend: the composer takes text only
//! where a message could be posted (a backend that posts, a workspace booted from it, a
//! conversation of the user's), by key or by click, and says why not elsewhere.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "no read is failed here")]
mod scripted;

use ratatui::crossterm::event::{MouseButton, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::{Command, Envelope, Event};
use slakio_core::model::SavedState;
use slakio_tui::app::Mode;
use slakio_tui::app::model::Row;
use slakio_world::World;

/// `name` open from the list, its newest page in.
fn opened(s: &mut Scripted, name: &str) {
    s.d.list_cursor_on(name);
    s.keys("enter");
    answer_all(s);
}

/// Answer every request held, as the world would, until none is left.
fn answer_all(s: &mut Scripted) {
    for _ in 0..20 {
        if s.b.held.is_empty() {
            return;
        }
        s.b.answer(0);
        s.pump();
    }
}

/// Where the focused pane's composer is: a cell in the middle of its input row.
fn composer_at(s: &Scripted) -> (u16, u16) {
    let focused = s.d.app.focused_pane().expect("a pane").handle();
    let (_, area) = s.d.app.panes_on_screen().into_iter().find(|(p, _)| p.handle() == focused).expect("on screen");
    let screen = s.d.screen();
    let y = screen.lines().position(|l| l.contains("\u{2502} \u{203A} ")).expect("a composer");
    (area.x + area.width / 2, y as u16)
}

/// Press and let go the left button at `at`.
fn click(s: &mut Scripted, (x, y): (u16, u16)) {
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    s.pump();
}

const READ_ONLY: &str = "Read only: nothing can be sent";

#[test]
fn a_click_in_a_read_only_composer_does_not_enter_insert() {
    // A backend that posts nothing.
    let mut s = Scripted::booted(true, None);
    opened(&mut s, "backend");
    assert!(s.d.screen().contains(READ_ONLY), "{}", s.d.screen());
    let at = composer_at(&s);
    click(&mut s, at);
    assert_eq!(s.d.app.mode(), Mode::Normal, "a click never writes where nothing can be sent");
    assert!(s.d.status_line().contains(READ_ONLY), "and says why: {}", s.d.status_line());
    s.keys("i");
    assert_eq!(s.d.app.mode(), Mode::Normal, "nor does i");
    // One that posts: the same click writes.
    let mut s = Scripted::booted(false, None);
    opened(&mut s, "backend");
    let at = composer_at(&s);
    click(&mut s, at);
    assert_eq!(s.d.app.mode(), Mode::Insert);
}

#[test]
fn a_conversation_not_in_the_users_list_offers_no_insert_and_says_why() {
    // A to-do in a conversation the user's list does not hold (one they are likely not in).
    let mut snapshot = World::demo().snapshot().clone();
    let saved = snapshot.saved.clone().unwrap_or_default();
    let item = saved.iter().find(|i| i.state == SavedState::InProgress && !i.thread).expect("a to-do").clone();
    snapshot.conversations.retain(|c| !(c.id == item.conversation && c.workspace == item.workspace));
    let mut s = Scripted::booted(false, Some(snapshot));
    s.keys("space o");
    let rows = s.d.app.list_rows();
    let at = rows
        .iter()
        .position(|r| matches!(r, Row::Item(i) if s.d.app.model.saved(*i).id == item.id))
        .expect("the to-do is listed");
    s.d.app.focus_list_row(at);
    s.keys("enter");
    answer_all(&mut s);
    let target = s.d.app.focused_pane().expect("the to-do's conversation opened").target().clone();
    assert_eq!(target.conversation(), &item.conversation);
    const WHY: &str = "You are not in this conversation: join it in Slack to write here";
    assert!(s.d.screen().contains(WHY), "the composer says why: {}", s.d.screen());
    s.keys("i");
    assert_eq!(s.d.app.mode(), Mode::Normal, "no Insert");
    // The status line has room for its start.
    assert!(s.d.status_line().contains("You are not in this conversation"), "{}", s.d.status_line());
    let hints = s.d.status_line();
    assert!(!hints.contains("i write"), "i is not offered: {hints}");
    let at = composer_at(&s);
    click(&mut s, at);
    assert_eq!(s.d.app.mode(), Mode::Normal, "nor by a click");
    // In Korean too.
    s.d.app.i18n = slakio_core::i18n::I18n::new(slakio_core::i18n::Lang::Ko);
    s.keys("i");
    assert_eq!(s.d.app.mode(), Mode::Normal);
    // The Korean words for "not taking part in it".
    assert!(s.d.status_line().contains("\u{CC38}\u{C5EC}\u{D558}\u{C9C0}"), "{}", s.d.status_line());
}

#[test]
fn a_cached_start_offers_no_insert_and_a_fresh_boot_does() {
    let mut s = Scripted::connected(false);
    s.pump();
    let boot = s.b.held.iter().find(|r| matches!(r.command, Command::Boot)).expect("the boot asked").id;
    // An earlier run's copy first: shown, nothing may be written yet.
    let event = Event::CachedBoot(Box::new(World::demo().snapshot().clone()));
    s.b.push(Envelope { generation: boot, event });
    s.pump();
    assert!(s.d.app.showing_cached());
    s.d.list_cursor_on("backend");
    s.keys("enter");
    let page = s.b.held.iter().position(|r| matches!(r.command, Command::History { .. })).expect("its page");
    s.b.answer(page);
    s.pump();
    assert!(s.d.screen().contains(READ_ONLY), "{}", s.d.screen());
    s.keys("i");
    assert_eq!(s.d.app.mode(), Mode::Normal, "a cached start takes no text");
    assert!(s.d.status_line().contains(READ_ONLY), "{}", s.d.status_line());
    // The backend's own answer: now it may be written in.
    let boot = s.b.held.iter().position(|r| matches!(r.command, Command::Boot)).expect("the boot still held");
    s.b.answer(boot);
    s.pump();
    assert!(!s.d.app.showing_cached());
    s.keys("i");
    assert_eq!(s.d.app.mode(), Mode::Insert, "a fresh boot does");
}
