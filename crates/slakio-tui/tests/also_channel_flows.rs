//! A thread reply that goes to its conversation too (Slack's "Also send to #general") over a
//! scripted backend: the row under a thread's composer says whether it does, `Ctrl+T` in that
//! composer or a click on the row (pressed and let go there) turns it on or off, and it is off
//! again for the next reply once one is sent. A main pane has no such row, and `Ctrl+T` does
//! nothing there. Sent again, a reply goes where it went; taken back into the composer, only its
//! text comes back. Its own copy, pushed live for the thread and the conversation, settles it and
//! shows once in each pane, whichever of it and Slack's answer comes first.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{
    answer_post, answer_recheck, here, last_client, me, newest_ts, posts, rechecks, refused, slack_message, unknown,
    wait,
};
use ratatui::crossterm::event::{MouseButton, MouseEventKind};
use ratatui::layout::Rect;
use scripted::Scripted;
use slakio_core::backend::{Command, Connection, Envelope, Event, FailKind, Generation, Live, Request, WriteOutcome};
use slakio_core::i18n::{I18n, Label, Lang, Msg};
use slakio_core::model::{ConversationKind, Message, Target, Ts};
use slakio_tui::app::Mode;
use slakio_tui::app::dialog::Question;
use slakio_tui::app::sending::echo::EchoState;
use slakio_world::World;
use std::time::Duration;

const OFF: &str = "[ ] Also send to #long-threads";
const ON: &str = "[x] Also send to #long-threads";

/// Past the hold of a question whose yes sends, and of a row that just changed.
const HOLD: Duration = Duration::from_millis(400);

/// The thread of long-threads' first message open beside it, its replies in, its composer
/// written in: that thread.
fn replying(s: &mut Scripted) -> Target {
    replying_after(s, "g g")
}

/// [`replying`], to the thread of the message `keys` select in long-threads.
fn replying_after(s: &mut Scripted, keys: &str) -> Target {
    s.writing("long-threads");
    s.keys(&format!("esc {keys} enter"));
    s.answer_reads();
    s.keys("i");
    let thread = here(s);
    assert!(matches!(thread, Target::Thread { .. }), "{thread:?}");
    thread
}

/// The conversation `thread` is in.
fn conversation_of(thread: &Target) -> Target {
    Target::Conversation { workspace: thread.workspace().clone(), conversation: thread.conversation().clone() }
}

/// The row under the focused pane's composer, while it is drawn.
fn also_row(s: &Scripted) -> Option<Rect> {
    s.d.app.also_row(s.d.app.focused_pane().expect("a pane").handle())
}

/// Press the left button at `at` and let it go at `to`.
fn press(s: &mut Scripted, at: (u16, u16), to: (u16, u16)) {
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), at.0, at.1);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), to.0, to.1);
    s.pump();
}

/// "not_in_channel": refused, nothing sent.
fn not_in() -> WriteOutcome {
    refused(FailKind::Api { code: "not_in_channel".to_string() })
}

/// The focused pane's row of the message sent last selected (`j` past the newest message), past
/// the hold of a row just selected.
fn select_sent(s: &mut Scripted) {
    s.keys("G");
    for _ in 0..5 {
        if s.d.app.selected_echo().is_some() {
            s.d.now += HOLD;
            return;
        }
        s.keys("j");
    }
    panic!("no row of a message sent: {}", s.d.screen());
}

#[test]
fn ctrl_t_and_a_click_toggle_also_send_to_channel_and_it_resets_after_send() {
    let mut s = Scripted::posting();
    let thread = replying(&mut s);
    assert!(s.d.screen().contains(OFF), "{}", s.d.screen());
    assert!(!s.d.app.also_channel(&thread));
    // Under the composer, out of the messages: what keeps clear of the composer keeps clear of it.
    let row = also_row(&s).expect("the row under the thread's composer");
    let messages = s.d.app.message_area(s.d.app.focused_pane().unwrap().handle()).unwrap();
    assert!(row.y >= messages.bottom() + 2, "{row:?} under the divider and the composer of {messages:?}");
    // `Ctrl+T`: on, and it says so.
    s.keys("ctrl+t");
    assert!(s.d.app.also_channel(&thread));
    assert!(s.d.screen().contains(ON), "{}", s.d.screen());
    // A click on the row: off again, the composer still written in.
    let on_row = (row.x + 6, row.y);
    let off_row = (row.x + 6, messages.bottom() - 2);
    press(&mut s, on_row, on_row);
    assert!(!s.d.app.also_channel(&thread) && s.d.screen().contains(OFF), "{}", s.d.screen());
    assert_eq!(s.d.app.mode(), Mode::Insert, "a press on the row keeps the composer written in");
    // Pressed on the row and let go off it: nothing.
    press(&mut s, on_row, off_row);
    assert!(!s.d.app.also_channel(&thread));
    // Pressed off it (a message: out of the composer) and let go on it: nothing either.
    press(&mut s, off_row, on_row);
    assert!(!s.d.app.also_channel(&thread));
    s.keys("i");
    // Clicked again: on. The reply goes to the conversation too.
    press(&mut s, on_row, on_row);
    assert!(s.d.app.also_channel(&thread) && s.d.screen().contains(ON));
    s.type_text("to both");
    s.keys("enter");
    let sent = posts(&s);
    assert_eq!((sent.len(), &sent[0].target, sent[0].also_channel), (1, &thread, true));
    // Off again once sent: the next reply goes to the thread only.
    assert!(!s.d.app.also_channel(&thread) && s.d.screen().contains(OFF), "{}", s.d.screen());
    s.type_text("thread only");
    s.keys("enter");
    let sent = posts(&s);
    assert_eq!((sent.len(), &sent[1].target, sent[1].also_channel), (2, &thread, false));
}

#[test]
fn ctrl_t_in_a_main_pane_does_nothing_and_no_post_there_carries_reply_broadcast() {
    let mut s = Scripted::posting();
    s.writing("backend");
    let main = here(&s);
    s.keys("ctrl+t");
    assert!(!s.d.app.also_channel(&main));
    assert_eq!(also_row(&s), None, "no row under a conversation's composer");
    assert!(!s.d.screen().contains("Also send to"), "{}", s.d.screen());
    assert!(!s.d.status_line().contains("Ctrl+T"), "not offered: {}", s.d.status_line());
    s.type_text("hello");
    s.keys("enter");
    assert_eq!((posts(&s).len(), posts(&s)[0].also_channel), (1, false));
    // Beside a thread whose reply goes to its conversation too, offered there: the main pane's
    // message still goes to the conversation alone.
    let mut s = Scripted::posting();
    let thread = replying(&mut s);
    // Offered last on the hint line, where it has room.
    s.d.app.resize(160, 40);
    assert!(s.d.status_line().contains("Esc stop typing \u{b7} Ctrl+T also send"), "{}", s.d.status_line());
    s.keys("ctrl+t esc ctrl+h i ctrl+t");
    let main = here(&s);
    assert_eq!(main, conversation_of(&thread));
    assert!(s.d.app.also_channel(&thread) && !s.d.app.also_channel(&main));
    assert_eq!(also_row(&s), None);
    s.type_text("to the channel");
    s.keys("enter");
    assert_eq!((&posts(&s)[0].target, posts(&s)[0].also_channel), (&main, false));
    assert!(s.d.app.also_channel(&thread), "the thread's stays as it was");
}

#[test]
fn send_again_of_a_failed_broadcast_reply_keeps_it_and_edit_does_not() {
    let mut s = Scripted::posting();
    let thread = replying(&mut s);
    s.keys("ctrl+t");
    s.type_text("both ways");
    s.keys("enter");
    answer_post(&mut s, not_in(), None);
    let client = last_client(&s);
    assert!(s.d.app.echoes(&thread)[0].also_channel, "kept as it was sent");
    assert!(!s.d.app.also_channel(&thread), "the composer's is off again");
    s.keys("esc");
    s.d.now += HOLD;
    // Send again: the same reply, to the conversation too again.
    select_sent(&mut s);
    s.keys("m s");
    let sent = posts(&s);
    assert_eq!(sent.len(), 2);
    assert!(sent[1].also_channel && sent[1].client == client && sent[1].target == thread, "{:?}", sent[1]);
    answer_post(&mut s, not_in(), None);
    s.d.now += HOLD;
    // The composer's turned on meanwhile; Edit brings back the text only: off, to the thread.
    s.keys("i ctrl+t esc");
    assert!(s.d.app.also_channel(&thread));
    s.d.now += HOLD;
    select_sent(&mut s);
    s.keys("m i");
    assert_eq!(s.d.app.mode(), Mode::Insert);
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "both ways");
    assert!(!s.d.app.also_channel(&thread) && s.d.screen().contains(OFF), "{}", s.d.screen());
    s.keys("enter");
    let sent = posts(&s);
    assert_eq!(sent.len(), 3);
    assert!(!sent[2].also_channel && sent[2].client != client, "{:?}", sent[2]);
}

/// `text` in a reply to `thread` (written in), `Ctrl+T` first when `also`, sent and answered
/// `outcome`.
fn reply_answered(s: &mut Scripted, text: &str, also: bool, outcome: WriteOutcome) {
    if also {
        s.keys("ctrl+t");
    }
    s.type_text(text);
    s.keys("enter");
    answer_post(s, outcome, None);
}

#[test]
fn an_unsent_reply_also_sent_to_the_conversation_says_so_on_its_row_and_in_the_send_again_question() {
    for lang in [Lang::En, Lang::Ko] {
        let i18n = I18n::new(lang);
        let mut s = Scripted::posting();
        s.d.app.i18n = I18n::new(lang);
        let thread = replying(&mut s);
        // Refused: one sent to the conversation too, one to the thread only.
        reply_answered(&mut s, "both ways", true, not_in());
        reply_answered(&mut s, "thread only", false, not_in());
        // Not there as far as Slack shows: one sent to the conversation too.
        reply_answered(&mut s, "maybe both", true, unknown());
        wait(&mut s, Duration::from_secs(5));
        answer_recheck(&mut s, Vec::new(), true);
        assert_eq!(s.d.app.echoes(&thread)[2].state, EchoState::Absent);
        // The thread pane zoomed, wide enough for the whole rows.
        s.keys("esc z");
        s.d.now += HOLD;
        s.d.app.resize(160, 40);
        let screen = s.d.screen();
        let mark = i18n.msg(&Msg::EchoAlsoTo { name: "#long-threads".to_string() }).to_string();
        let failed = i18n.msg(&Msg::EchoFailed { reason: i18n.label(Label::EchoNotIn).to_string() }).to_string();
        let absent = i18n.label(Label::EchoAbsent).to_string();
        let shows = |words: &str| screen.matches(words).count();
        let (marked, absent_marked) = (format!("{failed} \u{B7} {mark}"), format!("{absent} \u{B7} {mark}"));
        let masked = demo::mask_hangul(&screen);
        assert_eq!((shows(&failed), shows(&marked), shows(&absent_marked)), (2, 1, 1), "{lang:?}:\n{masked}");
        if lang == Lang::En {
            assert!(screen.contains("Not sent: you are not in this conversation \u{B7} also to #long-threads"));
            assert!(screen.contains("Not sent, as far as Slack shows \u{B7} also to #long-threads"));
        }
        // `m s` on the one not there asks first, and says it goes to the conversation too.
        let maybe = s.d.app.echoes(&thread)[2].client;
        select_sent(&mut s);
        for _ in 0..2 {
            if s.d.app.selected_echo() != Some(maybe) {
                s.keys("j");
            }
        }
        assert_eq!(s.d.app.selected_echo(), Some(maybe), "{masked}");
        s.d.now += HOLD;
        s.keys("m s");
        assert_eq!(s.d.app.question(), Some(Question::SendAgain));
        let asked = s.d.screen();
        let text = i18n.label(Label::DialogSendAgainTextAlso).to_string();
        for line in slakio_tui::text::wrap(&text, 56, 6).0 {
            assert!(asked.contains(line.trim_end()), "{lang:?}: {line:?} in\n{}", demo::mask_hangul(&asked));
        }
        if lang == Lang::En {
            assert_eq!(text, "Slack may already have this message. Send it again? It also goes to the conversation.");
        }
        s.d.now += HOLD;
        s.keys("enter");
        assert!(posts(&s)[3].also_channel, "sent again as it was sent");
    }
    // A group DM's thread: to the conversation, as its row under the composer says.
    let mut s = group_dm();
    replying(&mut s);
    reply_answered(&mut s, "both ways", true, not_in());
    s.keys("esc z");
    s.d.app.resize(160, 40);
    let screen = s.d.screen();
    assert!(screen.contains("you are not in this conversation \u{B7} also to the conversation"), "{screen}");
}

#[test]
fn a_reply_also_sent_refused_where_posting_is_not_allowed_says_to_try_without_also_send() {
    let not_allowed = || refused(FailKind::Api { code: "restricted_action".to_string() });
    for lang in [Lang::En, Lang::Ko] {
        let i18n = I18n::new(lang);
        let mut s = Scripted::posting();
        s.d.app.i18n = I18n::new(lang);
        s.d.app.resize(200, 40);
        let thread = replying(&mut s);
        let (plain, without) = (Label::SendNotAllowed, Label::SendNotAllowedAlso);
        let said = |s: &Scripted, l: Label| s.d.status_line().contains(i18n.label(l).as_str());
        // To the thread only: posting is not allowed, as for any message.
        reply_answered(&mut s, "thread only", false, not_allowed());
        assert!(said(&s, plain) && !said(&s, without), "{lang:?}: {}", demo::mask_hangul(&s.d.status_line()));
        // Also sent to the conversation: maybe that part only; the status line and the row say
        // to try without it.
        reply_answered(&mut s, "both ways", true, not_allowed());
        assert!(said(&s, without), "{lang:?}: {}", demo::mask_hangul(&s.d.status_line()));
        let why = Msg::Label(without);
        assert_eq!(s.d.app.echoes(&thread)[1].state, EchoState::Failed { why });
        s.keys("esc z");
        let row = i18n.msg(&Msg::EchoFailed { reason: i18n.label(without).to_string() }).to_string();
        let screen = s.d.screen();
        assert!(screen.contains(&row), "{lang:?}: {row:?} in\n{}", demo::mask_hangul(&screen));
    }
    let en = I18n::new(Lang::En);
    assert_eq!(en.label(Label::SendNotAllowedAlso), "Slack does not allow posting here: try without Also send");
}

#[test]
fn the_first_send_question_says_a_reply_goes_to_the_conversation_too_and_no_keeps_it_on() {
    let mut s = Scripted::asking();
    let thread = replying(&mut s);
    s.keys("ctrl+t");
    s.type_text("a reply");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    assert!(s.d.screen().contains("also goes to the conversation."), "{}", s.d.screen());
    // No: nothing sent, the text and the choice kept for the next `Enter`.
    s.d.now += HOLD;
    s.keys("esc");
    assert!(posts(&s).is_empty() && s.d.app.also_channel(&thread));
    // Turned off: the question says nothing of the conversation.
    s.keys("ctrl+t enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    assert!(!s.d.screen().contains("also goes"), "{}", s.d.screen());
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!((posts(&s).len(), posts(&s)[0].also_channel), (1, false));
}

/// `m` comes live as a reply in `thread` that shows in its conversation too.
fn push_broadcast(s: &mut Scripted, thread: &Target, m: Message) {
    let Target::Thread { workspace, conversation, thread } = thread.clone() else { panic!("a thread") };
    let (broadcast, changed, mention, users) = (true, false, false, Vec::new());
    let live =
        Live::Message { workspace, conversation, thread: Some(thread), broadcast, changed, mention, message: m, users };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
}

/// The replies counted on the message at `root` in the pane showing `target`.
fn replies(s: &Scripted, target: &Target, root: Ts) -> u32 {
    let pane = s.d.app.pane_showing(target).expect("shown");
    let m = pane.messages().iter().find(|m| m.ts == root).expect("the thread's own message there");
    m.thread.map_or(0, |t| t.replies)
}

/// How often the message at `ts` is among the messages of the pane showing `target`.
fn held(s: &Scripted, target: &Target, ts: Ts) -> usize {
    s.d.app.pane_showing(target).expect("shown").messages().iter().filter(|m| m.ts == ts).count()
}

#[test]
fn a_broadcast_reply_shows_once_in_each_pane_and_counts_once_whichever_comes_first() {
    for frame_first in [true, false] {
        let mut s = Scripted::posting();
        // A thread short enough to hold its own message whole: the second message's.
        let thread = replying_after(&mut s, "g g j");
        let main = conversation_of(&thread);
        let Target::Thread { thread: root, .. } = thread else { unreachable!() };
        let before = (replies(&s, &main, root), replies(&s, &thread, root));
        s.keys("ctrl+t");
        s.type_text("to both panes");
        s.keys("enter");
        let client = last_client(&s);
        let newest = (s.d.app.pane_showing(&main).unwrap().messages().iter().map(|m| m.ts)).max().unwrap();
        let ts = Ts(newest.max(newest_ts(&s)).0 + 1_000_000);
        let mine = slack_message(ts, &me(&s, &thread), "to both panes", Some(client));
        if frame_first {
            push_broadcast(&mut s, &thread, mine.clone());
            answer_post(&mut s, WriteOutcome::Applied, Some(ts));
        } else {
            answer_post(&mut s, WriteOutcome::Applied, Some(ts));
            // Until its copy comes: a row in the thread, nothing in the conversation.
            assert!(matches!(s.d.app.echoes(&thread)[0].state, EchoState::Sent { .. }));
            assert_eq!((held(&s, &main, ts), held(&s, &thread, ts)), (0, 0));
            push_broadcast(&mut s, &thread, mine.clone());
        }
        let case = if frame_first { "frame first" } else { "answer first" };
        assert!(s.d.app.echoes(&thread).is_empty(), "{case}: settled by its own copy");
        assert_eq!((held(&s, &main, ts), held(&s, &thread, ts)), (1, 1), "{case}: once in each pane");
        let thread_screen = s.d.screen().matches("to both panes").count();
        assert!(thread_screen >= 1, "{case}: {}", s.d.screen());
        // The thread's own message counts it once in each pane, the frame said twice too.
        let once = (before.0 + 1, before.1 + 1);
        assert_eq!((replies(&s, &main, root), replies(&s, &thread, root)), once, "{case}");
        push_broadcast(&mut s, &thread, mine.clone());
        assert_eq!((replies(&s, &main, root), replies(&s, &thread, root)), once, "{case}: again");
        assert_eq!((held(&s, &main, ts), held(&s, &thread, ts)), (1, 1), "{case}: again");
        // Pages read later hold it: the conversation's as a message of its own (no thread of its
        // own), the thread's as a reply. Still one in each.
        let state = Connection::Connected { catch_up: true };
        let live = Live::Connection { workspace: main.workspace().clone(), state };
        s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
        s.pump();
        for target in [&main, &thread] {
            let again = |r: &Request| matches!(&r.command, Command::Catchup { target: t, .. } if t == target);
            let Some(i) = s.b.held.iter().position(again) else {
                assert!(target != &main, "{case}: the conversation read again");
                continue;
            };
            let mut answer = s.b.reply(i);
            let Event::History(page) = &mut answer.event else { panic!("a page") };
            page.messages.push(mine.clone());
            s.b.push(answer);
        }
        s.pump();
        s.answer_reads();
        assert_eq!((held(&s, &main, ts), held(&s, &thread, ts)), (1, 1), "{case}: after a page");
        assert_eq!(posts(&s).len(), 1, "{case}: sent once");
    }
}

#[test]
fn a_broadcast_reply_not_known_to_have_arrived_is_found_among_its_threads_replies() {
    let mut s = Scripted::posting();
    let thread = replying(&mut s);
    s.keys("ctrl+t");
    s.type_text("maybe both");
    s.keys("enter");
    answer_post(&mut s, unknown(), None);
    wait(&mut s, Duration::from_secs(5));
    let asked = rechecks(&s);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, thread, "read in its thread's replies");
    let at = Ts(newest_ts(&s).0 + 1_000_000);
    let mine = slack_message(at, &me(&s, &thread), "maybe both", Some(last_client(&s)));
    answer_recheck(&mut s, vec![mine], true);
    let state = s.d.app.echoes(&thread)[0].state.clone();
    assert!(matches!(state, EchoState::Sent { ts, .. } if ts == at), "{state:?}");
    assert_eq!(posts(&s).len(), 1, "never sent again by itself");
}

/// [`Scripted::posting`], long-threads a group DM of three.
fn group_dm() -> Scripted {
    let mut snapshot = World::demo().snapshot().clone();
    let ws = snapshot.conversations.iter().find(|c| c.name == "long-threads").unwrap().workspace.clone();
    let users: Vec<_> = snapshot.users.iter().filter(|u| u.workspace == ws).take(3).map(|u| u.id.clone()).collect();
    let c = snapshot.conversations.iter_mut().find(|c| c.name == "long-threads").unwrap();
    c.kind = ConversationKind::GroupDm { users };
    let mut s = Scripted::booted(true, Some(snapshot));
    s.b.caps.messages = true;
    s.d.app.backend = Some(s.b.caps);
    s.accept_first_sends();
    s
}

#[test]
fn the_row_names_the_conversation_as_the_divider_does_cut_when_narrow_and_in_korean() {
    let mut s = Scripted::posting();
    replying(&mut s);
    // At 80 columns the thread's composer has 29: cut with `…`.
    s.d.app.resize(80, 24);
    assert!(s.d.screen().contains("[ ] Also send to #long-threa\u{2026} \u{2502}"), "{}", s.d.screen());
    s.d.app.resize(120, 40);
    s.d.app.i18n = I18n::new(Lang::Ko);
    // `#long-threads` with the particle right after it, then "send" (escaped: no Hangul here).
    let ko = "[ ] #long-threads\u{C5D0}\u{B3C4} \u{BCF4}\u{B0B4}\u{AE30}";
    assert!(s.d.screen().contains(ko), "{}", demo::mask_hangul(&s.d.screen()));
    // A group DM's thread: the conversation, not a channel.
    let mut s = group_dm();
    replying(&mut s);
    // Whole where the thread pane is wide enough, cut where it is not.
    assert!(s.d.screen().contains("[ ] Also send to the conversat\u{2026}"), "{}", s.d.screen());
    s.d.app.resize(160, 40);
    assert!(s.d.screen().contains("[ ] Also send to the conversation"), "{}", s.d.screen());
    // Its hint names no channel either, in neither language.
    let hint = s.d.status_line();
    assert!(hint.contains("Ctrl+T also send") && !hint.contains("channel"), "{hint}");
    let ko = I18n::new(Lang::Ko).label(Label::HintAlsoChannel).to_string();
    assert!(!ko.contains("\u{CC44}\u{B110}"), "{}", demo::mask_hangul(&ko));
    s.keys("ctrl+t");
    assert!(s.d.screen().contains("[x] Also send to the conversation"), "{}", s.d.screen());
}

#[test]
fn the_ctrl_t_hint_shows_only_beside_the_newline_and_stop_keys_never_in_place_of_them() {
    for lang in [Lang::En, Lang::Ko] {
        let mut s = Scripted::posting();
        replying(&mut s);
        s.d.app.i18n = I18n::new(lang);
        for (w, h) in [(80, 24), (100, 30), (120, 40), (140, 40), (160, 40)] {
            s.d.app.resize(w, h);
            let line = s.d.status_line();
            let shown = demo::mask_hangul(&line);
            // Enter sends here: the newline key and the way out matter more than the toggle.
            assert!(
                !line.contains("Ctrl+T") || (line.contains("Ctrl+J") && line.contains("Esc")),
                "{lang:?} {w}: {shown}"
            );
        }
        // Where there is room for all of them, it is offered.
        s.d.app.resize(200, 50);
        assert!(s.d.status_line().contains("Ctrl+T"), "{lang:?}: {}", demo::mask_hangul(&s.d.status_line()));
    }
}

#[test]
fn each_ctrl_t_or_click_on_the_row_says_where_the_reply_goes_in_the_rows_words_in_english_and_korean() {
    for lang in [Lang::En, Lang::Ko] {
        let i18n = I18n::new(lang);
        let on = i18n.msg(&Msg::ComposerAlsoOn { name: "#long-threads".to_string() }).to_string();
        let off = i18n.label(Label::ComposerAlsoOff).to_string();
        let mut s = Scripted::posting();
        s.d.app.i18n = I18n::new(lang);
        replying(&mut s);
        let row = also_row(&s).expect("the row");
        let said = |s: &Scripted, words: &str| {
            let line = s.d.status_line();
            assert!(line.contains(words), "{lang:?}: {words:?} in {}", demo::mask_hangul(&line));
        };
        s.keys("ctrl+t");
        said(&s, &on);
        s.keys("ctrl+t");
        said(&s, &off);
        press(&mut s, (row.x + 6, row.y), (row.x + 6, row.y));
        said(&s, &on);
        press(&mut s, (row.x + 6, row.y), (row.x + 6, row.y));
        said(&s, &off);
    }
    assert_eq!(
        I18n::new(Lang::En).msg(&Msg::ComposerAlsoOn { name: "#general".to_string() }).to_string(),
        "This reply also goes to #general"
    );
    // A group DM's: the conversation, as its row says.
    let mut s = group_dm();
    replying(&mut s);
    s.keys("ctrl+t");
    assert!(s.d.status_line().contains("This reply also goes to the conversation"), "{}", s.d.status_line());
    s.keys("ctrl+t");
    assert!(s.d.status_line().contains("This reply goes to the thread only"), "{}", s.d.status_line());
}

#[test]
fn while_on_the_row_stays_in_a_low_pane_under_a_long_reply_the_composer_scrolling_instead() {
    let mut s = Scripted::posting();
    let thread = replying(&mut s);
    s.keys("ctrl+t");
    s.type_text("line-1");
    for line in ["line-2", "line-3", "line-4", "line-5"] {
        s.keys("ctrl+j");
        s.type_text(line);
    }
    // Five lines and the row need nine rows inside the border: as low as the screen goes (seven)
    // and one row higher, the composer gives up lines and the row stays, the line written in in
    // view.
    for (height, lines) in [(10, 3), (11, 4), (12, 5)] {
        s.d.app.resize(120, height);
        let screen = s.d.screen();
        let row = also_row(&s).unwrap_or_else(|| panic!("{height} rows: no row\n{screen}"));
        assert!(screen.contains(ON), "{height} rows:\n{screen}");
        let messages = s.d.app.message_area(s.d.app.focused_pane().unwrap().handle()).unwrap();
        assert_eq!(row.y - messages.bottom() - 1, lines, "{height} rows: the composer's lines\n{screen}");
        assert!(screen.contains("line-5"), "{height} rows:\n{screen}");
        assert_eq!(screen.contains("line-1"), lines == 5, "{height} rows: scrolled\n{screen}");
    }
    // Sent whole, where the row says.
    s.d.app.resize(120, 40);
    s.keys("enter");
    let sent = posts(&s);
    assert_eq!((sent.len(), &sent[0].target, sent[0].also_channel), (1, &thread, true));
    assert_eq!(sent[0].text.wire().to_string(), "line-1\nline-2\nline-3\nline-4\nline-5");
}

#[test]
fn a_thread_whose_composer_takes_no_text_has_no_row() {
    // A backend that posts nothing: the thread's composer is read only.
    let mut s = Scripted::booted(true, None);
    s.d.list_cursor_on("long-threads");
    s.keys("enter");
    s.answer_reads();
    s.keys("g g enter");
    s.answer_reads();
    assert!(matches!(here(&s), Target::Thread { .. }));
    assert_eq!(also_row(&s), None);
    assert!(!s.d.screen().contains("Also send to"), "{}", s.d.screen());
    s.keys("ctrl+t");
    assert!(!s.d.app.also_channel(&here(&s)));
}
