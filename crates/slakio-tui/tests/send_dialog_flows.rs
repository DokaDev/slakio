//! The questions a message sent from the composer may call for: the first send in a workspace
//! asks once ("Enter now sends to Slack as you"), `Esc` sends nothing and asks again next time;
//! only `Enter` sends, never from the keys that opened the question, from pasted text, nor
//! within 300 ms of it or of any other key (a held `Enter`, `Tab`); typing on or a paste (`y`, a
//! syllable, in the keys that opened it too) closes it, sends nothing and goes into the text.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{ch, here, key, posts, sent_texts};
use ratatui::crossterm::event::{Event as Term, KeyCode};
use scripted::Scripted;
use slakio_tui::app::Mode;
use slakio_tui::app::dialog::Question;
use slakio_tui::app::sending::echo::EchoState;
use std::time::Duration;

/// Past the hold of a question whose yes sends.
const HOLD: Duration = Duration::from_millis(400);

#[test]
fn the_first_send_in_a_workspace_asks_once_and_esc_sends_nothing_and_asks_again() {
    let mut s = Scripted::asking();
    s.writing("backend");
    let ws = here(&s).workspace().clone();
    s.type_text("first");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    let screen = s.d.screen();
    assert!(screen.contains("Enter now sends to Slack as you"), "{screen}");
    assert!(screen.contains("Send this message to #backend in A company?"), "{screen}");
    assert!(screen.contains("[ Back to editing ]") && screen.contains("[ Send ]"), "{screen}");
    assert!(posts(&s).is_empty(), "nothing sent while it asks");
    // Esc: back to editing; nothing sent, the text kept, not remembered.
    s.d.now += HOLD;
    s.keys("esc");
    assert_eq!(s.d.app.question(), None);
    assert_eq!(s.d.app.mode(), Mode::Insert);
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "first");
    assert!(posts(&s).is_empty() && !s.d.app.first_send.accepted(&ws));
    // The next Enter asks again; Enter on its yes sends.
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(s.d.app.question(), None);
    assert_eq!(sent_texts(&s), ["first"]);
    assert!(s.d.app.first_send.accepted(&ws), "kept for the workspace");
    let me = s.d.app.model.me(&ws).expect("signed in").clone();
    assert_eq!(s.d.app.first_send.take_accepted(), [(ws.clone(), me)], "for the binary to write, the user's");
    // Asked once: the next one goes.
    s.type_text("second");
    s.keys("enter");
    assert_eq!(s.d.app.question(), None);
    assert_eq!(sent_texts(&s), ["first", "second"]);
    // Another workspace asks of its own.
    let other = s.d.app.model.workspaces().iter().map(|w| w.id.clone()).find(|w| *w != ws).expect("two workspaces");
    assert!(!s.d.app.first_send.accepted(&other));
    // The demo sends nothing to Slack: it never asks.
    let mut d = demo::Demo::new(120, 40);
    d.open("backend");
    d.keys("i");
    d.type_text("demo");
    d.keys("enter");
    assert_eq!(d.app.question(), None);
    // Sent: in place at once (the demo's copy came), nothing left to settle.
    let pane = d.app.focused_pane().unwrap();
    assert_eq!(pane.messages().last().map(|m| (m.own, m.text.as_str())), Some((true, "demo")), "sent");
    assert!(d.app.echoes(pane.target()).is_empty());
}

#[test]
fn a_dialog_ignores_sending_keys_for_300ms_and_keys_of_the_opening_burst() {
    let mut s = Scripted::asking();
    s.writing("backend");
    s.type_text("hold");
    // The burst that opens it: the Enter, and the jamo on the `y` key just after it (an input
    // method's commit, which joins the text).
    s.burst(vec![key(KeyCode::Enter), ch('\u{315B}')]);
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    // A held Enter every 50 ms, then Tab, then Left: each held, each holding on.
    for _ in 0..10 {
        s.d.now += Duration::from_millis(50);
        s.burst(vec![key(KeyCode::Enter)]);
    }
    s.d.now += Duration::from_millis(50);
    s.burst(vec![key(KeyCode::Tab)]);
    s.d.now += Duration::from_millis(250);
    s.burst(vec![key(KeyCode::Left)]);
    assert_eq!(s.d.app.question(), Some(Question::FirstSend), "nothing answered");
    assert!(posts(&s).is_empty());
    // 300 ms after the last: Enter sends what the question asked about.
    s.d.now += Duration::from_millis(300);
    s.burst(vec![key(KeyCode::Enter)]);
    assert_eq!(s.d.app.question(), None);
    assert_eq!(sent_texts(&s), ["hold\u{315B}"]);
    let target = here(&s);
    assert!(matches!(s.d.app.echoes(&target)[0].state, EchoState::Sending));
}

/// The broadcast question is asked, `sent` messages sent before it (nothing while it asks): the
/// screen.
fn asked_broadcast(s: &Scripted, sent: usize) -> String {
    assert_eq!(s.d.app.question(), Some(Question::Broadcast));
    assert_eq!(posts(s).len(), sent, "nothing sent while it asks");
    s.d.screen()
}

/// The words of the dialog in the middle of the screen, its rows joined (it wraps its text) and
/// each run of blank space made one.
fn dialog_words(s: &Scripted) -> String {
    let buf = s.d.buffer();
    let w = buf.area.width.saturating_sub(4).min(60);
    let left = (buf.area.width - w) / 2;
    let mut words = String::new();
    for y in 0..buf.area.height {
        let mut x = left + 1;
        while x < left + w - 1 {
            let sym = buf[(x, y)].symbol();
            words.push_str(sym);
            x += (ratatui::text::Span::raw(sym).width() as u16).max(1);
        }
        words.push(' ');
    }
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn a_broadcast_word_asks_in_every_conversation_dm_included_and_names_the_widest() {
    let mut s = Scripted::posting();
    s.writing("backend");
    // Two words: the one that notifies the most is named.
    s.type_text("ship it @here and (@EVERYONE)");
    s.keys("enter");
    let screen = asked_broadcast(&s, 0);
    assert!(screen.contains("Notify everyone?"), "{screen}");
    assert!(screen.contains("@everyone notifies everyone who can read #backend."), "{screen}");
    assert!(!screen.contains("@here notifies"), "{screen}");
    // Enter on its yes, after the hold: sent, each word as Slack's own sequence.
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(s.d.app.question(), None);
    assert_eq!(sent_texts(&s), ["ship it <!here> and (<!everyone>)"]);
    // In a DM too, with the word it has.
    s.keys("esc");
    s.writing("Minsu Kim");
    s.type_text("@channel lunch?");
    s.keys("enter");
    let screen = asked_broadcast(&s, 1);
    let said = dialog_words(&s);
    assert!(said.contains("@channel notifies everyone in this conversation with Minsu Kim."), "{screen}");
    assert!(!said.contains("every member of"), "{screen}");
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(sent_texts(&s)[1], "<!channel> lunch?");
    // A conversation shared with another organisation says so.
    s.keys("esc");
    s.writing("partner-shared");
    s.type_text("@here");
    s.keys("enter");
    let screen = asked_broadcast(&s, 2);
    assert!(screen.contains("@here notifies every member of"), "{screen}");
    assert!(screen.contains("It is shared with another organisation."), "{screen}");
    s.d.now += HOLD;
    s.keys("esc");
    // No broadcast word, no question: an address, a longer word, code.
    s.keys("ctrl+u");
    s.type_text("mail@channel.example.com @channels `@here`");
    s.keys("enter");
    assert_eq!(s.d.app.question(), None);
    assert_eq!(sent_texts(&s).len(), 3);
    // With the first send in the workspace too: one question each, the first send's first.
    let mut s = Scripted::asking();
    s.writing("backend");
    s.type_text("@channel hello");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    s.d.now += HOLD;
    s.keys("enter");
    asked_broadcast(&s, 0);
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(sent_texts(&s), ["<!channel> hello"]);
    // A group DM: the conversation with its people, never "every member of" them.
    let mut s = Scripted::posting();
    let m = &s.d.app.model;
    let group = (m.conversations().iter())
        .find(|c| matches!(c.kind, slakio_core::model::ConversationKind::GroupDm { .. }))
        .map(|c| c.name.unsanitized().to_string())
        .expect("a group DM");
    s.writing(&group);
    s.type_text("@here standup");
    s.keys("enter");
    let screen = asked_broadcast(&s, 0);
    let said = dialog_words(&s);
    assert!(said.contains("@here notifies everyone in this conversation with "), "{screen}");
    assert!(said.contains(" who is active now."), "{screen}");
    assert!(!said.contains("every member of"), "{screen}");
    // In Korean, the DM's name apart from the words around it.
    let mut s = Scripted::posting();
    s.d.app.i18n = slakio_core::i18n::I18n::new(slakio_core::i18n::Lang::Ko);
    s.writing("Minsu Kim");
    s.type_text("@everyone hi");
    s.keys("enter");
    let screen = asked_broadcast(&s, 0);
    let said = dialog_words(&s);
    assert!(said.contains("@everyone\u{C740} \u{C774} \u{B300}\u{D654}(Minsu Kim)\u{C758}"), "{screen}");
}

#[test]
fn the_broadcast_dialog_has_no_plain_text_choice_and_esc_keeps_the_text() {
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text("@channel deploy now");
    s.keys("enter");
    let screen = asked_broadcast(&s, 0);
    // Two answers: back to editing, or send and notify. No third (no "send as plain text").
    assert!(screen.contains("[ Back to editing ]") && screen.contains("[ Send and notify ]"), "{screen}");
    assert_eq!(screen.matches("[ ").count(), 2, "{screen}");
    s.d.now += HOLD;
    s.keys("tab");
    assert_eq!(s.d.app.question(), Some(Question::Broadcast), "Tab answers nothing");
    // Esc: back to editing, the text as typed, nothing sent.
    s.keys("esc");
    assert_eq!(s.d.app.question(), None);
    assert_eq!(s.d.app.mode(), Mode::Insert);
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "@channel deploy now");
    assert!(posts(&s).is_empty());
    // The next Enter asks again; Left answers nothing there, Esc goes back once more.
    s.keys("enter");
    asked_broadcast(&s, 0);
    s.d.now += HOLD;
    s.keys("left");
    asked_broadcast(&s, 0);
    s.keys("esc");
    assert_eq!(s.d.app.question(), None);
    assert!(posts(&s).is_empty());
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "@channel deploy now");
    // Asked once more and answered yes: it notifies.
    s.keys("enter");
    asked_broadcast(&s, 0);
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(sent_texts(&s), ["<!channel> deploy now"]);
    let target = here(&s);
    assert!(matches!(s.d.app.echoes(&target)[0].state, EchoState::Sending));
    assert_eq!(s.d.app.echoes(&target)[0].typed.text(), "@channel deploy now", "the typed text kept apart");
}

#[test]
fn keys_that_type_no_character_never_answer_a_send_question_and_only_enter_says_yes() {
    // The first send: the keys that move the focus and others that type no character, each
    // after a pause: none answers, and each holds the yes for 300 ms more.
    let mut s = Scripted::asking();
    s.writing("backend");
    s.type_text("note one");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    assert!(s.d.screen().contains("Enter Send \u{B7} Esc Back to editing"), "{}", s.d.screen());
    let keys = [KeyCode::Tab, KeyCode::Left, KeyCode::Right, KeyCode::Up, KeyCode::Backspace, KeyCode::Delete];
    for k in keys.map(key) {
        s.d.now += HOLD;
        s.burst(vec![k.clone()]);
        assert_eq!(s.d.app.question(), Some(Question::FirstSend), "{k:?} answers nothing");
    }
    s.d.now += Duration::from_millis(250);
    s.burst(vec![key(KeyCode::Enter)]);
    assert_eq!(s.d.app.question(), Some(Question::FirstSend), "held from the last key");
    assert!(posts(&s).is_empty());
    // A pause, then Enter: yes (the focus never left it).
    s.d.now += HOLD;
    s.burst(vec![key(KeyCode::Enter)]);
    assert_eq!(s.d.app.question(), None);
    assert_eq!(sent_texts(&s), ["note one"]);
    // A broadcast: an Enter read with an arrow before it (pasted, as a burst with a key that
    // types no character before its Enter) answers nothing; Esc goes back to editing.
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text("@here hi");
    s.keys("enter");
    asked_broadcast(&s, 0);
    s.d.now += HOLD;
    s.burst(vec![key(KeyCode::Left), key(KeyCode::Enter)]);
    asked_broadcast(&s, 0);
    s.d.now += HOLD;
    s.keys("esc");
    assert_eq!(s.d.app.question(), None);
    assert_eq!(s.d.app.mode(), Mode::Insert);
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "@here hi");
    assert!(posts(&s).is_empty());
}

/// What the focused pane's composer holds.
fn composer(s: &Scripted) -> String {
    s.d.app.focused_pane().unwrap().composer_text().to_string()
}

/// `who` typed on while a send question is open: the question is gone, nothing sent, the
/// keyboard back in the composer, the status line says so.
fn typed_on(s: &Scripted, sent: usize, who: &str) {
    assert_eq!(s.d.app.question(), None, "{who}: the question is gone");
    assert_eq!(posts(s).len(), sent, "{who}: nothing sent");
    assert_eq!(s.d.app.mode(), Mode::Insert, "{who}");
    assert!(s.d.status_line().contains("You kept writing: nothing was sent"), "{who}: {}", s.d.status_line());
}

#[test]
fn korean_typed_on_over_the_first_send_or_broadcast_question_goes_into_the_text_and_sends_nothing() {
    // The first send: Korean typed on, a syllable a key event every 150 ms, as an input method
    // commits them (U+D655 U+C778 U+D588 U+C2B5 U+B2C8).
    let mut s = Scripted::asking();
    s.writing("backend");
    s.type_text("note one ");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    let syllables = "\u{D655}\u{C778}\u{D588}\u{C2B5}\u{B2C8}";
    for c in syllables.chars() {
        s.d.now += Duration::from_millis(150);
        s.burst(vec![ch(c)]);
        typed_on(&s, 0, "first send");
    }
    assert_eq!(composer(&s), format!("note one {syllables}"), "every syllable, in order");
    // Asked again; the last syllable and an Enter in one input: the syllable goes into the
    // text, and that Enter is a new line, never a send.
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    s.d.now += HOLD;
    s.burst(vec![ch('\u{B2E4}'), key(KeyCode::Enter)]);
    typed_on(&s, 0, "first send, with an Enter");
    assert_eq!(composer(&s), format!("note one {syllables}\u{B2E4}\n"));
    // Asked once more, its yes sends the whole text, once.
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(sent_texts(&s), [format!("note one {syllables}\u{B2E4}")]);
    // A broadcast: jamo typed on (U+314B twice), the same.
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text("@here lunch");
    s.keys("enter");
    asked_broadcast(&s, 0);
    for _ in 0..2 {
        s.d.now += Duration::from_millis(150);
        s.burst(vec![ch('\u{314B}')]);
        typed_on(&s, 0, "broadcast");
    }
    assert_eq!(composer(&s), "@here lunch\u{314B}\u{314B}");
    s.d.now += HOLD;
    s.keys("enter");
    asked_broadcast(&s, 0);
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(sent_texts(&s), ["<!here> lunch\u{314B}\u{314B}"]);
}

#[test]
fn keys_typed_in_the_burst_that_opened_a_send_question_stay_in_the_text_and_nothing_is_sent() {
    // The first send, opened by the Enter of `ok`, `t` and `h` read with it.
    let mut s = Scripted::asking();
    s.writing("backend");
    s.type_text("ok");
    s.burst(vec![key(KeyCode::Enter), ch('t'), ch('h')]);
    typed_on(&s, 0, "first send");
    assert_eq!(composer(&s), "okth");
    // A broadcast, the same.
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text("@channel up");
    s.burst(vec![key(KeyCode::Enter), ch('!')]);
    typed_on(&s, 0, "broadcast");
    assert_eq!(composer(&s), "@channel up!");
    // Asked again by the next Enter, as for any message.
    s.keys("enter");
    asked_broadcast(&s, 0);
}

#[test]
fn a_paste_over_a_send_question_goes_into_the_text_and_sends_nothing() {
    // A bracketed paste 250 ms after the first send's question opened.
    let mut s = Scripted::asking();
    s.writing("backend");
    s.type_text("pasted on");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    s.d.now += Duration::from_millis(250);
    s.burst(vec![Term::Paste(" and on\nmore".to_string())]);
    typed_on(&s, 0, "bracketed paste");
    assert_eq!(composer(&s), "pasted on and on\nmore");
    // A paste without brackets, an Enter in it, over the broadcast question: every key in the
    // text, the Enter a new line.
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text("@here hi");
    s.keys("enter");
    asked_broadcast(&s, 0);
    s.d.now += HOLD;
    let pasted = " ok so".chars().map(ch).chain([key(KeyCode::Enter)]).chain("xyzw".chars().map(ch));
    s.burst(pasted.collect());
    assert_eq!(s.d.app.question(), None);
    assert!(posts(&s).is_empty());
    assert_eq!(composer(&s), "@here hi ok so\nxyzw");
}

#[test]
fn the_first_send_question_names_the_workspace_and_a_reply_as_one() {
    // A thread reply, and the workspace named: the yes is kept for it.
    let mut s = Scripted::asking();
    s.writing("long-threads");
    s.keys("esc g g enter");
    s.answer_reads();
    s.keys("i");
    assert!(matches!(here(&s), slakio_core::model::Target::Thread { .. }));
    s.type_text("a reply");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    let screen = s.d.screen();
    assert!(screen.contains("Send this thread reply to #long-threads in A company?"), "{screen}");
    s.d.now += HOLD;
    s.keys("esc");
    // In Korean too.
    s.d.app.i18n = slakio_core::i18n::I18n::new(slakio_core::i18n::Lang::Ko);
    s.keys("enter");
    let screen = s.d.screen();
    assert!(screen.contains("A company\u{C758} #long-threads"), "{screen}");
}

/// What changes while a send question is open, and what the status line then says.
type Change = (&'static str, fn(&mut Scripted), &'static str);

/// Each way a message may stop being sendable while a question about it is open.
fn changes() -> [Change; 5] {
    use slakio_core::backend::{Connection, Envelope, Event, Generation, Live};
    [
        ("messages off", |s| s.d.app.prefs.config.messages = "off".to_string(), "Sending messages is off"),
        ("writes off for the run", |s| s.d.app.prefs.writes_env = Some("off".to_string()), "switched off for this run"),
        ("network off", |s| s.d.app.set_net(false, s.d.now), "Network is off"),
        ("the backend posts no more", |s| s.d.app.backend.as_mut().unwrap().messages = false, "Read only"),
        (
            "signed out",
            |s| {
                let workspace = here(s).workspace().clone();
                let live = Live::Connection { workspace, state: Connection::SignedOut };
                s.d.app.on_backend(
                    Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) },
                    s.d.now,
                );
            },
            "Signed out",
        ),
    ]
}

#[test]
fn every_gate_is_checked_again_when_the_last_question_is_answered() {
    for (what, change, says) in changes() {
        let mut s = Scripted::posting();
        s.writing("backend");
        s.type_text("@here gated");
        s.keys("enter");
        assert_eq!(s.d.app.question(), Some(Question::Broadcast), "{what}");
        change(&mut s);
        s.d.now += HOLD;
        s.keys("enter");
        assert_eq!(s.d.app.question(), None, "{what}: answered");
        assert!(posts(&s).is_empty(), "{what}: nothing sent");
        assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "@here gated", "{what}: the text stays");
        assert!(s.d.status_line().contains(says), "{what}: {}", s.d.status_line());
    }
}

/// Without the kitty keyboard protocol the first send's question says, under what it asks, that
/// `Shift+Enter` sends here and which key makes a new line; with the protocol it says nothing of
/// the kind. Its keys and its hold stay those of every send question.
#[test]
fn the_first_send_question_says_shift_enter_sends_only_without_the_kitty_protocol() {
    use slakio_core::i18n::{I18n, Lang};
    use slakio_tui::keymap::Keymap;
    let warning = "\u{2502} Shift+Enter sends here \u{B7} Ctrl+J newline";
    for kitty in [false, true] {
        let mut s = Scripted::asking();
        s.d.app.keymap = Keymap::new(kitty);
        s.writing("backend");
        s.type_text("first");
        s.keys("enter");
        assert_eq!(s.d.app.question(), Some(Question::FirstSend));
        let screen = s.d.screen();
        assert!(screen.contains("Send this message to #backend in A company?"), "{screen}");
        // In the question's box, right under what it asks.
        let lines: Vec<&str> = screen.lines().collect();
        let asked = lines.iter().position(|l| l.contains("Send this message to #backend")).expect("asked");
        assert_eq!(lines[asked + 1].contains(warning), !kitty, "kitty {kitty}:\n{screen}");
        assert_eq!(screen.contains("Shift+Enter"), !kitty, "kitty {kitty}:\n{screen}");
        // Its keys: nothing within the hold, `Enter` after it sends.
        s.keys("enter");
        assert_eq!(s.d.app.question(), Some(Question::FirstSend), "kitty {kitty}: held");
        assert!(posts(&s).is_empty());
        s.d.now += HOLD;
        s.keys("enter");
        assert_eq!(s.d.app.question(), None);
        assert_eq!(sent_texts(&s), ["first"], "kitty {kitty}");
    }
    // In Korean.
    let mut s = Scripted::asking();
    s.d.app.i18n = I18n::new(Lang::Ko);
    s.writing("backend");
    s.type_text("first");
    s.keys("enter");
    let screen = s.d.screen();
    let ko = "\u{2502} \u{C5EC}\u{AE30}\u{C11C}\u{B294} Shift+Enter\u{B3C4} \u{BCF4}\u{B0C5}\u{B2C8}\u{B2E4} \u{B7} Ctrl+J \u{C904}\u{BC14}\u{AFC8}";
    assert!(screen.contains(ko), "{screen}");
}
