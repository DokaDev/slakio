//! A workspace's own emoji: once a frame shows a shortcode the standard emoji do not know, the
//! workspace's list is asked for once; then each emoji that is drawn is asked for as a picture
//! and shown as two placeholder cells in the text and the reaction chips (a line never breaks
//! inside one, and it takes two cells, not its name's); an alias of a standard emoji is that
//! emoji. Pictures off, not here yet, failed, refused (another host, a cycle): `:name:` stays;
//! past a frame's share of pictures, a small box.
//! Only what is shown asks for a picture; scrolled away or `:images off`, its cells are gone.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/scripted.rs"]
mod scripted;

use scripted::Scripted;
use slakio_core::backend::{Command, Envelope, Event, FailKind, Request};
use slakio_core::images::Source;
use slakio_core::model::{Message, Reaction, Ts, WorkspaceId};
use slakio_core::sanitize::Remote;
use slakio_tui::app::Effect;
use slakio_tui::app::model::SignedIn;
use slakio_tui::images::graphics::is_placeholder;
use slakio_tui::images::prepare;

/// The white check mark: what the world's `:yes:` (an alias) draws.
const CHECK: &str = "\u{2705}";

/// Booted, `deploys` open at `w`×`h` with `messages` (text, reactions), oldest first, pictures
/// `on` (as the binary sets them in kitty) or off; its workspace.
fn shown(messages: &[(&str, &[&str])], w: u16, h: u16, on: bool) -> (Scripted, WorkspaceId) {
    let mut s = Scripted::booted(true, None);
    if on {
        s.d.app.images.env = slakio_tui::images::detect::Env { term: "xterm-kitty".into(), ..Default::default() };
        (s.d.app.images.setting, s.d.app.images.tty) = ("auto".into(), true);
        s.d.app.images.resolve();
        assert!(s.d.app.images.on);
    }
    s.d.app.resize(w, h);
    let ws = open(&mut s, messages);
    (s, ws)
}

/// Booted with pictures on, 120×40, `deploys` open with `messages` each giving the emoji
/// addresses `given` makes of the workspace's id; its workspace.
fn shown_giving(
    messages: &[(&str, &[&str])],
    given: impl Fn(&WorkspaceId) -> Vec<(Remote, String)>,
) -> (Scripted, WorkspaceId) {
    let mut s = Scripted::booted(true, None);
    s.d.app.images.env = slakio_tui::images::detect::Env { term: "xterm-kitty".into(), ..Default::default() };
    (s.d.app.images.setting, s.d.app.images.tty) = ("auto".into(), true);
    s.d.app.images.resolve();
    s.d.app.resize(120, 40);
    let ws = open_with(&mut s, messages, given);
    (s, ws)
}

/// `deploys` opened with `messages` (text, reactions), oldest first; its workspace.
fn open(s: &mut Scripted, messages: &[(&str, &[&str])]) -> WorkspaceId {
    open_with(s, messages, |_| Vec::new())
}

/// [`open`], each message giving the emoji addresses `given` makes of the workspace's id.
fn open_with(
    s: &mut Scripted,
    messages: &[(&str, &[&str])],
    given: impl Fn(&WorkspaceId) -> Vec<(Remote, String)>,
) -> WorkspaceId {
    s.d.list_cursor_on("deploys");
    s.keys("enter");
    let mut e = s.b.reply(0);
    let Event::History(page) = &mut e.event else { panic!("a page") };
    let ws = page.target.workspace().clone();
    let author = page.messages[0].user.clone();
    let given = given(&ws);
    page.messages = (messages.iter().enumerate())
        .map(|(k, (text, reactions))| Message {
            ts: Ts(1_767_603_600_000_000 + k as u64 * 3_600_000_000),
            user: author.clone(),
            text: Remote::new(*text),
            thread: None,
            reactions: reactions
                .iter()
                .map(|r| Reaction { name: Remote::new(*r), count: 2, mine: false, users: Vec::new() })
                .collect(),
            edited: false,
            emoji_pictures: given.clone(),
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

/// Draw a frame and ask for what it wanted, as the binary's loop does: the lists and pictures
/// asked for (taken from those the backend holds).
fn frame(s: &mut Scripted) -> Vec<Request> {
    s.d.screen();
    s.d.app.ask_images(s.d.now);
    s.pump();
    let (asked, kept) = s.b.held.drain(..).partition(|r| matches!(r.command, Command::Image { .. } | Command::Emoji));
    s.b.held = kept;
    asked
}

fn lists(asked: &[Request]) -> Vec<&Request> {
    asked.iter().filter(|r| r.command == Command::Emoji).collect()
}

fn pictures(asked: &[Request]) -> Vec<Source> {
    (asked.iter())
        .filter_map(|r| match &r.command {
            Command::Image { source, .. } => Some(source.clone()),
            _ => None,
        })
        .collect()
}

/// Answer list request `r` as the world's backend does.
fn give_list(s: &mut Scripted, r: &Request) {
    s.b.held.push(r.clone());
    let i = s.b.held.len() - 1;
    s.b.answer(i);
    s.pump();
}

/// Answer picture request `r` with an emoji's picture and decode it as the binary does.
fn give_picture(s: &mut Scripted, r: &Request) {
    s.b.push(Envelope { generation: r.id, event: Event::Image { bytes: slakio_world::pictures::png("e", 64, 64) } });
    s.pump();
    for effect in s.d.app.take_effects() {
        if let Effect::Decode(job) = effect {
            let result = prepare(&job, Some((9, 18)));
            s.d.app.images.decoded((job.source, job.request), result);
        }
    }
}

fn emoji(ws: &WorkspaceId, name: &str) -> Source {
    Source::Emoji(slakio_world::emoji::picture(ws.as_str(), name))
}

/// The list given, then each picture asked for given: what the screen shows then.
fn drawn(s: &mut Scripted) {
    let asked = frame(s);
    for r in lists(&asked) {
        give_list(s, r);
    }
    for _ in 0..3 {
        let asked = frame(s);
        for r in asked.iter().filter(|r| matches!(r.command, Command::Image { .. })) {
            give_picture(s, r);
        }
    }
}

/// Each row's placeholder cells: (row, their columns).
fn cells(s: &Scripted) -> Vec<(u16, Vec<u16>)> {
    let buf = s.d.buffer();
    let area = buf.area;
    (0..area.height)
        .map(|y| (y, (0..area.width).filter(|&x| is_placeholder(buf[(x, y)].symbol())).collect::<Vec<_>>()))
        .filter(|(_, xs)| !xs.is_empty())
        .collect()
}

#[test]
fn the_list_is_asked_once_then_the_picture_and_it_is_drawn_in_two_cells() {
    let (mut s, ws) = shown(&[("ship it :party-blob: now :yes:", &[])], 120, 40, true);
    let asked = frame(&mut s);
    assert_eq!(lists(&asked).len(), 1, "the list, once");
    assert_eq!(lists(&asked)[0].workspace.as_ref(), Some(&ws));
    assert!(pictures(&asked).is_empty(), "no picture before the list says where it is");
    assert!(lists(&frame(&mut s)).is_empty(), "not asked again while it comes");
    give_list(&mut s, lists(&asked)[0]);
    let asked = frame(&mut s);
    assert_eq!(pictures(&asked), [emoji(&ws, "party-blob")]);
    // Until it comes: the box standing in for it, two cells like the picture, not its name.
    let waiting = s.d.screen();
    assert!(!waiting.contains(":party-blob:"), "no name while it comes:\n{waiting}");
    assert!(waiting.contains(slakio_tui::ui::timeline::custom::STAND_IN), "its box while it comes:\n{waiting}");
    give_picture(&mut s, &asked[0]);
    assert!(s.d.app.images.take_graphics().starts_with("\x1b_Ga=T,U=1,f=100"), "sent once");
    let screen = s.d.screen();
    assert!(!screen.contains(":party-blob:"), "{screen}");
    assert!(screen.contains(CHECK), "an alias of a standard emoji is that emoji:\n{screen}");
    let rows = cells(&s);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let y = rows[0].0;
    let line = screen.lines().nth(usize::from(y)).unwrap();
    assert!(line.contains("ship it") && line.contains("now"), "{line}");
    assert_eq!(rows[0].1.len(), 2, "two cells");
    assert_eq!(rows[0].1[1], rows[0].1[0] + 1, "side by side");
    // Two cells, not its name's twelve: `now` starts one blank after them.
    let buf = s.d.buffer();
    let after = rows[0].1[1] + 2;
    let next: String = (after..after + 3).map(|x| buf[(x, y)].symbol().to_string()).collect();
    assert_eq!(next, "now");
    assert!(frame(&mut s).is_empty(), "never asked again");
}

#[test]
fn a_reaction_of_the_workspace_s_own_is_its_picture_in_the_chip() {
    let (mut s, ws) = shown(&[("hello", &["party-blob", "yes", "far-away"])], 120, 40, true);
    drawn(&mut s);
    let rows = cells(&s);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].1.len(), 2);
    let screen = s.d.screen();
    let line = screen.lines().nth(usize::from(rows[0].0)).unwrap();
    assert!(line.contains(&format!(" {CHECK} 2 ")), "{line}");
    assert!(line.contains(" :far-away: 2 "), "another host: text\n{line}");
    assert!(!line.contains("party-blob"), "{line}");
    assert!(s.d.app.images.held().0 == 1);
    let _ = ws;
}

#[test]
fn a_line_never_breaks_inside_an_emoji_and_it_takes_two_cells() {
    let words = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu";
    for w in 64..=100u16 {
        let text = format!("{words} :party-blob: {words} :ship-it:. {words}");
        let (mut s, _) = shown(&[(text.as_str(), &[])], w, 40, true);
        drawn(&mut s);
        let rows = cells(&s);
        assert_eq!(rows.iter().map(|(_, xs)| xs.len()).sum::<usize>(), 4, "{w}: {rows:?}");
        for (y, xs) in &rows {
            assert_eq!(xs.len(), 2, "{w}: row {y} holds one emoji whole: {rows:?}");
            assert_eq!(xs[1], xs[0] + 1, "{w}: {rows:?}");
        }
        let screen = s.d.screen();
        let shown_words: Vec<&str> = screen.split_whitespace().filter(|t| words.contains(*t)).collect();
        assert!(shown_words.len() >= 36, "{w}: no word lost:\n{screen}");
        assert!(!screen.lines().any(|l| l.trim_start().starts_with('.')), "{w}: the period stays:\n{screen}");
    } // Written against a word too long for a line, it still moves whole.
    for n in 20..=70 {
        let text = format!("{}:party-blob:{}", "x".repeat(n), "y".repeat(n));
        let (mut s, _) = shown(&[(text.as_str(), &[])], 80, 40, true);
        drawn(&mut s);
        let rows = cells(&s);
        assert_eq!(rows.len(), 1, "{n}: {rows:?}");
        assert_eq!(rows[0].1.len(), 2, "{n}: {rows:?}");
    }
}

#[test]
fn pictures_off_the_name_stays_and_no_picture_is_asked() {
    let (mut s, _) = shown(&[("ship it :party-blob: :yes:", &["party-blob"])], 120, 40, false);
    let asked = frame(&mut s);
    assert_eq!(lists(&asked).len(), 1, "the list still: an alias of a standard emoji draws it");
    give_list(&mut s, lists(&asked)[0]);
    assert!(frame(&mut s).is_empty(), "no picture with pictures off");
    let screen = s.d.screen();
    assert!(screen.contains(":party-blob:") && screen.contains(" :party-blob: 2 "), "{screen}");
    assert!(screen.contains(CHECK), "{screen}");
    assert!(cells(&s).is_empty());
    assert_eq!(s.d.app.images.take_graphics(), "");
}

#[test]
fn an_emoji_refused_or_failed_stays_text_and_nothing_is_said() {
    let (mut s, ws) = shown(&[(":far-away: :plain: :loop-a: :party-blob:", &[])], 120, 40, true);
    let status = s.d.status_line();
    let asked = frame(&mut s);
    give_list(&mut s, lists(&asked)[0]);
    let asked = frame(&mut s);
    assert_eq!(pictures(&asked), [emoji(&ws, "party-blob")], "another host, http, a cycle: never asked");
    s.b.push(Envelope::failed(asked[0].id, FailKind::Api { code: "file_not_available".into() }, "gone"));
    s.pump();
    let screen = s.d.screen();
    for name in [":far-away:", ":plain:", ":loop-a:", ":party-blob:"] {
        assert!(screen.contains(name), "{name}\n{screen}");
    }
    assert!(cells(&s).is_empty());
    assert_eq!(s.d.status_line(), status, "never in the status line");
    assert!(frame(&mut s).is_empty(), "a picture gone is not asked again");
}

#[test]
fn a_list_that_failed_leaves_text_unsaid_and_is_asked_again_after_its_wait() {
    let (mut s, _) = shown(&[("ship :party-blob:", &[])], 120, 40, true);
    let status = s.d.status_line();
    let asked = frame(&mut s);
    s.b.held.push(lists(&asked)[0].clone());
    s.b.fail(s.b.held.len() - 1, FailKind::Network);
    s.pump();
    assert_eq!(s.d.status_line(), status, "never in the status line");
    assert!(s.d.screen().contains(":party-blob:"));
    assert!(frame(&mut s).is_empty(), "not again before its wait");
    s.d.now += slakio_tui::images::RETRY_AFTER * 2;
    let asked = frame(&mut s);
    assert_eq!(lists(&asked).len(), 1, "asked again once its wait is over");
    s.b.push(Envelope::failed(lists(&asked)[0].id, FailKind::Api { code: "missing_scope".into() }, "no"));
    s.pump();
    s.d.now += slakio_tui::images::RETRY_AFTER * 2;
    assert!(frame(&mut s).is_empty(), "refused: never again this run");
}

#[test]
fn text_without_the_workspace_s_own_emoji_asks_for_nothing() {
    let (mut s, _) = shown(&[("at 10:30:00 :+1: :eyes: :thinking_face: plain", &["+1", "tada"])], 120, 40, true);
    assert!(frame(&mut s).is_empty());
}

#[test]
fn scrolled_away_or_images_off_the_cells_go_and_only_what_is_shown_is_asked() {
    let mut texts: Vec<String> = vec!["yankee :ship-it: up here".to_string()];
    texts.extend((0..30).map(|k| format!("filler {k}")));
    texts.push("zulu :party-blob: here".to_string());
    let messages: Vec<(&str, &[&str])> = texts.iter().map(|t| (t.as_str(), &[][..])).collect();
    let (mut s, ws) = shown(&messages, 100, 20, true);
    drawn(&mut s);
    assert!(!s.d.screen().contains("yankee"), "the oldest is off screen");
    assert_eq!(s.d.app.images.held().0, 1, "only the one shown was asked and held");
    assert_eq!(cells(&s).len(), 1);
    // Scrolled to the top: its cells go, the one now shown is asked.
    s.keys("g g");
    let screen = s.d.screen();
    assert!(screen.contains("yankee") && !screen.contains("zulu"), "{screen}");
    assert!(cells(&s).is_empty(), "nothing of it left");
    let asked = frame(&mut s);
    assert_eq!(pictures(&asked), [emoji(&ws, "ship-it")]);
    give_picture(&mut s, &asked[0]);
    assert_eq!(cells(&s).len(), 1);
    // `:images off`: every picture leaves at once, the names are text again.
    s.d.app.images.take_graphics();
    s.d.app.images.choose("off");
    let sent = s.d.app.images.take_graphics();
    assert!(sent.contains("a=d,d=I") && sent.ends_with("\x1b_Ga=d,d=A,q=2\x1b\\"), "{sent:?}");
    assert!(cells(&s).is_empty());
    assert!(s.d.screen().contains(":ship-it:"));
    assert!(pictures(&frame(&mut s)).is_empty());
}

#[test]
fn more_emoji_than_the_terminal_holds_ask_a_frame_s_share_once_each_and_the_rest_stay_text() {
    use slakio_core::images::emoji::Custom;
    use slakio_tui::images::EMOJI_PER_FRAME;
    let walls: Vec<String> = (0..200).map(|k| format!("wall-{k}")).collect();
    let chips: Vec<String> = (0..=EMOJI_PER_FRAME).map(|k| format!("chip-{k}")).collect();
    let wall_text = walls.iter().map(|n| format!(":{n}:")).collect::<Vec<_>>().join(" ");
    let chip_names: Vec<&str> = chips.iter().map(String::as_str).collect();
    let last_chip = format!("chip-{EMOJI_PER_FRAME}");
    for (text, last) in [(wall_text.as_str(), "wall-199"), ("hello", last_chip.as_str())] {
        let (mut s, ws) = shown(&[(text, &chip_names)], 200, 50, true);
        let asked = frame(&mut s);
        let list = lists(&asked)[0].clone();
        let emoji = (walls.iter().chain(&chips))
            .map(|n| (n.clone(), Custom::Picture(slakio_world::emoji::picture(ws.as_str(), n))))
            .collect();
        s.b.push(Envelope { generation: list.id, event: Event::Emoji { emoji, truncated: false } });
        s.pump();
        let mut all: Vec<Source> = Vec::new();
        for _ in 0..20 {
            for r in frame(&mut s) {
                all.extend(pictures(std::slice::from_ref(&r)));
                give_picture(&mut s, &r);
            }
        }
        let distinct: std::collections::HashSet<&Source> = all.iter().collect();
        assert_eq!(distinct.len(), all.len(), "{last}: an emoji on screen was asked for again");
        let share = s.d.app.images.emoji_share();
        assert_eq!(share, EMOJI_PER_FRAME, "{last}: no other picture shrinks the share");
        assert_eq!(all.len(), share, "{last}: a frame's share, no more");
        assert!(frame(&mut s).is_empty(), "{last}: settled");
        assert_eq!(cells(&s).iter().map(|(_, xs)| xs.len()).sum::<usize>(), 2 * share, "{last}");
        let screen = s.d.screen();
        assert!(!screen.contains(&format!(":{last}:")), "{last}: past the share, no name:\n{screen}");
        assert!(screen.contains('\u{25AB}'), "{last}: past the share, a box:\n{screen}");
    }
}

#[test]
fn emoji_of_a_message_only_measured_off_screen_leave_the_share_to_those_shown() {
    use slakio_core::images::emoji::Custom;
    // The oldest shows ten emoji; the newest, a wall of a share's worth and more, one a line.
    let tops: Vec<String> = (0..10).map(|k| format!("top-{k}")).collect();
    let walls: Vec<String> = (0..40).map(|k| format!("wall-{k}")).collect();
    let top = format!("oldest {}", tops.iter().map(|n| format!(":{n}:")).collect::<Vec<_>>().join(" "));
    let wall = walls.iter().map(|n| format!(":{n}:")).collect::<Vec<_>>().join("\n");
    let mut texts = vec![top];
    texts.extend((0..3).map(|k| format!("filler {k}")));
    texts.push(wall);
    let messages: Vec<(&str, &[&str])> = texts.iter().map(|t| (t.as_str(), &[][..])).collect();
    let (mut s, ws) = shown(&messages, 100, 20, true);
    let list = lists(&frame(&mut s))[0].clone();
    let named = (tops.iter().chain(&walls))
        .map(|n| (n.clone(), Custom::Picture(slakio_world::emoji::picture(ws.as_str(), n))))
        .collect();
    s.b.push(Envelope { generation: list.id, event: Event::Emoji { emoji: named, truncated: false } });
    s.pump();
    let bottom = frame(&mut s);
    assert!(!pictures(&bottom).is_empty(), "the wall's pictures, shown at the bottom");
    for r in &bottom {
        give_picture(&mut s, r);
    }
    // Up from the wall: it is measured first (does the view still fit?), then left off screen.
    s.keys("k k");
    let up = frame(&mut s);
    let asked = pictures(&up);
    let screen = s.d.screen();
    assert!(screen.contains("oldest") && !screen.contains(":wall-"), "{screen}");
    let want: Vec<Source> = tops.iter().map(|n| emoji(&ws, n)).collect();
    // Every one it shows is asked for, first; the rest of the twelve places go to the wall's
    // own next two not drawn yet, whose header is still on screen (a message counts as shown once any of it
    // is).
    let walls: Vec<Source> = walls.iter().map(|n| emoji(&ws, n)).collect();
    assert_eq!(asked.len(), slakio_tui::images::CDN_IN_FLIGHT_MAX, "{asked:?}");
    assert_eq!(asked[..want.len()], want[..], "the first frame up there asks for those it shows");
    let drawn_before = pictures(&bottom);
    let next: Vec<Source> = walls.iter().filter(|w| !drawn_before.contains(w)).take(2).cloned().collect();
    assert_eq!(asked[want.len()..], next[..], "then the wall's next two, in the order it draws them");
    assert!(screen.contains("13:00"), "the wall's header is on screen:\n{screen}");
    // Those answered, and the pane made shorter until none of the wall is on screen: it is only
    // measured now, and asks for nothing though every place is free.
    for r in &up {
        give_picture(&mut s, r);
    }
    // Each height a frame of its own, as the binary draws and asks: what a frame still shows of
    // the wall (its header, or only the blank row above it: a message counts as shown once any
    // of it is) is asked and answered. The wall is out of view once the row under the last
    // filler is the composer's border.
    let wall_out = |screen: &str| {
        let lines: Vec<&str> = screen.lines().collect();
        let last = lines.iter().position(|l| l.contains("filler 2"));
        last.is_some_and(|i| lines.get(i + 1).is_some_and(|next| next.contains("Message #deploys")))
    };
    for h in (10..20).rev() {
        s.d.app.resize(100, h);
        if wall_out(&s.d.screen()) {
            break;
        }
        for r in frame(&mut s) {
            give_picture(&mut s, &r);
        }
    }
    let screen = s.d.screen();
    assert!(!screen.contains("13:00") && screen.contains("oldest"), "{screen}");
    assert!(wall_out(&screen), "the wall's top row is out of view:\n{screen}");
    assert_eq!(pictures(&frame(&mut s)), Vec::<Source>::new(), "a message only measured asks nothing:\n{screen}");
}

/// Signed in again to `ws` as someone else, then booted and `deploys` opened again with
/// `messages`.
fn signed_in_as_someone_else(s: &mut Scripted, ws: &WorkspaceId, messages: &[(&str, &[&str])]) {
    let other =
        SignedIn { id: ws.clone(), name: "A".into(), read_only: true, host: String::new(), user: "UOTHER".into() };
    s.d.app.signed_in_again(&[other], &["A".to_string()], s.d.now);
    s.pump();
    let boot = s.b.held.iter().position(|r| r.command == Command::Boot).expect("booted again");
    s.b.answer(boot);
    s.pump();
    open(s, messages);
}

/// As [`shown`] at 120×40, pictures on, but signed in to `deploys`'s workspace as the binary
/// does (so it can be signed in to again).
fn shown_signed_in(messages: &[(&str, &[&str])]) -> (Scripted, WorkspaceId) {
    use slakio_core::backend::Backend;
    let world = slakio_world::World::demo();
    let snapshot = world.snapshot();
    let deploys = snapshot.conversations.iter().find(|c| c.name == "deploys").expect("deploys");
    let w = snapshot.workspaces.iter().find(|w| w.id == deploys.workspace).expect("its workspace");
    let mut s = Scripted::connected(true);
    let mut app = slakio_tui::app::App::new(slakio_core::i18n::Lang::En, slakio_tui::theme::Theme::terminal());
    app.resize(120, 40);
    let me = SignedIn {
        id: w.id.clone(),
        name: "A".into(),
        read_only: true,
        host: String::new(),
        user: w.me.as_str().into(),
    };
    app.connect_workspaces(s.b.capabilities(), &[me]);
    s.d.app = app;
    s.pump();
    let boot = s.b.held.iter().position(|r| r.command == Command::Boot).expect("booted");
    s.b.answer(boot);
    s.pump();
    s.d.app.images.env = slakio_tui::images::detect::Env { term: "xterm-kitty".into(), ..Default::default() };
    (s.d.app.images.setting, s.d.app.images.tty) = ("auto".into(), true);
    s.d.app.images.resolve();
    let ws = open(&mut s, messages);
    (s, ws)
}

#[test]
fn signed_in_again_as_someone_else_a_refused_list_is_asked_again_once() {
    let text: &[(&str, &[&str])] = &[("ship :party-blob:", &[])];
    let (mut s, ws) = shown_signed_in(text);
    let asked = frame(&mut s);
    s.b.push(Envelope::failed(lists(&asked)[0].id, FailKind::Auth, "invalid_auth"));
    s.pump();
    assert!(frame(&mut s).is_empty(), "refused: never again for this sign-in");
    signed_in_as_someone_else(&mut s, &ws, text);
    let asked = frame(&mut s);
    assert_eq!(lists(&asked).len(), 1, "the new user's list, once");
    assert!(lists(&frame(&mut s)).is_empty());
    // Signed in as yet another user while that list is on its way: its late refusal is the
    // sign-in before's, and the list is asked again.
    let late = lists(&asked)[0].id;
    let third =
        SignedIn { id: ws.clone(), name: "A".into(), read_only: true, host: String::new(), user: "UTHIRD".into() };
    s.d.app.signed_in_again(&[third], &["A".to_string()], s.d.now);
    s.pump();
    let boot = s.b.held.iter().position(|r| r.command == Command::Boot).expect("booted again");
    s.b.answer(boot);
    s.pump();
    open(&mut s, text);
    s.b.push(Envelope::failed(late, FailKind::Auth, "invalid_auth"));
    s.pump();
    assert_eq!(lists(&frame(&mut s)).len(), 1, "not barred by the old sign-in's answer");
}

#[test]
fn signed_in_again_as_someone_else_the_list_and_its_pictures_go_and_are_read_again() {
    let text: &[(&str, &[&str])] = &[("ship :party-blob:", &[])];
    let (mut s, ws) = shown_signed_in(text);
    drawn(&mut s);
    assert_eq!(s.d.app.images.held().0, 1, "the picture is held");
    s.d.app.images.take_graphics();
    signed_in_as_someone_else(&mut s, &ws, text);
    assert_eq!(s.d.app.images.held(), (0, 0), "the user before's emoji picture left");
    assert!(s.d.app.images.take_graphics().contains("a=d"), "deleted from the terminal");
    let asked = frame(&mut s);
    assert_eq!(lists(&asked).len(), 1, "the list is read again");
    assert!(pictures(&asked).is_empty(), "no picture before the new list says where it is");
    give_list(&mut s, lists(&asked)[0]);
    assert_eq!(pictures(&frame(&mut s)), [emoji(&ws, "party-blob")], "its picture is asked again");
}

#[test]
fn signed_in_again_as_the_same_user_the_pictures_stay() {
    let text: &[(&str, &[&str])] = &[("ship :party-blob:", &[])];
    let (mut s, ws) = shown_signed_in(text);
    drawn(&mut s);
    let me = s.d.app.model.me(&ws).expect("booted").as_str().to_string();
    let same = SignedIn { id: ws.clone(), name: "A".into(), read_only: true, host: String::new(), user: me };
    s.d.app.signed_in_again(&[same], &["A".to_string()], s.d.now);
    s.pump();
    assert_eq!(s.d.app.images.held().0, 1, "kept for the same user");
}

#[test]
fn a_skin_tone_or_a_joining_mark_right_after_a_picture_is_left_out() {
    for text in ["ship :party-blob::skin-tone-3: now", "ship :party-blob:\u{301} now", "ship :party-blob:\u{fe0f} now"]
    {
        let (mut s, _) = shown(&[(text, &["party-blob::skin-tone-2"])], 120, 40, true);
        drawn(&mut s);
        let screen = s.d.screen();
        assert!(!screen.contains("skin-tone"), "{text:?}:\n{screen}");
        let rows = cells(&s);
        assert_eq!(rows.len(), 2, "{text:?}: the text's picture and the chip's: {rows:?}");
        assert!(rows.iter().all(|(_, xs)| xs.len() == 2), "{text:?}: two whole cells each: {rows:?}");
        // Nothing joins a picture's cell: a mark there is read as part of the picture's id.
        let buf = s.d.buffer();
        for (y, xs) in &rows {
            for &x in xs {
                let cell = buf[(x, *y)].symbol();
                assert!(!cell.contains(['\u{301}', '\u{fe0f}']), "{text:?}: a mark joined the cell at {x},{y}");
            }
        }
        let line = screen.lines().nth(usize::from(rows[0].0)).unwrap();
        assert!(line.contains("ship") && line.contains("now"), "{text:?}: {line}");
    }
}

/// Korean names of a workspace's own emoji (synthetic): a clap, a mixed one.
const CLAP: &str = "\u{C9DD}\u{C9DD}-\u{BCD1}\u{C544}\u{B9AC}";
const MIXED: &str = "\u{C9F1}\u{AD6C}_wow-2";

#[test]
fn a_korean_name_asks_for_the_list_and_is_drawn_in_the_text_and_the_chip() {
    use slakio_core::images::emoji::Custom;
    let text = format!("great :{CLAP}: work");
    let (mut s, ws) = shown(&[(text.as_str(), &[MIXED])], 120, 40, true);
    let asked = frame(&mut s);
    assert_eq!(lists(&asked).len(), 1, "a frame showing only Korean names wants the list");
    let named = [(CLAP, "clap"), (MIXED, "mixed")]
        .map(|(n, p)| (n.to_string(), Custom::Picture(slakio_world::emoji::picture(ws.as_str(), p))));
    s.b.push(Envelope {
        generation: lists(&asked)[0].id,
        event: Event::Emoji { emoji: named.to_vec(), truncated: false },
    });
    s.pump();
    for _ in 0..3 {
        for r in frame(&mut s) {
            give_picture(&mut s, &r);
        }
    }
    let screen = s.d.screen();
    assert!(!screen.contains(CLAP) && !screen.contains(MIXED), "{screen}");
    let rows = cells(&s);
    assert_eq!(rows.len(), 2, "one in the text, one in the chip: {rows:?}");
    assert!(rows.iter().all(|(_, xs)| xs.len() == 2), "{rows:?}");
    let buf = s.d.buffer();
    let (y, xs) = &rows[0];
    let next: String = (xs[1] + 2..xs[1] + 6).map(|x| buf[(x, *y)].symbol().to_string()).collect();
    assert_eq!(next, "work", "two cells, not the name's");
}

/// A guard, not a regression test: it passes with the names as text before and after they were
/// read, and pins that a name of double-width letters is measured by its cells when it wraps.
#[test]
fn a_korean_name_left_as_text_wraps_by_its_double_width_cells() {
    let text = format!("{} :{CLAP}: :{MIXED}: {}", "word ".repeat(8), "tail ".repeat(8));
    for w in 70..=110u16 {
        let (s, _) = shown(&[(text.as_str(), &[CLAP])], w, 60, false);
        let screen = s.d.screen();
        assert!(screen.contains(&format!(":{CLAP}:")), "{w}: text with pictures off\n{screen}");
        assert!(screen.contains(&format!(" :{CLAP}: 2 ")), "{w}: the chip\n{screen}");
        // Measured as one cell a byte or a character, the line would run past the pane and lose
        // what the edge cuts: every word stays, the names whole.
        let words: Vec<&str> = screen.split_whitespace().collect();
        assert_eq!(words.iter().filter(|t| **t == "word").count(), 8, "{w}:\n{screen}");
        assert_eq!(words.iter().filter(|t| **t == "tail").count(), 8, "{w}:\n{screen}");
        assert!(words.contains(&format!(":{MIXED}:").as_str()), "{w}:\n{screen}");
    }
}

#[test]
fn a_skin_tone_right_after_a_korean_name_is_left_out_in_the_text_and_the_chip() {
    use slakio_core::images::emoji::Custom;
    let text = format!("great :{CLAP}::skin-tone-3: work");
    let chip = format!("{CLAP}::skin-tone-2");
    let (mut s, ws) = shown(&[(text.as_str(), &[chip.as_str()])], 120, 40, true);
    let asked = frame(&mut s);
    let named = vec![(CLAP.to_string(), Custom::Picture(slakio_world::emoji::picture(ws.as_str(), "clap")))];
    s.b.push(Envelope { generation: lists(&asked)[0].id, event: Event::Emoji { emoji: named, truncated: false } });
    s.pump();
    for _ in 0..3 {
        for r in frame(&mut s) {
            give_picture(&mut s, &r);
        }
    }
    let screen = s.d.screen();
    assert!(!screen.contains("skin-tone") && !screen.contains(CLAP), "{screen}");
    let rows = cells(&s);
    assert_eq!(rows.len(), 2, "the text's picture and the chip's: {rows:?}");
    assert!(rows.iter().all(|(_, xs)| xs.len() == 2), "{rows:?}");
}

/// A synthetic Korean name ("gamsahaeyong") as it is typed (syllables, NFC) and as a Mac writes
/// it (conjoining jamo, NFD).
const THANKS_NFC: &str = "\u{AC10}\u{C0AC}\u{D574}\u{C6A9}";
const THANKS_NFD: &str = "\u{1100}\u{1161}\u{11B7}\u{1109}\u{1161}\u{1112}\u{1162}\u{110B}\u{116D}\u{11BC}";

#[test]
fn an_nfd_korean_reaction_and_text_draw_the_nfc_list_picture() {
    use slakio_core::images::emoji::Custom;
    let text = format!("great :{THANKS_NFD}: work");
    let (mut s, ws) = shown(&[(text.as_str(), &[THANKS_NFD])], 120, 40, true);
    let asked = frame(&mut s);
    assert_eq!(lists(&asked).len(), 1, "a frame showing only a name in jamo wants the list");
    let named = vec![(THANKS_NFC.to_string(), Custom::Picture(slakio_world::emoji::picture(ws.as_str(), "thanks")))];
    s.b.push(Envelope { generation: lists(&asked)[0].id, event: Event::Emoji { emoji: named, truncated: false } });
    s.pump();
    for _ in 0..3 {
        for r in frame(&mut s) {
            give_picture(&mut s, &r);
        }
    }
    let screen = s.d.screen();
    assert!(!screen.contains(THANKS_NFD) && !screen.contains(THANKS_NFC), "{screen}");
    let rows = cells(&s);
    assert_eq!(rows.len(), 2, "one in the text, one in the chip: {rows:?}");
    assert!(rows.iter().all(|(_, xs)| xs.len() == 2), "{rows:?}");
    let buf = s.d.buffer();
    let (y, xs) = &rows[0];
    let next: String = (xs[1] + 2..xs[1] + 6).map(|x| buf[(x, *y)].symbol().to_string()).collect();
    assert_eq!(next, "work", "the text past the name's jamo goes on after the picture");
}

#[test]
fn prose_with_colons_stays_as_it_is_and_digits_only_ask_nothing() {
    // Korean prose (synthetic): "time: 3 o'clock: check", with and without spaces.
    let spaced = "\u{C2DC}\u{AC04}: 3\u{C2DC}: \u{D655}\u{C778}";
    let tight = "\u{C2DC}\u{AC04}:3\u{C2DC}:\u{D655}\u{C778}";
    for (text, asks) in
        [(spaced, false), (tight, true), ("see https://x.y:8080/a:b now", false), ("at 10:30:00 sharp", false)]
    {
        let (mut s, _) = shown(&[(text, &[])], 120, 40, true);
        let asked = frame(&mut s);
        assert_eq!(lists(&asked).len(), usize::from(asks), "{text:?}");
        for r in lists(&asked) {
            give_list(&mut s, r);
        }
        let _ = frame(&mut s);
        let screen = s.d.screen();
        assert!(screen.contains(text), "{text:?} unchanged:\n{screen}");
        assert!(cells(&s).is_empty(), "{text:?}: no picture");
    }
}

#[test]
fn an_alias_of_a_standard_emoji_takes_the_skin_tone_after_it() {
    use slakio_core::images::emoji::Custom;
    let (mut s, _) = shown(&[("ok :yes2::skin-tone-3: done", &["yes2::skin-tone-2"])], 120, 40, true);
    let asked = frame(&mut s);
    let list = vec![("yes2".to_string(), Custom::Standard("+1".into()))];
    s.b.push(Envelope { generation: lists(&asked)[0].id, event: Event::Emoji { emoji: list, truncated: false } });
    s.pump();
    let screen = s.d.screen();
    assert!(!screen.contains("skin-tone") && !screen.contains("yes2"), "{screen}");
    // The toned thumbs up (medium-light skin tone) in the text, the light one in the chip.
    assert!(screen.contains("\u{1F44D}\u{1F3FC}"), "{screen}");
    assert!(screen.contains("\u{1F44D}\u{1F3FB}"), "{screen}");
}

/// The decode jobs the app handed over or still holds.
fn jobs(s: &mut Scripted) -> Vec<slakio_tui::images::Job> {
    let mut jobs: Vec<_> = s.d.app.images.take_lookups();
    for effect in s.d.app.take_effects() {
        if let Effect::Decode(job) = effect {
            jobs.push(job);
        }
    }
    jobs
}

#[test]
fn signed_in_again_as_someone_else_the_pictures_kept_on_disk_go() {
    use slakio_core::picture_cache::PictureCache;
    let text: &[(&str, &[&str])] = &[("ship :party-blob:", &[])];
    let (mut s, ws) = shown_signed_in(text);
    let dir = std::env::temp_dir().join(format!("slakio-emoji-flows-kept-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cache = PictureCache::new(dir.clone());
    cache.open().unwrap();
    let png = slakio_world::pictures::png("e", 64, 64);
    let _ = cache.store(&emoji(&ws, "party-blob"), "emoji@9x18", &png);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    s.d.app.images.cache = Some(cache.clone());
    // The same user again: nothing kept goes.
    let me = s.d.app.model.me(&ws).expect("booted").as_str().to_string();
    let same = SignedIn { id: ws.clone(), name: "A".into(), read_only: true, host: String::new(), user: me };
    s.d.app.signed_in_again(&[same], &["A".to_string()], s.d.now);
    assert!(jobs(&mut s).iter().all(|j| !j.empty));
    s.pump();
    let boot = s.b.held.iter().position(|r| r.command == Command::Boot).expect("booted again");
    s.b.answer(boot);
    s.pump();
    open(&mut s, text);
    // Someone else: a job that empties the folder, run off the loop's thread as any.
    signed_in_as_someone_else(&mut s, &ws, text);
    let empty: Vec<_> = jobs(&mut s).into_iter().filter(|j| j.empty).collect();
    assert_eq!(empty.len(), 1, "{empty:?}");
    let diag = s.d.app.images.diag().clone();
    let result = slakio_tui::images::cached::run(&empty[0], Some((9, 18)), Some(&cache), &diag);
    assert!(result.is_err(), "it shows nothing");
    s.d.app.images.decoded((empty[0].source.clone(), empty[0].request), result);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "the user before's pictures left the disk");
    assert!(dir.is_dir(), "the folder stays for the new user's");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A guard of the loop past the room (160 pictures, a frame's share of emoji): 200 distinct emoji
/// on one screen, each first ask refused by the budget, a frame every two seconds (past the
/// first wait of a photo or an emoji): each is asked twice at most, only a frame's share of them
/// ever, and it settles.
#[test]
fn two_hundred_emoji_with_two_second_retries_ask_each_at_most_twice() {
    use slakio_core::images::emoji::Custom;
    use slakio_tui::images::EMOJI_PER_FRAME;
    let walls: Vec<String> = (0..200).map(|k| format!("many-{k}")).collect();
    let text = walls.iter().map(|n| format!(":{n}:")).collect::<Vec<_>>().join(" ");
    let (mut s, ws) = shown(&[(text.as_str(), &[])], 200, 50, true);
    let list = lists(&frame(&mut s))[0].clone();
    let emoji =
        walls.iter().map(|n| (n.clone(), Custom::Picture(slakio_world::emoji::picture(ws.as_str(), n)))).collect();
    s.b.push(Envelope { generation: list.id, event: Event::Emoji { emoji, truncated: false } });
    s.pump();
    let mut all: Vec<Source> = Vec::new();
    for _ in 0..30 {
        s.d.now += std::time::Duration::from_secs(2);
        s.d.app.images.woke(s.d.now);
        for r in frame(&mut s) {
            let source = pictures(std::slice::from_ref(&r)).pop().expect("a picture");
            let first = !all.contains(&source);
            all.push(source);
            if first {
                s.b.push(Envelope::failed(r.id, FailKind::CapReached, "the picture hosts' budget is reached"));
                s.pump();
            } else {
                give_picture(&mut s, &r);
            }
        }
    }
    let mut times: std::collections::HashMap<&Source, usize> = std::collections::HashMap::new();
    for a in &all {
        *times.entry(a).or_default() += 1;
    }
    let share = s.d.app.images.emoji_share();
    assert_eq!(share, EMOJI_PER_FRAME, "no other picture shrinks the share");
    assert_eq!(times.len(), share, "a frame's share of them, no more");
    assert!(times.values().all(|n| *n == 2), "each asked twice: refused, then again: {times:?}");
    assert_eq!(all.len(), 2 * share);
    assert!(frame(&mut s).is_empty(), "settled");
    assert_eq!(cells(&s).iter().map(|(_, xs)| xs.len()).sum::<usize>(), 2 * share, "a frame's share drawn");
}

/// Another workspace's emoji (synthetic): a Korean "thanks" and a wave, of team `TPARTNER`.
fn partner(name: &str) -> String {
    slakio_world::emoji::picture("TPARTNER", name)
}

#[test]
fn a_shared_channel_reaction_of_another_workspace_draws_its_picture() {
    use slakio_core::images::emoji::Custom;
    let given = |_: &WorkspaceId| {
        vec![(Remote::new(THANKS_NFC), partner("thanks")), (Remote::new("partner-wave"), partner("partner-wave"))]
    };
    let (mut s, ws) = shown_giving(&[("hi :partner-wave: all", &[THANKS_NFC])], given);
    let asked = frame(&mut s);
    assert!(pictures(&asked).is_empty(), "no picture before the list says the names are none of ours");
    // Our list lacks both names.
    let named =
        vec![("party-blob".to_string(), Custom::Picture(slakio_world::emoji::picture(ws.as_str(), "party-blob")))];
    s.b.push(Envelope { generation: lists(&asked)[0].id, event: Event::Emoji { emoji: named, truncated: false } });
    s.pump();
    let mut sources = Vec::new();
    for _ in 0..3 {
        for r in frame(&mut s) {
            sources.extend(pictures(std::slice::from_ref(&r)));
            give_picture(&mut s, &r);
        }
    }
    let want = [Source::Emoji(partner("partner-wave")), Source::Emoji(partner("thanks"))];
    for w in &want {
        assert_eq!(sources.iter().filter(|s| *s == w).count(), 1, "{w:?} asked once: {sources:?}");
    }
    let screen = s.d.screen();
    assert!(!screen.contains("partner-wave") && !screen.contains(THANKS_NFC), "{screen}");
    let rows = cells(&s);
    assert_eq!(rows.len(), 2, "one in the text, one in the chip: {rows:?}");
}

/// A guard: where the workspace's own list names the emoji, its picture is drawn, never the one
/// the message gives an address for.
#[test]
fn our_own_list_wins_over_a_message_address_for_the_same_name() {
    use slakio_core::images::emoji::Custom;
    let given = |_: &WorkspaceId| vec![(Remote::new("party-blob"), partner("party-blob"))];
    let (mut s, ws) = shown_giving(&[("ship :party-blob: now", &["party-blob"])], given);
    let asked = frame(&mut s);
    let ours = slakio_world::emoji::picture(ws.as_str(), "party-blob");
    let named = vec![("party-blob".to_string(), Custom::Picture(ours.clone()))];
    s.b.push(Envelope { generation: lists(&asked)[0].id, event: Event::Emoji { emoji: named, truncated: false } });
    s.pump();
    let mut sources = Vec::new();
    for _ in 0..3 {
        for r in frame(&mut s) {
            sources.extend(pictures(std::slice::from_ref(&r)));
            give_picture(&mut s, &r);
        }
    }
    assert_eq!(sources, [Source::Emoji(ours)], "only ours");
    assert_eq!(cells(&s).len(), 2);
}

/// Our list cut at its cap may lack one of our own names: a message's address for a name it
/// lacks is never drawn then, the name stays `:name:`.
#[test]
fn a_list_cut_at_its_cap_never_draws_a_message_address() {
    use slakio_core::images::emoji::Custom;
    let given = |_: &WorkspaceId| vec![(Remote::new("partner-wave"), partner("partner-wave"))];
    let (mut s, ws) = shown_giving(&[("hi :partner-wave: all", &[])], given);
    let asked = frame(&mut s);
    let named =
        vec![("party-blob".to_string(), Custom::Picture(slakio_world::emoji::picture(ws.as_str(), "party-blob")))];
    s.b.push(Envelope { generation: lists(&asked)[0].id, event: Event::Emoji { emoji: named, truncated: true } });
    s.pump();
    let mut sources = Vec::new();
    for _ in 0..3 {
        for r in frame(&mut s) {
            sources.extend(pictures(std::slice::from_ref(&r)));
            give_picture(&mut s, &r);
        }
    }
    assert!(sources.is_empty(), "the partner's picture is never asked: {sources:?}");
    let screen = s.d.screen();
    assert!(screen.contains(":partner-wave:"), "{screen}");
    assert!(cells(&s).is_empty(), "nothing drawn as a picture");
}

/// A custom emoji in a reaction chip is drawn on the chip's colour, its cells in the colour that
/// names the picture; selecting the message leaves both as they are.
#[test]
fn a_custom_emoji_reaction_keeps_its_picture_id() {
    use slakio_tui::theme::{Background, resolve};
    let (mut s, _) = shown(&[("hello", &["party-blob"])], 120, 40, true);
    let t = resolve("dark", true, Background::Dark);
    s.d.app.theme = t.clone();
    drawn(&mut s);
    let rows = cells(&s);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let (y, xs) = rows[0].clone();
    let picture = |s: &Scripted| {
        let buf = s.d.buffer();
        xs.iter().map(|&x| (buf[(x, y)].symbol().to_string(), buf[(x, y)].fg, buf[(x, y)].bg)).collect::<Vec<_>>()
    };
    let before = picture(&s);
    let id = before[0].1;
    assert!(before.iter().all(|(_, fg, bg)| *fg == id && *bg == t.reaction), "on the chip: {before:?}");
    assert!(![t.fg, t.fg_muted, t.accent, t.reaction, t.reaction_mine].contains(&id), "the picture's id: {id:?}");
    s.d.app.select_message(0);
    assert_eq!(picture(&s), before, "selected, the picture's cells stay");
}

/// Slack's live updates saying the workspace's own emoji changed.
fn emoji_changed(s: &mut Scripted, ws: &WorkspaceId, change: slakio_core::images::emoji::Change) {
    let live = slakio_core::backend::Live::Emoji { workspace: ws.clone(), change };
    s.b.push(Envelope { generation: slakio_core::backend::Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
}

/// An emoji added while slakio runs is drawn as its picture with no list asked again; renamed,
/// its old name is text and its new one its picture; removed, its name is text again.
#[test]
fn an_emoji_added_live_is_drawn_without_a_list_renamed_it_moves_removed_it_is_text() {
    use slakio_core::images::emoji::Change;
    let (mut s, ws) = shown(&[("new :sand-cat: and :party-blob:", &[]), ("later :dune-cat:", &[])], 120, 40, true);
    drawn(&mut s);
    let screen = s.d.screen();
    assert!(screen.contains(":sand-cat:") && !screen.contains(":party-blob:"), "the list lacks it:\n{screen}");
    let pic = |n: &str| slakio_world::emoji::picture(ws.as_str(), n);
    emoji_changed(&mut s, &ws, Change::Added { name: "sand-cat".into(), value: pic("sand-cat") });
    let asked = frame(&mut s);
    assert!(lists(&asked).is_empty(), "no list asked again");
    assert_eq!(pictures(&asked), [emoji(&ws, "sand-cat")]);
    give_picture(&mut s, &asked[0]);
    let screen = s.d.screen();
    assert!(!screen.contains(":sand-cat:"), "drawn as its picture:\n{screen}");
    assert_eq!(cells(&s).iter().map(|(_, xs)| xs.len()).sum::<usize>(), 4, "two emoji, two cells each");
    emoji_changed(
        &mut s,
        &ws,
        Change::Renamed { from: "sand-cat".into(), to: "dune-cat".into(), value: pic("dune-cat") },
    );
    let asked = frame(&mut s);
    assert!(lists(&asked).is_empty(), "no list asked again");
    assert_eq!(pictures(&asked), [emoji(&ws, "dune-cat")]);
    give_picture(&mut s, &asked[0]);
    let screen = s.d.screen();
    assert!(screen.contains(":sand-cat:") && !screen.contains(":dune-cat:"), "the picture moved:\n{screen}");
    emoji_changed(&mut s, &ws, Change::Removed { names: vec!["dune-cat".into()] });
    let screen = s.d.screen();
    assert!(screen.contains(":sand-cat:") && screen.contains(":dune-cat:"), "text again:\n{screen}");
    assert_eq!(cells(&s).iter().map(|(_, xs)| xs.len()).sum::<usize>(), 2, "party-blob alone");
    assert!(frame(&mut s).is_empty(), "nothing asked");
}

/// An emoji change Slack's live updates could not read, or one added on another host: the list
/// is kept and read again once its fifteen minutes allow, and the other host's picture never
/// asked for.
#[test]
fn an_emoji_change_not_read_reads_the_list_again_once_allowed_and_another_host_is_never_asked() {
    use slakio_core::images::emoji::Change;
    let (mut s, ws) = shown(&[("new :sand-cat: and :party-blob:", &[])], 120, 40, true);
    drawn(&mut s);
    emoji_changed(&mut s, &ws, Change::Removed { names: vec!["sand-cat".into()] });
    emoji_changed(&mut s, &ws, Change::Added { name: "sand-cat".into(), value: "https://evil.example/s.png".into() });
    let asked = frame(&mut s);
    assert!(asked.is_empty(), "nothing asked: {asked:?}");
    assert!(s.d.screen().contains(":sand-cat:"));
    emoji_changed(&mut s, &ws, Change::Unread);
    assert!(!s.d.screen().contains(":party-blob:"), "kept: still its picture");
    assert!(lists(&frame(&mut s)).is_empty(), "within fifteen minutes of the first read: none");
    s.d.now += slakio_tui::images::custom::REREAD_AFTER;
    let asked = frame(&mut s);
    assert_eq!(lists(&asked).len(), 1, "read again, once allowed");
}

/// A name the list lacks (an emoji added while the live updates were away) reads the list again
/// once fifteen minutes passed since it was asked, through the same checks (another host's
/// picture still draws nothing), and not again for fifteen minutes more.
#[test]
fn a_name_the_list_lacks_reads_it_again_once_a_quarter_hour_through_the_same_checks() {
    use slakio_tui::images::custom::REREAD_AFTER;
    let (mut s, ws) = shown(&[("new :sand-cat: :party-blob: :far-away:", &[])], 120, 40, true);
    drawn(&mut s);
    assert!(s.d.screen().contains(":sand-cat:"));
    s.d.now += REREAD_AFTER - std::time::Duration::from_secs(1);
    assert!(lists(&frame(&mut s)).is_empty(), "within fifteen minutes of the first: none");
    s.d.now += std::time::Duration::from_secs(1);
    let asked = frame(&mut s);
    assert_eq!(lists(&asked).len(), 1, "read again, once");
    assert_eq!(lists(&asked)[0].workspace.as_ref(), Some(&ws));
    assert!(lists(&frame(&mut s)).is_empty(), "on its way: not again");
    give_list(&mut s, lists(&asked)[0]);
    let screen = s.d.screen();
    assert!(screen.contains(":far-away:") && !screen.contains(":party-blob:"), "the same checks:\n{screen}");
    s.d.now += REREAD_AFTER / 2;
    assert!(lists(&frame(&mut s)).is_empty(), "a second within fifteen minutes: none");
    s.d.now += REREAD_AFTER / 2;
    assert_eq!(lists(&frame(&mut s)).len(), 1, "fifteen minutes on: one more");
}

/// A busy screen of the owner's kind: 80 distinct emoji of the workspace's own, each drawn as its
/// picture, none left as text, each asked for once.
#[test]
fn eighty_distinct_emoji_on_one_screen_are_all_drawn_as_pictures() {
    use slakio_core::images::emoji::Custom;
    let names: Vec<String> = (0..80).map(|k| format!("sand-{k}")).collect();
    let text = names.iter().map(|n| format!(":{n}:")).collect::<Vec<_>>().join(" ");
    let (mut s, ws) = shown(&[(text.as_str(), &[])], 200, 50, true);
    let list = lists(&frame(&mut s))[0].clone();
    let emoji =
        names.iter().map(|n| (n.clone(), Custom::Picture(slakio_world::emoji::picture(ws.as_str(), n)))).collect();
    s.b.push(Envelope { generation: list.id, event: Event::Emoji { emoji, truncated: false } });
    s.pump();
    let mut all: Vec<Source> = Vec::new();
    for _ in 0..20 {
        for r in frame(&mut s) {
            all.extend(pictures(std::slice::from_ref(&r)));
            give_picture(&mut s, &r);
        }
    }
    let distinct: std::collections::HashSet<&Source> = all.iter().collect();
    assert_eq!((distinct.len(), all.len()), (80, 80), "each asked once");
    assert!(frame(&mut s).is_empty(), "settled");
    let screen = s.d.screen();
    assert!(!screen.contains(":sand-"), "none left as text:\n{screen}");
    assert_eq!(cells(&s).iter().map(|(_, xs)| xs.len()).sum::<usize>(), 160, "eighty pictures, two cells each");
}
