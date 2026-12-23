//! The reactions popup (`K`, `:reactions`): every reaction of the selected message and who
//! reacted with it in exact words (the user first, unknown people only counted, never "nobody"),
//! the author's status first while it holds; a message with neither says so in the status line.
//! `j`/`k`, the arrows and the wheel scroll it, `Esc`, any other key and a press outside close
//! it; it stays in the pane's messages (never over the composer), keeps every picture cell
//! outside it as it was and none inside it, and no hover tip shows while it is up. The help and
//! the palette list it.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "the shared harness has more than these tests use")]
mod scripted;

use pictures::{booted, drawn, open};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{Event as TermEvent, MouseButton, MouseEventKind};
use ratatui::layout::Rect;
use scripted::Scripted;
use slakio_core::backend::{Envelope, Event, Generation, Live};
use slakio_core::i18n::{I18n, Lang};
use slakio_core::model::{Org, Presence, Reaction, Status, Ts, User, UserId, WorkspaceId};
use slakio_core::sanitize::Remote;
use slakio_tui::action::{Action, PaneAction};
use slakio_tui::app::PaneKind;
use slakio_tui::app::help;
use slakio_tui::app::tips::TIP_DELAY;
use slakio_tui::images::graphics::is_placeholder;

/// People the cache knows, by id and name.
const PEOPLE: [(&str, &str); 3] = [("UADA00001", "Ada Lee"), ("UBOK00002", "Bo Kim"), ("UCYP00003", "Cy Park")];

fn person(k: usize) -> UserId {
    UserId::new(PEOPLE[k].0)
}

fn user(ws: &WorkspaceId, id: &str, name: &str, status: Option<Status>) -> User {
    User {
        id: UserId::new(id),
        workspace: ws.clone(),
        name: Remote::new(name.to_lowercase().replace(' ', ".")),
        display_name: Remote::new(name),
        org: Org::Own,
        bot: false,
        presence: Presence::Unknown,
        avatar: None,
        no_photo: false,
        avatar_guessed: false,
        status,
        no_status: false,
        real_name: None,
        deactivated: None,
    }
}

/// The cache knows [`PEOPLE`] in `ws`; the user's id.
fn know_people(s: &mut Scripted, ws: &WorkspaceId) -> UserId {
    let users: Vec<User> = PEOPLE.iter().map(|(id, name)| user(ws, id, name, None)).collect();
    s.d.app.model.add_users(ws, &users);
    s.d.app.model.me(ws).cloned().expect("signed in")
}

fn reaction(name: &str, count: u32, mine: bool, users: Vec<UserId>) -> Reaction {
    Reaction { name: Remote::new(name), count, mine, users }
}

/// One message "hello" with `make(me)` as its reactions, at `w`×`h` in `lang`, selected; the
/// cache knows [`PEOPLE`]; its workspace.
fn one(w: u16, h: u16, lang: Lang, make: impl Fn(&UserId) -> Vec<Reaction>) -> (Scripted, WorkspaceId) {
    let mut first = booted(w, h, false);
    let ws = open(&mut first, vec![("hello", Vec::new())]);
    let me = know_people(&mut first, &ws);
    let mut s = booted(w, h, false);
    s.d.app.i18n = I18n::new(lang);
    assert_eq!(open(&mut s, vec![("hello", make(&me))]), ws, "the same world");
    know_people(&mut s, &ws);
    s.keys("G");
    s.d.screen();
    (s, ws)
}

/// The popup drawn in `buf`, its title starting `title`: its box and its rows' text, trimmed.
fn popup(buf: &Buffer, title: &str) -> Option<(Rect, Vec<String>)> {
    let area = buf.area;
    let (x0, y0) = (0..area.height).flat_map(|y| (0..area.width).map(move |x| (x, y))).find(|&(x, y)| {
        buf[(x, y)].symbol() == "\u{256d}"
            && pictures::text_at(buf, y, x + 1, area.width).starts_with(&format!(" {title}"))
    })?;
    let x1 = (x0 + 1..area.width).find(|&x| buf[(x, y0)].symbol() == "\u{256e}")?;
    let y1 = (y0 + 1..area.height).find(|&y| buf[(x0, y)].symbol() == "\u{2570}")?;
    let rows = (y0 + 1..y1).map(|y| pictures::text_at(buf, y, x0 + 1, x1).trim().to_string()).collect();
    Some((Rect { x: x0, y: y0, width: x1 - x0 + 1, height: y1 - y0 + 1 }, rows))
}

fn rows(s: &Scripted, title: &str) -> Vec<String> {
    popup(&s.d.buffer(), title).expect("the popup").1
}

fn three(me: &UserId) -> Vec<Reaction> {
    vec![
        reaction("tada", 6, true, vec![person(0), me.clone(), person(1), person(2)]),
        reaction("eyes", 3, false, vec![person(0), UserId::new("UNOBODY99")]),
        reaction("party-blob", 2, false, Vec::new()),
    ]
}

#[test]
fn k_lists_every_reaction_and_who_en() {
    let (mut s, _) = one(120, 40, Lang::En, three);
    assert!(popup(&s.d.buffer(), "Reactions").is_none());
    s.keys("K");
    assert_eq!(
        rows(&s, "Reactions"),
        [
            "\u{1f389} :tada: 6",
            "You, Ada Lee, Bo Kim, Cy Park and 2 others",
            "\u{1f440} :eyes: 3",
            "Ada Lee and 2 others",
            ":party-blob: 2",
            "2 people",
        ]
    );
}

#[test]
fn k_lists_every_reaction_and_who_ko() {
    let (mut s, _) = one(120, 40, Lang::Ko, three);
    s.keys("K");
    assert_eq!(
        rows(&s, "\u{bc18}\u{c751}"),
        [
            "\u{1f389} :tada: 6",
            "\u{b098}, Ada Lee, Bo Kim, Cy Park \u{c678} 2\u{ba85}",
            "\u{1f440} :eyes: 3",
            "Ada Lee \u{c678} 2\u{ba85}",
            ":party-blob: 2",
            "2\u{ba85}",
        ]
    );
}

/// The author of the one message gets status `status`: their name as drawn.
fn author_status(s: &mut Scripted, ws: &WorkspaceId, status: Status) -> String {
    let m = s.d.pane(PaneKind::Conversation).expect("a pane").messages()[0].clone();
    let name = m.author.as_str().to_string();
    s.d.app.model.add_users(ws, &[user(ws, m.user.as_str(), &name, Some(status))]);
    name
}

#[test]
fn k_shows_the_author_status_first() {
    let holiday = || Status { emoji: Remote::new("palm_tree"), text: Remote::new("On holiday"), expires: None };
    let (mut s, ws) = one(120, 40, Lang::En, |_| vec![reaction("eyes", 1, false, vec![person(2)])]);
    let author = author_status(&mut s, &ws, holiday());
    s.keys("K");
    assert_eq!(
        rows(&s, "Reactions"),
        [format!("{author} \u{b7} \u{1f334} On holiday"), "\u{1f440} :eyes: 1".to_string(), "Cy Park".to_string()]
    );
    // No reactions, a status that holds: the popup opens with the status alone.
    let (mut s, ws) = one(120, 40, Lang::En, |_| Vec::new());
    let author = author_status(&mut s, &ws, holiday());
    s.keys("K");
    assert_eq!(rows(&s, "Reactions"), [format!("{author} \u{b7} \u{1f334} On holiday")]);
    // A status that ended is not said: nothing to show.
    let (mut s, ws) = one(120, 40, Lang::En, |_| Vec::new());
    author_status(&mut s, &ws, Status { expires: Some(1), ..holiday() });
    s.keys("K");
    assert!(popup(&s.d.buffer(), "Reactions").is_none());
    assert!(s.d.status_line().contains("No reactions on this message"), "{}", s.d.status_line());
}

#[test]
fn no_reactions_says_so() {
    let (mut s, _) = one(120, 40, Lang::En, |_| Vec::new());
    s.keys("K");
    assert!(popup(&s.d.buffer(), "Reactions").is_none(), "no empty popup");
    assert!(s.d.status_line().contains("No reactions on this message"), "{}", s.d.status_line());
    let (mut s, _) = one(120, 40, Lang::Ko, |_| Vec::new());
    s.keys("K");
    let want =
        "\u{c774} \u{BA54}\u{C2DC}\u{C9C0}\u{C5D0}\u{B294} \u{bc18}\u{c751}\u{c774} \u{c5c6}\u{c2b5}\u{b2c8}\u{b2e4}";
    assert!(s.d.status_line().contains(want), "{}", s.d.status_line());
}

/// Twelve reactions, at 80×24: more rows than the popup shows.
fn many() -> Scripted {
    let names = ["+1", "eyes", "tada", "rocket", "heart", "fire", "clap", "pray", "wave", "smile", "joy", "100"];
    let (s, _) = one(80, 24, Lang::En, move |_| names.iter().map(|n| reaction(n, 2, false, Vec::new())).collect());
    s
}

#[test]
fn esc_or_any_key_closes_and_jk_scroll() {
    let mut s = many();
    s.keys("K");
    let (rect, first) = popup(&s.d.buffer(), "Reactions 1\u{2013}").expect("scrolled from the top");
    assert_eq!(first[0], "\u{1f44d} :+1: 2");
    assert!(first.len() < 24);
    // Two rows a reaction: it and who reacted with it.
    let shown = first.len() / 2;
    assert!(popup(&s.d.buffer(), &format!("Reactions 1\u{2013}{shown}/12 ")).is_some());
    s.keys("j");
    assert_eq!(rows(&s, &format!("Reactions 2\u{2013}{}/12 ", shown + 1))[0], "\u{1f440} :eyes: 2");
    s.keys("down");
    assert_eq!(rows(&s, &format!("Reactions 3\u{2013}{}/12 ", shown + 2))[0], "\u{1f389} :tada: 2");
    s.keys("k up");
    assert!(popup(&s.d.buffer(), &format!("Reactions 1\u{2013}{shown}/12 ")).is_some());
    s.keys("k");
    assert!(popup(&s.d.buffer(), &format!("Reactions 1\u{2013}{shown}/12 ")).is_some(), "no further than the top");
    for _ in 0..40 {
        s.keys("j");
    }
    let last = rows(&s, &format!("Reactions {}\u{2013}12/12 ", 12 - shown + 1));
    // Whole reactions only: a row the last one does not need stays blank.
    let drawn: Vec<&String> = last.iter().filter(|r| !r.is_empty()).collect();
    assert_eq!(drawn.len(), shown * 2, "{last:?}");
    assert_eq!(drawn.last().map(|r| r.as_str()), Some("2 people"), "no further than the end");
    // The wheel scrolls; a press inside keeps it, outside closes it.
    s.d.mouse(MouseEventKind::ScrollUp, rect.x + 2, rect.y + 2);
    assert!(popup(&s.d.buffer(), &format!("Reactions {}\u{2013}11/12 ", 12 - shown)).is_some());
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), rect.x + 2, rect.y + 2);
    assert!(popup(&s.d.buffer(), "Reactions").is_some());
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), rect.right() + 1, rect.y);
    assert!(popup(&s.d.buffer(), "Reactions").is_none());
    // Esc closes it.
    s.keys("K");
    assert!(popup(&s.d.buffer(), "Reactions").is_some());
    s.keys("esc");
    assert!(popup(&s.d.buffer(), "Reactions").is_none());
    assert!(s.d.pane(PaneKind::Conversation).expect("a pane").selected().is_some(), "Esc only closed it");
    // Any other key closes it and does nothing else.
    s.keys("K i");
    assert!(popup(&s.d.buffer(), "Reactions").is_none());
    assert_eq!(s.d.app.mode(), slakio_tui::app::Mode::Normal, "not writing");
}

#[test]
fn help_and_palette_list_it() {
    let (mut s, _) = one(120, 40, Lang::En, three);
    s.keys("?");
    let listed = s.d.app.help_rows().into_iter().any(
        |r| matches!(r, help::Row::Entry { action: Action::Pane(PaneAction::Reactions), ref keys, .. } if keys == "w / K / :reactions"),
    );
    assert!(listed, "the help lists w, K and :reactions");
    s.keys("esc");
    s.keys(":");
    s.d.type_text("reactions");
    let rows = s.d.app.palette_rows();
    assert_eq!((rows[0].name.as_str(), rows[0].keys.as_str()), (":reactions", "w \u{b7} K"), "{rows:?}");
    assert_eq!(rows[0].label, "Show who reacted to a message");
    s.keys("enter");
    assert_eq!(popup(&s.d.buffer(), "Reactions").expect("opened").1[0], "\u{1f389} :tada: 6");
}

#[test]
fn never_covers_the_input_line() {
    for (w, h) in [(120, 40), (80, 24)] {
        let mut s = many();
        s.d.app.resize(w, h);
        s.keys("K");
        let parts = s.d.app.frame().panes[0].parts;
        let (rect, _) = popup(&s.d.buffer(), "Reactions").expect("the popup");
        assert!(rect.x >= parts.messages.x && rect.right() <= parts.messages.right(), "{rect:?} {parts:?}");
        assert!(rect.y >= parts.messages.y && rect.bottom() <= parts.messages.bottom(), "{rect:?} {parts:?}");
        assert!(!rect.intersects(parts.input), "{rect:?} {:?}", parts.input);
        assert!(parts.divider.is_none_or(|d| d >= rect.bottom()), "{rect:?}");
    }
}

#[test]
fn no_hover_tip_while_it_is_up() {
    let (mut s, _) = one(120, 40, Lang::En, three);
    let spot = s.d.pane(PaneKind::Conversation).expect("a pane").tip_spots()[0].clone();
    s.keys("K");
    let base = s.d.app.deadline();
    s.d.mouse(MouseEventKind::Moved, spot.x0, spot.y);
    assert_eq!(s.d.app.deadline(), base, "no rest");
    s.d.now += TIP_DELAY;
    assert!(!s.d.app.on_tick(s.d.now));
    assert!(!s.d.screen().contains("reacted with"), "no tip");
    assert!(popup(&s.d.buffer(), "Reactions").is_some());
}

#[test]
fn the_popup_keeps_every_picture_cell_outside_it_and_none_inside() {
    let mut s = booted(120, 40, true);
    let messages: Vec<_> =
        (0..30).map(|_| ("the release went out fine :party-blob: yes", pictures::reactions(&["tada"]))).collect();
    open(&mut s, messages);
    drawn(&mut s);
    s.keys("G");
    drawn(&mut s);
    let before = s.d.buffer();
    let pictured: Vec<(u16, u16)> =
        pictures::cells(&before).into_iter().flat_map(|(y, xs)| xs.into_iter().map(move |x| (x, y))).collect();
    s.keys("K");
    let after = s.d.buffer();
    let (rect, rows) = popup(&after, "Reactions").expect("the popup");
    assert_eq!(rows, ["\u{1f389} :tada: 2", "2 people"]);
    let (mut inside, mut outside) = (0, 0);
    for &(x, y) in &pictured {
        if rect.contains((x, y).into()) {
            inside += 1;
            assert!(!is_placeholder(after[(x, y)].symbol()), "({x}, {y})");
            assert_ne!(after[(x, y)].fg, before[(x, y)].fg, "({x}, {y}) keeps no picture's colour");
        } else {
            outside += 1;
            assert_eq!(after[(x, y)], before[(x, y)], "({x}, {y}) outside the popup stays");
        }
    }
    assert!(inside > 0 && outside > 0, "{rect:?} {pictured:?}");
}

/// `deploys` with four messages, the last one's reaction drawn; the second selected and its
/// popup up: the selected message's ts.
fn up_on_the_second(s: &mut Scripted) -> Ts {
    open(
        s,
        vec![
            ("one", Vec::new()),
            ("two", pictures::reactions(&["tada"])),
            ("three", Vec::new()),
            ("four", pictures::reactions(&["eyes"])),
        ],
    );
    s.keys("G k k");
    s.keys("K");
    assert!(popup(&s.d.buffer(), "Reactions").is_some(), "up");
    selected(s)
}

fn selected(s: &Scripted) -> Ts {
    let p = s.d.pane(PaneKind::Conversation).expect("a pane");
    p.messages()[p.selected().expect("a selection")].ts
}

/// Once the popup cannot be drawn any more, `j` moves the selection, the hover shows a tip and
/// the popup does not come back.
fn gone_for_good(s: &mut Scripted) {
    assert!(popup(&s.d.buffer(), "Reactions").is_none(), "not drawn");
    let before = selected(s);
    s.keys("j");
    assert_ne!(selected(s), before, "j moved the selection, not swallowed by an unseen popup");
    assert!(popup(&s.d.buffer(), "Reactions").is_none(), "not back");
    let spot = s.d.pane(PaneKind::Conversation).expect("a pane").tip_spots().last().cloned().expect("a chip");
    s.d.mouse(MouseEventKind::Moved, spot.x0, spot.y);
    s.d.now += TIP_DELAY;
    assert!(s.d.app.on_tick(s.d.now), "the hover rests again");
    assert!(s.d.screen().contains("reacted with"), "a tip");
}

#[test]
fn its_message_deleted_the_popup_goes() {
    let mut s = booted(120, 40, false);
    let ts = up_on_the_second(&mut s);
    let target = s.d.pane(PaneKind::Conversation).expect("a pane").target().clone();
    let (workspace, conversation) = (target.workspace().clone(), target.conversation().clone());
    let live = Live::Deleted { workspace, conversation, thread: None, ts };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
    assert!(s.d.pane(PaneKind::Conversation).expect("a pane").messages().iter().all(|m| m.ts != ts), "deleted");
    gone_for_good(&mut s);
}

#[test]
fn too_small_to_draw_the_popup_goes() {
    let mut s = booted(120, 40, false);
    up_on_the_second(&mut s);
    s.d.app.handle_event(TermEvent::Resize(120, 6), s.d.now);
    s.d.app.handle_event(TermEvent::Resize(120, 40), s.d.now);
    gone_for_good(&mut s);
}

#[test]
fn a_long_reaction_name_is_cut_so_its_count_shows() {
    let long = "a-very-long-custom-emoji-name-that-a-workspace-uploaded-once-for-fun-x";
    assert_eq!(long.len(), 70);
    // Two cells a letter: cut by the cells it takes.
    let wide = "\u{d55c}".repeat(35);
    let (mut s, _) =
        one(120, 40, Lang::En, |_| vec![reaction(long, 3, false, Vec::new()), reaction(&wide, 12, false, Vec::new())]);
    s.keys("K");
    let buf = s.d.buffer();
    let (rect, rows) = popup(&buf, "Reactions").expect("the popup");
    for (y, count) in [(rect.y + 1, " 3"), (rect.y + 3, " 12")] {
        let row = pictures::text_at(&buf, y, rect.x + 1, rect.right() - 1);
        assert!(row.trim_end().ends_with(count), "the count inside the box: {row:?}");
    }
    assert!(rows[0].starts_with(":a-very-long") && rows[0].contains('\u{2026}'), "cut with an ellipsis: {rows:?}");
    assert!(rows[2].starts_with(":\u{d55c}") && rows[2].contains('\u{2026}'), "cut with an ellipsis: {rows:?}");
    assert_eq!(rows[1], "3 people");
}

/// WCAG 2 relative luminance of an RGB colour.
fn luminance(c: ratatui::style::Color) -> f64 {
    let ratatui::style::Color::Rgb(r, g, b) = c else { panic!("{c:?} is not RGB") };
    let lin = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn contrast(a: ratatui::style::Color, b: ratatui::style::Color) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// How many reacted is what the row is for: it reads 3:1 at least on the popup in every
/// built-in theme that draws with 24-bit colours (it is body text).
#[test]
fn the_counts_read_on_the_popup_in_every_theme() {
    use slakio_tui::theme::{BUILTINS, Kind};
    for theme in BUILTINS.iter().filter(|t| t.kind == Kind::Truecolor) {
        let (mut s, _) = one(120, 40, Lang::En, three);
        s.d.app.theme = (*theme).clone();
        s.keys("K");
        let buf = s.d.buffer();
        let (rect, rows) = popup(&buf, "Reactions").expect("the popup");
        assert_eq!(rows[0], "\u{1f389} :tada: 6");
        let x = (rect.x..rect.right() - 1).rev().find(|&x| buf[(x, rect.y + 1)].symbol() == "6").expect("the count");
        let cell = &buf[(x, rect.y + 1)];
        let n = &theme.name;
        assert!(contrast(cell.fg, cell.bg) >= 3.0, "{n}: the count {:.2}", contrast(cell.fg, cell.bg));
        assert_eq!(Some(cell.fg), theme.text().fg, "{n}: body text");
    }
}

/// The text of row `y` of `buf` inside `rect`'s borders, as drawn (not trimmed).
fn row_at(buf: &Buffer, rect: Rect, y: u16) -> String {
    pictures::text_at(buf, y, rect.x + 1, rect.right() - 1)
}

/// At the smallest size the app draws, the reactions get the rows first: the author's status
/// gives way, the counter and `j/k` show, and `j` scrolls to the next reaction. Where it shows,
/// the status is one line, cut with `…`.
#[test]
fn at_the_smallest_size_the_reactions_show_and_scroll() {
    let shipping = || Status { emoji: Remote::new("tada"), text: Remote::new("Shipping"), expires: None };
    let (mut s, ws) = one(50, 10, Lang::En, three);
    author_status(&mut s, &ws, shipping());
    s.keys("K");
    let buf = s.d.buffer();
    let (rect, shown) = popup(&buf, "1/3").expect("the popup, its counter in its title");
    assert_eq!(shown[0], "\u{1f389} :tada: 6", "{shown:?}");
    assert!(shown.iter().all(|r| !r.contains("Shipping")), "the status gives way: {shown:?}");
    assert!(row_at(&buf, rect, rect.bottom() - 1).contains("j/k"), "{}", row_at(&buf, rect, rect.bottom() - 1));
    s.keys("j");
    assert_eq!(rows(&s, "2/3")[0], "\u{1f440} :eyes: 3");
    // Room for it: the status shows first, on one line.
    let long = "Shipping the new release to every workspace this week, then a long holiday by the sea";
    let (mut s, ws) = one(120, 40, Lang::En, three);
    let author = author_status(&mut s, &ws, Status { text: Remote::new(long), ..shipping() });
    s.keys("K");
    let shown = rows(&s, "Reactions");
    assert!(shown[0].starts_with(&format!("{author} \u{b7} \u{1f389} Shipping")), "{shown:?}");
    assert!(shown[0].ends_with('\u{2026}'), "cut: {shown:?}");
    assert_eq!(shown[1], "\u{1f389} :tada: 6", "one line: {shown:?}");
}

/// Scrolled to its end, the title's counter says the last reaction is in view: N/N.
#[test]
fn the_counter_reaches_the_last_reaction() {
    let mut s = many();
    s.keys("K");
    for _ in 0..40 {
        s.keys("j");
    }
    let buf = s.d.buffer();
    let (rect, _) = popup(&buf, "Reactions").expect("the popup");
    let title = row_at(&buf, rect, rect.y);
    assert!(title.contains("12/12 "), "{title}");
}

/// Who reacted never shows without the reaction above it: at every size, scrolled anywhere,
/// the popup's first row is a reaction or the author's status.
#[test]
fn who_reacted_never_shows_without_its_reaction() {
    let names = ["tada", "eyes", "rocket", "heart", "fire", "clap"];
    let make = |me: &UserId| {
        (names.iter())
            .map(|n| reaction(n, 9, true, vec![me.clone(), person(0), person(1), person(2)]))
            .collect::<Vec<_>>()
    };
    for (w, h) in [(120, 40), (80, 24), (120, 12), (60, 20), (50, 10)] {
        let (mut s, _) = one(w, h, Lang::En, make);
        s.keys("K");
        let messages = s.d.app.frame().panes[0].parts.messages;
        for step in 0..10 {
            let buf = s.d.buffer();
            // The popup's box: the one corner inside the pane's messages.
            let (x, y) = (messages.y..messages.bottom())
                .flat_map(|y| (messages.x..messages.right()).map(move |x| (x, y)))
                .find(|&(x, y)| buf[(x, y)].symbol() == "\u{256d}")
                .expect("the popup");
            let title = pictures::text_at(&buf, y, x + 1, messages.right());
            let (rect, _) = popup(&buf, title.trim_start().split(' ').next().unwrap()).expect("its box");
            assert_eq!((rect.x, rect.y), (x, y));
            let first = row_at(&buf, rect, rect.y + 1);
            assert!(!first.starts_with("   "), "{w}x{h}, {step} down: {first:?}");
            s.keys("j");
        }
    }
}

/// Who reacted breaks between the names and "and 2 others", never inside one, at any width
/// (a line may still be cut with `…`).
#[test]
fn who_reacted_never_breaks_inside_a_name_or_how_many_more() {
    let six = |me: &UserId| vec![reaction("tada", 6, true, vec![person(0), me.clone(), person(1), person(2)])];
    let en = ["Ada Lee", "Bo Kim", "Cy Park", "and 2 others"];
    let ko = ["Ada Lee", "Bo Kim", "Cy Park", "\u{c678} 2\u{ba85}"];
    for (lang, kept) in [(Lang::En, en), (Lang::Ko, ko)] {
        let (mut s, _) = one(120, 40, lang, six);
        let mut broke = 0;
        for w in 50..=120 {
            s.d.app.resize(w, 40);
            s.keys("K");
            let buf = s.d.buffer();
            let messages = s.d.app.frame().panes[0].parts.messages;
            let (x, y) = (messages.y..messages.bottom())
                .flat_map(|y| (messages.x..messages.right()).map(move |x| (x, y)))
                .find(|&(x, y)| buf[(x, y)].symbol() == "\u{256d}")
                .expect("the popup");
            let title = pictures::text_at(&buf, y, x + 1, messages.right());
            let (_, rows) = popup(&buf, title.trim_start().split(' ').next().unwrap()).expect("its box");
            let names: Vec<&String> = rows.iter().skip(1).filter(|r| !r.is_empty()).collect();
            broke += usize::from(names.len() > 1);
            if w == 120 {
                let all = names.iter().map(|l| l.as_str()).collect::<Vec<_>>().join(" ");
                assert!(kept.iter().all(|k| all.contains(k)), "{lang:?}: every phrase is said: {rows:?}");
            }
            for (k, pair) in kept.iter().flat_map(|k| names.windows(2).map(move |p| (k, p))) {
                let across = format!("{} {}", pair[0].trim_end(), pair[1]);
                let split = across.contains(k) && !pair[0].contains(k) && !pair[1].contains(k);
                assert!(!split, "{lang:?} at {w}: {k:?} broken in {rows:?}");
            }
            s.keys("esc");
        }
        assert!(broke > 0, "{lang:?}: some width wraps who reacted");
    }
}

/// With no message selected, `K` says so (not that the message has no reactions).
#[test]
fn no_message_selected_says_so() {
    for (lang, title, want) in [
        (Lang::En, "Reactions", "No message selected"),
        (
            Lang::Ko,
            "\u{bc18}\u{c751}",
            "\u{ace0}\u{b978} \u{BA54}\u{C2DC}\u{C9C0}\u{AC00} \u{c5c6}\u{c2b5}\u{b2c8}\u{b2e4}",
        ),
    ] {
        let mut s = booted(120, 40, false);
        s.d.app.i18n = I18n::new(lang);
        open(&mut s, vec![("hello", pictures::reactions(&["tada"]))]);
        assert!(s.d.pane(PaneKind::Conversation).expect("a pane").selected().is_none(), "nothing selected");
        s.keys("K");
        assert!(popup(&s.d.buffer(), title).is_none(), "no popup");
        assert!(s.d.status_line().contains(want), "{lang:?}: {}", s.d.status_line());
    }
}

/// The author's status is the popup's first line, which never scrolls: on the first view and
/// scrolled to the end, with the reactions scrolling under it.
#[test]
fn the_status_stays_the_first_line_while_the_reactions_scroll() {
    let names = ["+1", "eyes", "tada", "rocket", "heart", "fire", "clap", "pray", "wave", "smile", "joy", "100"];
    let (mut s, ws) =
        one(120, 12, Lang::En, move |_| names.iter().map(|n| reaction(n, 2, false, Vec::new())).collect());
    let shipping = Status { emoji: Remote::new("tada"), text: Remote::new("Shipping"), expires: None };
    let author = author_status(&mut s, &ws, shipping);
    let header = format!("{author} \u{b7} \u{1f389} Shipping");
    s.keys("K");
    let first = rows(&s, "Reactions 1\u{2013}");
    assert_eq!(first[0], header, "{first:?}");
    assert_eq!(first[1], "\u{1f44d} :+1: 2", "{first:?}");
    for _ in 0..40 {
        s.keys("j");
    }
    let last = rows(&s, "Reactions");
    assert_eq!(last[0], header, "{last:?}");
    assert_ne!(last[1], "\u{1f44d} :+1: 2", "scrolled: {last:?}");
    assert_eq!(last.iter().rfind(|r| !r.is_empty()).map(|r| r.as_str()), Some("2 people"), "{last:?}");
    let buf = s.d.buffer();
    let (rect, _) = popup(&buf, "Reactions").expect("the popup");
    assert!(row_at(&buf, rect, rect.y).contains("12/12 "), "{}", row_at(&buf, rect, rect.y));
}

/// A popup that does not scroll shows the status first and every reaction under it, as before.
#[test]
fn a_status_with_few_reactions_or_none_is_shown_whole() {
    let holiday = || Status { emoji: Remote::new("palm_tree"), text: Remote::new("On holiday"), expires: None };
    let (mut s, ws) = one(120, 40, Lang::En, three);
    let author = author_status(&mut s, &ws, holiday());
    s.keys("K");
    let shown = rows(&s, "Reactions");
    assert_eq!(shown[0], format!("{author} \u{b7} \u{1f334} On holiday"));
    assert_eq!(
        shown[1..],
        [
            "\u{1f389} :tada: 6",
            "You, Ada Lee, Bo Kim, Cy Park and 2 others",
            "\u{1f440} :eyes: 3",
            "Ada Lee and 2 others",
            ":party-blob: 2",
            "2 people"
        ]
    );
    let (mut s, ws) = one(50, 10, Lang::En, |_| Vec::new());
    let author = author_status(&mut s, &ws, holiday());
    s.keys("K");
    let buf = s.d.buffer();
    let messages = s.d.app.frame().panes[0].parts.messages;
    let (x, y) = (messages.y..messages.bottom())
        .flat_map(|y| (messages.x..messages.right()).map(move |x| (x, y)))
        .find(|&(x, y)| buf[(x, y)].symbol() == "\u{256d}")
        .expect("the popup");
    let title = pictures::text_at(&buf, y, x + 1, messages.right());
    let (_, shown) = popup(&buf, title.trim_start().split(' ').next().unwrap()).expect("its box");
    assert_eq!(shown.len(), 1, "one line: {shown:?}");
    assert!(shown[0].starts_with(&author) && shown[0].ends_with('\u{2026}'), "cut to one line: {shown:?}");
}
