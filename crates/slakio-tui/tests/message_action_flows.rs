//! The actions on a message: the `m` keys and their which-key popup (only what the message
//! offers, the quick reactions as one entry of their emoji), the quick reactions (`m 1` to `m 3`,
//! never bare digits), copy link (`c`), who reacted (`w`, `K`), the menu (`m m`, a right-click),
//! and the keys a Korean input source types for them.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "the shared harness has more than these tests use")]
mod scripted;

use pictures::{open, reactions};
use ratatui::crossterm::event::{MouseButton, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::{Command, Envelope, Event, Reacted, Request, WriteOutcome};
use slakio_core::model::{Message, System, Target, Ts};
use slakio_core::sanitize::Remote;
use slakio_tui::app::model::SignedIn;
use slakio_tui::app::query::PaneKind;
use slakio_tui::app::{Effect, WHICH_KEY_DELAY};
use slakio_tui::permalink;
use slakio_world::World;

/// The quick reactions of a user who never reacted: the first three defaults.
const QUICK: &str = "\u{1F440} \u{2705} \u{1F64F}";

/// Booted with reactions on (`host`: every workspace on its host, as signed in), `deploys` open
/// with "first" and "hello" (reacted `tada` by others), "hello" selected.
fn ready(host: bool) -> Scripted {
    ready_with(host, false)
}

/// [`ready`], "first" one of Slack's notices (someone joined) when `notice`.
fn ready_with(host: bool, notice: bool) -> Scripted {
    let mut s = Scripted::connected(true);
    s.b.caps.reactions = true;
    if host {
        let snapshot = World::demo().snapshot().clone();
        let hosts = ["acme.slack.com", "other-co.slack.com"];
        let signed: Vec<SignedIn> = (snapshot.workspaces.iter().zip(hosts))
            .map(|(w, host)| SignedIn {
                id: w.id.clone(),
                name: w.name.unsanitized().to_string(),
                read_only: true,
                host: host.to_string(),
                user: String::new(),
            })
            .collect();
        s.d.app.connect_workspaces(s.b.caps, &signed);
    } else {
        s.d.app.connect(s.b.caps);
    }
    s.pump();
    while !s.b.held.is_empty() {
        s.b.answer(0);
        s.pump();
    }
    if notice {
        open_notice(&mut s);
    } else {
        open(&mut s, vec![("first", Vec::new()), ("hello", reactions(&["tada"]))]);
    }
    s.d.app.select_message(1);
    s.d.screen();
    s
}

/// [`open`] with "first" a notice of Slack's that its author joined.
fn open_notice(s: &mut Scripted) {
    s.d.list_cursor_on("deploys");
    s.keys("enter");
    let mut e = s.b.reply(0);
    let Event::History(page) = &mut e.event else { panic!("a page") };
    let author = page.messages[0].user.clone();
    page.messages = [("", Some(Box::new(System::Joined))), ("hello", None)]
        .into_iter()
        .enumerate()
        .map(|(k, (text, system))| Message {
            ts: Ts(1_767_603_600_000_000 + k as u64 * 3_600_000_000),
            user: author.clone(),
            text: Remote::new(text),
            thread: None,
            reactions: Vec::new(),
            edited: false,
            emoji_pictures: Vec::new(),
            client_msg_id: None,
            parent: None,
            system,
            files: Vec::new(),
        })
        .collect();
    page.complete = true;
    s.b.push(e);
    s.pump();
}

/// Every reaction request the backend got: (name, add).
fn writes(s: &Scripted) -> Vec<(String, bool)> {
    let of = |r: &Request| match &r.command {
        Command::React { name, add, .. } => Some((name.as_str().to_string(), *add)),
        _ => None,
    };
    s.b.log.iter().chain(&s.b.held).filter_map(of).collect()
}

/// Slack's answer to the reaction held: applied.
fn applied(s: &mut Scripted) {
    let i = s.b.held.iter().position(|r| matches!(r.command, Command::React { .. })).expect("a reaction held");
    let r = s.b.held.remove(i);
    s.b.log.push(r.clone());
    let Command::React { conversation, ts, name, add } = r.command else { unreachable!() };
    let outcome = WriteOutcome::Applied;
    let event = Event::Reacted(Box::new(Reacted { request: r.id, conversation, ts, name, add, outcome }));
    s.b.push(Envelope { generation: r.id, event });
    s.pump();
}

/// What was put on the clipboard since the last call.
fn copied(s: &mut Scripted) -> Vec<String> {
    let effects = s.d.app.take_effects();
    effects.into_iter().filter_map(|e| if let Effect::Copy(t) = e { Some(t) } else { None }).collect()
}

/// The which-key popup after `m` and its wait.
fn guide(s: &mut Scripted) -> String {
    s.keys("m");
    s.d.now += WHICH_KEY_DELAY;
    let screen = s.d.screen();
    s.keys("esc");
    screen
}

/// Type `text` as a Korean input source sends it outside text, then a turn of the loop.
fn jamo(s: &mut Scripted, text: &str) {
    use ratatui::crossterm::event::{Event as Term, KeyCode, KeyEvent, KeyModifiers};
    for c in text.chars() {
        s.d.app.handle_event(Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), s.d.now);
    }
    s.pump();
}

fn picker_open(s: &Scripted) -> bool {
    s.d.screen().lines().any(|l| l.contains("\u{256D} React "))
}

fn reactions_open(s: &Scripted) -> bool {
    s.d.screen().lines().any(|l| l.contains("\u{256D} Reactions"))
}

fn menu_labels(s: &Scripted) -> Vec<String> {
    s.d.app.menu_rows().into_iter().map(|(_, l)| l).collect()
}

fn selected(s: &Scripted) -> Option<usize> {
    s.d.pane(PaneKind::Conversation).expect("a pane").selected()
}

fn mouse(s: &mut Scripted, kind: MouseEventKind, (x, y): (u16, u16)) {
    s.d.mouse(kind, x, y);
    s.pump();
}

#[test]
fn m_shows_the_message_actions_after_the_delay_and_m_e_runs_at_once() {
    let mut s = ready(true);
    s.keys("m");
    assert!(!s.d.screen().contains("Copy a link to the message"), "not before the wait");
    s.d.now += WHICH_KEY_DELAY;
    let screen = s.d.screen();
    for label in ["Message", "React to message", "Copy a link to the message", "Copy the selected messages"] {
        assert!(screen.contains(label), "{label}:\n{screen}");
    }
    assert!(screen.contains("Show who reacted"), "hello has reactions:\n{screen}");
    assert!(!screen.contains("Download a file"), "hello shares no file:\n{screen}");
    assert!(!screen.contains("Undo last reaction"), "nothing to undo:\n{screen}");
    s.keys("esc");
    // Typed quickly, the keys run at once.
    s.keys("m e");
    assert!(picker_open(&s), "{}", s.d.screen());
}

#[test]
fn quick_reactions_are_one_entry_with_their_emoji() {
    let mut s = ready(true);
    let screen = guide(&mut s);
    let row = screen.lines().find(|l| l.contains("1\u{2026}3")).unwrap_or_else(|| panic!("1…3:\n{screen}"));
    assert!(row.contains(QUICK), "{row}");
    assert!(!screen.contains("quick reaction"), "one entry:\n{screen}");
}

#[test]
fn bare_digits_on_a_message_never_react_and_m_1_does() {
    let mut s = ready(true);
    for k in ["1", "2", "3", "4", "9"] {
        s.keys(k);
    }
    assert!(writes(&s).is_empty(), "{:?}", writes(&s));
    s.keys("m 1");
    assert_eq!(writes(&s), [("eyes".to_string(), true)]);
    // The user's own now: `m 1` takes it back, as a click on its chip does.
    applied(&mut s);
    s.keys("m 1");
    assert_eq!(writes(&s)[1], ("eyes".to_string(), false));
}

#[test]
fn the_dubeolsik_jamo_for_m_e_c_w_u_run_their_actions() {
    let mut s = ready(true);
    // m e
    jamo(&mut s, "\u{3161}\u{3137}");
    assert!(picker_open(&s), "{}", s.d.screen());
    s.keys("esc");
    // c
    copied(&mut s);
    jamo(&mut s, "\u{314A}");
    assert_eq!(copied(&mut s).len(), 1, "a link copied");
    // w
    jamo(&mut s, "\u{3148}");
    assert!(reactions_open(&s), "{}", s.d.screen());
    s.keys("esc");
    // u: the last reaction undone.
    s.keys("m 1");
    applied(&mut s);
    jamo(&mut s, "\u{3155}");
    assert_eq!(writes(&s), [("eyes".to_string(), true), ("eyes".to_string(), false)]);
}

#[test]
fn w_opens_the_reactions_popup_and_k_still_does() {
    let mut s = ready(false);
    s.keys("w");
    assert!(reactions_open(&s), "{}", s.d.screen());
    s.keys("esc");
    assert!(!reactions_open(&s));
    s.keys("K");
    assert!(reactions_open(&s), "{}", s.d.screen());
}

#[test]
fn m_m_and_right_click_open_the_full_list_and_right_click_selects() {
    let mut s = ready(true);
    s.keys("m m");
    let labels = menu_labels(&s);
    assert_eq!(labels.len(), 8, "{labels:?}");
    assert_eq!(labels[0], "\u{1F440}  :eyes:");
    for label in ["React to message…", "Copy a link to the message", "Copy the selected messages"] {
        assert!(labels.iter().any(|l| l == label), "{label} in {labels:?}");
    }
    assert!(s.d.screen().contains("Message actions"), "{}", s.d.screen());
    s.keys("esc");
    assert!(s.d.app.message_menu().is_none(), "Esc closes it");
    // A right-click on "first" selects it and opens its menu (no reactions: no who reacted).
    let (_, y) = s.d.pane(PaneKind::Conversation).unwrap().drawn_rows().into_iter().find(|r| r.0 == 0).unwrap();
    mouse(&mut s, MouseEventKind::Down(MouseButton::Right), (60, y));
    mouse(&mut s, MouseEventKind::Up(MouseButton::Right), (60, y));
    assert_eq!(selected(&s), Some(0));
    let labels = menu_labels(&s);
    assert!(!labels.iter().any(|l| l.contains("who reacted")), "{labels:?}");
    assert!(writes(&s).is_empty(), "a right-click never writes");
    // q closes; Ctrl+C too.
    s.keys("q");
    assert!(s.d.app.message_menu().is_none());
    s.keys("m m");
    s.keys("ctrl+c");
    assert!(s.d.app.message_menu().is_none());
}

#[test]
fn the_menu_runs_the_row_under_its_cursor_an_actions_key_or_a_click() {
    let mut s = ready(true);
    // Enter: the row under the cursor, moved up to the first quick reaction.
    s.keys("m m");
    s.keys("k k k k");
    assert_eq!(s.d.app.message_menu().map(|m| m.cursor), Some(0));
    s.keys("enter");
    assert_eq!(writes(&s), [("eyes".to_string(), true)]);
    assert!(s.d.app.message_menu().is_none());
    // j moves; an action's key runs it.
    copied(&mut s);
    s.keys("m m");
    s.keys("j");
    assert_eq!(s.d.app.message_menu().map(|m| m.cursor), Some(5));
    s.keys("y");
    assert_eq!(copied(&mut s), ["hello"]);
    // A click on a row: run on its release over the same row.
    s.keys("m m");
    let screen = s.d.screen();
    let (y, line) =
        screen.lines().enumerate().find(|(_, l)| l.contains("Copy the selected messages")).expect("the row");
    let x = line.chars().take_while(|c| *c != 'C').count() as u16;
    mouse(&mut s, MouseEventKind::Down(MouseButton::Left), (x, y as u16));
    assert!(s.d.app.message_menu().is_some(), "not on the press");
    mouse(&mut s, MouseEventKind::Up(MouseButton::Left), (x, y as u16));
    assert_eq!(copied(&mut s), ["hello"]);
    assert!(s.d.app.message_menu().is_none());
    // A press outside closes it, nothing run.
    s.d.now += std::time::Duration::from_millis(500);
    s.keys("m m");
    mouse(&mut s, MouseEventKind::Down(MouseButton::Left), (0, 0));
    assert!(s.d.app.message_menu().is_none());
    assert!(copied(&mut s).is_empty());
    assert_eq!(writes(&s).len(), 1);
}

#[test]
fn the_menu_opens_on_a_read_row_and_enter_there_sends_nothing() {
    let mut s = ready(true);
    s.keys("m m");
    let cursor = s.d.app.message_menu().map(|m| m.cursor).expect("the menu");
    let rows = s.d.app.menu_rows();
    assert_eq!(rows[cursor], (String::new(), "Open the thread (with none selected: write)".to_string()), "{rows:?}");
    assert!(rows.iter().all(|(k, _)| k != "Enter"), "Enter runs the row under the cursor: {rows:?}");
    s.keys("enter");
    assert!(writes(&s).is_empty(), "m m then Enter never writes");
    assert!(s.d.app.message_menu().is_none());
}

/// Press and let go the left button on the menu's row that shows `text`.
fn click_row(s: &mut Scripted, text: &str) {
    let screen = s.d.screen();
    let (y, line) = screen.lines().enumerate().find(|(_, l)| l.contains(text)).expect("the row");
    let x = line.chars().take_while(|c| *c != ':').count() as u16;
    mouse(s, MouseEventKind::Down(MouseButton::Left), (x, y as u16));
    mouse(s, MouseEventKind::Up(MouseButton::Left), (x, y as u16));
}

#[test]
fn losing_the_focus_closes_the_menu() {
    use ratatui::crossterm::event::Event as Term;
    let mut s = ready(true);
    s.keys("m m");
    assert!(s.d.app.message_menu().is_some());
    assert!(s.d.app.handle_event(Term::FocusLost, s.d.now), "drawn away");
    assert!(s.d.app.message_menu().is_none());
    assert!(writes(&s).is_empty());
}

#[test]
fn a_click_on_a_quick_reaction_row_right_after_the_focus_came_back_sends_nothing() {
    use ratatui::crossterm::event::Event as Term;
    use std::time::Duration;
    let mut s = ready(true);
    s.keys("m m");
    s.d.app.handle_event(Term::FocusGained, s.d.now);
    s.d.now += Duration::from_millis(100);
    click_row(&mut s, ":eyes:");
    assert!(writes(&s).is_empty(), "too soon after the focus came back");
    assert!(s.d.app.message_menu().is_some(), "the menu stays");
    s.d.now += Duration::from_millis(200);
    click_row(&mut s, ":eyes:");
    assert_eq!(writes(&s), [("eyes".to_string(), true)]);
}

#[test]
fn without_focus_events_the_first_click_on_a_quick_reaction_row_after_2s_idle_sends_nothing() {
    use std::time::Duration;
    let mut s = ready(true);
    s.keys("m m");
    s.d.now += Duration::from_secs(3);
    click_row(&mut s, ":eyes:");
    assert!(writes(&s).is_empty(), "the click that brought the window forward");
    assert!(s.d.app.message_menu().is_some(), "the menu stays");
    s.d.now += Duration::from_millis(500);
    click_row(&mut s, ":eyes:");
    assert_eq!(writes(&s), [("eyes".to_string(), true)], "the next one sends");
}

#[test]
fn a_right_click_while_writing_leaves_the_composer_and_jamo_run_in_the_menu() {
    let mut s = ready(true);
    // A backend that posts too (as Slack's): a click in the composer is Insert mode.
    s.b.caps.messages = true;
    s.d.app.backend = Some(s.b.caps);
    let screen = s.d.screen();
    let input = screen.lines().position(|l| l.contains("\u{203A} Press i to write")).expect("the composer") as u16;
    mouse(&mut s, MouseEventKind::Down(MouseButton::Left), (60, input));
    mouse(&mut s, MouseEventKind::Up(MouseButton::Left), (60, input));
    assert!(s.d.app.typing_text(), "in the composer");
    let (_, y) = s.d.pane(PaneKind::Conversation).unwrap().drawn_rows().into_iter().find(|r| r.0 == 0).unwrap();
    mouse(&mut s, MouseEventKind::Down(MouseButton::Right), (60, y));
    mouse(&mut s, MouseEventKind::Up(MouseButton::Right), (60, y));
    assert!(s.d.app.message_menu().is_some());
    assert!(!s.d.app.typing_text(), "the menu takes the keys, not the composer");
    copied(&mut s);
    // The jamo of c: copy link.
    jamo(&mut s, "\u{314A}");
    assert_eq!(copied(&mut s).len(), 1, "a link copied");
    assert!(s.d.app.message_menu().is_none());
}

#[test]
fn a_notice_of_slacks_offers_no_reaction() {
    let mut s = ready_with(true, true);
    s.d.app.select_message(0);
    s.keys("m m");
    let labels = menu_labels(&s);
    assert!(!labels.iter().any(|l| l.contains(":eyes:") || l.starts_with("React")), "{labels:?}");
    assert!(labels.iter().any(|l| l == "Copy the selected messages"), "{labels:?}");
    s.keys("esc");
    s.keys("m 1");
    assert!(writes(&s).is_empty(), "m 1 sends nothing on a notice");
    // The message someone wrote still offers them.
    s.d.app.select_message(1);
    s.keys("m m");
    assert!(menu_labels(&s).iter().any(|l| l.contains(":eyes:")), "{:?}", menu_labels(&s));
}

#[test]
fn e_on_a_notice_of_slacks_opens_no_picker() {
    let mut s = ready_with(true, true);
    s.d.app.select_message(0);
    s.keys("e");
    assert!(!picker_open(&s), "{}", s.d.screen());
    s.d.app.select_message(1);
    s.keys("e");
    assert!(picker_open(&s), "the message someone wrote: {}", s.d.screen());
}

#[test]
fn a_key_the_menu_does_not_handle_closes_it_and_the_rest_of_its_sequence_is_dropped() {
    let mut s = ready(true);
    // A reaction sent and applied: undo is offered (`u` in the pane and in the menu).
    s.keys("m 1");
    applied(&mut s);
    let tabs = s.d.app.tab_titles();
    // `space 2` (go to tab 2) typed into the menu: its `2` is not the second quick reaction.
    s.keys("m m");
    s.keys("space 2");
    assert!(s.d.app.message_menu().is_none(), "a key it does not handle closes it");
    assert_eq!(writes(&s), [("eyes".to_string(), true)], "nothing more sent");
    // `space t u` (reopen a tab): its `u` is not the undo, in the menu nor in the pane.
    s.keys("m m");
    s.keys("space t u");
    assert!(s.d.app.message_menu().is_none());
    assert_eq!(writes(&s), [("eyes".to_string(), true)], "nothing undone");
    assert_eq!(s.d.app.tab_titles(), tabs, "the sequence is dropped, not run");
    // The next key is the pane's again.
    s.keys("u");
    assert_eq!(writes(&s)[1], ("eyes".to_string(), false));
}

#[test]
fn the_strip_the_guide_the_menu_and_m_1_follow_the_order_shown() {
    let mut s = ready(true);
    let spots = |s: &Scripted| -> Vec<String> {
        let pane = s.d.pane(PaneKind::Conversation).expect("a pane");
        pane.strip_spots().into_iter().map(|t| t.name).filter(|n| !n.is_empty()).collect()
    };
    let shown = ["eyes", "white_check_mark", "pray"];
    assert_eq!(spots(&s), shown, "the strip on hello");
    // The user's ranking changes while the strip stays on hello: rocket first now.
    let ws = s.d.pane(PaneKind::Conversation).unwrap().target().workspace().clone();
    let rocket = slakio_core::emoji_name::EmojiName::parse("rocket").unwrap();
    let now = s.d.app.now_ts().secs();
    for _ in 0..5 {
        s.d.app.emoji_use.sent(&ws, &rocket, now);
    }
    assert_eq!(s.d.app.quick_reactions(&ws)[0], "rocket");
    s.d.screen();
    assert_eq!(spots(&s), shown, "the strip keeps its order");
    let screen = guide(&mut s);
    let row = screen.lines().find(|l| l.contains("1\u{2026}3")).unwrap_or_else(|| panic!("1…3:\n{screen}"));
    assert!(row.contains(QUICK), "the guide lists the strip's order: {row}");
    s.keys("m m");
    assert_eq!(menu_labels(&s)[..3], ["\u{1F440}  :eyes:", "\u{2705}  :white_check_mark:", "\u{1F64F}  :pray:"]);
    s.keys("esc");
    s.keys("m 1");
    assert_eq!(writes(&s), [("eyes".to_string(), true)], "what the strip shows first");
}

/// Slack's live word that message `i` of the conversation was deleted.
fn deleted(s: &mut Scripted, i: usize) {
    use slakio_core::backend::{Generation, Live};
    let p = s.d.pane(PaneKind::Conversation).expect("a pane");
    let (target, ts) = (p.target().clone(), p.messages()[i].ts);
    let (workspace, conversation) = (target.workspace().clone(), target.conversation().clone());
    let live = Live::Deleted { workspace, conversation, thread: None, ts };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
}

/// The menu's top row on the screen.
fn menu_y(s: &mut Scripted) -> usize {
    let screen = s.d.screen();
    screen.lines().position(|l| l.contains("Message actions")).unwrap_or_else(|| panic!("the menu:\n{screen}"))
}

#[test]
fn the_menu_goes_with_its_message_and_follows_it_when_it_moves() {
    use ratatui::crossterm::event::Event as Term;
    let mut s = ready(true);
    s.d.app.handle_event(Term::Resize(120, 60), s.d.now);
    s.d.app.select_message(0);
    s.d.screen();
    s.keys("m m");
    let first_row = |s: &Scripted, i: usize| {
        let rows = s.d.pane(PaneKind::Conversation).unwrap().drawn_rows();
        usize::from(rows.into_iter().find(|r| r.0 == i).expect("drawn").1)
    };
    let before = menu_y(&mut s);
    assert_eq!(before, first_row(&s, 0), "it hangs from first");
    // hello, below it, deleted: first moves down, and the menu with it.
    deleted(&mut s, 1);
    let after = menu_y(&mut s);
    assert!(after > before, "it moves down with first: {before} to {after}");
    assert!(after <= first_row(&s, 0), "from first's row, or above it where there is no room below");
    // first deleted: the menu goes, and Enter sends nothing.
    deleted(&mut s, 0);
    assert!(s.d.app.message_menu().is_none(), "its message is gone");
    s.keys("k k k k enter");
    assert!(writes(&s).is_empty());
}

#[test]
fn copy_link_builds_a_link_permalink_parses_back_for_a_message_and_a_reply() {
    let mut s = ready(true);
    let target = s.d.pane(PaneKind::Conversation).unwrap().target().clone();
    let ts = s.d.pane(PaneKind::Conversation).unwrap().messages()[1].ts;
    copied(&mut s);
    s.keys("c");
    let url = copied(&mut s).pop().expect("a link copied");
    let link = permalink::parse(&url).unwrap_or_else(|| panic!("{url}"));
    assert_eq!(
        (link.conversation.as_str(), link.message, link.thread),
        (target.conversation().as_str(), Some(ts), None)
    );
    assert!(url.starts_with("https://acme.slack.com/"), "{url}");
    assert!(s.d.status_line().contains("Copied a link"), "{}", s.d.status_line());
    // In the thread under "hello": the reply's link names the thread, the thread's own message's
    // does not.
    let thread = Target::Thread {
        workspace: target.workspace().clone(),
        conversation: target.conversation().clone(),
        thread: ts,
    };
    s.d.app.open_beside(thread.clone());
    s.pump();
    let i = s.b.held.iter().position(|r| matches!(&r.command, Command::History { target, .. } if *target == thread));
    let mut e = s.b.reply(i.expect("the thread asked for"));
    let Event::History(page) = &mut e.event else { panic!("a page") };
    let reply = Ts(ts.0 + 60_000_000);
    let author = s.d.pane(PaneKind::Conversation).unwrap().messages()[1].user.clone();
    page.messages = [(ts, "hello"), (reply, "a reply")]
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
    for (i, want) in [(1, Some(ts)), (0, None)] {
        s.d.app.select_message(i);
        s.keys("c");
        let url = copied(&mut s).pop().expect("a link copied");
        let link = permalink::parse(&url).unwrap_or_else(|| panic!("{url}"));
        let at = if i == 1 { reply } else { ts };
        assert_eq!((link.message, link.thread), (Some(at), want), "{url}");
    }
}

#[test]
fn with_no_host_copy_link_is_not_offered() {
    let mut s = ready(false);
    let screen = guide(&mut s);
    assert!(screen.contains("Copy the selected messages"), "{screen}");
    assert!(!screen.contains("Copy a link"), "{screen}");
    s.keys("m m");
    assert!(!menu_labels(&s).iter().any(|l| l.contains("Copy a link")), "{:?}", menu_labels(&s));
    s.keys("esc");
    copied(&mut s);
    s.keys("c");
    assert!(copied(&mut s).is_empty());
    assert!(s.d.status_line().contains("address is not known"), "{}", s.d.status_line());
}
