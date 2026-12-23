//! More of a workspace's own emoji on screen than a frame's share of pictures
//! ([`slakio_tui::images::Images::emoji_share`], 128 with no other picture on screen): the share
//! is drawn as pictures and each one past it as a small box of two cells, never its `:name:`. The
//! share does not move as the view goes away and back, nothing is fetched twice and the frames
//! settle. An emoji whose picture is on its way is the same box, and its picture comes in its
//! place: nothing after it moves. Hovering a box tips its name; copying the message and searching
//! for it use its text, `:name:` and all.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/looks.rs"]
mod looks;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "the shared harness has more than these tests use")]
mod scripted;

use pictures::{booted, cells, frame, open};
use ratatui::crossterm::event::{Event as TermEvent, KeyCode, KeyEvent, KeyModifiers, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::{Command, Envelope, Event, Found, Hit, Request};
use slakio_core::images::emoji::Custom;
use slakio_core::model::{Ts, UserId, WorkspaceId};
use slakio_core::sanitize::Remote;
use slakio_tui::app::Effect;
use slakio_tui::app::PaneKind;
use slakio_tui::app::pane::Tip;
use slakio_tui::app::search::PAUSE;
use slakio_tui::app::tips::TIP_DELAY;
use slakio_tui::images::{EMOJI_PER_FRAME, prepare};
use slakio_tui::ui::timeline::custom::STAND_IN;

/// The distinct emoji of the message: two past the share.
const MANY: usize = EMOJI_PER_FRAME + 2;

/// The small square of the box standing in for an emoji past the share.
const BOX: char = '\u{25AB}';

fn name(k: usize) -> String {
    format!("many-{k}")
}

/// The message's text: each emoji once.
fn text() -> String {
    (0..MANY).map(|k| format!(":{}:", name(k))).collect::<Vec<_>>().join(" ")
}

/// Picture request `r` answered with an emoji's picture and decoded as the binary does.
fn give(s: &mut Scripted, r: &Request) {
    s.b.push(Envelope { generation: r.id, event: Event::Image { bytes: slakio_world::pictures::png("e", 64, 64) } });
    s.pump();
    for effect in s.d.app.take_effects() {
        if let Effect::Decode(job) = effect {
            let result = prepare(&job, Some((9, 18)));
            s.d.app.images.decoded((job.source, job.request), result);
        }
    }
}

/// Frames drawn, each picture asked for given, until one asks nothing (at most 30 frames): how
/// many pictures were asked.
fn settle(s: &mut Scripted) -> usize {
    let mut asked = 0;
    for _ in 0..30 {
        let pictures: Vec<Request> =
            frame(s).into_iter().filter(|r| matches!(r.command, Command::Image { .. })).collect();
        if pictures.is_empty() {
            return asked;
        }
        asked += pictures.len();
        pictures.iter().for_each(|r| give(s, r));
    }
    panic!("still asking after 30 frames");
}

/// The workspace's list given with the [`MANY`] emoji, at its first frame's ask.
fn give_list(s: &mut Scripted, ws: &WorkspaceId) {
    let asked = frame(s);
    let list = asked.iter().find(|r| r.command == Command::Emoji).expect("the list asked");
    let emoji = (0..MANY).map(|k| (name(k), Custom::Picture(slakio_world::emoji::picture(ws.as_str(), &name(k)))));
    s.b.push(Envelope { generation: list.id, event: Event::Emoji { emoji: emoji.collect(), truncated: false } });
    s.pump();
}

/// Booted at 200×50 with pictures on, `deploys` open with the one message of [`MANY`] emoji,
/// the list and every picture asked for given: its workspace and how many pictures were asked.
fn shown() -> (Scripted, WorkspaceId, usize) {
    let mut s = booted(200, 50, true);
    let text = text();
    let ws = open(&mut s, vec![(text.as_str(), Vec::new())]);
    give_list(&mut s, &ws);
    let asked = settle(&mut s);
    s.d.screen();
    (s, ws, asked)
}

/// The boxes on screen: (column, row) of each small square.
fn boxes(s: &Scripted) -> Vec<(u16, u16)> {
    let buf = s.d.buffer();
    let all = (0..buf.area.height).flat_map(|y| (0..buf.area.width).map(move |x| (x, y)));
    all.filter(|&(x, y)| buf[(x, y)].symbol() == BOX.to_string()).collect()
}

fn pictured(s: &Scripted) -> usize {
    cells(&s.d.buffer()).iter().map(|(_, xs)| xs.len()).sum()
}

#[test]
fn past_the_share_each_emoji_is_a_box_of_two_cells_never_its_name() {
    assert_eq!(slakio_tui::text::width(STAND_IN), 2, "two cells, like a picture");
    let (s, _, asked) = shown();
    let share = s.d.app.images.emoji_share();
    assert_eq!(share, EMOJI_PER_FRAME, "no other picture on screen: the whole share");
    assert_eq!(asked, share, "each picture of the share asked once, none past it");
    assert_eq!(pictured(&s), 2 * share, "the share drawn as pictures");
    let screen = s.d.screen();
    let named: Vec<usize> = (0..MANY).filter(|k| screen.contains(&format!(":{}:", name(*k)))).collect();
    assert!(named.is_empty(), "no name drawn as text: {named:?}\n{screen}");
    let found = boxes(&s);
    assert_eq!(found.len(), MANY - share, "the rest a box each: {found:?}\n{screen}");
    let buf = s.d.buffer();
    let look = s.d.app.theme.emoji_stand_in();
    for &(x, y) in &found {
        assert_eq!(buf[(x + 1, y)].symbol(), " ", "the box's second cell");
        assert_eq!(Some(buf[(x, y)].fg), look.fg, "dim");
        if let Some(bg) = look.bg {
            assert_eq!((buf[(x, y)].bg, buf[(x + 1, y)].bg), (bg, bg), "both cells in the box");
        }
    }
}

#[test]
fn going_away_and_back_keeps_the_share_and_fetches_nothing_again() {
    let mut s = booted(200, 50, true);
    let text = text();
    let mut messages = vec![(text.as_str(), Vec::new())];
    let plain: Vec<String> = (0..60).map(|k| format!("plain {k}")).collect();
    messages.extend(plain.iter().map(|p| (p.as_str(), Vec::new())));
    let ws = open(&mut s, messages);
    s.keys("g g");
    give_list(&mut s, &ws);
    let first = settle(&mut s);
    let share = s.d.app.images.emoji_share();
    assert_eq!((share, first), (EMOJI_PER_FRAME, EMOJI_PER_FRAME));
    let held = s.d.app.images.held();
    assert_eq!(held.0, share);
    s.d.app.images.take_graphics();
    for round in 0..5 {
        s.keys("G");
        assert_eq!(settle(&mut s), 0, "round {round}: away, nothing asked");
        assert!(boxes(&s).is_empty() && pictured(&s) == 0, "round {round}: the message is off screen");
        s.keys("g g");
        assert_eq!(settle(&mut s), 0, "round {round}: back, every picture still held");
        assert_eq!(s.d.app.images.emoji_share(), share, "round {round}: the share stays");
        assert_eq!(s.d.app.images.held(), held, "round {round}: nothing fetched or evicted");
        assert_eq!(s.d.app.images.take_graphics(), "", "round {round}: nothing sent or removed");
        assert_eq!((pictured(&s), boxes(&s).len()), (2 * share, MANY - share), "round {round}");
    }
    // Settled: a frame with no input asks and sends nothing.
    assert!(frame(&mut s).is_empty());
    assert_eq!(s.d.app.images.take_graphics(), "");
}

#[test]
fn hovering_a_box_tips_the_emoji_s_name() {
    let (mut s, _, _) = shown();
    let last = name(MANY - 1);
    let spots = s.d.pane(PaneKind::Conversation).expect("a pane").tip_spots();
    let spot = spots.into_iter().find(|t| t.tip == Tip::Emoji(last.clone())).expect("the box is tipped");
    assert_eq!(spot.x1 - spot.x0, 2, "its two cells");
    assert!(boxes(&s).contains(&(spot.x0, spot.y)), "the spot is the box");
    s.d.mouse(MouseEventKind::Moved, spot.x0, spot.y);
    s.d.screen();
    s.d.now += TIP_DELAY;
    assert!(s.d.app.on_tick(s.d.now), "the tip shows");
    let screen = s.d.screen();
    assert!(screen.contains(&format!(":{last}:")), "the tip names it:\n{screen}");
}

#[test]
fn copying_and_searching_use_the_message_s_text_names_and_all() {
    let (mut s, _, _) = shown();
    assert_eq!(boxes(&s).len(), MANY - EMOJI_PER_FRAME, "boxes drawn");
    s.keys("G");
    settle(&mut s);
    s.d.app.take_effects();
    s.keys("y");
    let copied: Vec<Effect> = s.d.app.take_effects().into_iter().filter(|e| matches!(e, Effect::Copy(_))).collect();
    assert_eq!(copied, [Effect::Copy(text())], "the text as written, not what is drawn");
    // Searching for the name of one drawn as a box: the words typed, its result's text drawn.
    let last = format!(":{}:", name(MANY - 1));
    s.keys("/");
    for c in last.chars() {
        s.d.app.handle_event(TermEvent::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), s.d.now);
    }
    s.pump();
    s.d.now += PAUSE * 2;
    s.d.app.on_tick(s.d.now);
    s.pump();
    let at = s.b.held.iter().position(|r| matches!(r.command, Command::Search { .. })).expect("a search asked");
    let r = s.b.held.remove(at);
    let Command::Search { query, .. } = r.command else { unreachable!() };
    assert_eq!(query, last, "the name searched");
    let pane = s.d.pane(PaneKind::Conversation).expect("a pane");
    let hit = Hit {
        conversation: pane.target().conversation().clone(),
        name: Remote::new("deploys"),
        ts: Ts(1_767_603_600_000_000),
        thread: None,
        user: UserId::new("U-NOBODY"),
        author: Remote::new("someone"),
        text: Remote::new(format!("found {last} here")),
        permalink: String::new(),
    };
    let ws = r.workspace.expect("a workspace");
    let found = Found { workspace: ws, query, page: 1, pages: 1, total: 1, hits: vec![hit], users: Vec::new() };
    s.b.push(Envelope { generation: r.id, event: Event::Found(Box::new(found)) });
    s.pump();
    let screen = s.d.screen();
    let result = format!("found{last}here");
    assert!(screen.replace(' ', "").contains(&result), "the result's text names it:\n{screen}");
}

#[test]
fn an_emoji_on_its_way_is_a_box_and_its_picture_comes_in_its_place() {
    let mut s = booted(200, 50, true);
    let text = format!(":{}: :{}: tail", name(0), name(1));
    let ws = open(&mut s, vec![(text.as_str(), Vec::new())]);
    give_list(&mut s, &ws);
    // The pictures asked for, not given yet: each emoji a box, never its name.
    let asked: Vec<Request> =
        frame(&mut s).into_iter().filter(|r| matches!(r.command, Command::Image { .. })).collect();
    assert_eq!(asked.len(), 2, "both asked");
    let screen = s.d.screen();
    assert!(!screen.contains(&format!(":{}:", name(0))), "on its way: no name drawn\n{screen}");
    let waiting = boxes(&s);
    assert_eq!(waiting.len(), 2, "a box each\n{screen}");
    // Where "tail" starts: its cells, not the screen's text (a picture's cells are many marks).
    let tail = |s: &Scripted| {
        let buf = s.d.buffer();
        let all = (0..buf.area.height).flat_map(|y| (0..buf.area.width.saturating_sub(4)).map(move |x| (x, y)));
        let word = |&(x, y): &(u16, u16)| (0..4).map(|i| buf[(x + i, y)].symbol()).collect::<String>() == "tail";
        all.into_iter().find(word).expect("the text")
    };
    let before = tail(&s);
    asked.iter().for_each(|r| give(&mut s, r));
    assert_eq!(settle(&mut s), 0, "nothing more asked");
    s.d.screen();
    assert!(boxes(&s).is_empty(), "the pictures came");
    let buf = s.d.buffer();
    for &(x, y) in &waiting {
        let shown = slakio_tui::images::graphics::is_placeholder(buf[(x, y)].symbol());
        assert!(shown, "({x}, {y}): the picture where its box was");
    }
    assert_eq!(tail(&s), before, "nothing after them moved");
}

/// In every theme of 24-bit colours the box's small square is seen on its box.
#[test]
fn the_box_is_seen_in_every_theme() {
    for theme in looks::truecolor_themes() {
        let look = theme.emoji_stand_in();
        if let (Some(fg), Some(bg)) = (look.fg, look.bg) {
            let k = looks::contrast(fg, bg);
            assert!(k >= 1.5, "{}: the square {fg:?} on {bg:?} {k:.2}", theme.name);
        }
    }
}
