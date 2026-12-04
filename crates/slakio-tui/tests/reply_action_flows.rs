//! Reply in thread (`m r`, the menu, the palette): on a message of the main pane it opens the
//! message's thread (or goes to it where it is open, in any tab, never a second pane) and puts
//! the keyboard in its composer; nothing is sent. Offered only where a reply could be sent (hidden,
//! never greyed): not in a thread's pane, not on Slack's notices nor on the row of a message not
//! settled yet, not while messages may not be sent, nor where the user may not post.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{answer_post, here, posts, push_live, refused, slack_message, someone_else};
use ratatui::crossterm::event::{Event as Term, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::{Command, Connection, Envelope, Event, FailKind, Generation, Live};
use slakio_core::i18n::{I18n, Label, Lang};
use slakio_core::model::{SavedState, System, Target, Ts};
use slakio_tui::action::{Action, PaneAction, REGISTRY};
use slakio_tui::app::help::Row as HelpRow;
use slakio_tui::app::model::Row;
use slakio_tui::app::palette::Item;
use slakio_tui::app::{Mode, WHICH_KEY_DELAY};
use slakio_world::World;
use std::time::Duration;

const REPLY: &str = "Reply in thread";
const ACTION: Action = Action::Pane(PaneAction::ReplyInThread);

/// Booted over a backend that posts, `backend` open with its newest page in and its newest
/// message selected.
fn ready() -> Scripted {
    let mut s = Scripted::posting();
    opened(&mut s, "backend");
    s
}

/// `name` open from the list, its newest page in, its newest message selected.
fn opened(s: &mut Scripted, name: &str) {
    s.d.list_cursor_on(name);
    s.keys("enter");
    s.answer_reads();
    s.d.app.select_message(usize::MAX);
}

/// The message selected in the focused pane.
fn selected_ts(s: &Scripted) -> Ts {
    let p = s.d.app.focused_pane().expect("a pane");
    p.messages()[p.selected().expect("a message selected")].ts
}

/// The keyboard is in the composer of the thread of `root`.
fn writing_in_thread(s: &Scripted, root: Ts) -> bool {
    s.d.app.mode() == Mode::Insert && matches!(here(s), Target::Thread { thread, .. } if thread == root)
}

/// The which-key popup after `m` and its wait.
fn guide(s: &mut Scripted) -> String {
    s.keys("m");
    s.d.now += WHICH_KEY_DELAY;
    let screen = s.d.screen();
    s.keys("esc");
    screen
}

/// The rows of the menu `m m` opens on the selected message (closed again).
fn menu(s: &mut Scripted) -> Vec<(String, String)> {
    s.keys("m m");
    let rows = s.d.app.menu_rows();
    s.keys("esc");
    rows
}

/// The palette lists reply in thread for "reply".
fn in_palette(s: &mut Scripted) -> bool {
    s.keys(":");
    s.type_text("reply");
    let items = s.d.app.palette_items();
    s.keys("esc");
    items.iter().any(|i| matches!(i, Item::Action(i) | Item::Command(i) if REGISTRY[*i].action == ACTION))
}

/// The help lists reply in thread for "reply in".
fn in_help(s: &mut Scripted) -> bool {
    s.keys("?");
    s.keys("/");
    for c in "reply in".chars() {
        s.d.app.handle_event(Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), s.d.now);
    }
    let rows = s.d.app.help_rows();
    s.keys("esc esc");
    rows.iter().any(|r| matches!(r, HelpRow::Entry { action, .. } if *action == ACTION))
}

/// Offered nowhere on the selected row, and `m r` there does nothing: the keyboard stays in
/// Normal mode in the same pane, no pane opens, nothing is sent.
fn offered_nowhere(s: &mut Scripted, at: &str) {
    let guide = guide(s);
    assert!(!guide.contains(REPLY), "{at}: {guide}");
    let menu = menu(s);
    assert!(!menu.iter().any(|(_, l)| l == REPLY), "{at}: {menu:?}");
    assert!(!in_palette(s), "{at}: the palette");
    let (pane, panes, sent) = (here(s), s.d.app.open_panes().len(), posts(s).len());
    s.keys("m r");
    assert_eq!(s.d.app.mode(), Mode::Normal, "{at}: no composer written in");
    assert_eq!(here(s), pane, "{at}: the keyboard stays where it was");
    assert_eq!(s.d.app.open_panes().len(), panes, "{at}: no pane opened");
    assert_eq!(posts(s).len(), sent, "{at}: nothing sent");
}

#[test]
fn m_r_opens_the_thread_in_insert_and_is_hidden_while_messages_are_off() {
    for off in [true, false] {
        let mut s = ready();
        if off {
            s.d.app.prefs.config.messages = "off".to_string();
        }
        let on = !off;
        assert_eq!(guide(&mut s).contains(REPLY), on, "the m guide");
        let menu = menu(&mut s);
        assert_eq!(menu.iter().any(|(k, l)| k == "r" && l == REPLY), on, "the menu: {menu:?}");
        assert_eq!(in_palette(&mut s), on, "the palette");
        assert_eq!(in_help(&mut s), on, "the help");
        // Not on the strip: its thread item stays the one there.
        assert!(!s.d.screen().contains(REPLY), "{}", s.d.screen());
        let (main, root) = (here(&s), selected_ts(&s));
        s.keys("m r");
        if off {
            assert_eq!(s.d.app.mode(), Mode::Normal, "nothing opened");
            assert_eq!((here(&s), s.d.app.open_panes().len()), (main, 1));
            continue;
        }
        assert!(writing_in_thread(&s, root), "{:?} {:?}", s.d.app.mode(), here(&s));
        assert_eq!(s.d.app.open_panes().len(), 2, "the thread beside the conversation");
        // Its replies come in; the keyboard stays in its composer, ready to type.
        s.answer_reads();
        s.type_text("zq");
        assert!(writing_in_thread(&s, root));
        assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "zq");
        assert!(posts(&s).is_empty(), "nothing is sent");
    }
}

#[test]
fn m_r_focuses_an_open_thread_and_opens_no_second_pane() {
    // Open in the thread panel: the keyboard goes back to it, its draft kept.
    let mut s = ready();
    let root = selected_ts(&s);
    s.keys("m r");
    assert!(writing_in_thread(&s, root), "{:?} {:?}", s.d.app.mode(), here(&s));
    s.answer_reads();
    let thread = s.d.app.focused_pane().unwrap().handle();
    s.type_text("draft");
    s.keys("esc h");
    assert!(matches!(here(&s), Target::Conversation { .. }), "back in the conversation");
    s.keys("m r");
    assert!(writing_in_thread(&s, root));
    assert_eq!(s.d.app.focused_pane().unwrap().handle(), thread, "the same pane");
    assert_eq!(s.d.app.open_panes().len(), 2, "no second pane");
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "draft");
    // Open in another tab: that tab is shown, the first gets no thread panel.
    let mut s = ready();
    let root = selected_ts(&s);
    s.keys("t");
    s.answer_reads();
    assert_eq!(s.d.app.current_tab(), Some(1));
    let thread = s.d.app.focused_pane().unwrap().handle();
    s.keys("g T");
    assert_eq!(s.d.app.current_tab(), Some(0));
    s.keys("m r");
    assert_eq!(s.d.app.current_tab(), Some(1), "the tab that shows it");
    assert!(writing_in_thread(&s, root));
    assert_eq!(s.d.app.focused_pane().unwrap().handle(), thread);
    assert_eq!(s.d.app.tab_titles().len(), 2, "no tab opened");
    s.keys("esc g T");
    assert_eq!(s.d.app.open_panes().len(), 1, "no thread panel in the first tab");
    assert!(posts(&s).is_empty());
}

#[test]
fn m_r_is_offered_nowhere_on_a_notice_an_unsent_row_or_in_a_thread_pane() {
    // One of Slack's notices (someone joined).
    let mut s = ready();
    let at = here(&s);
    let mut notice = slack_message(Ts(1_900_000_000_000_000), &someone_else(), "", None);
    notice.system = Some(Box::new(System::Joined));
    push_live(&mut s, &at, notice);
    s.d.app.select_message(usize::MAX);
    assert!(s.d.screen().contains("joined"), "{}", s.d.screen());
    offered_nowhere(&mut s, "a notice");
    // The message before it still offers it.
    s.keys("k");
    assert!(guide(&mut s).contains(REPLY));
    // The row of a message sent from here, refused: an unguarded write would put the main pane
    // into Insert mode.
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text("refused");
    s.keys("enter");
    answer_post(&mut s, refused(FailKind::Api { code: "not_in_channel".to_string() }), None);
    s.keys("esc");
    s.d.now += Duration::from_millis(400);
    s.keys("j j");
    assert!(s.d.app.selected_echo().is_some(), "the row selected");
    offered_nowhere(&mut s, "an unsent row");
    // A message in a thread's pane.
    let mut s = ready();
    s.keys("enter");
    s.answer_reads();
    assert!(matches!(here(&s), Target::Thread { .. }));
    s.d.app.select_message(0);
    offered_nowhere(&mut s, "a thread pane");
}

#[test]
fn m_r_is_hidden_where_the_user_cannot_post() {
    // A conversation the user's list does not hold (opened from a to-do in it).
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
    s.answer_reads();
    assert_eq!(here(&s).conversation(), &item.conversation);
    s.d.app.select_message(usize::MAX);
    offered_nowhere(&mut s, "an unlisted conversation");
    // Shown from an earlier run's copy, before the backend's own boot.
    let mut s = Scripted::connected(false);
    s.pump();
    let boot = s.b.held.iter().find(|r| matches!(r.command, Command::Boot)).expect("the boot asked").id;
    s.b.push(Envelope { generation: boot, event: Event::CachedBoot(Box::new(World::demo().snapshot().clone())) });
    s.pump();
    assert!(s.d.app.showing_cached());
    s.d.list_cursor_on("backend");
    s.keys("enter");
    let page = s.b.held.iter().position(|r| matches!(r.command, Command::History { .. })).expect("its page");
    s.b.answer(page);
    s.pump();
    s.d.app.select_message(usize::MAX);
    offered_nowhere(&mut s, "a cached start");
    let boot = s.b.held.iter().position(|r| matches!(r.command, Command::Boot)).expect("the boot still held");
    s.b.answer(boot);
    s.pump();
    assert!(guide(&mut s).contains(REPLY), "booted: offered");
    // Signed out while running.
    let mut s = ready();
    assert!(guide(&mut s).contains(REPLY));
    let live = Live::Connection { workspace: here(&s).workspace().clone(), state: Connection::SignedOut };
    s.d.app.on_backend(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) }, s.d.now);
    offered_nowhere(&mut s, "signed out");
}

/// Type `text` as a Korean input source sends it outside text, then a turn of the loop.
fn jamo(s: &mut Scripted, text: &str) {
    for c in text.chars() {
        s.d.app.handle_event(Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), s.d.now);
    }
    s.pump();
}

#[test]
fn the_jamo_for_m_r_run_it_in_the_pane_and_in_the_menu() {
    let mut s = ready();
    let root = selected_ts(&s);
    // The dubeolsik jamo of m and r.
    jamo(&mut s, "\u{3161}\u{3131}");
    assert!(writing_in_thread(&s, root), "{:?} {:?}", s.d.app.mode(), here(&s));
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "", "nothing typed into it");
    s.answer_reads();
    // Closed again; in the menu, the jamo of r.
    s.keys("esc ctrl+w");
    assert!(matches!(here(&s), Target::Conversation { .. }));
    assert_eq!(s.d.app.open_panes().len(), 1);
    s.keys("m m");
    assert!(s.d.app.message_menu().is_some());
    jamo(&mut s, "\u{3131}");
    assert!(s.d.app.message_menu().is_none());
    assert!(writing_in_thread(&s, root));
    // The Korean label is the catalog's own.
    s.keys("esc h");
    s.d.app.i18n = I18n::new(Lang::Ko);
    let ko = s.d.app.i18n.label(Label::ActionPaneReplyInThread).to_string();
    assert_ne!(ko, REPLY);
    assert!(menu(&mut s).iter().any(|(k, l)| k == "r" && *l == ko));
    assert!(posts(&s).is_empty());
}

#[test]
fn a_click_on_its_menu_row_or_the_palette_runs_it() {
    let mut s = ready();
    let root = selected_ts(&s);
    s.keys("m m");
    let screen = s.d.screen();
    let (y, line) = screen.lines().enumerate().find(|(_, l)| l.contains(REPLY)).expect("the row");
    let x = line.chars().take_while(|c| *c != 'R').count() as u16;
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y as u16);
    s.pump();
    assert!(s.d.app.message_menu().is_some(), "not on the press");
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y as u16);
    s.pump();
    assert!(s.d.app.message_menu().is_none());
    assert!(writing_in_thread(&s, root), "{:?} {:?}", s.d.app.mode(), here(&s));
    // From the palette.
    let mut s = ready();
    let root = selected_ts(&s);
    s.keys(":");
    s.type_text("reply");
    let items = s.d.app.palette_items();
    assert!(matches!(items.first(), Some(Item::Action(i)) if REGISTRY[*i].action == ACTION), "{items:?}");
    s.keys("enter");
    assert!(writing_in_thread(&s, root), "{:?} {:?}", s.d.app.mode(), here(&s));
    assert!(posts(&s).is_empty());
}
