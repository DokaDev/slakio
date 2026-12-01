//! The emoji picker (`e`, `:react` alone, the palette's "React to message…") over a scripted
//! backend that may react: it opens with the selected message's reactions first, so `e` then
//! `Enter` joins or leaves the first one; typing searches Slack's names and aliases, the Korean
//! names and the workspace's own emoji; `Enter` or a click (on release) sends one reaction and
//! closes it. The search line is text: Hangul typed and pasted lines never act as keys.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/scripted.rs"]
mod scripted;

use ratatui::crossterm::event::{Event as Term, MouseButton, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::{Command, Envelope, Event, Generation, Live, Request};
use slakio_core::emoji_name::EmojiName;
use slakio_core::images::emoji::Custom;
use slakio_core::model::{Message, Reaction, Target, Ts, UserId, WorkspaceId};
use slakio_core::sanitize::Remote;

/// The party popper and the sloth, as drawn.
const TADA: &str = "\u{1F389}";
const SLOTH: &str = "\u{1F9A5}";
/// The thumbs up.
const THUMBS: &str = "\u{1F44D}";

/// The one message's time.
const TS: Ts = Ts(1_767_603_600_000_000);

/// Booted over a backend that may react (as Slack's), `deploys` open with one message whose
/// reactions are `reactions` (name, mine), selected; its workspace.
fn opened(reactions: &[(&str, bool)]) -> (Scripted, WorkspaceId) {
    let (s, target) = opened_at(reactions);
    (s, target.workspace().clone())
}

/// As [`opened`]; the conversation's target.
fn opened_at(reactions: &[(&str, bool)]) -> (Scripted, Target) {
    let mut s = Scripted::booted(true, None);
    s.b.caps.reactions = true;
    s.d.app.backend = Some(s.b.caps);
    let target = open(&mut s, reactions);
    (s, target)
}

/// `deploys` opened with one message reacted to with `reactions`, selected; its target.
fn open(s: &mut Scripted, reactions: &[(&str, bool)]) -> Target {
    s.d.list_cursor_on("deploys");
    s.keys("enter");
    let mut e = s.b.reply(0);
    let Event::History(page) = &mut e.event else { panic!("a page") };
    let target = page.target.clone();
    let author = page.messages[0].user.clone();
    page.messages = vec![Message {
        ts: TS,
        user: author,
        text: Remote::new("the deploy went out"),
        thread: None,
        reactions: (reactions.iter())
            .map(|(name, mine)| Reaction { name: Remote::new(*name), count: 2, mine: *mine, users: Vec::new() })
            .collect(),
        edited: false,
        emoji_pictures: Vec::new(),
        system: None,
        files: Vec::new(),
    }];
    page.complete = true;
    s.b.push(e);
    s.pump();
    s.keys("k");
    target
}

/// Slack's live word that `user`, someone else, took reaction `name` back from the message.
fn unreacted(s: &mut Scripted, target: &Target, name: &str, user: &str) {
    let live = Live::Reaction {
        workspace: target.workspace().clone(),
        conversation: target.conversation().clone(),
        ts: TS,
        name: EmojiName::parse(name).unwrap(),
        user: UserId::new(user),
        added: false,
    };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
}

/// Slack's live word that `user`, someone else, added reaction `name` to the message.
fn reacted(s: &mut Scripted, target: &Target, name: &str, user: &str) {
    let live = Live::Reaction {
        workspace: target.workspace().clone(),
        conversation: target.conversation().clone(),
        ts: TS,
        name: EmojiName::parse(name).unwrap(),
        user: UserId::new(user),
        added: true,
    };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
}

/// Where `symbol` is drawn on the row under the first row that says `heading`.
fn cell_of(s: &Scripted, heading: &str, symbol: &str) -> (u16, u16) {
    let buf = s.d.buffer();
    let screen = s.d.screen();
    let y = screen.lines().position(|l| l.contains(heading)).expect("the heading") as u16 + 1;
    let x = (0..buf.area.width).find(|&x| buf[(x, y)].symbol() == symbol).expect("the cell");
    (x, y)
}

/// The reactions sent, as (name, add).
fn sent(s: &Scripted) -> Vec<(String, bool)> {
    (s.b.held.iter().chain(&s.b.log))
        .filter_map(|r| match &r.command {
            Command::React { name, add, .. } => Some((name.as_str().to_string(), *add)),
            _ => None,
        })
        .collect()
}

/// Draw a frame and ask for what it wanted, as the binary's loop does: the emoji lists asked
/// for (taken from those the backend holds).
fn frame(s: &mut Scripted) -> Vec<Request> {
    s.d.screen();
    s.d.app.ask_images(s.d.now);
    s.pump();
    let (asked, kept) = s.b.held.drain(..).partition(|r| r.command == Command::Emoji);
    s.b.held = kept;
    asked
}

/// Answer list request `r` with `names` (each a picture), cut at the cap when `truncated`.
fn give_list(s: &mut Scripted, r: &Request, names: &[&str], truncated: bool) {
    let emoji =
        (names.iter()).map(|n| (n.to_string(), Custom::Picture(slakio_world::emoji::picture("T1", n)))).collect();
    s.b.push(Envelope { generation: r.id, event: Event::Emoji { emoji, truncated } });
    s.pump();
}

/// The picker open: its search line shows.
fn picker_open(s: &Scripted) -> bool {
    s.d.screen().lines().any(|l| l.contains("\u{256D} React "))
}

/// The screen's row under the first row that says `heading`.
fn row_under(s: &Scripted, heading: &str) -> String {
    let screen = s.d.screen();
    let lines: Vec<&str> = screen.lines().collect();
    let at = lines.iter().position(|l| l.contains(heading)).unwrap_or_else(|| panic!("no {heading}:\n{screen}"));
    lines[at + 1].to_string()
}

fn paste(s: &mut Scripted, text: &str) {
    s.d.app.handle_event(Term::Paste(text.to_string()), s.d.now);
    s.pump();
}

#[test]
fn e_opens_the_picker_and_the_dubeolsik_jamo_for_e_does_too() {
    let (mut s, _) = opened(&[("tada", false)]);
    s.keys("e");
    assert!(picker_open(&s), "e opens it:\n{}", s.d.screen());
    s.keys("esc");
    assert!(!picker_open(&s), "Esc closes it");
    // With a Korean input source, the key of `e` types this jamo.
    s.d.type_text("\u{3137}");
    assert!(picker_open(&s), "the jamo opens it too:\n{}", s.d.screen());
    s.keys("ctrl+c");
    assert!(!picker_open(&s), "Ctrl+C closes it");
    assert!(sent(&s).is_empty());
}

#[test]
fn no_reaction_binding_is_a_shift_letter() {
    use slakio_tui::action::spec;
    let ids = ["pane.react", "pane.unreact", "pane.undo_reaction", "pane.emoji_pick"];
    let writes: Vec<_> = (slakio_tui::keymap::DEFAULTS.iter()).filter(|b| ids.contains(&spec(b.action).id)).collect();
    assert!(writes.iter().any(|b| spec(b.action).id == "pane.emoji_pick" && b.keys == "e"), "e opens the picker");
    for b in writes {
        assert!(!b.keys.chars().any(|c| c.is_ascii_uppercase()), "{} is bound to {}", spec(b.action).id, b.keys);
    }
}

#[test]
fn opens_with_the_messages_reactions_first_enter_toggles_the_first() {
    let (mut s, _) = opened(&[("tada", false), ("+1", true)]);
    s.keys("e");
    assert!(row_under(&s, "On this message").contains(TADA), "{}", s.d.screen());
    s.keys("enter");
    assert_eq!(sent(&s), [("tada".to_string(), true)], "the first one, joined");
    assert!(!picker_open(&s), "and the picker closed");
    // The next one is the user's own: Enter removes it, as its chip would.
    s.keys("e");
    s.keys("right");
    assert!(s.d.screen().contains("Enter remove"), "{}", s.d.screen());
    s.keys("enter");
    assert_eq!(sent(&s)[1], ("+1".to_string(), false));
}

#[test]
fn search_matches_shortcode_alias_korean_name_and_custom_hangul_name() {
    let (mut s, _) = opened(&[]);
    s.keys("e");
    let lists = frame(&mut s);
    assert_eq!(lists.len(), 1, "the workspace's own emoji asked for");
    give_list(&mut s, &lists[0], &["party-blob", "\u{CE6D}\u{CC2C}"], false);
    s.d.type_text("tad");
    assert!(row_under(&s, "Results").contains(":tada:"), "a prefix of a name:\n{}", s.d.screen());
    s.keys("ctrl+u");
    s.d.type_text("thumbsup");
    assert!(row_under(&s, "Results").contains(":+1:"), "an alias, as Slack keeps it:\n{}", s.d.screen());
    s.keys("ctrl+u");
    // A Korean name: the result says which.
    s.d.type_text("\u{C5C4}\u{C9C0}");
    let screen = s.d.screen();
    assert!(screen.lines().any(|l| l.contains(":+1:") && l.contains("\u{C5C4}\u{C9C0}")), "{screen}");
    s.keys("ctrl+u");
    // A workspace's own Hangul name, typed composed or not.
    s.d.type_text("\u{CE6D}");
    assert!(row_under(&s, "Results").contains(":\u{CE6D}\u{CC2C}:"), "{}", s.d.screen());
    s.keys("ctrl+u");
    s.d.type_text("\u{110E}\u{1175}\u{11BC}");
    assert!(row_under(&s, "Results").contains(":\u{CE6D}\u{CC2C}:"), "{}", s.d.screen());
    assert!(sent(&s).is_empty());
}

#[test]
fn an_alias_result_toggles_the_canonical_chip() {
    let (mut s, _) = opened(&[("+1", true)]);
    s.keys("e");
    s.d.type_text("thumbsup");
    s.keys("enter");
    assert_eq!(sent(&s), [("+1".to_string(), false)], "the user's own +1, removed under its own name");
}

#[test]
fn typing_hangul_in_the_search_is_text_not_keys() {
    let (mut s, _) = opened(&[("tada", false)]);
    s.keys("e");
    // The jamo on the keys of `e` and `j`: text here, never a key.
    s.d.type_text("\u{3137}\u{3153}");
    assert!(picker_open(&s));
    assert!(s.d.screen().contains("> \u{3137}\u{3153}"), "{}", s.d.screen());
    assert!(sent(&s).is_empty());
}

#[test]
fn a_pasted_newline_is_text_and_never_submits() {
    let (mut s, _) = opened(&[("tada", false)]);
    s.keys("e");
    paste(&mut s, "sloth\n\r");
    assert!(picker_open(&s), "a paste never closes it");
    assert!(s.d.screen().contains("> sloth"), "{}", s.d.screen());
    assert!(sent(&s).is_empty(), "nor sends");
    s.keys("enter");
    assert_eq!(sent(&s), [("sloth".to_string(), true)], "Enter does");
}

#[test]
fn custom_list_not_yet_loaded_asks_once_and_says_loading() {
    let (mut s, _) = opened(&[]);
    s.keys("e");
    assert!(s.d.screen().contains("Custom emoji loading"), "{}", s.d.screen());
    let lists = frame(&mut s);
    assert_eq!(lists.len(), 1, "asked once");
    assert!(frame(&mut s).is_empty(), "not again while it is on its way");
    s.keys("esc");
    s.keys("e");
    assert!(frame(&mut s).is_empty(), "nor when it opens again");
    give_list(&mut s, &lists[0], &["party-blob"], false);
    assert!(!s.d.screen().contains("Custom emoji loading"));
    assert!(row_under(&s, "Custom").contains(":party-blob:"), "{}", s.d.screen());
}

#[test]
fn truncated_custom_list_offers_use_name() {
    let (mut s, _) = opened(&[]);
    s.keys("e");
    let lists = frame(&mut s);
    give_list(&mut s, &lists[0], &["party-blob"], true);
    s.d.type_text("ship-it-now");
    assert!(s.d.screen().contains("Use :ship-it-now:"), "{}", s.d.screen());
    s.keys("enter");
    assert_eq!(sent(&s), [("ship-it-now".to_string(), true)]);
}

#[test]
fn enter_closes_so_a_held_enter_sends_once() {
    let (mut s, _) = opened(&[("tada", false)]);
    s.keys("e enter enter enter");
    assert_eq!(sent(&s).len(), 1);
}

#[test]
fn a_click_on_a_cell_picks_it() {
    let (mut s, _) = opened(&[("tada", false)]);
    s.keys("e");
    let buf = s.d.buffer();
    let screen = s.d.screen();
    let heading = screen.lines().position(|l| l.contains("On this message")).expect("the heading") as u16;
    let y = heading + 1;
    let x = (0..buf.area.width).find(|&x| buf[(x, y)].symbol() == TADA).expect("the cell");
    settled(&mut s);
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    assert!(sent(&s).is_empty(), "a press sends nothing");
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x + 9, y);
    assert!(sent(&s).is_empty(), "nor a release away from it");
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    s.pump();
    assert_eq!(sent(&s), [("tada".to_string(), true)]);
    assert!(!picker_open(&s));
    // A press outside closes it, sending nothing.
    s.keys("e");
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), 0, 0);
    assert!(!picker_open(&s));
    assert_eq!(sent(&s).len(), 1);
}

#[test]
fn writes_off_the_picker_is_not_offered() {
    let (mut s, _) = opened(&[("tada", false)]);
    let offered = |s: &Scripted| s.d.app.palette_rows().iter().any(|r| r.label == "React to message\u{2026}");
    s.keys("ctrl+p");
    assert!(offered(&s), "offered while reactions may be sent");
    s.keys("ctrl+p");
    s.b.caps.reactions = false;
    s.d.app.backend = Some(s.b.caps);
    s.keys("ctrl+p");
    assert!(!offered(&s), "not offered when none may be");
    s.keys("ctrl+p");
    s.keys("e");
    assert!(!picker_open(&s));
    assert!(s.d.status_line().contains("Not allowed here"), "{}", s.d.status_line());
}

#[test]
fn frequently_used_row_comes_from_the_store() {
    let (mut s, ws) = opened(&[]);
    let now = s.d.app.now_ts().secs();
    let sloth = EmojiName::parse("sloth").unwrap();
    s.d.app.emoji_use.sent(&ws, &sloth, now);
    s.keys("e");
    let row = row_under(&s, "Frequently used");
    let at = |e: &str| row.find(e).unwrap_or_else(|| panic!("no {e}: {row}"));
    assert!(at(SLOTH) < at("\u{1F440}"), "the one used first, before the defaults: {row}");
    assert!(row.contains(THUMBS), "topped up from the defaults: {row}");
}

#[test]
fn a_custom_list_that_failed_says_so() {
    let (mut s, _) = opened(&[]);
    s.keys("e");
    let lists = frame(&mut s);
    s.b.held.push(lists[0].clone());
    let i = s.b.held.len() - 1;
    s.b.fail(i, slakio_core::backend::FailKind::Api { code: "not_authed".to_string() });
    s.pump();
    assert!(s.d.screen().contains("Custom emoji unavailable"), "{}", s.d.screen());
}

#[test]
fn a_click_sends_the_emoji_pressed_though_the_highlight_moved() {
    let (mut s, _) = opened(&[("tada", false), ("+1", false)]);
    s.keys("e");
    let (x, y) = cell_of(&s, "On this message", TADA);
    settled(&mut s);
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    s.keys("right");
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    s.pump();
    assert_eq!(sent(&s), [("tada".to_string(), true)], "the one clicked, not the one highlighted");
}

#[test]
fn a_click_sends_nothing_when_another_emoji_took_the_place_pressed() {
    let (mut s, target) = opened_at(&[("tada", false), ("+1", false)]);
    s.keys("e");
    let (x, y) = cell_of(&s, "On this message", TADA);
    settled(&mut s);
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    // Both who reacted with it take it back: it goes, and the next one takes its place.
    unreacted(&mut s, &target, "tada", "U0OTHER1");
    unreacted(&mut s, &target, "tada", "U0OTHER2");
    assert_eq!(cell_of(&s, "On this message", THUMBS), (x, y), "{}", s.d.screen());
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    s.pump();
    assert!(sent(&s).is_empty(), "{:?}", sent(&s));
    assert!(picker_open(&s));
}

#[test]
fn enter_or_a_click_sends_nothing_while_the_picker_is_not_drawn() {
    let (mut s, _) = opened(&[("tada", false)]);
    s.keys("e");
    let (x, y) = cell_of(&s, "On this message", TADA);
    let size = s.d.app.size;
    s.d.app.resize(size.width, 8);
    s.keys("enter");
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    s.pump();
    assert!(sent(&s).is_empty(), "{:?}", sent(&s));
    s.keys("esc");
    s.d.app.resize(size.width, size.height);
    assert!(!picker_open(&s), "Esc closes it all the same");
    assert!(sent(&s).is_empty());
}

#[test]
fn format_characters_typed_or_pasted_are_left_out_of_the_search() {
    let (mut s, _) = opened(&[("tada", false)]);
    s.keys("e");
    paste(&mut s, "\u{202E}sl\u{200B}o");
    s.d.type_text("\u{2066}th\u{FEFF}");
    assert_eq!(s.d.app.emoji_pick_query(), Some("sloth"));
}

#[test]
fn frequently_used_keeps_a_name_a_cut_custom_list_may_lack() {
    let (mut s, ws) = opened(&[]);
    let now = s.d.app.now_ts().secs();
    s.d.app.emoji_use.sent(&ws, &EmojiName::parse("ship-it-now").unwrap(), now);
    s.keys("e");
    let lists = frame(&mut s);
    give_list(&mut s, &lists[0], &["party-blob"], true);
    let row = row_under(&s, "Frequently used");
    assert!(row.contains(":ship-it-now:"), "{}", s.d.screen());
}

#[test]
fn enter_sends_the_emoji_highlighted_though_the_list_moved() {
    let (mut s, target) = opened_at(&[("+1", false)]);
    s.keys("e right");
    assert!(s.d.screen().contains("Frequently used"), "{}", s.d.screen());
    // The first of "Frequently used" highlighted; someone adds another reaction, and every
    // emoji after the message's own moves one place on.
    reacted(&mut s, &target, "fire", "U0OTHER1");
    assert!(row_under(&s, "On this message").contains("\u{1F525}"), "{}", s.d.screen());
    s.keys("enter");
    assert_eq!(sent(&s), [("eyes".to_string(), true)], "the one highlighted, not the one now in its place");
}

#[test]
fn enter_sends_nothing_once_the_emoji_highlighted_is_gone() {
    let (mut s, target) = opened_at(&[("tada", false), ("+1", true)]);
    s.keys("e");
    // Both who reacted with it take it back: the user's own +1 takes its place.
    unreacted(&mut s, &target, "tada", "U0OTHER1");
    unreacted(&mut s, &target, "tada", "U0OTHER2");
    s.keys("enter");
    assert!(sent(&s).is_empty(), "never the user's own +1 taken back: {:?}", sent(&s));
    assert!(picker_open(&s));
    // A move shows the highlight again, where it is drawn; Enter sends that one.
    s.keys("right enter");
    assert_eq!(sent(&s), [("+1".to_string(), false)]);
}

#[test]
fn a_held_enter_opens_no_thread_once_the_picker_closed() {
    use slakio_tui::app::PaneKind;
    use std::time::Duration;
    let (mut s, _) = opened(&[("tada", false)]);
    s.keys("e enter");
    assert_eq!(sent(&s).len(), 1);
    // The terminal repeats the held Enter as presses, a little apart, for a while.
    for _ in 0..40 {
        s.d.now += Duration::from_millis(40);
        s.keys("enter");
    }
    assert!(s.d.pane(PaneKind::Thread).is_none(), "no thread opened:\n{}", s.d.screen());
    assert_eq!(sent(&s).len(), 1);
    // Let go, then pressed again: the timeline's Enter.
    s.d.now += Duration::from_secs(1);
    s.keys("enter");
    assert!(s.d.pane(PaneKind::Thread).is_some(), "{}", s.d.screen());
}

#[test]
fn a_large_custom_list_is_built_once_per_change_not_per_event() {
    let (mut s, _) = opened(&[]);
    s.keys("e");
    let lists = frame(&mut s);
    let names: Vec<String> = (0..5_000).map(|i| format!("blob-{i}")).collect();
    give_list(&mut s, &lists[0], &names.iter().map(String::as_str).collect::<Vec<_>>(), false);
    s.d.screen();
    let start = s.d.app.emoji_pick_builds();
    s.d.type_text("b");
    s.d.screen();
    assert_eq!(s.d.app.emoji_pick_builds() - start, 1, "one search for one key typed");
    for x in 0..40 {
        s.d.mouse(MouseEventKind::Moved, x, 3);
    }
    s.keys("right right left");
    s.d.screen();
    assert_eq!(s.d.app.emoji_pick_builds() - start, 1, "none for the pointer moving or the highlight");
    s.d.type_text("l");
    s.d.screen();
    assert_eq!(s.d.app.emoji_pick_builds() - start, 2, "another for the next key");
    assert!(s.d.screen().contains(":blob-0:"), "{}", s.d.screen());
}

/// What a terminal that draws each emoji as wide as slakio counts it (an emoji with a variation
/// selector, a keycap or a flag two cells, as every terminal tried does) shows once `frames`
/// are written in turn, as Ratatui's crossterm backend writes them: a cursor move only where a
/// cell does not follow the one written just before. The cells where it differs from the last
/// frame: (x, y, shown, meant).
fn terminal_differs(frames: &[ratatui::buffer::Buffer]) -> Vec<(u16, u16, String, String)> {
    use slakio_tui::text::width;
    let area = frames[0].area;
    let mut shown = vec![vec![" ".to_string(); usize::from(area.width) + 4]; usize::from(area.height)];
    let mut prev = ratatui::buffer::Buffer::empty(area);
    for next in frames {
        let (mut cursor, mut last): ((u16, u16), Option<(u16, u16)>) = ((0, 0), None);
        for (x, y, cell) in prev.diff(next) {
            if last != Some((x.wrapping_sub(1), y)) {
                cursor = (x, y);
            }
            let w = width(cell.symbol()).max(1) as u16;
            let row = &mut shown[usize::from(cursor.1)];
            row[usize::from(cursor.0)] = cell.symbol().to_string();
            for k in 1..w {
                row[usize::from(cursor.0 + k)] = String::new();
            }
            cursor.0 += w;
            last = Some((x, y));
        }
        prev = next.clone();
    }
    let mut out = Vec::new();
    for y in 0..area.height {
        let mut x = 0;
        while x < area.width {
            let meant = prev[(x, y)].symbol();
            let got = &shown[usize::from(y)][usize::from(x)];
            if got != meant {
                out.push((x, y, got.clone(), meant.to_string()));
            }
            x += (width(meant) as u16).max(1);
        }
    }
    out
}

/// The frame drawn now, as Ratatui hands it to the terminal (with the cells it leaves alone).
fn drawn(s: &Scripted) -> ratatui::buffer::Buffer {
    let (w, h) = (s.d.app.size.width, s.d.app.size.height);
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
    t.draw(|f| slakio_tui::ui::draw(f, &s.d.app, s.d.now)).unwrap().buffer.clone()
}

#[test]
fn emoji_with_a_variation_selector_keep_their_rows_in_place() {
    let (mut s, _) = opened(&[("heart", false), ("flag-kr", false), ("+1", true)]);
    let mut frames = vec![drawn(&s)];
    s.keys("e");
    frames.push(drawn(&s));
    assert!(row_under(&s, "Frequently used").contains("\u{2764}\u{FE0F}"), "{}", s.d.screen());
    for c in ["h", "e", "a"] {
        s.d.type_text(c);
        frames.push(drawn(&s));
    }
    s.keys("ctrl+u");
    s.d.type_text("hash");
    frames.push(drawn(&s));
    assert!(s.d.screen().contains(":hash:"), "{}", s.d.screen());
    let differs = terminal_differs(&frames);
    assert!(differs.is_empty(), "{differs:?}\n{}", s.d.screen());
}

/// Where `text` starts on the screen (its first row with it).
fn text_at(s: &Scripted, text: &str) -> (u16, u16) {
    let screen = s.d.screen();
    let y = screen.lines().position(|l| l.contains(text)).unwrap_or_else(|| panic!("no {text}:\n{screen}"));
    let line = screen.lines().nth(y).unwrap();
    (slakio_tui::text::width(&line[..line.find(text).unwrap()]) as u16, y as u16)
}

/// The screen drawn, then the time a list that moved takes to settle passed.
fn settled(s: &mut Scripted) {
    s.d.screen();
    s.d.now += std::time::Duration::from_millis(500);
}

#[test]
fn a_click_right_after_the_list_scrolled_only_highlights() {
    let (mut s, _) = opened(&[]);
    s.keys("e");
    let lists = frame(&mut s);
    let names: Vec<String> = (0..180).map(|i| format!("sand-{i:03}")).collect();
    give_list(&mut s, &lists[0], &names.iter().map(String::as_str).collect::<Vec<_>>(), false);
    s.d.type_text("sand-1");
    settled(&mut s);
    let (x, y) = text_at(&s, ":sand-104:");
    // The wheel turns, and the click comes with it, before the list is drawn again.
    for _ in 0..20 {
        s.d.mouse(MouseEventKind::ScrollDown, x, y);
    }
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    s.pump();
    assert!(sent(&s).is_empty(), "sent what was never seen there: {:?}", sent(&s));
    assert!(picker_open(&s));
    // Drawn, but just now: still only a highlight.
    s.d.screen();
    s.d.now += std::time::Duration::from_millis(100);
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    s.pump();
    assert!(sent(&s).is_empty(), "{:?}", sent(&s));
    // Once it has stayed put, a click picks what is shown there.
    settled(&mut s);
    let shown = s.d.screen().lines().nth(usize::from(y)).unwrap().to_string();
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    s.pump();
    let got = sent(&s);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(shown.contains(&format!(":{}:", got[0].0)), "{got:?} not in {shown}");
}

#[test]
fn a_scroll_between_press_and_release_sends_nothing() {
    let (mut s, _) = opened(&[]);
    s.keys("e");
    let lists = frame(&mut s);
    let names: Vec<String> = (0..180).map(|i| format!("sand-{i:03}")).collect();
    give_list(&mut s, &lists[0], &names.iter().map(String::as_str).collect::<Vec<_>>(), false);
    s.d.type_text("sand-1");
    settled(&mut s);
    let (x, y) = text_at(&s, ":sand-104:");
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    s.d.mouse(MouseEventKind::ScrollDown, x, y);
    s.d.mouse(MouseEventKind::ScrollUp, x, y);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    s.pump();
    assert!(sent(&s).is_empty(), "{:?}", sent(&s));
}
