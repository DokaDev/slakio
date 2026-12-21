//! Writing and sending from the composer over a scripted backend: the composer takes text only
//! where a message could be posted (a backend that posts, a workspace booted from it, a
//! conversation of the user's), by key or by click, and says why not elsewhere; `Enter` sends
//! what the composer holds once, where its divider says, whatever else the same input does; what
//! cannot be sent (too long, sending off) stays in the composer with the reason; Slack's answer
//! settles the message, refused or not known it is never sent again by itself.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{answer_post, ch, here, is_post, key, posts, refused, sent_texts, unknown};
use ratatui::crossterm::event::{Event as Term, KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::{Command, Envelope, Event, FailKind, Generation, Live, WriteOutcome};
use slakio_core::i18n::{I18n, Label, Lang, Msg};
use slakio_core::model::{Message, SavedState, Target, Ts, UserId};
use slakio_core::sanitize::Remote;
use slakio_tui::app::Mode;
use slakio_tui::app::dialog::Question;
use slakio_tui::app::model::Row;
use slakio_tui::app::sending::echo::EchoState;
use slakio_world::World;
use std::time::Duration;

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

/// The messages sent to `target` not settled yet: (state, what was typed).
fn echoes(s: &Scripted, target: &Target) -> Vec<(EchoState, String)> {
    s.d.app.echoes(target).iter().map(|e| (e.state.clone(), e.typed.text().to_string())).collect()
}

/// What the focused pane's composer holds.
fn composer(s: &Scripted) -> String {
    s.d.app.focused_pane().expect("a pane").composer_text().to_string()
}

#[test]
fn enter_sends_once_and_the_echo_shows_sending_then_sent_in_place() {
    let mut s = Scripted::posting();
    s.writing("backend");
    let target = here(&s);
    s.type_text("hello there");
    s.keys("enter");
    let sent = posts(&s);
    assert_eq!(sent.len(), 1);
    assert_eq!((&sent[0].target, sent[0].text.wire()), (&target, "hello there"));
    let held = s.b.held.iter().find(|r| is_post(r)).expect("the post held");
    assert_eq!(held.workspace.as_ref(), Some(target.workspace()), "asked of its own workspace");
    assert_eq!(echoes(&s, &target), [(EchoState::Sending, "hello there".to_string())]);
    assert!(composer(&s).is_empty(), "taken from the composer");
    assert_eq!(s.d.app.mode(), Mode::Insert, "still writing");
    // A second Enter finds nothing to send.
    s.keys("enter");
    assert_eq!(posts(&s).len(), 1);
    // Slack's answer: sent, at its place; nothing said.
    let newest = s.d.app.focused_pane().unwrap().messages().last().unwrap().ts;
    let ts = Ts(newest.0 + 1_000_000);
    answer_post(&mut s, WriteOutcome::Applied, Some(ts));
    let answered = s.d.app.echoes(&target);
    assert!(matches!(answered[0].state, EchoState::Sent { ts: t, .. } if t == ts), "{:?}", answered[0]);
    assert!(!s.d.status_line().contains("sent"), "{}", s.d.status_line());
    // Its own copy comes live: the echo goes, the message is in the timeline at its place.
    let client = posts(&s)[0].client;
    let me = s.d.app.model.me(target.workspace()).unwrap().clone();
    let mut message = message(ts, &me, "hello there");
    message.client_msg_id = Some(client);
    live(&mut s, &target, message);
    assert!(echoes(&s, &target).is_empty(), "settled by its own copy");
    let last = s.d.app.focused_pane().unwrap().messages().last().unwrap().clone();
    assert!(last.ts == ts && last.own && last.text.as_str() == "hello there");
    assert_eq!(posts(&s).len(), 1, "sent once");
}

/// `m` comes live in `at`.
fn live(s: &mut Scripted, at: &Target, m: Message) {
    let (workspace, conversation) = (at.workspace().clone(), at.conversation().clone());
    let thread = match at {
        Target::Thread { thread, .. } => Some(*thread),
        Target::Conversation { .. } => None,
    };
    let live = Live::Message {
        workspace,
        conversation,
        thread,
        broadcast: false,
        changed: false,
        mention: false,
        message: m,
        users: Vec::new(),
    };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
}

fn message(ts: Ts, user: &UserId, text: &str) -> Message {
    Message {
        ts,
        user: user.clone(),
        text: Remote::new(text),
        thread: None,
        reactions: Vec::new(),
        edited: false,
        files: Vec::new(),
        emoji_pictures: Vec::new(),
        system: None,
        client_msg_id: None,
        parent: None,
    }
}

/// Two syllables of Korean, and one more that an input method commits with the `Enter`.
const TYPED: &str = "\u{C548}\u{B155}";
const COMMIT: char = '\u{D558}';

#[test]
fn an_ime_commit_in_the_same_burst_as_enter_is_part_of_the_message() {
    let mut s = Scripted::posting();
    s.writing("backend");
    // The syllable committed before the Enter, in its burst.
    s.type_text(TYPED);
    s.burst(vec![ch(COMMIT), key(KeyCode::Enter)]);
    // And after it (some terminals deliver the Enter first).
    s.type_text(TYPED);
    s.burst(vec![key(KeyCode::Enter), ch(COMMIT)]);
    let whole = format!("{TYPED}{COMMIT}");
    assert_eq!(sent_texts(&s), [whole.clone(), whole], "both orders send the syllable with the text");
    assert!(composer(&s).is_empty(), "nothing left behind");
}

#[test]
fn keys_typed_after_a_sending_enter_in_its_burst_stay_as_the_next_draft() {
    let mut s = Scripted::posting();
    s.writing("backend");
    // `ok`, Enter, `th` in one burst (input that lagged): only `ok` goes; `th` is the next draft.
    s.type_text("o");
    s.burst(vec![ch('k'), key(KeyCode::Enter), ch('t'), ch('h')]);
    assert_eq!(sent_texts(&s), ["ok"]);
    assert_eq!(composer(&s), "th");
    // An input method's commit right after the Enter goes with it; a key typed after the
    // commit does not.
    s.keys("ctrl+u");
    s.type_text(TYPED);
    s.burst(vec![key(KeyCode::Enter), ch(COMMIT), ch('x')]);
    assert_eq!(sent_texts(&s)[1], format!("{TYPED}{COMMIT}"));
    assert_eq!(composer(&s), "x");
}

#[test]
fn a_late_ime_commit_after_send_stays_in_the_composer_unsent() {
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text(TYPED);
    s.burst(vec![key(KeyCode::Enter)]);
    s.d.now += Duration::from_millis(50);
    s.burst(vec![ch(COMMIT)]);
    assert_eq!(sent_texts(&s), [TYPED.to_string()]);
    assert_eq!(composer(&s), COMMIT.to_string(), "a new draft, shown, not sent on its own");
    s.d.now += Duration::from_secs(5);
    s.d.app.on_tick(s.d.now);
    s.pump();
    assert_eq!(posts(&s).len(), 1);
}

#[test]
fn keys_after_enter_in_one_burst_never_change_the_send_target() {
    let mut s = Scripted::posting();
    s.writing("backend");
    let backend = here(&s);
    s.type_text("to backend");
    // Keys after the Enter in its burst (x, Esc, Space w l): the burst reads as pasted, nothing
    // is sent anywhere, the text stays where it was written.
    s.burst(vec![key(KeyCode::Enter), ch('x'), key(KeyCode::Esc), ch(' '), ch('w'), ch('l')]);
    assert!(posts(&s).is_empty(), "{:?}", posts(&s));
    let draft = s.d.app.pane_showing(&backend).expect("backend still open").composer_text().to_string();
    assert_eq!(draft, "to backend\nx");
    // A click on another conversation in the burst of an Enter that sends: sent where the Enter
    // was, then the other one opens.
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text("still to backend");
    let screen = s.d.screen();
    // A conversation row of the list panel other than backend's.
    let (y, line) = (screen.lines().enumerate())
        .find(|(_, l)| l.starts_with("\u{2502}   # ") && !l.contains("backend"))
        .expect("a list row");
    let x = line.chars().take_while(|c| *c != '#').count() as u16 + 2;
    let (down, up) = (MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left));
    let mouse = |kind| Term::Mouse(MouseEvent { kind, column: x, row: y as u16, modifiers: KeyModifiers::NONE });
    s.burst(vec![key(KeyCode::Enter), mouse(down), mouse(up)]);
    let sent = posts(&s);
    assert_eq!(sent.len(), 1);
    assert_eq!((&sent[0].target, sent[0].text.wire()), (&backend, "still to backend"));
    assert_ne!(here(&s), backend, "the click ran after the send, and opened the other one");
}

#[test]
fn a_held_enter_sends_once() {
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text("once");
    for _ in 0..8 {
        s.burst(vec![key(KeyCode::Enter)]);
        s.d.now += Duration::from_millis(30);
    }
    assert_eq!(sent_texts(&s), ["once"]);
}

#[test]
fn the_draft_is_keyed_by_target_so_enter_sends_only_where_the_divider_says() {
    let mut s = Scripted::posting();
    s.writing("backend");
    let backend = here(&s);
    s.type_text("for backend");
    s.keys("esc");
    s.writing("random");
    let random = here(&s);
    assert!(s.d.screen().contains("Message #random"), "{}", s.d.screen());
    assert!(composer(&s).is_empty(), "random has its own composer");
    s.type_text("for random");
    s.keys("enter");
    let sent = posts(&s);
    assert_eq!(sent.len(), 1);
    assert_eq!((&sent[0].target, sent[0].text.wire()), (&random, "for random"));
    s.keys("esc");
    s.writing("backend");
    assert_eq!(here(&s), backend);
    assert_eq!(composer(&s), "for backend", "backend's draft stays, not sent");
}

#[test]
fn a_pasted_escape_sequence_never_reaches_the_post() {
    let mut s = Scripted::posting();
    s.writing("backend");
    s.burst(vec![Term::Paste("\x1b[31mred\x1b[0m\x07".to_string())]);
    s.burst(vec![key(KeyCode::Enter)]);
    let sent = sent_texts(&s);
    assert_eq!(sent.len(), 1, "a paste never sends; the Enter after it does");
    assert!(sent[0].contains("red"), "{:?}", sent[0]);
    assert!(sent[0].chars().all(|c| c == '\n' || c >= ' '), "a control character in {:?}", sent[0]);
    assert!(!sent[0].contains('\u{FFFD}'), "{:?}", sent[0]);
    assert!(!sent[0].contains('\u{7F}'), "{:?}", sent[0]);
}

/// Paste `text` into the empty composer as its own burst, then `Enter`.
fn paste_and_send(s: &mut Scripted, text: &str) {
    s.keys("ctrl+u");
    s.burst(vec![Term::Paste(text.to_string())]);
    s.burst(vec![key(KeyCode::Enter)]);
}

#[test]
fn a_message_over_4000_characters_is_refused_with_the_overflow_and_over_40000_too() {
    let mut s = Scripted::posting();
    s.writing("backend");
    paste_and_send(&mut s, &"a".repeat(4_001));
    assert!(posts(&s).is_empty());
    assert!(s.d.status_line().contains("Too long by 1 characters"), "{}", s.d.status_line());
    assert_eq!(composer(&s).chars().count(), 4_001, "the text is kept");
    // Counted escaped: `&` is five characters on the wire.
    paste_and_send(&mut s, &"&".repeat(1_000));
    assert!(posts(&s).is_empty());
    assert!(s.d.status_line().contains("Too long by 1,000 characters"), "{}", s.d.status_line());
    // Over Slack's own 40,000 too: still by how much past 4,000, the most that is sent.
    paste_and_send(&mut s, &"&".repeat(9_000));
    assert!(posts(&s).is_empty());
    assert!(s.d.status_line().contains("Too long by 41,000 characters"), "{}", s.d.status_line());
    // A broadcast word goes as Slack's sequence (`@here` as `<!here>`): two more.
    paste_and_send(&mut s, &format!("@here {}", "a".repeat(3_994)));
    assert!(posts(&s).is_empty());
    assert!(s.d.status_line().contains("Too long by 2 characters"), "{}", s.d.status_line());
    // 4,000 exactly is sent.
    paste_and_send(&mut s, &"a".repeat(4_000));
    assert_eq!(posts(&s).len(), 1);
}

#[test]
fn refused_keeps_the_text_as_failed() {
    let mut s = Scripted::posting();
    s.writing("backend");
    let target = here(&s);
    s.type_text("keep me");
    s.keys("enter");
    answer_post(&mut s, refused(FailKind::Api { code: "not_in_channel".to_string() }), None);
    let why = Msg::Label(Label::SendNotIn);
    assert_eq!(echoes(&s, &target), [(EchoState::Failed { why }, "keep me".to_string())]);
    assert!(s.d.status_line().contains("You are not in this conversation"), "{}", s.d.status_line());
    // Not sent: quitting asks.
    s.keys("esc");
    s.keys("ctrl+q");
    assert_eq!(s.d.app.question(), Some(Question::Quit));
}

#[test]
fn a_refused_post_says_why_in_both_languages() {
    let api = |code: &str| FailKind::Api { code: code.to_string() };
    let cases = [
        (
            api("not_in_channel"),
            "You are not in this conversation",
            "\u{CC38}\u{C5EC}\u{D558}\u{C9C0} \u{C54A}\u{C544}",
        ),
        (api("is_archived"), "This channel is archived", "\u{BCF4}\u{AD00}\u{B41C} \u{CC44}\u{B110}"),
        (api("restricted_action"), "Slack does not allow posting here", "\u{D5C8}\u{C6A9}\u{D558}\u{C9C0}"),
        (api("odd_code"), "Slack refused the message (odd_code)", "\u{AC70}\u{BD80}\u{D588}\u{C2B5}\u{B2C8}\u{B2E4}"),
        (FailKind::RateLimited { retry_after: None }, "try again in 30s", "\u{C18D}\u{B3C4}\u{B97C}"),
        (FailKind::CapReached, "Too many messages in a minute", "\u{B108}\u{BB34} \u{B9CE}\u{C2B5}\u{B2C8}\u{B2E4}"),
        (FailKind::Network, "Could not reach Slack", "\u{C5F0}\u{ACB0}\u{D558}\u{C9C0} \u{BABB}\u{D574}"),
    ];
    for (lang, ko) in [(Lang::En, false), (Lang::Ko, true)] {
        for (kind, en_words, ko_words) in &cases {
            let mut s = Scripted::posting();
            s.d.app.i18n = I18n::new(lang);
            s.writing("backend");
            s.type_text("hi");
            s.keys("enter");
            answer_post(&mut s, refused(kind.clone()), None);
            let line = s.d.status_line();
            let words = if ko { ko_words } else { en_words };
            assert!(line.contains(words), "{kind:?} in {lang:?}: {line}");
            assert!(!line.contains("hi "), "no text of the message: {line}");
        }
    }
    // Unknown: not sure, checking.
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text("hi");
    s.keys("enter");
    answer_post(&mut s, unknown(), None);
    assert!(s.d.status_line().contains("Not sure the message was sent: checking"), "{}", s.d.status_line());
    assert!(matches!(s.d.app.echoes(&here(&s))[0].state, EchoState::Unknown { .. }));
}

#[test]
fn after_every_post_failure_r_and_any_backoff_send_nothing_more() {
    let outcomes = [
        refused(FailKind::Network),
        refused(FailKind::RateLimited { retry_after: Some(Duration::from_secs(1)) }),
        refused(FailKind::Api { code: "not_in_channel".to_string() }),
        refused(FailKind::Offline),
        unknown(),
    ];
    for outcome in outcomes {
        let mut s = Scripted::posting();
        s.writing("backend");
        s.type_text("once only");
        s.keys("enter");
        answer_post(&mut s, outcome.clone(), None);
        s.keys("esc");
        s.keys("r");
        for _ in 0..10 {
            s.d.now += Duration::from_secs(60);
            s.d.app.on_tick(s.d.now);
            s.pump();
        }
        s.keys("r");
        assert_eq!(posts(&s).len(), 1, "{outcome:?}: sent again");
    }
}

#[test]
fn a_post_that_failed_goes_to_the_error_log_as_its_kind_and_code_never_its_text() {
    use slakio_tui::app::Effect;
    let outcomes = [
        WriteOutcome::Refused {
            kind: FailKind::Api { code: "not_in_channel".to_string() },
            detail: "not_in_channel\u{1b}[31m\nx".to_string(),
        },
        WriteOutcome::Unknown { kind: FailKind::Network, detail: "timed out".to_string() },
    ];
    for outcome in outcomes {
        let mut s = Scripted::posting();
        s.writing("backend");
        s.type_text("SECRET-TEXT & <b>");
        s.keys("enter");
        s.d.app.take_effects();
        answer_post(&mut s, outcome.clone(), None);
        let logged: Vec<(&str, String)> = (s.d.app.take_effects().into_iter())
            .filter_map(|e| match e {
                Effect::Record { context, fault } => Some((context, fault.detail)),
                _ => None,
            })
            .collect();
        assert_eq!(logged.len(), 1, "{outcome:?}: {logged:?}");
        let (context, detail) = &logged[0];
        assert_eq!(*context, "post");
        let want = match &outcome {
            WriteOutcome::Refused { .. } => "Api { code: \"not_in_channel\" }: not_in_channel",
            _ => "Network: timed out",
        };
        assert!(detail.starts_with(want), "{detail}");
        assert!(!detail.chars().any(char::is_control), "{detail:?}");
        assert!(!detail.contains("SECRET") && !detail.contains("&amp;"), "never the text: {detail}");
    }
}

#[test]
fn messages_off_keeps_the_text_and_says_why_and_writes_env_off_wins() {
    let mut s = Scripted::posting();
    s.d.app.prefs.config.messages = "off".to_string();
    s.d.list_cursor_on("backend");
    s.keys("enter");
    s.answer_reads();
    assert!(s.d.screen().contains("Sending is off: Enter keeps the text"), "{}", s.d.screen());
    s.keys("i");
    assert_eq!(s.d.app.mode(), Mode::Insert, "a draft may still be written");
    s.type_text("draft");
    s.keys("enter");
    assert!(posts(&s).is_empty());
    assert_eq!(composer(&s), "draft");
    assert!(s.d.status_line().contains("Sending messages is off: :set messages=on"), "{}", s.d.status_line());
    // SLAKIO_WRITES=off says itself, whatever the setting.
    s.d.app.prefs.writes_env = Some("off".to_string());
    s.keys("enter");
    assert!(s.d.status_line().contains("Sending is switched off for this run"), "{}", s.d.status_line());
    s.d.app.prefs.config.messages = "on".to_string();
    s.keys("enter");
    assert!(s.d.status_line().contains("Sending is switched off for this run"), "{}", s.d.status_line());
    // The network off.
    s.d.app.prefs.writes_env = None;
    s.d.app.model.net.off = true;
    s.keys("enter");
    assert!(s.d.status_line().contains("Network is off: nothing was sent"), "{}", s.d.status_line());
    assert!(posts(&s).is_empty() && composer(&s) == "draft", "nothing queued, the text kept");
    // On again: the next Enter sends (nothing was queued meanwhile).
    s.d.app.model.net.off = false;
    s.keys("enter");
    assert_eq!(sent_texts(&s), ["draft"]);
}

/// The words of the divider over the focused pane's composer.
fn divider(s: &Scripted) -> String {
    let focused = s.d.app.focused_pane().expect("a pane").handle();
    let (_, area) = s.d.app.panes_on_screen().into_iter().find(|(p, _)| p.handle() == focused).expect("on screen");
    let buf = s.d.buffer();
    let row = |y: u16| (area.x..area.right()).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>();
    let line = (area.y..area.bottom()).rev().map(row).find(|l| l.contains("\u{2500} ")).expect("a divider");
    let words = line.split_once("\u{2500} ").map_or("", |(_, w)| w);
    words.split(" \u{2500}").next().unwrap_or_default().to_string()
}

#[test]
fn the_divider_names_the_workspace_when_several_are_open_and_the_handle_when_names_collide() {
    // One workspace: where the message goes, nothing more.
    let mut one = World::demo().snapshot().clone();
    let first = one.workspaces[0].id.clone();
    one.workspaces.truncate(1);
    one.conversations.retain(|c| c.workspace == first);
    one.users.retain(|u| u.workspace == first);
    let mut s = Scripted::booted(false, Some(one));
    s.d.app.resize(250, 40);
    s.writing("backend");
    assert_eq!(divider(&s), "Message #backend");
    // Two: the workspace too, for a channel, a DM (by its person's name), one shared with
    // another organisation, and a thread.
    let mut snapshot = World::demo().snapshot().clone();
    let mut s = Scripted::booted(false, Some(snapshot.clone()));
    s.d.app.resize(250, 40);
    s.writing("backend");
    assert_eq!(divider(&s), "Message #backend \u{B7} A company");
    s.keys("esc");
    s.writing("Minsu Kim");
    assert_eq!(divider(&s), "Message Minsu Kim \u{B7} A company");
    s.keys("esc");
    s.writing("partner-shared");
    let shared = "\u{B7} shared with another organisation";
    assert_eq!(divider(&s), format!("Message #partner-shared \u{B7} A company {shared}"));
    s.keys("esc g g enter");
    s.answer_reads();
    assert!(here(&s).workspace() == &snapshot.workspaces[0].id && matches!(here(&s), Target::Thread { .. }));
    // (The thread's panel is narrower: its words are cut at its width.)
    let thread = divider(&s);
    assert!(thread.starts_with("Reply in thread \u{B7} #partner-shared \u{B7} A company \u{B7} shared"), "{thread}");
    // In Korean: the sentence's own order.
    s.d.app.i18n = I18n::new(Lang::Ko);
    assert!(divider(&s).contains("#partner-shared \u{B7} A company"), "{}", divider(&s));
    // Another person of the workspace named Minsu Kim: the DM says whose handle.
    let ws = snapshot.workspaces[0].id.clone();
    let minsu = snapshot.users.iter().find(|u| u.workspace == ws && u.display_name == "Minsu Kim").expect("Minsu");
    let mut twin = minsu.clone();
    twin.id = UserId::new("UTWINMINSU");
    twin.name = Remote::new("minsu.k2");
    snapshot.users.push(twin);
    let mut s = Scripted::booted(false, Some(snapshot));
    s.d.app.resize(250, 40);
    s.writing("Minsu Kim");
    assert_eq!(divider(&s), "Message Minsu Kim (@minsu.kim) \u{B7} A company");
    // The first send's question names it the same way.
    s.type_text("hi");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    // (wrapped in the dialog's width after "in A")
    let screen = s.d.screen();
    assert!(screen.contains("Send this message to Minsu Kim (@minsu.kim) in A "), "{screen}");
    assert!(screen.contains("\u{2502} company?"), "{screen}");
}

/// One name written in two Unicode forms is one name: the DM says whose handle.
#[test]
fn a_dm_with_a_korean_name_someone_else_has_in_decomposed_form_names_the_handle() {
    // I, SEO, YEON as syllables in the demo; the same in jamo here.
    let (name, jamo) = ("\u{C774}\u{C11C}\u{C5F0}", "\u{110B}\u{1175}\u{1109}\u{1165}\u{110B}\u{1167}\u{11AB}");
    let mut snapshot = World::demo().snapshot().clone();
    let ws = snapshot.workspaces[0].id.clone();
    let of_that_name = |u: &&slakio_core::model::User| u.workspace == ws && u.display_name == name;
    let mut twin = snapshot.users.iter().find(of_that_name).expect("in the demo").clone();
    (twin.id, twin.name, twin.display_name) = (UserId::new("UTWINLEE"), Remote::new("s.lee"), Remote::new(jamo));
    snapshot.users.push(twin);
    let mut s = Scripted::booted(false, Some(snapshot));
    s.d.app.resize(250, 40);
    s.writing(name);
    assert!(divider(&s).contains("(@seoyeon.lee)"), "{}", divider(&s));
}

/// Where `text` is drawn on the screen, by cells: its row and first column.
fn cells_of(s: &Scripted, text: &str) -> Option<(u16, u16)> {
    let buf = s.d.buffer();
    let (w, h, n) = (buf.area.width, buf.area.height, text.chars().count() as u16);
    let spells = |x: u16, y: u16| (0..n).map(|k| buf[(x + k, y)].symbol()).collect::<String>() == text;
    (0..h).find_map(|y| (0..w.saturating_sub(n)).find(|&x| spells(x, y)).map(|x| (y, x)))
}

/// The colour `text` is drawn in.
fn colour_of(s: &Scripted, text: &str) -> Option<ratatui::style::Color> {
    let (y, x) = cells_of(s, text)?;
    Some(s.d.buffer()[(x, y)].fg)
}

#[test]
fn the_counter_shows_from_3600_and_warns_past_4000() {
    let mut s = Scripted::posting();
    s.writing("backend");
    let (muted, warning) = (s.d.app.theme.muted().fg, s.d.app.theme.warning().fg);
    s.burst(vec![Term::Paste("a".repeat(3_599))]);
    assert!(cells_of(&s, "/ 4,000").is_none(), "no count below 3,600");
    // From 90 % of what one message sends: muted.
    s.type_text("a");
    assert_eq!(colour_of(&s, "3,600 / 4,000"), muted, "{}", s.d.screen());
    // Counted as it is sent: `&` is five characters.
    s.type_text("&");
    assert_eq!(colour_of(&s, "3,605 / 4,000"), muted);
    // Over it: in the warning colour, out of Insert too.
    s.burst(vec![Term::Paste("b".repeat(396))]);
    s.keys("esc");
    assert_eq!(colour_of(&s, "4,001 / 4,000"), warning, "{}", s.d.screen());
    assert_ne!(muted, warning);
    s.keys("i enter");
    assert!(posts(&s).is_empty());
    // The count goes with the text.
    s.keys("ctrl+u");
    assert!(cells_of(&s, "/ 4,000").is_none());
}

#[test]
fn the_empty_composer_in_insert_names_the_newline_key_that_works() {
    let mut s = Scripted::posting();
    s.writing("backend");
    let composer =
        |s: &Scripted| s.d.screen().lines().find(|l| l.contains("\u{203A} ")).unwrap_or_default().to_string();
    // Without the kitty keyboard protocol `Shift+Enter` sends too, and it says so.
    assert!(composer(&s).contains("\u{203A} Shift+Enter sends here \u{B7} Ctrl+J newline"), "{}", composer(&s));
    // With the kitty keyboard protocol too: Ctrl+J is a new line in every terminal.
    s.d.app.keymap = slakio_tui::keymap::Keymap::new(true);
    assert!(composer(&s).contains("\u{203A} Enter sends \u{B7} Ctrl+J newline"), "{}", composer(&s));
    // Gone once something is written.
    s.type_text("x");
    assert!(!composer(&s).contains("newline"), "{}", composer(&s));
    s.keys("ctrl+u");
    // In Korean.
    s.d.app.i18n = I18n::new(Lang::Ko);
    assert!(composer(&s).contains("Ctrl+J \u{C904}\u{BC14}\u{AFC8}"), "{}", composer(&s));
    // While sending is off, Enter sends nothing: it says so instead.
    s.d.app.i18n = I18n::new(Lang::En);
    s.d.app.prefs.config.messages = "off".to_string();
    assert!(composer(&s).contains("Sending is off: Enter keeps the text"), "{}", composer(&s));
}

#[test]
fn the_insert_hints_offer_enter_send_only_while_a_message_may_be_sent() {
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text("x");
    let offered = |s: &Scripted| {
        let hints = s.d.status_line();
        assert!(hints.contains("Esc stop typing"), "{hints}");
        hints.contains("Enter send")
    };
    assert!(offered(&s), "{}", s.d.status_line());
    // Enter then keeps the text and says why: not offered.
    s.d.app.prefs.config.messages = "off".to_string();
    assert!(!offered(&s), "{}", s.d.status_line());
    s.d.app.prefs.config.messages = "on".to_string();
    assert!(offered(&s), "{}", s.d.status_line());
    s.d.app.prefs.writes_env = Some("off".to_string());
    assert!(!offered(&s), "{}", s.d.status_line());
    s.d.app.prefs.writes_env = None;
    assert!(offered(&s), "{}", s.d.status_line());
}

#[test]
fn the_newline_key_reads_the_same_in_the_composer_and_the_status_line() {
    // The words after `Ctrl+J`, up to the next hint or the end of the line.
    let after = |line: &str| {
        let rest = line.split("Ctrl+J ").nth(1).unwrap_or_default();
        let end = [" \u{B7}", "\u{2502}", "  "].iter().filter_map(|p| rest.find(p)).min().unwrap_or(rest.len());
        rest[..end].trim().to_string()
    };
    for lang in [Lang::En, Lang::Ko] {
        let mut s = Scripted::posting();
        s.d.app.i18n = I18n::new(lang);
        s.writing("backend");
        let screen = s.d.screen();
        let composer = screen.lines().find(|l| l.contains("\u{203A} ")).unwrap_or_default();
        let (composer, status) = (after(composer), after(&s.d.status_line()));
        assert!(!composer.is_empty(), "{screen}");
        assert_eq!(composer, status, "{lang:?}:\n{screen}");
    }
}

/// Without the kitty keyboard protocol a terminal sends `Shift+Enter` as `Enter`, which sends: in
/// Insert the composer says so, empty (on its own line) and while it holds text (on the hint
/// line), with the newline key that works there. With the protocol `Shift+Enter` is a new line:
/// no warning. While sending is off nothing is sent, so nothing warns either.
#[test]
fn the_composer_says_shift_enter_sends_only_without_the_kitty_protocol() {
    use slakio_tui::keymap::Keymap;
    let composer =
        |s: &Scripted| s.d.screen().lines().find(|l| l.contains("\u{203A} ")).unwrap_or_default().to_string();
    let mut s = Scripted::posting();
    s.writing("backend");
    // Not active: what a terminal is taken to do until it answers the protocol's query.
    assert!(!s.d.app.keymap.kitty());
    assert!(composer(&s).contains("\u{203A} Shift+Enter sends here \u{B7} Ctrl+J newline"), "{}", composer(&s));
    s.type_text("half a th");
    let hints = s.d.status_line();
    assert!(hints.contains("Enter/Shift+Enter send \u{B7} Ctrl+J newline \u{B7} Esc stop typing"), "{hints}");
    // In Korean, with text and empty.
    s.d.app.i18n = I18n::new(Lang::Ko);
    let hints = s.d.status_line();
    assert!(hints.contains("Enter/Shift+Enter \u{BCF4}\u{B0B4}\u{AE30} \u{B7} Ctrl+J"), "{hints}");
    s.keys("ctrl+u");
    let ko = "\u{C5EC}\u{AE30}\u{C11C}\u{B294} Shift+Enter\u{B3C4} \u{BCF4}\u{B0C5}\u{B2C8}\u{B2E4} \u{B7} Ctrl+J \u{C904}\u{BC14}\u{AFC8}";
    assert!(composer(&s).contains(ko), "{}", composer(&s));
    s.d.app.i18n = I18n::new(Lang::En);
    // Active: `Shift+Enter` is a new line; no warning, empty or not.
    s.d.app.keymap = Keymap::new(true);
    assert!(composer(&s).contains("\u{203A} Enter sends \u{B7} Ctrl+J newline"), "{}", composer(&s));
    assert!(!s.d.screen().contains("Shift+Enter"), "{}", s.d.screen());
    s.type_text("half a th");
    let hints = s.d.status_line();
    assert!(hints.contains("Enter send \u{B7} Ctrl+J newline \u{B7} Esc stop typing"), "{hints}");
    assert!(!s.d.screen().contains("Shift+Enter"), "{}", s.d.screen());
    // Sending off, protocol not active: `Enter` keeps the text, so does `Shift+Enter`.
    s.d.app.keymap = Keymap::new(false);
    s.d.app.prefs.config.messages = "off".to_string();
    assert!(!s.d.screen().contains("Shift+Enter"), "{}", s.d.screen());
    s.keys("ctrl+u");
    assert!(composer(&s).contains("Sending is off: Enter keeps the text"), "{}", composer(&s));
    assert!(!s.d.screen().contains("Shift+Enter"), "{}", s.d.screen());
}
