//! A reply also sent to its conversation shows there as a message of its own, and names the
//! thread it is in (its thread's own message, `Message::parent`). Whatever opens the thread of
//! the selected message on that copy (`Enter`, `m Enter`, `m r`, the strip's thread item, `t`)
//! opens that thread, or goes to it where it is open, so the pane, its draft and a reply typed
//! there go to the real thread: never one under a reply, which Slack refuses. The same whether the
//! copy came live, in a page or in the demo.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use demo::Demo;
use posting::{here, newest_ts, posts, slack_message, someone_else};
use ratatui::crossterm::event::{MouseButton, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::{Command, Envelope, Event, Generation, Live};
use slakio_core::model::{Message, Target, Ts};
use slakio_tui::action::{Action, PaneAction};
use slakio_tui::app::Mode;
use slakio_tui::app::pane::Tip;
use slakio_tui::app::query::PaneKind;
use slakio_tui::app::sending::echo::EchoState;
use std::time::Duration;

/// Every way to open the thread of the selected message: keys, or `strip` for a click on the
/// strip's thread item.
const OPENERS: [&str; 5] = ["enter", "m enter", "m r", "strip", "t"];

/// The thread of `root` in `main`'s conversation.
fn thread_of(main: &Target, root: Ts) -> Target {
    Target::Thread { workspace: main.workspace().clone(), conversation: main.conversation().clone(), thread: root }
}

/// Someone's reply at `at` in the thread of `root`, also sent to the conversation: as Slack has
/// it, it names its thread.
fn copy(root: Ts, at: Ts) -> Message {
    Message { parent: Some(root), ..slack_message(at, &someone_else(), "zq copy", None) }
}

/// The message selected in the focused pane.
fn selected_ts(s: &Scripted) -> Ts {
    let p = s.d.app.focused_pane().expect("a pane");
    p.messages()[p.selected().expect("a message selected")].ts
}

/// Open the thread of the selected message as `opener` does, then the keyboard in its composer.
fn open_and_write(s: &mut Scripted, opener: &str) {
    match opener {
        "strip" => {
            s.d.screen();
            s.d.now += Duration::from_millis(600);
            s.d.screen();
            let ts = selected_ts(s);
            let spots = s.d.pane(PaneKind::Conversation).expect("a pane").strip_spots();
            let thread = Tip::Action(Action::Pane(PaneAction::OpenThread));
            let spot = spots.iter().find(|t| t.tip == thread && t.ts == ts).expect("the strip's thread item");
            s.d.mouse(MouseEventKind::Down(MouseButton::Left), spot.x0, spot.y);
            s.d.mouse(MouseEventKind::Up(MouseButton::Left), spot.x0, spot.y);
            s.pump();
        }
        keys => s.keys(keys),
    }
    s.answer_reads();
    if s.d.app.mode() != Mode::Insert {
        s.keys("i");
    }
}

/// The copy selected in the main pane opens the thread of `root` by `opener`, and a reply typed
/// there is sent to that thread.
fn replies_to_root(s: &mut Scripted, opener: &str, main: &Target, root: Ts) {
    let thread = thread_of(main, root);
    open_and_write(s, opener);
    assert_eq!(here(s), thread, "{opener}: the thread of the copy's own thread");
    assert_eq!(s.d.app.mode(), Mode::Insert, "{opener}");
    let sent = posts(s).len();
    s.type_text("zq reply");
    s.keys("enter");
    let all = posts(s);
    assert_eq!(all.len(), sent + 1, "{opener}: sent");
    let last = all.last().unwrap();
    assert_eq!((&last.target, last.also_channel), (&thread, false), "{opener}: to the thread only");
}

/// `backend` open, its newest page in: the conversation, and its newest message.
fn opened(s: &mut Scripted) -> (Target, Ts) {
    s.d.list_cursor_on("backend");
    s.keys("enter");
    s.answer_reads();
    (here(s), newest_ts(s))
}

#[test]
fn every_way_to_open_the_thread_of_a_copy_that_came_live_opens_its_own_thread() {
    for opener in OPENERS {
        let mut s = Scripted::posting();
        let (main, root) = opened(&mut s);
        let at = Ts(root.0 + 1_000_000);
        let Target::Conversation { workspace, conversation } = main.clone() else { unreachable!() };
        let live = Live::Message {
            workspace,
            conversation,
            thread: Some(root),
            broadcast: true,
            changed: false,
            mention: false,
            message: copy(root, at),
            users: Vec::new(),
        };
        s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
        s.pump();
        s.d.app.select_message(usize::MAX);
        assert_eq!((here(&s), selected_ts(&s)), (main.clone(), at), "{opener}: the copy selected");
        replies_to_root(&mut s, opener, &main, root);
    }
}

#[test]
fn a_copy_read_in_a_page_opens_its_own_thread_and_a_reply_goes_there() {
    for opener in ["enter", "m r"] {
        let mut s = Scripted::posting();
        s.d.list_cursor_on("backend");
        s.keys("enter");
        let i = s.b.held.iter().position(|r| matches!(r.command, Command::History { .. })).expect("its page");
        let mut e = s.b.reply(i);
        let Event::History(page) = &mut e.event else { panic!("a page") };
        let main = page.target.clone();
        let root = page.messages.last().expect("a message").ts;
        let at = Ts(root.0 + 1_000_000);
        page.messages.push(copy(root, at));
        s.b.push(e);
        s.pump();
        s.answer_reads();
        s.d.app.select_message(usize::MAX);
        assert_eq!((here(&s), selected_ts(&s)), (main.clone(), at), "{opener}: the copy selected");
        replies_to_root(&mut s, opener, &main, root);
    }
}

#[test]
fn in_the_demo_a_reply_from_the_copy_of_a_reply_sent_to_the_channel_too_is_applied() {
    let mut d = Demo::new(120, 40);
    d.open("backend");
    let main = d.pane(PaneKind::Conversation).expect("open").target().clone();
    d.app.select_message(usize::MAX);
    let root = {
        let p = d.app.focused_pane().expect("a pane");
        p.messages()[p.selected().expect("selected")].ts
    };
    let thread = thread_of(&main, root);
    // In its thread, sent to the conversation too: its copy shows there.
    d.keys("enter");
    d.keys("i ctrl+t");
    d.type_text("zq both");
    d.keys("enter");
    assert!(d.app.echoes(&thread).is_empty(), "applied and settled");
    d.keys("esc ctrl+h");
    assert_eq!(d.app.focused_pane().expect("a pane").target(), &main);
    d.app.select_message(usize::MAX);
    let copy = {
        let p = d.app.focused_pane().expect("a pane");
        p.messages()[p.selected().expect("selected")].clone()
    };
    assert!(copy.own && copy.text.as_str() == "zq both" && copy.ts > root, "the copy selected");
    // `m r` on it: its own thread, where a reply is applied, not refused.
    d.keys("m r");
    assert_eq!(d.app.focused_pane().expect("a pane").target(), &thread, "the copy's own thread");
    assert_eq!(d.app.mode(), Mode::Insert);
    d.type_text("zq again");
    d.keys("enter");
    let echoes = d.app.echoes(&thread);
    assert!(echoes.iter().all(|e| !matches!(e.state, EchoState::Failed { .. })), "not refused");
    assert!(echoes.is_empty(), "applied and settled");
    let pane = d.app.focused_pane().expect("a pane");
    assert!(pane.messages().iter().any(|m| m.own && m.text.as_str() == "zq again"), "in the thread");
}

/// The messages of the conversation drawn, by their place in it, and their rows.
fn drawn(s: &Scripted) -> Vec<(usize, u16)> {
    s.d.pane(PaneKind::Conversation).expect("a pane").drawn_rows()
}

/// The place of the message at `ts` in the focused pane.
fn index_of(s: &Scripted, ts: Ts) -> usize {
    let p = s.d.app.focused_pane().expect("a pane");
    p.messages().iter().position(|m| m.ts == ts).expect("loaded")
}

/// `backend` open with the copy of a reply to its oldest message as its newest, drawn: the
/// conversation, the root (far up, out of view) and the copy (selected, at the bottom).
fn copy_far_below(s: &mut Scripted) -> (Target, Ts, Ts) {
    s.d.list_cursor_on("backend");
    s.keys("enter");
    let i = s.b.held.iter().position(|r| matches!(r.command, Command::History { .. })).expect("its page");
    let mut e = s.b.reply(i);
    let Event::History(page) = &mut e.event else { panic!("a page") };
    let main = page.target.clone();
    let root = page.messages.first().expect("a message").ts;
    let at = Ts(page.messages.last().expect("a message").ts.0 + 1_000_000);
    page.messages.push(copy(root, at));
    s.b.push(e);
    s.pump();
    s.answer_reads();
    s.d.app.select_message(usize::MAX);
    s.d.screen();
    assert_eq!(selected_ts(s), at, "the copy selected");
    let root_at = index_of(s, root);
    assert!(drawn(s).iter().all(|&(m, _)| m != root_at), "its root out of view\n{}", s.d.screen());
    (main, root, at)
}

/// Close the thread pane with the keyboard on it: `Ctrl+W`, or a click on its `×`.
fn close(s: &mut Scripted, closer: &str) {
    if closer == "ctrl+w" {
        s.keys("ctrl+w");
        return;
    }
    let x = s.d.app.frame().panes.iter().find_map(|p| p.close).expect("the thread's close button");
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x.x + 1, x.y);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x.x + 1, x.y);
    s.pump();
}

#[test]
fn closing_a_thread_opened_from_a_copy_selects_the_copy_again_and_leaves_the_view() {
    for closer in ["ctrl+w", "\u{d7}"] {
        let mut s = Scripted::posting();
        let (main, root, at) = copy_far_below(&mut s);
        let view = drawn(&s);
        s.keys("enter");
        s.answer_reads();
        assert_eq!(here(&s), thread_of(&main, root), "{closer}: the copy's own thread");
        close(&mut s, closer);
        assert_eq!((here(&s), selected_ts(&s)), (main, at), "{closer}: the copy selected again");
        s.d.screen();
        assert_eq!(drawn(&s), view, "{closer}: the view where it was\n{}", s.d.screen());
    }
    // Opened from the root: the root, as before.
    let mut s = Scripted::posting();
    let (main, root, _) = copy_far_below(&mut s);
    s.d.app.select_message(index_of(&s, root));
    s.keys("enter");
    s.answer_reads();
    s.keys("ctrl+w");
    assert_eq!((here(&s), selected_ts(&s)), (main, root), "opened from the root");
    // Opened from the copy, the copy deleted since: its root.
    let mut s = Scripted::posting();
    let (main, root, at) = copy_far_below(&mut s);
    s.keys("enter");
    s.answer_reads();
    let Target::Conversation { workspace, conversation } = main.clone() else { unreachable!() };
    let live = Live::Deleted { workspace, conversation, thread: None, ts: at };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
    s.keys("ctrl+w");
    assert_eq!((here(&s), selected_ts(&s)), (main, root), "the copy gone");
}
