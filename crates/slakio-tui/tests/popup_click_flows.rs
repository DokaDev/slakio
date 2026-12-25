//! The palette, the search, the workspace switcher and the lists of links and files close at the press
//! that picks a row of them, or beside them: the second click of a double click does nothing to
//! what was behind, and a later one works.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "support/posting.rs"]
mod posting;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[path = "support/scripted.rs"]
mod scripted;

use pictures::reactions;
use ratatui::crossterm::event::{Event as Term, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::{Command, Envelope, Event, Found, Hit};
use slakio_core::model::{FILE_HOST, File, FileId, Message, Target, Ts, UserId};
use slakio_core::sanitize::Remote;
use slakio_tui::app::Overlay;
use slakio_tui::app::dialog::Question;
use slakio_tui::app::model::SignedIn;
use slakio_tui::app::query::Focus;
use slakio_tui::app::shell::View;
use slakio_tui::text::width;
use slakio_world::World;
use std::time::Duration;

const LEFT: MouseButton = MouseButton::Left;
const LATER: Duration = Duration::from_secs(1);
const GAPS: [u64; 6] = [40, 90, 200, 350, 600, 900];

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// `deploys` at `w`x`h`, full of messages with reactions; the newest, selected, is
/// longer than the screen, each line a link, and has two files.
fn shown(w: u16, h: u16) -> Scripted {
    let mut s = Scripted::connected(true);
    s.b.caps.reactions = true;
    s.d.app.resize(w, h);
    let signed: Vec<SignedIn> = (World::demo().snapshot().workspaces.iter())
        .map(|w| SignedIn {
            id: w.id.clone(),
            name: w.name.unsanitized().to_string(),
            read_only: true,
            host: "acme.slack.com".to_string(),
            user: String::new(),
        })
        .collect();
    s.d.app.connect_workspaces(s.b.caps, &signed);
    s.pump();
    while !s.b.held.is_empty() {
        s.b.answer(0);
        s.pump();
    }
    s.d.list_cursor_on("deploys");
    s.keys("enter");
    let mut e = s.b.reply(0);
    let Event::History(page) = &mut e.event else { panic!("a page") };
    let user = page.messages[0].user.clone();
    let file = |id: &str, name: &str| File {
        id: FileId::new(id),
        name: Remote::new(name),
        kind: Remote::new("PDF"),
        size: Some(2000),
        download: Some(format!("https://{FILE_HOST}/files-pri/T-{id}/download/x")),
        thumb: None,
    };
    page.messages = (0..20)
        .map(|k| Message {
            ts: Ts(1_767_603_600_000_000 + k * 3_600_000_000),
            user: user.clone(),
            text: Remote::new(match k {
                19 => (0..50).map(|n| format!("<https://l{n}.example.com/|{}>\n", "words ".repeat(12))).collect(),
                _ => format!("message {k}"),
            }),
            thread: None,
            reactions: reactions(&["tada", "eyes"]),
            edited: false,
            emoji_pictures: Vec::new(),
            client_msg_id: None,
            parent: None,
            system: None,
            files: if k == 19 { vec![file("F1", "first.pdf"), file("F2", "second.pdf")] } else { Vec::new() },
        })
        .collect();
    page.complete = true;
    s.b.push(e);
    s.pump();
    s.d.app.downloads.dir = Some(scratch::folder("popup-click"));
    s.d.app.downloads.max = 1024 * 1024;
    s.keys("G");
    s.d.screen();
    s
}

fn palette(s: &mut Scripted) {
    s.keys(":");
    s.type_text("density compact");
    assert_eq!(s.d.app.overlay(), Some(Overlay::Palette));
}

fn search(s: &mut Scripted) {
    s.keys("/");
    if s.d.screen().contains("found 2") {
        return;
    }
    s.type_text("words");
    s.keys("enter");
    let i =
        s.b.held
            .iter()
            .position(|r| matches!(r.command, Command::Search { .. }))
            .unwrap_or_else(|| panic!("{:?}\n{}", s.b.held, s.d.screen()));
    let r = s.b.held.remove(i);
    let Command::Search { query, .. } = r.command else { unreachable!() };
    let Some(Target::Conversation { conversation, .. }) = s.d.app.open_target().cloned() else { panic!("open") };
    let hits = (0..4)
        .map(|k| Hit {
            conversation: conversation.clone(),
            name: Remote::new("deploys"),
            ts: Ts(1_767_603_600_000_000 + k * 3_600_000_000),
            thread: None,
            user: UserId::new("U-NOBODY"),
            author: Remote::new("someone"),
            text: Remote::new(format!("found {k}")),
            permalink: String::new(),
        })
        .collect();
    let workspace = r.workspace.unwrap();
    let found = Found { workspace, query, page: 1, pages: 1, total: 4, hits, users: Vec::new() };
    s.b.push(Envelope { generation: r.id, event: Event::Found(Box::new(found)) });
    s.pump();
}

/// What opens a popup, and words on a row of it (none: clicked beside only, its rows are in
/// `click_through_flows.rs`).
type Case = (&'static str, fn(&mut Scripted), &'static str);

const CASES: [Case; 7] = [
    ("the palette", palette, "ompact"),
    ("the search", search, "found 2"),
    ("the switcher", |s| s.keys("space W"), "B side"),
    ("the links", |s| s.keys("o"), "l2.example.com"),
    ("the files", |s| s.keys("f"), "second.pdf"),
    ("the menu", |s| s.keys("m m"), ""),
    ("the reaction picker", |s| s.keys("e"), ""),
];

fn mouse(s: &mut Scripted, kind: MouseEventKind, at: (u16, u16)) {
    s.burst(vec![Term::Mouse(MouseEvent { kind, column: at.0, row: at.1, modifiers: KeyModifiers::NONE })]);
    s.d.screen();
}

fn click(s: &mut Scripted, at: (u16, u16)) {
    mouse(s, MouseEventKind::Down(LEFT), at);
    s.d.now += ms(30);
    mouse(s, MouseEventKind::Up(LEFT), at);
}

/// The last place on the screen that says `words`.
fn place(s: &Scripted, words: &str) -> (u16, u16) {
    let screen = s.d.screen();
    let (y, line) = screen
        .lines()
        .enumerate()
        .filter(|(_, l)| l.contains(words))
        .last()
        .unwrap_or_else(|| panic!("{words} in\n{screen}"));
    (width(&line[..line.rfind(words).unwrap()]) as u16 + 1, y as u16)
}

/// Something of the popup is up: it takes the keys.
fn up(s: &Scripted) -> bool {
    s.d.app.overlay().is_some()
        || s.d.app.picker().is_some()
        || s.d.app.file_picker().is_some()
        || s.d.app.message_menu().is_some()
}

/// What a click may change.
#[derive(Debug, PartialEq)]
struct State {
    focus: Focus,
    view: View,
    panes: usize,
    selected: Option<usize>,
    typing: bool,
    up: bool,
    asked: usize,
}

fn state(s: &mut Scripted) -> State {
    s.d.screen();
    State {
        focus: s.d.app.focus(),
        view: s.d.app.view(),
        panes: s.d.app.open_panes().len(),
        selected: s.d.app.focused_pane().and_then(|p| p.selected()),
        typing: s.d.app.typing_text(),
        up: up(s),
        asked: s.d.app.take_effects().len()
            + s.b.held.iter().filter(|r| matches!(r.command, Command::React { .. } | Command::Download { .. })).count(),
    }
}

/// `case` open at `w`x`h`; and where to click, on the row or beside the popup.
fn opened(case: &Case, w: u16, h: u16, beside: bool) -> (Scripted, (u16, u16)) {
    let mut s = shown(w, h);
    case.1(&mut s);
    s.d.app.take_effects();
    // Beside it: over the messages, at the right edge.
    let at = if beside { (w - 2, 2) } else { place(&s, case.2) };
    assert!(up(&s), "{}: open\n{}", case.0, s.d.screen());
    s.d.now += LATER;
    (s, at)
}

#[test]
fn a_second_click_reaches_nothing_behind_a_popup_the_first_closed() {
    let mut reached = Vec::new();
    for (w, h) in [(120, 40), (80, 24)] {
        for case in &CASES {
            for beside in [false, true].into_iter().filter(|b| *b || !case.2.is_empty()) {
                let (mut s, at) = opened(case, w, h, beside);
                let what = format!("{} at {w}x{h}, beside {beside}, {at:?}", case.0);
                click(&mut s, at);
                let once = state(&mut s);
                assert!(!once.up, "{what}: closed\n{}", s.d.screen());
                for (gap, more) in GAPS.iter().flat_map(|g| [(*g, 1), (*g, 2)]) {
                    let (mut s, _) = opened(case, w, h, beside);
                    click(&mut s, at);
                    for _ in 0..more {
                        s.d.now += ms(gap);
                        click(&mut s, at);
                    }
                    let after = state(&mut s);
                    if after != once {
                        reached.push(format!("{what}: {more} more, {gap} ms apart: {after:?}"));
                    }
                }
            }
        }
    }
    assert!(reached.is_empty(), "{}", reached.join("\n"));
}

#[test]
fn a_later_click_or_one_elsewhere_works() {
    for case in CASES.iter().filter(|c| !c.2.is_empty()) {
        let (mut s, at) = opened(case, 120, 40, false);
        click(&mut s, at);
        s.d.now += ms(600);
        let elsewhere = place(&s, "To-dos");
        click(&mut s, elsewhere);
        assert_eq!(s.d.app.view(), View::Todos, "{}\n{}", case.0, s.d.screen());
        let (mut s, at) = opened(case, 120, 40, false);
        click(&mut s, at);
        // The pointer still, a second later: the popup opens again and the same row is picked again.
        s.d.now += ms(1100);
        case.1(&mut s);
        assert!(up(&s), "{}", case.0);
        s.d.now += ms(100);
        let at = place(&s, case.2);
        click(&mut s, at);
        assert!(!up(&s), "{}: picked again\n{}", case.0, s.d.screen());
    }
}

/// The second and the third click are no answers.
#[test]
fn a_double_click_on_the_row_that_quits_only_asks() {
    let mut s = shown(80, 24);
    s.keys(":");
    s.type_text("qa");
    s.d.screen();
    let list = s.d.app.palette_box().expect("the palette").list;
    s.d.now += LATER;
    for _ in 0..3 {
        click(&mut s, (list.x + 4, list.y));
        s.d.now += ms(200);
    }
    assert!(s.d.app.question() == Some(Question::QuitConfirm) && !s.d.app.quit);
}
