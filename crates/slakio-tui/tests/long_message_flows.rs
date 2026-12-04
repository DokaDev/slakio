//! A long message, as in GUI Slack: up to 200 wrapped rows of text show whole; a longer one
//! folds behind a "Show more" row drawn as a link (underlined under the pointer, which moving
//! onto it draws). A click on it, or `x` on the selected message, shows it whole, up to what the
//! sanitiser keeps, with a "Show less" row under it that folds it again; `Enter` still opens the
//! thread. A thread's own message shows whole in its pane, with neither row. The rows counted
//! are wrapped ones: a narrow pane folds sooner. A message taller than the pane scrolls through
//! by rows with the wheel, the selection on it, and the keys take the view back.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "the shared harness has more than these tests use")]
mod scripted;

use ratatui::crossterm::event::{MouseButton, MouseEventKind};
use ratatui::style::Modifier;
use scripted::Scripted;
use slakio_core::backend::{Command, Envelope, Event, Page};
use slakio_core::model::{Message, Target, Ts};
use slakio_core::sanitize::Remote;
use slakio_tui::app::PaneKind;
use slakio_tui::keymap::{Ctx, KeyState, Resolved, parse_keys};

const ROOT_TS: u64 = 1_767_603_600_000_000;

/// `n` lines, each `L` and its number (`L001`), padded with `word`s to `pad` characters.
fn lines(n: usize, pad: usize) -> String {
    (1..=n)
        .map(|k| {
            let mut l = format!("L{k:03}");
            while l.len() + 5 <= pad {
                l.push_str(" word");
            }
            l
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Booted at `w`×`h`, `deploys` open with a short message and then `text`, the newest.
fn shown(text: &str, w: u16, h: u16) -> Scripted {
    let mut s = Scripted::booted(true, None);
    s.d.app.resize(w, h);
    s.d.list_cursor_on("deploys");
    s.keys("enter");
    let mut e = s.b.reply(0);
    let Event::History(page) = &mut e.event else { panic!("a page") };
    let author = page.messages[0].user.clone();
    page.messages = [("a short one", ROOT_TS - 3_600_000_000), (text, ROOT_TS)]
        .into_iter()
        .map(|(text, ts)| Message {
            ts: Ts(ts),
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
    s.d.screen();
    s
}

/// The screen row whose text holds `what`, and where on it `what` starts.
fn find(s: &Scripted, what: &str) -> Option<(u16, u16)> {
    s.d.screen().lines().enumerate().find_map(|(y, l)| {
        let at = l.find(what)?;
        Some((l[..at].chars().count() as u16, y as u16))
    })
}

fn click(s: &mut Scripted, (x, y): (u16, u16)) {
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    s.pump();
    s.d.screen();
}

/// Two seconds later: the next click is not the second of a double click.
fn later(s: &mut Scripted) {
    s.d.now += std::time::Duration::from_secs(2);
}

#[test]
fn two_hundred_rows_show_whole_and_a_longer_message_folds_behind_show_more() {
    for n in [199, 200] {
        let s = shown(&lines(n, 4), 120, 40);
        let screen = s.d.screen();
        assert!(screen.contains(&format!("L{n:03}")) && !screen.contains("Show more"), "{n}: {screen}");
    }
    let s = shown(&lines(201, 4), 120, 40);
    let screen = s.d.screen();
    assert!(screen.contains("L200") && !screen.contains("L201"), "{screen}");
    assert!(screen.contains("Show more") && !screen.contains("the rest of this message"), "{screen}");
    // The row reads as a link, as "N replies" does.
    let (x, y) = find(&s, "Show more").unwrap();
    let buf = s.d.buffer();
    assert_eq!(buf[(x, y)].fg, s.d.app.theme.link().fg.unwrap_or_default(), "the link's colour");
}

#[test]
fn a_click_on_show_more_shows_it_whole_and_show_less_folds_it_again() {
    let mut s = shown(&lines(250, 4), 120, 40);
    let more = find(&s, "Show more").expect("folded");
    click(&mut s, more);
    let screen = s.d.screen();
    assert!(screen.contains("L250") && screen.contains("Show less") && !screen.contains("Show more"), "{screen}");
    later(&mut s);
    let less = find(&s, "Show less").unwrap();
    click(&mut s, less);
    let screen = s.d.screen();
    assert!(screen.contains("L200") && !screen.contains("L201") && screen.contains("Show more"), "{screen}");
}

#[test]
fn x_on_the_selected_long_message_toggles_it_and_enter_still_opens_the_thread() {
    let mut s = shown(&lines(250, 4), 120, 40);
    s.keys("k");
    s.d.screen();
    s.keys("j");
    s.d.screen();
    assert_eq!(s.d.pane(PaneKind::Conversation).unwrap().selected(), Some(1));
    // `m` is the message actions' prefix: it folds nothing.
    let m = parse_keys("m").unwrap().remove(0);
    let km = &s.d.app.keymap;
    assert!(matches!(km.feed(&mut KeyState::default(), Ctx::PaneNormal, m), Resolved::Pending), "m in a pane");
    s.keys("m");
    assert!(s.d.screen().contains("Show more"), "m unfolds nothing");
    s.keys("esc");
    s.keys("x");
    let screen = s.d.screen();
    assert!(screen.contains("L250") && screen.contains("Show less"), "{screen}");
    s.keys("x");
    let screen = s.d.screen();
    assert!(!screen.contains("L201") && screen.contains("Show more"), "{screen}");
    // On a short message `x` does nothing (it has no row to take).
    s.keys("k");
    s.d.screen();
    s.keys("x j");
    assert!(s.d.screen().contains("Show more"));
    s.b.held.clear();
    s.keys("enter");
    let thread =
        s.b.held
            .iter()
            .any(|r| matches!(&r.command, Command::History { target, .. } if matches!(target, Target::Thread { .. })));
    assert!(thread, "Enter asks for the thread: {:?}", s.b.held);
}

#[test]
fn the_thread_shows_its_own_message_whole() {
    let mut s = shown(&lines(250, 4), 120, 40);
    s.keys("j");
    s.d.screen();
    s.b.held.clear();
    s.keys("enter");
    let at =
        s.b.held.iter().position(
            |r| matches!(&r.command, Command::History { target, .. } if matches!(target, Target::Thread { .. })),
        );
    let r = s.b.held.remove(at.expect("the thread asked for"));
    let Command::History { target, .. } = r.command else { unreachable!() };
    let root = s.d.pane(PaneKind::Conversation).unwrap().messages()[1].clone();
    let message = Message {
        ts: root.ts,
        user: root.user.clone(),
        text: Remote::new(lines(250, 4)),
        thread: None,
        reactions: Vec::new(),
        edited: false,
        emoji_pictures: Vec::new(),
        client_msg_id: None,
        parent: None,
        system: None,
        files: Vec::new(),
    };
    let page =
        Page { target, messages: vec![message], complete: true, users: Vec::new(), cut: false, cached_before: None };
    s.b.push(Envelope { generation: r.id, event: Event::History(Box::new(page)) });
    s.pump();
    let screen = s.d.screen();
    let thread = s.d.pane_area(PaneKind::Thread).expect("the thread panel");
    let rows: Vec<String> = screen
        .lines()
        .skip(usize::from(thread.y))
        .take(usize::from(thread.height))
        .map(|l| l.chars().skip(usize::from(thread.x)).take(usize::from(thread.width)).collect())
        .collect();
    let rows = rows.join("\n");
    assert!(rows.contains("L250") && !rows.contains("Show more") && !rows.contains("Show less"), "{rows}");
}

#[test]
fn a_narrow_pane_counts_wrapped_rows() {
    // 150 lines of 70 characters: one row each at 120 columns, two at 80.
    let text = lines(150, 70);
    let wide = shown(&text, 120, 40).d.screen();
    assert!(wide.contains("L150") && !wide.contains("Show more"), "{wide}");
    let narrow = shown(&text, 80, 24).d.screen();
    assert!(narrow.contains("Show more") && !narrow.contains("L150"), "{narrow}");
}

#[test]
fn moving_onto_show_more_draws_it_underlined() {
    let mut s = shown(&lines(250, 4), 120, 40);
    let (x, y) = find(&s, "Show more").unwrap();
    let (tx, ty) = find(&s, "L200").unwrap();
    assert!(s.d.mouse(MouseEventKind::Moved, tx, ty), "onto the message draws");
    let buf = s.d.buffer();
    assert!(!buf[(x, y)].modifier.contains(Modifier::UNDERLINED), "not under the pointer: plain");
    // Within the same message, onto its row: drawn again, the row underlined.
    assert!(s.d.mouse(MouseEventKind::Moved, x + 2, y), "onto the row draws");
    let buf = s.d.buffer();
    let label = "Show more".chars().count() as u16;
    assert!((x..x + label).all(|c| buf[(c, y)].modifier.contains(Modifier::UNDERLINED)), "under the pointer");
    assert!(!buf[(x - 1, y)].modifier.contains(Modifier::UNDERLINED), "the blank before it is not");
    assert!(s.d.mouse(MouseEventKind::Moved, tx, ty), "off the row draws");
}

#[test]
fn a_message_taller_than_the_pane_scrolls_through_with_the_selection_on_it() {
    let mut s = shown(&lines(250, 4), 120, 40);
    s.keys("j x");
    s.d.screen();
    let a = s.d.app.message_area(s.d.pane(PaneKind::Conversation).unwrap().handle()).unwrap();
    // The number of the first of its lines on screen.
    let first_line = |s: &Scripted| -> Option<usize> {
        s.d.screen().lines().find_map(|l| {
            l.match_indices('L').find_map(|(at, _)| {
                l.get(at + 1..at + 4).filter(|d| d.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()
            })
        })
    };
    let mut last = first_line(&s).expect("its lines");
    let start = last;
    // Up by rows, through the message, to its first line; never a jump back down.
    for _ in 0..200 {
        s.d.mouse(MouseEventKind::ScrollUp, a.x + 5, a.y + a.height / 2);
        s.d.screen();
        let now = first_line(&s).unwrap_or(0);
        assert!(now <= last, "the view only moves up: {last} then {now}");
        last = now;
        if s.d.screen().contains("L001") {
            break;
        }
    }
    assert!(s.d.screen().contains("L001") && start > 1, "the start of the message, from {start}");
    assert_eq!(s.d.pane(PaneKind::Conversation).unwrap().selected(), Some(1), "the selection stays");
    // Drawn again, it stays where the wheel left it.
    let at = s.d.screen();
    assert_eq!(s.d.screen(), at);
    // A key takes the view back to the selection: its end, as before the wheel.
    s.keys("k j");
    let screen = s.d.screen();
    assert!(screen.contains("L250") && screen.contains("Show less"), "{screen}");
}
