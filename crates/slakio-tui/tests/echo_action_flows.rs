//! Messages sent from here and not settled yet, drawn under their conversation's messages (on
//! their way, sent, not known, not there, refused), and what can be done with one: its row
//! selected (`j` past the newest message, or a click), `m` offers send again (refused or not
//! there; asked first when Slack may have it), edit (its text back in the composer), discard,
//! check again (a read) and copy, in the which-key popup and the menu (`m m`) only. Never on a
//! row not selected, never from the keys that selected it or right after it changed, and send
//! again never while messages may not be sent.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{
    answer_post, answer_recheck, ch, fail_recheck, here, key, last_client, me, newest_ts, posts, push_live, rechecks,
    refused, sent_texts, slack_message, unknown, wait,
};
use ratatui::crossterm::event::{Event as Term, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::{
    Command, Connection, Envelope, Event, FailKind, Generation, Live, Page, Request, WriteOutcome,
};
use slakio_core::model::{ClientMsgId, Target, Ts};
use slakio_tui::action::{Action, PaneAction, REGISTRY};
use slakio_tui::app::dialog::Question;
use slakio_tui::app::help::Row;
use slakio_tui::app::palette::Item;
use slakio_tui::app::sending::echo::{Check, EchoState};
use slakio_tui::app::{Mode, WHICH_KEY_DELAY};
use std::time::Duration;

/// Past the hold of a question whose yes sends, and of a row that just changed.
const HOLD: Duration = Duration::from_millis(750);

/// "not_in_channel": refused, nothing sent.
fn not_in() -> WriteOutcome {
    refused(FailKind::Api { code: "not_in_channel".to_string() })
}

/// `text` sent to backend (opened first unless its composer is written in) and answered
/// `outcome`, then out of the composer and past the hold.
fn sent(s: &mut Scripted, text: &str, outcome: WriteOutcome) -> Target {
    sent_at(s, text, outcome, None)
}

/// [`sent`], placed at `ts` when Slack's answer gives one.
fn sent_at(s: &mut Scripted, text: &str, outcome: WriteOutcome, ts: Option<Ts>) -> Target {
    if s.d.app.mode() != Mode::Insert {
        s.writing("backend");
    }
    let target = here(s);
    s.type_text(text);
    s.keys("enter");
    answer_post(s, outcome, ts);
    s.keys("esc");
    s.d.now += HOLD;
    target
}

/// The state of the message sent with `client`.
fn state_of(s: &Scripted, target: &Target, client: ClientMsgId) -> Option<EchoState> {
    s.d.app.echoes(target).into_iter().find(|e| e.client == client).map(|e| e.state.clone())
}

/// The which-key popup after `m` and its wait.
fn guide(s: &mut Scripted) -> String {
    s.keys("m");
    s.d.now += WHICH_KEY_DELAY;
    let screen = s.d.screen();
    s.keys("esc");
    screen
}

/// The labels of the menu `m m` opens on the selected row (closed again).
fn menu(s: &mut Scripted) -> Vec<(String, String)> {
    s.keys("m m");
    let rows = s.d.app.menu_rows();
    s.keys("esc");
    rows
}

/// How often `text` shows in the messages of the screen.
fn shown(s: &Scripted, text: &str) -> usize {
    s.d.screen().lines().filter(|l| l.contains(text) && !l.contains('\u{203A}')).count()
}

#[test]
fn refused_keeps_the_text_as_failed_with_send_again_and_edit() {
    let mut s = Scripted::posting();
    let target = sent(&mut s, "keep me", not_in());
    let screen = s.d.screen();
    // Under the newest message: the text, and why it was not sent.
    assert!(screen.contains("keep me"), "{screen}");
    assert!(screen.contains("Not sent: you are not in this conversation"), "{screen}");
    assert_eq!(s.d.app.selected_echo(), None, "not selected by itself");
    // `j` reaches it past the newest message, `k` goes back.
    s.keys("j");
    assert_eq!(s.d.app.selected_echo(), None, "the newest message first");
    s.keys("j");
    assert_eq!(s.d.app.selected_echo(), Some(last_client(&s)));
    s.keys("k");
    assert_eq!(s.d.app.selected_echo(), None);
    let newest = s.d.app.focused_pane().unwrap().messages().len() - 1;
    assert_eq!(s.d.app.focused_pane().unwrap().selected(), Some(newest));
    s.keys("j");
    assert_eq!(s.d.app.selected_echo(), Some(last_client(&s)));
    assert_eq!(s.d.app.focused_pane().unwrap().selected(), None, "one selection at a time");
    let guide = guide(&mut s);
    for offered in ["Send again", "Edit", "Discard", "Copy the selected messages"] {
        assert!(guide.contains(offered), "{offered} in:\n{guide}");
    }
    assert!(!guide.contains("Check again") && !guide.contains("React to message"), "{guide}");
    let menu: Vec<String> = menu(&mut s).into_iter().map(|(_, label)| label).collect();
    assert_eq!(menu, ["Send again", "Edit", "Discard", "Copy the selected messages"]);
    // Send again: the same message, once more.
    s.keys("m s");
    assert_eq!(sent_texts(&s), ["keep me", "keep me"]);
    assert_eq!(state_of(&s, &target, last_client(&s)), Some(EchoState::Sending));
    answer_post(&mut s, not_in(), None);
    s.d.now += HOLD;
    // Edit: its text back in the composer, the row gone.
    s.keys("m i");
    assert_eq!(s.d.app.mode(), Mode::Insert);
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "keep me");
    assert!(s.d.app.echoes(&target).is_empty());
    s.keys("esc");
    assert_eq!(s.d.app.selected_echo(), None);
    assert!(!s.d.screen().contains("Not sent"), "{}", s.d.screen());
}

#[test]
fn an_unsent_row_says_why_once_and_never_a_countdown() {
    use slakio_core::i18n::{I18n, Lang};
    let slow = refused(FailKind::RateLimited { retry_after: Some(Duration::from_secs(20)) });
    let cases = [
        (Lang::En, not_in(), "Not sent: you are not in this conversation"),
        (Lang::En, refused(FailKind::Api { code: "is_archived".to_string() }), "Not sent: this channel is archived"),
        (Lang::En, refused(FailKind::Network), "Not sent: could not reach Slack"),
        (Lang::En, slow.clone(), "Not sent: Slack asked to slow down"),
        (
            Lang::Ko,
            not_in(),
            "\u{BCF4}\u{B0B4}\u{C9C0} \u{C54A}\u{C74C}: \u{C774} \u{B300}\u{D654}\u{C5D0} \u{CC38}\u{C5EC}\u{D558}\u{C9C0} \u{C54A}\u{C558}\u{C2B5}\u{B2C8}\u{B2E4}",
        ),
        (
            Lang::Ko,
            slow,
            "\u{BCF4}\u{B0B4}\u{C9C0} \u{C54A}\u{C74C}: Slack\u{C774} \u{C18D}\u{B3C4}\u{B97C} \u{B2A6}\u{CDB0} \u{B2EC}\u{B77C}\u{ACE0} \u{D588}\u{C2B5}\u{B2C8}\u{B2E4}",
        ),
    ];
    for (lang, outcome, says) in cases {
        let mut s = Scripted::posting();
        s.d.app.i18n = I18n::new(lang);
        sent(&mut s, "zq why", outcome);
        let screen = s.d.screen();
        let row = screen.lines().find(|l| l.contains(says)).unwrap_or_else(|| panic!("{says:?} in:\n{screen}"));
        // The status line said that nothing was sent, and when to try again: the row does not
        // say it again, nor a countdown that would stand still on screen.
        for twice in
            ["nothing was sent", "try again in", "\u{BCF4}\u{B0B4}\u{C9C0} \u{C54A}\u{C558}", "\u{CD08} \u{B4A4}"]
        {
            assert!(!row.contains(twice), "{twice:?} in {row:?}");
        }
        // Above the status line (the last one), nowhere.
        assert!(!screen.lines().rev().skip(1).any(|l| l.contains("try again in")), "{screen}");
    }
    // The status line keeps its countdown.
    let mut s = Scripted::posting();
    sent(&mut s, "zq slow", refused(FailKind::RateLimited { retry_after: Some(Duration::from_secs(20)) }));
    assert!(s.d.status_line().contains("Slack asked to slow down: try again in 20s"), "{}", s.d.status_line());
}

#[test]
fn a_reply_refused_for_a_locked_thread_says_so_keeps_its_text_and_offers_send_again() {
    use slakio_core::i18n::{I18n, Label, Lang, Msg};
    for lang in [Lang::En, Lang::Ko] {
        let mut s = Scripted::posting();
        s.d.app.i18n = I18n::new(lang);
        s.writing("long-threads");
        s.keys("esc g g enter");
        s.answer_reads();
        s.keys("i");
        let thread = here(&s);
        assert!(matches!(thread, Target::Thread { .. }), "{thread:?}");
        s.type_text("zq locked reply");
        s.keys("enter");
        let locked = refused(FailKind::Api { code: "restricted_action_thread_locked".to_string() });
        answer_post(&mut s, locked, None);
        let client = last_client(&s);
        // The status line and the row say the thread is locked, not that posting is not allowed.
        let i18n = I18n::new(lang);
        let line = s.d.status_line();
        assert!(line.contains(i18n.label(Label::SendThreadLocked).as_str()), "{lang:?}: {line}");
        assert!(!line.contains(i18n.label(Label::SendNotAllowed).as_str()), "{lang:?}: {line}");
        let why = Msg::Label(Label::SendThreadLocked);
        assert_eq!(state_of(&s, &thread, client), Some(EchoState::Failed { why }));
        s.keys("esc");
        s.d.now += HOLD;
        // Wide enough for the thread pane to show the whole row.
        s.d.app.resize(240, 40);
        let reason = i18n.label(Label::EchoThreadLocked).to_string();
        let row = i18n.msg(&Msg::EchoFailed { reason }).to_string();
        let screen = s.d.screen();
        assert!(screen.contains(&row), "{row:?} in:\n{screen}");
        if lang == Lang::En {
            assert!(screen.contains("Not sent: this thread is locked"), "{screen}");
            assert!(line.contains("This thread is locked: nothing was sent"), "{line}");
        }
        // Its text is kept, under the thread.
        assert_eq!(s.d.app.echoes(&thread).len(), 1);
        assert_eq!(s.d.app.echoes(&thread)[0].typed.text(), "zq locked reply");
        assert!(screen.contains("zq locked reply"), "{screen}");
        assert_eq!(sent_texts(&s), ["zq locked reply"], "nothing else posted");
    }
    // Send again stays offered on its row, and sends the same reply once more, to the thread.
    let mut s = Scripted::posting();
    s.writing("long-threads");
    s.keys("esc g g enter");
    s.answer_reads();
    s.keys("i");
    let thread = here(&s);
    s.type_text("zq locked reply");
    s.keys("enter");
    answer_post(&mut s, refused(FailKind::Api { code: "restricted_action_thread_locked".to_string() }), None);
    let client = last_client(&s);
    s.keys("esc");
    s.d.now += HOLD;
    s.keys("G");
    for _ in 0..3 {
        if s.d.app.selected_echo() == Some(client) {
            break;
        }
        s.keys("j");
    }
    assert_eq!(s.d.app.selected_echo(), Some(client), "{}", s.d.screen());
    let menu: Vec<String> = menu(&mut s).into_iter().map(|(_, label)| label).collect();
    assert!(menu.iter().any(|l| l == "Send again"), "{menu:?}");
    s.keys("m s");
    assert_eq!(sent_texts(&s), ["zq locked reply", "zq locked reply"]);
    assert!(posts(&s).iter().all(|p| p.target == thread), "every post to the thread");
}

#[test]
fn unknown_never_offers_send_again_until_absent_and_absent_asks_first() {
    let mut s = Scripted::posting();
    let target = sent(&mut s, "maybe", unknown());
    let client = last_client(&s);
    assert!(s.d.screen().contains("Not sure it was sent \u{B7} checking"), "{}", s.d.screen());
    s.keys("j j");
    assert_eq!(s.d.app.selected_echo(), Some(client));
    let popup = guide(&mut s);
    assert!(!popup.contains("Send again") && popup.contains("Edit"), "{popup}");
    assert!(menu(&mut s).iter().all(|(_, l)| l != "Send again"));
    s.keys("m s");
    assert_eq!(posts(&s).len(), 1, "never sent again while it may be in Slack");
    // The read covers its time without it: not there, as far as Slack shows.
    wait(&mut s, Duration::from_secs(5));
    answer_recheck(&mut s, Vec::new(), true);
    assert_eq!(state_of(&s, &target, client), Some(EchoState::Absent));
    assert!(s.d.screen().contains("Not sent, as far as Slack shows"), "{}", s.d.screen());
    s.d.now += HOLD;
    assert!(guide(&mut s).contains("Send again"));
    // Send again asks first, and sends nothing until its yes.
    s.keys("m s");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain));
    assert!(s.d.screen().contains("Slack may already have this message. Send it again?"), "{}", s.d.screen());
    assert_eq!(posts(&s).len(), 1);
    s.d.now += HOLD;
    s.keys("esc");
    assert_eq!((s.d.app.question(), posts(&s).len()), (None, 1), "kept");
    assert_eq!(state_of(&s, &target, client), Some(EchoState::Absent));
    s.d.now += HOLD;
    s.keys("m s");
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(posts(&s).len(), 2);
    assert_eq!(posts(&s)[1].client, client, "the same message");
}

#[test]
fn send_again_reuses_the_client_msg_id() {
    let mut s = Scripted::posting();
    let target = sent(&mut s, "again please", not_in());
    let first = posts(&s);
    s.keys("j j");
    s.keys("m s");
    let all = posts(&s);
    assert_eq!(all.len(), 2, "sent again at once: it was refused, so it is not in Slack");
    assert_eq!(s.d.app.question(), None);
    assert_eq!((all[1].client, all[1].text.wire()), (first[0].client, first[0].text.wire()));
    assert_eq!(s.d.app.echoes(&target).len(), 1, "one message, sent twice");
    // A second `m s` while it is on its way sends nothing.
    s.d.now += HOLD;
    s.keys("m s");
    assert_eq!(posts(&s).len(), 2);
    let at = Ts(newest_ts(&s).0 + 1_000_000);
    answer_post(&mut s, WriteOutcome::Applied, Some(at));
    assert!(matches!(s.d.app.echoes(&target)[0].state, EchoState::Sent { .. }));
}

/// `text` (with a broadcast word) sent from #backend, its broadcast question answered yes, and
/// answered `outcome`; then out of the composer, past the hold, its row selected.
fn broadcast_sent(s: &mut Scripted, text: &str, outcome: WriteOutcome) -> (Target, ClientMsgId) {
    s.writing("backend");
    let target = here(s);
    s.type_text(text);
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::Broadcast));
    s.d.now += HOLD;
    s.keys("enter");
    answer_post(s, outcome, None);
    s.keys("esc");
    s.d.now += HOLD;
    let client = last_client(s);
    s.keys("j j");
    assert_eq!(s.d.app.selected_echo(), Some(client));
    (target, client)
}

#[test]
fn send_again_of_a_confirmed_broadcast_asks_the_broadcast_question_again() {
    // Refused: send again asks whether to notify everyone again, naming the word.
    let mut s = Scripted::posting();
    let restricted = refused(FailKind::Api { code: "restricted_action".to_string() });
    let (target, client) = broadcast_sent(&mut s, "@channel hi", restricted);
    assert_eq!(sent_texts(&s), ["<!channel> hi"]);
    s.keys("m s");
    assert_eq!(s.d.app.question(), Some(Question::Broadcast), "asked again before it goes");
    assert!(s.d.screen().contains("@channel notifies every member of #backend."), "{}", s.d.screen());
    assert_eq!(posts(&s).len(), 1, "nothing sent while it asks");
    // Esc: nothing sent, the row as it was.
    s.d.now += HOLD;
    s.keys("esc");
    assert_eq!((s.d.app.question(), posts(&s).len()), (None, 1));
    assert!(matches!(state_of(&s, &target, client), Some(EchoState::Failed { .. })), "kept as it was");
    assert_eq!(s.d.app.selected_echo(), Some(client));
    // Its yes sends it again, notifying, under its id.
    s.d.now += HOLD;
    s.keys("m s");
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(sent_texts(&s), ["<!channel> hi", "<!channel> hi"]);
    assert_eq!(last_client(&s), client);
    // Not there, as far as Slack shows: the broadcast question first, then whether to send again.
    let mut s = Scripted::posting();
    let (target, client) = broadcast_sent(&mut s, "@here standup", unknown());
    wait(&mut s, Duration::from_secs(5));
    answer_recheck(&mut s, Vec::new(), true);
    assert_eq!(state_of(&s, &target, client), Some(EchoState::Absent));
    s.d.now += HOLD;
    s.keys("m s");
    assert_eq!(s.d.app.question(), Some(Question::Broadcast));
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain));
    assert_eq!(posts(&s).len(), 1);
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(sent_texts(&s), ["<!here> standup", "<!here> standup"]);
}

#[test]
fn send_again_checks_every_gate_again_when_its_question_is_answered() {
    let mut s = Scripted::posting();
    let target = sent(&mut s, "gone?", unknown());
    let client = last_client(&s);
    wait(&mut s, Duration::from_secs(5));
    answer_recheck(&mut s, Vec::new(), true);
    s.d.now += HOLD;
    s.keys("j j m s");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain));
    // Sending switched off while it asks: its yes sends nothing, the row stays as it was.
    s.d.app.prefs.config.messages = "off".to_string();
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(s.d.app.question(), None);
    assert_eq!(posts(&s).len(), 1, "nothing sent again");
    assert_eq!(state_of(&s, &target, client), Some(EchoState::Absent));
    assert!(s.d.status_line().contains("Sending messages is off"), "{}", s.d.status_line());
}

/// The requests to read one message of `target` again that the backend got.
fn rereads(s: &Scripted, target: &Target) -> usize {
    let all = s.b.log.iter().chain(&s.b.held);
    all.filter(|r| matches!(&r.command, Command::Reread { target: t, .. } if t == target)).count()
}

#[test]
fn a_post_refused_for_a_conversation_not_read_since_signing_in_reads_it_and_sends_again() {
    // After a sign-in again the backend has read only some of the open conversations again: a
    // post to another is refused before it leaves, for that reason.
    let mut s = Scripted::posting();
    let detail = slakio_core::backend::UNREAD_CONVERSATION.to_string();
    let target = sent(&mut s, "after signing in", WriteOutcome::Refused { kind: FailKind::ReadOnly, detail });
    let client = last_client(&s);
    let screen = s.d.screen();
    assert!(screen.contains("Not sent: slakio had to read this conversation again"), "{screen}");
    assert!(!screen.contains("does not allow posting here"), "never blamed on Slack: {screen}");
    assert!(s.d.status_line().contains("slakio had to read this conversation again"), "{}", s.d.status_line());
    // Read again once, in the background: one message of it.
    assert_eq!(rereads(&s, &target), 1);
    s.answer_reads();
    // Send again sends it there, under its id.
    s.keys("j j m s");
    assert_eq!(sent_texts(&s), ["after signing in", "after signing in"]);
    assert_eq!(last_client(&s), client);
    assert_eq!(rereads(&s, &target), 1, "read once");
}

#[test]
fn edit_after_failed_restores_typed_text_and_reasks_for_channel() {
    let mut s = Scripted::posting();
    s.writing("backend");
    let target = here(&s);
    s.type_text("@channel standup <now>");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::Broadcast));
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(sent_texts(&s), ["<!channel> standup &lt;now&gt;"]);
    answer_post(&mut s, not_in(), None);
    // Something written meanwhile: the text comes after it, a blank line between.
    s.type_text("draft");
    s.keys("esc");
    s.d.now += HOLD;
    s.keys("j j m i");
    assert_eq!(s.d.app.mode(), Mode::Insert);
    let composer = s.d.app.focused_pane().unwrap().composer_text().to_string();
    assert_eq!(composer, "draft\n\n@channel standup <now>", "as typed, never as sent");
    assert!(s.d.app.echoes(&target).is_empty(), "the row goes: its text is in the composer");
    // Sent again from the composer: the broadcast is asked again.
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::Broadcast));
    s.d.now += HOLD;
    s.keys("esc");
    assert_eq!(posts(&s).len(), 1);
}

#[test]
fn edit_on_unknown_keeps_the_echo_and_sending_that_text_asks_first() {
    let mut s = Scripted::posting();
    let target = sent(&mut s, "lost?", unknown());
    let client = last_client(&s);
    s.keys("j j m i");
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "lost?");
    assert!(matches!(state_of(&s, &target, client), Some(EchoState::Unknown { .. })), "kept, and still checked");
    // Sending it asks first: Slack may have it already.
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain));
    assert_eq!(posts(&s).len(), 1);
    s.d.now += HOLD;
    s.keys("esc");
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "lost?");
    s.keys("enter");
    s.d.now += HOLD;
    s.keys("enter");
    let all = posts(&s);
    assert_eq!(all.len(), 2);
    assert_ne!(all[1].client, client, "a message of its own");
    assert!(matches!(state_of(&s, &target, client), Some(EchoState::Unknown { .. })));
    // Its read later finds the first: it is sent, as any other.
    wait(&mut s, Duration::from_secs(5));
    let mine = slack_message(Ts(newest_ts(&s).0 + 1_000_000), &me(&s, &target), "lost?", Some(client));
    answer_recheck(&mut s, vec![mine], true);
    assert!(matches!(state_of(&s, &target, client), Some(EchoState::Sent { .. })));
}

#[test]
fn edit_on_absent_and_every_edit_into_one_draft_keep_asking_before_a_send() {
    // Not there, as far as Slack shows: Edit takes the row away, and sending its text asks first.
    let mut s = Scripted::posting();
    let target = sent(&mut s, "gone?", unknown());
    wait(&mut s, Duration::from_secs(5));
    answer_recheck(&mut s, Vec::new(), true);
    assert_eq!(state_of(&s, &target, last_client(&s)), Some(EchoState::Absent));
    s.d.now += HOLD;
    s.keys("j j m i");
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "gone?");
    assert!(s.d.app.echoes(&target).is_empty(), "the row goes: its text is in the composer");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain));
    assert_eq!(posts(&s).len(), 1);
    // Back to editing keeps the mark: asked again, and its yes sends it, a message of its own.
    s.d.now += HOLD;
    s.keys("esc enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain));
    s.d.now += HOLD;
    s.keys("enter");
    let all = posts(&s);
    assert_eq!(all.len(), 2);
    assert_ne!(all[1].client, all[0].client);
    // Two messages not known taken back into one draft: one turns out sent, the other still asks.
    let mut s = Scripted::posting();
    let target = sent(&mut s, "first?", unknown());
    let first = last_client(&s);
    s.keys("i");
    sent(&mut s, "second?", unknown());
    let second = last_client(&s);
    s.keys("j j m i esc j m i");
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "first?\n\nsecond?");
    wait(&mut s, Duration::from_secs(5));
    fail_recheck(&mut s, FailKind::Network);
    let mine = slack_message(Ts(newest_ts(&s).0 + 1_000_000), &me(&s, &target), "second?", Some(second));
    answer_recheck(&mut s, vec![mine], true);
    assert!(matches!(state_of(&s, &target, first), Some(EchoState::Unknown { .. })));
    assert!(matches!(state_of(&s, &target, second), Some(EchoState::Sent { .. })));
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain), "the first may be in Slack still");
    assert_eq!(posts(&s).len(), 2);
}

#[test]
fn text_taken_from_a_row_not_known_still_asks_once_that_row_turned_out_sent() {
    let mut s = Scripted::posting();
    let target = sent(&mut s, "landed?", unknown());
    let client = last_client(&s);
    s.keys("j j m i");
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "landed?");
    // Its read finds it: sent, so the copy in the composer would be a second one.
    wait(&mut s, Duration::from_secs(5));
    let mine = slack_message(Ts(newest_ts(&s).0 + 1_000_000), &me(&s, &target), "landed?", Some(client));
    answer_recheck(&mut s, vec![mine.clone()], true);
    assert!(matches!(state_of(&s, &target, client), Some(EchoState::Sent { .. })));
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain), "Slack has it: asked first");
    assert_eq!(posts(&s).len(), 1);
    s.d.now += HOLD;
    s.keys("esc");
    // Its copy came, the row settled and gone: still asked.
    push_live(&mut s, &target, mine);
    assert_eq!(state_of(&s, &target, client), None, "settled");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain), "asked while the draft holds that text");
    assert_eq!(posts(&s).len(), 1);
    // Its yes sends it, a message of its own.
    s.d.now += HOLD;
    s.keys("enter");
    let all = posts(&s);
    assert_eq!(all.len(), 2);
    assert_ne!(all[1].client, client);
}

/// What the focused pane's composer holds.
fn composer(s: &Scripted) -> String {
    s.d.app.focused_pane().unwrap().composer_text().to_string()
}

#[test]
fn korean_typed_on_over_the_send_again_question_keeps_every_syllable_and_sends_nothing() {
    // Text taken back from a row not known, its Enter asks whether Slack may have it already.
    let mut s = Scripted::posting();
    sent(&mut s, "R4 take back", unknown());
    s.keys("j j m i");
    assert_eq!(composer(&s), "R4 take back");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain));
    // Typed on in Korean, a syllable a key event every 150 ms (U+D655 U+C778 U+D588 U+C2B5
    // U+B2C8), as an input method commits them: each one in the text, in order, none sent.
    let syllables = "\u{D655}\u{C778}\u{D588}\u{C2B5}\u{B2C8}";
    for c in syllables.chars() {
        s.d.now += Duration::from_millis(150);
        s.burst(vec![ch(c)]);
        assert_eq!(s.d.app.question(), None, "{c:?}: the question is gone");
        assert_eq!(s.d.app.mode(), Mode::Insert);
    }
    assert_eq!(posts(&s).len(), 1, "nothing more sent");
    assert_eq!(composer(&s), format!("R4 take back{syllables}"));
    assert!(s.d.status_line().contains("You kept writing: nothing was sent"), "{}", s.d.status_line());
    // After a rest, an Enter and the input method's last syllable (U+B2E4) read together: the
    // whole text goes, once (it is no longer the text taken back: not asked).
    s.d.now += HOLD;
    s.burst(vec![key(KeyCode::Enter), ch('\u{B2E4}')]);
    assert_eq!(s.d.app.question(), None);
    assert_eq!(sent_texts(&s), ["R4 take back".to_string(), format!("R4 take back{syllables}\u{B2E4}")]);
    assert_eq!(composer(&s), "");
    // A syllable and an Enter read together while it asks: the syllable in the text, and the
    // Enter a new line, never a send of the changed text.
    let mut s = Scripted::posting();
    sent(&mut s, "R5 take back", unknown());
    s.keys("j j m i enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain));
    s.d.now += HOLD;
    s.burst(vec![ch('\u{B2E4}'), key(KeyCode::Enter)]);
    assert_eq!(s.d.app.question(), None);
    assert_eq!(posts(&s).len(), 1, "nothing more sent");
    assert_eq!(composer(&s), "R5 take back\u{B2E4}\n");
}

#[test]
fn a_draft_changed_after_edit_no_longer_asks_whether_slack_has_it_and_an_unchanged_one_does() {
    // Taken back from a row not known, which then turns out sent (its row settles): the draft
    // unchanged, sending it asks.
    let mut s = Scripted::posting();
    let target = sent(&mut s, "R6 original two", unknown());
    let client = last_client(&s);
    s.keys("j j m i");
    wait(&mut s, Duration::from_secs(5));
    let mine = slack_message(Ts(newest_ts(&s).0 + 1_000_000), &me(&s, &target), "R6 original two", Some(client));
    answer_recheck(&mut s, vec![mine], true);
    assert!(matches!(state_of(&s, &target, client), Some(EchoState::Sent { .. })));
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain), "unchanged: asked");
    s.d.now += HOLD;
    s.keys("esc");
    // Blank space after it changes nothing sent: still asked.
    s.type_text(" ");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain), "the same text sent: asked");
    s.d.now += HOLD;
    s.keys("esc");
    // Cleared and written anew: a message of its own, sent at once.
    s.keys("ctrl+u");
    s.type_text("R6 brand new text");
    s.keys("enter");
    assert_eq!(s.d.app.question(), None, "a new text: not asked");
    assert_eq!(sent_texts(&s), ["R6 original two", "R6 brand new text"]);
    // Changed, then changed back: the text taken back again, so asked.
    let mut s = Scripted::posting();
    sent(&mut s, "same again?", unknown());
    s.keys("j j m i");
    s.type_text("!");
    s.keys("backspace");
    assert_eq!(composer(&s), "same again?");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain), "the text taken back again: asked");
    assert_eq!(posts(&s).len(), 1);
    // A later Edit of a row Slack may have marks the draft anew, with what it holds then.
    let mut s = Scripted::posting();
    sent(&mut s, "one?", unknown());
    s.keys("i");
    sent(&mut s, "two?", unknown());
    s.keys("j j m i");
    s.type_text(" and more");
    s.keys("esc j m i");
    assert_eq!(composer(&s), "one? and more\n\ntwo?");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain), "marked anew by the Edit");
    assert_eq!(posts(&s).len(), 2);
}

#[test]
fn a_letter_typed_after_edit_and_deleted_still_asks_before_resending_the_taken_back_text() {
    // A letter typed after the Edit and deleted again: the text taken back, so asked, none sent.
    let mut s = Scripted::posting();
    sent(&mut s, "dup me", unknown());
    s.keys("j j m i");
    s.type_text("x");
    s.keys("backspace");
    assert_eq!(composer(&s), "dup me");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain), "typed and deleted: asked");
    assert_eq!(posts(&s).len(), 1, "nothing more sent");
    // Changed for real at the Enter: a message of its own, sent at once.
    s.d.now += HOLD;
    s.keys("esc");
    s.type_text("!");
    s.keys("enter");
    assert_eq!(s.d.app.question(), None, "another text: not asked");
    assert_eq!(sent_texts(&s), ["dup me", "dup me!"]);
}

#[test]
fn typing_on_and_deleting_it_still_asks_before_resending_the_taken_back_text() {
    let mut s = Scripted::posting();
    sent(&mut s, "dup me", unknown());
    s.keys("j j m i enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain));
    // A key typed over the question closes it (nothing sent) and goes into the text; deleted
    // again, the next Enter asks again.
    s.d.now += HOLD;
    s.burst(vec![ch('y')]);
    assert_eq!(s.d.app.question(), None);
    assert_eq!(composer(&s), "dup mey");
    s.keys("backspace");
    assert_eq!(composer(&s), "dup me");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain), "typed on and deleted: asked again");
    assert_eq!(posts(&s).len(), 1, "nothing more sent");
    // Its yes sends it once, a message of its own; the mark goes with the text sent.
    s.d.now += HOLD;
    s.keys("enter");
    assert_eq!(sent_texts(&s), ["dup me", "dup me"]);
    assert_eq!(composer(&s), "");
    s.type_text("dup me");
    s.keys("enter");
    assert_eq!(s.d.app.question(), None, "written anew after the send: not asked");
    assert_eq!(posts(&s).len(), 3);
}

/// Two rows not known edited back into one draft: `A one?`, a blank line, `B two?`.
fn two_taken_back(s: &mut Scripted) {
    sent(s, "A one?", unknown());
    s.keys("i");
    sent(s, "B two?", unknown());
    s.keys("j j m i esc j m i");
    assert_eq!(composer(s), "A one?\n\nB two?");
}

#[test]
fn deleting_the_later_text_after_two_edits_still_asks_before_resending_the_first() {
    let mut s = Scripted::posting();
    two_taken_back(&mut s);
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain), "the draft right after both: asked");
    s.d.now += HOLD;
    s.keys("esc");
    // The later text's line deleted: the first text is left, so asked.
    s.keys("ctrl+u");
    assert_eq!(composer(&s), "A one?\n\n");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain), "the first text: asked");
    assert_eq!(posts(&s).len(), 2, "nothing more sent");
    // Changed for real: a message of its own, sent at once.
    s.d.now += HOLD;
    s.keys("esc backspace backspace");
    s.type_text("!");
    s.keys("enter");
    assert_eq!(s.d.app.question(), None, "another text: not asked");
    assert_eq!(sent_texts(&s), ["A one?", "B two?", "A one?!"]);
}

#[test]
fn deleting_the_earlier_text_after_two_edits_still_asks_before_resending_the_second() {
    let mut s = Scripted::posting();
    two_taken_back(&mut s);
    // The first text's line deleted: the second text is left (blank lines before it are not
    // sent), so asked.
    s.keys("up up home ctrl+k");
    assert_eq!(composer(&s), "\n\nB two?");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain), "the second text: asked");
    assert_eq!(posts(&s).len(), 2, "nothing more sent");
}

#[test]
fn an_edit_of_a_refused_row_into_a_changed_draft_keeps_what_it_took_back() {
    let mut s = Scripted::posting();
    sent(&mut s, "keep?", unknown());
    s.keys("i");
    sent(&mut s, "nope", not_in());
    // Taken back and changed, then a refused row's text after it: nothing new to ask about.
    s.keys("j j m i");
    s.type_text(" x");
    s.keys("esc j m i");
    assert_eq!(composer(&s), "keep? x\n\nnope");
    // Both deleted again: the text taken back first, so asked.
    for _ in 0.." x\n\nnope".chars().count() {
        s.keys("backspace");
    }
    assert_eq!(composer(&s), "keep?");
    s.keys("enter");
    assert_eq!(s.d.app.question(), Some(Question::SendAgain), "the text taken back: asked");
    assert_eq!(posts(&s).len(), 2, "nothing more sent");
}

#[test]
fn edit_into_a_draft_with_no_room_for_the_text_keeps_both() {
    let mut s = Scripted::posting();
    let target = sent(&mut s, "keep me", not_in());
    let client = last_client(&s);
    // A draft 39,995 characters long: the text and the blank line before it do not fit.
    s.keys("i");
    let long = "x".repeat(39_995);
    s.d.app.handle_event(Term::Paste(long.clone()), s.d.now);
    s.keys("esc");
    s.d.now += HOLD;
    s.keys("j j m i");
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), long, "the draft as it was");
    assert!(matches!(state_of(&s, &target, client), Some(EchoState::Failed { .. })), "the row stays");
    assert!(s.d.status_line().contains("No room in the composer"), "{}", s.d.status_line());
    // With room for it: in the composer, the row gone.
    s.keys("i ctrl+u esc");
    s.d.now += HOLD;
    s.keys("m i");
    assert_eq!(s.d.app.focused_pane().unwrap().composer_text(), "keep me");
    assert_eq!(state_of(&s, &target, client), None);
}

#[test]
fn m_s_acts_only_on_the_selected_failed_echo_and_has_the_first_key_guard() {
    let mut s = Scripted::posting();
    sent(&mut s, "alpha-one", not_in());
    let one = last_client(&s);
    s.keys("i");
    sent(&mut s, "bravo-two", not_in());
    let two = last_client(&s);
    // Nothing selected, or a message: nothing sent.
    s.keys("m s");
    s.keys("j m s");
    assert_eq!(posts(&s).len(), 2);
    // The key that selected the row and `m s` in one input: dropped.
    s.burst(vec![ch('j'), ch('m'), ch('s')]);
    assert_eq!(s.d.app.selected_echo(), Some(one));
    assert_eq!(posts(&s).len(), 2, "keys of the input that selected it");
    // Its own keys: only the selected row is sent again (and goes after the other).
    s.keys("m s");
    let all = posts(&s);
    assert_eq!((all.len(), all[2].client), (3, one));
    // Right after a row changed: dropped (one is refused again just now).
    answer_post(&mut s, not_in(), None);
    let refused_again = s.d.now;
    s.keys("k");
    assert_eq!(s.d.app.selected_echo(), Some(two));
    s.keys("m s");
    let all = posts(&s);
    assert_eq!((all.len(), all[3].client), (4, two), "two was refused long ago");
    s.keys("k");
    assert_eq!(s.d.app.selected_echo(), Some(one));
    s.d.now = refused_again;
    s.keys("m s");
    assert_eq!(posts(&s).len(), 4, "one changed a moment ago");
    s.d.now += HOLD;
    s.keys("m s");
    assert_eq!(posts(&s).len(), 5);
    // A click on a row selects it; Esc lets go of it.
    answer_post(&mut s, not_in(), None);
    answer_post(&mut s, not_in(), None);
    s.d.now += HOLD;
    s.keys("esc");
    assert_eq!(s.d.app.selected_echo(), None, "Esc lets go of it");
    let screen = s.d.screen();
    let (y, line) = screen.lines().enumerate().find(|(_, l)| l.contains("bravo-two")).expect("the row of two");
    let x = line.split("bravo-two").next().unwrap_or_default().chars().count() as u16 + 2;
    s.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y as u16);
    s.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y as u16);
    s.pump();
    assert_eq!(s.d.app.selected_echo(), Some(two));
    assert_eq!(s.d.app.mode(), Mode::Normal);
}

#[test]
fn m_l_checks_again_and_k_still_moves_up_in_the_menu() {
    let mut s = Scripted::posting();
    let target = sent(&mut s, "where?", unknown());
    let client = last_client(&s);
    wait(&mut s, Duration::from_secs(5));
    fail_recheck(&mut s, FailKind::Network);
    assert_eq!(state_of(&s, &target, client), Some(EchoState::Unknown { check: Check::Idle }));
    assert!(s.d.screen().contains("Not sure it was sent"), "{}", s.d.screen());
    assert!(!s.d.screen().contains("sent \u{B7} checking"), "{}", s.d.screen());
    s.d.now += HOLD;
    s.keys("j j");
    let guide = guide(&mut s);
    assert!(guide.contains("Check again"), "{guide}");
    s.keys("m l");
    assert_eq!(rechecks(&s).len(), 2, "read again at once (its end is long past)");
    assert!(matches!(state_of(&s, &target, client), Some(EchoState::Unknown { check: Check::Asked(_) })));
    assert!(s.d.screen().contains("Not sure it was sent \u{B7} checking"), "{}", s.d.screen());
    fail_recheck(&mut s, FailKind::Network);
    s.d.now += HOLD;
    // In the menu: `l` is its key; `k` is still up, `j` down.
    let rows = menu(&mut s);
    let labels: Vec<&str> = rows.iter().map(|(_, l)| l.as_str()).collect();
    assert_eq!(labels, ["Edit", "Check again", "Copy the selected messages"]);
    assert_eq!(rows[1].0, "l");
    s.keys("m m");
    let at = s.d.app.message_menu().map(|m| m.cursor).expect("the menu");
    s.keys("j");
    assert_eq!(s.d.app.message_menu().map(|m| m.cursor), Some(at + 1));
    s.keys("k");
    assert_eq!(s.d.app.message_menu().map(|m| m.cursor), Some(at), "k moves up");
    assert_eq!(rechecks(&s).len(), 2, "nothing run");
    s.keys("l");
    assert!(s.d.app.message_menu().is_none());
    assert_eq!(rechecks(&s).len(), 3);
}

#[test]
fn echo_actions_are_offered_nowhere_while_messages_are_off() {
    let is_send_again = |a: Action| a == Action::Pane(PaneAction::SendAgain);
    for off in [false, true] {
        let mut s = Scripted::posting();
        sent(&mut s, "refused", not_in());
        s.keys("j j");
        if off {
            s.d.app.prefs.config.messages = "off".to_string();
        }
        let on = !off;
        // No strip on its row.
        assert!(!s.d.screen().contains("[+]"), "{}", s.d.screen());
        let guide = guide(&mut s);
        assert_eq!(guide.contains("Send again"), on, "{guide}");
        assert!(guide.contains("Edit") && guide.contains("Discard"), "{guide}");
        assert_eq!(menu(&mut s).iter().any(|(_, l)| l == "Send again"), on);
        // The palette.
        s.keys(":");
        s.type_text("again");
        let items = s.d.app.palette_items();
        s.keys("esc");
        let listed =
            items.iter().any(|i| matches!(i, Item::Action(i) | Item::Command(i) if is_send_again(REGISTRY[*i].action)));
        assert_eq!(listed, on, "{items:?}");
        // The help.
        s.keys("?");
        s.keys("/");
        for c in "send again".chars() {
            s.d.app.handle_event(Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), s.d.now);
        }
        let rows = s.d.app.help_rows();
        let listed = rows.iter().any(|r| matches!(r, Row::Entry { action, .. } if is_send_again(*action)));
        assert_eq!(listed, on, "{rows:?}");
        s.keys("esc esc");
        // And its key sends nothing.
        s.keys("m s");
        assert_eq!(posts(&s).len(), 1 + usize::from(on));
    }
}

#[test]
fn echo_before_answer_and_answer_before_echo_show_one_message() {
    // Slack's copy comes live before its answer: one message, the late answer changes nothing.
    let mut s = Scripted::posting();
    s.writing("backend");
    let target = here(&s);
    let at = Ts(newest_ts(&s).0 + 1_000_000);
    s.type_text("first copy");
    s.keys("enter");
    assert_eq!(shown(&s, "first copy"), 1, "on its way:\n{}", s.d.screen());
    assert!(s.d.screen().contains("Sending\u{2026}"), "{}", s.d.screen());
    let mine = slack_message(at, &me(&s, &target), "first copy", Some(last_client(&s)));
    push_live(&mut s, &target, mine);
    assert_eq!(shown(&s, "first copy"), 1, "{}", s.d.screen());
    answer_post(&mut s, WriteOutcome::Applied, Some(at));
    assert_eq!(shown(&s, "first copy"), 1, "{}", s.d.screen());
    assert!(s.d.app.echoes(&target).is_empty());
    // The answer first: drawn sent until its copy comes, then in its place, once.
    let at = Ts(at.0 + 1_000_000);
    s.type_text("second copy");
    s.keys("enter");
    answer_post(&mut s, WriteOutcome::Applied, Some(at));
    assert_eq!(shown(&s, "second copy"), 1, "{}", s.d.screen());
    assert!(!s.d.screen().contains("Sending"), "{}", s.d.screen());
    let mine = slack_message(at, &me(&s, &target), "second copy", Some(last_client(&s)));
    push_live(&mut s, &target, mine);
    assert_eq!(shown(&s, "second copy"), 1, "{}", s.d.screen());
    assert!(s.d.app.echoes(&target).is_empty());
}

#[test]
fn a_page_issued_before_the_post_does_not_hide_the_sent_echo() {
    let mut s = Scripted::posting();
    s.writing("backend");
    let target = here(&s);
    let at = Ts(newest_ts(&s).0 + 1_000_000);
    s.type_text("still here");
    s.keys("enter");
    let client = last_client(&s);
    answer_post(&mut s, WriteOutcome::Applied, Some(at));
    // A page asked before the post, answered now, holding the message: it may not be in the
    // timeline that page fed, so it does not settle what was sent after it was asked.
    let mine = slack_message(at, &me(&s, &target), "still here", Some(client));
    let (complete, users, cut, cached_before) = (false, Vec::new(), false, None);
    let page = Page { target: target.clone(), messages: vec![mine], complete, users, cut, cached_before };
    s.b.push(Envelope { generation: Generation(1), event: Event::History(Box::new(page)) });
    s.pump();
    assert!(matches!(state_of(&s, &target, client), Some(EchoState::Sent { .. })));
    assert_eq!(shown(&s, "still here"), 1, "{}", s.d.screen());
}

#[test]
fn a_kept_thread_page_never_settles_a_reply_echo() {
    let mut s = Scripted::posting();
    s.writing("long-threads");
    s.keys("esc g g enter");
    s.answer_reads();
    s.keys("i");
    let thread = here(&s);
    assert!(matches!(thread, Target::Thread { .. }), "{thread:?}");
    s.type_text("a reply");
    s.keys("enter");
    let client = last_client(&s);
    let at = Ts(newest_ts(&s).0 + 1_000_000);
    answer_post(&mut s, WriteOutcome::Applied, Some(at));
    let mine = slack_message(at, &me(&s, &thread), "a reply", Some(client));
    // Live updates back: the thread is read again, and its timeline takes the page.
    let read_again = |s: &mut Scripted| {
        let state = Connection::Connected { catch_up: true };
        let live = Live::Connection { workspace: thread.workspace().clone(), state };
        s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
        s.pump();
        let again = |r: &&Request| matches!(&r.command, Command::Catchup { target: t, .. } if *t == thread);
        let i = s.b.held.iter().position(|r| again(&r)).expect("read again");
        s.b.reply(i)
    };
    // A page of the thread taken after the answer, but served from the copy kept of the thread.
    let mut answer = read_again(&mut s);
    let Event::History(page) = &mut answer.event else { panic!("a page") };
    page.messages.push(mine.clone());
    page.cached_before = Page::ALL_KEPT;
    s.b.push(answer);
    s.pump();
    assert!(matches!(state_of(&s, &thread, client), Some(EchoState::Sent { .. })), "a kept copy settles nothing");
    assert_eq!(shown(&s, "a reply"), 1, "{}", s.d.screen());
    // Read from Slack, but no timeline asked for it: it settles nothing either.
    let read = Page {
        target: thread.clone(),
        messages: vec![mine.clone()],
        complete: false,
        users: Vec::new(),
        cut: false,
        cached_before: None,
    };
    s.b.push(Envelope { generation: Generation(u64::MAX / 2 + 1), event: Event::History(Box::new(read)) });
    s.pump();
    assert!(matches!(state_of(&s, &thread, client), Some(EchoState::Sent { .. })), "a page not taken");
    assert_eq!(shown(&s, "a reply"), 1, "{}", s.d.screen());
    // Read from Slack now, and taken: settled.
    let mut answer = read_again(&mut s);
    let Event::History(page) = &mut answer.event else { panic!("a page") };
    page.messages.push(mine);
    s.b.push(answer);
    s.pump();
    assert_eq!(state_of(&s, &thread, client), None, "settled");
    assert_eq!(shown(&s, "a reply"), 1, "{}", s.d.screen());
}

#[test]
fn only_a_page_a_timeline_took_settles_an_echo() {
    let mut s = Scripted::posting();
    s.writing("backend");
    let target = here(&s);
    let at = Ts(newest_ts(&s).0 + 1_000_000);
    s.type_text("still mine");
    s.keys("enter");
    let client = last_client(&s);
    answer_post(&mut s, WriteOutcome::Applied, Some(at));
    let mine = slack_message(at, &me(&s, &target), "still mine", Some(client));
    // A page asked after the answer that no timeline waits for: the row stays, shown once.
    let (complete, users, cut, cached_before) = (false, Vec::new(), false, None);
    let page = Page { target: target.clone(), messages: vec![mine.clone()], complete, users, cut, cached_before };
    s.b.push(Envelope { generation: Generation(u64::MAX / 2), event: Event::History(Box::new(page)) });
    s.pump();
    assert!(matches!(state_of(&s, &target, client), Some(EchoState::Sent { .. })), "a page not taken");
    assert_eq!(shown(&s, "still mine"), 1, "{}", s.d.screen());
    // Live updates back: the conversation is read again, and its page, taken, holds the message.
    let state = Connection::Connected { catch_up: true };
    let live = Live::Connection { workspace: target.workspace().clone(), state };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
    let again = |r: &&Request| matches!(&r.command, Command::Catchup { target: t, .. } if *t == target);
    let i = s.b.held.iter().position(|r| again(&r)).expect("read again");
    let mut answer = s.b.reply(i);
    let Event::History(page) = &mut answer.event else { panic!("a page") };
    page.messages.push(mine);
    s.b.push(answer);
    s.pump();
    assert_eq!(state_of(&s, &target, client), None, "settled");
    assert_eq!(shown(&s, "still mine"), 1, "{}", s.d.screen());
}

/// A fixed time for the clock, after every message of the demo world.
fn later() -> Ts {
    Ts(1_900_000_000_000_000)
}

/// The screen row `text` is on (outside the composer), if any.
fn row_of(screen: &str, text: &str) -> Option<usize> {
    screen.lines().position(|l| l.contains(text) && !l.contains('\u{203A}'))
}

/// `text` sent from the composer of `target` (written in), answered applied at `at`, and its copy
/// come live: in place in the messages. The screen while it was on its way.
fn sent_in_place(s: &mut Scripted, target: &Target, text: &str, at: Ts) -> String {
    s.type_text(text);
    s.keys("enter");
    let on_its_way = s.d.screen();
    let client = last_client(s);
    answer_post(s, WriteOutcome::Applied, Some(at));
    push_live(s, target, slack_message(at, &me(s, target), text, Some(client)));
    assert!(s.d.app.echoes(target).is_empty(), "settled");
    on_its_way
}

#[test]
fn a_message_on_its_way_goes_on_its_group_and_nothing_moves_once_it_is_in_place() {
    for compact in [false, true] {
        let mut s = Scripted::posting();
        s.d.app.clock = Some(later);
        s.d.app.settings.compact = compact;
        s.writing("backend");
        let target = here(&s);
        sent_in_place(&mut s, &target, "zq first one", Ts(later().0 - 60_000_000));
        // The next one, on its way: the next line of the user's group, its state beside it.
        let sending = sent_in_place(&mut s, &target, "zq second one", Ts(later().0 - 30_000_000));
        let (first, second) = (row_of(&sending, "zq first one"), row_of(&sending, "zq second one"));
        assert_eq!(second, first.map(|r| r + 1), "compact {compact}: no picture, no name\n{sending}");
        assert!(sending.contains("zq second one \u{B7} Sending\u{2026}"), "compact {compact}:\n{sending}");
        // In place now: nothing on screen moved.
        let sent = s.d.screen();
        assert_eq!((row_of(&sent, "zq first one"), row_of(&sent, "zq second one")), (first, second), "{sent}");
        // Not known: still on the group, one row as it would be once in place (what is above
        // goes up by that row).
        s.type_text("zq third one");
        s.keys("enter");
        answer_post(&mut s, unknown(), None);
        let unsure = s.d.screen();
        let up = |r: Option<usize>| r.map(|r| r - 1);
        let rows = ["zq first one", "zq second one", "zq third one"].map(|t| row_of(&unsure, t));
        assert_eq!(rows, [up(first), up(second), second], "compact {compact}:\n{unsure}");
        assert!(unsure.contains("zq third one \u{B7} Not sure it was sent"), "{unsure}");
    }
}

#[test]
fn echo_rows_in_both_densities() {
    for compact in [false, true] {
        let mut s = Scripted::posting();
        s.d.app.clock = Some(later);
        s.d.app.resize(120, 48);
        s.d.app.settings.compact = compact;
        sent(&mut s, "Refused, and a longer text that wraps onto a second row of the pane", not_in());
        s.keys("i");
        sent(&mut s, "Not known", unknown());
        s.keys("i");
        sent(&mut s, "Not placed", WriteOutcome::Applied);
        s.keys("i");
        let at = Ts(later().0 + 60_000_000);
        sent_at(&mut s, "Sent, waiting for its copy", WriteOutcome::Applied, Some(at));
        s.keys("i");
        s.type_text("On its way");
        s.keys("enter esc");
        // The refused one selected.
        s.keys("j j");
        let name = if compact { "echo_rows_compact_120x48" } else { "echo_rows_comfortable_120x48" };
        insta::assert_snapshot!(name, s.d.snap());
        // Too many for half the rows: the ones left out are counted where they are.
        s.d.app.resize(120, 20);
        let screen = s.d.screen();
        assert!(screen.contains("more not shown"), "{screen}");
        assert!(screen.contains("Not sent: you are not in this conversation"), "the selected one stays: {screen}");
    }
}

/// While writing, the help says first how a message is sent (`Enter`; the newline key that works
/// in this terminal; a paste never sends), that only a pick mentions someone, how to list emoji and
/// that a sent one cannot be taken back, in both languages, and from the pane it lists the actions on a message sent from here. While messages
/// may not be sent it says that `Enter` keeps the text instead, and lists those actions but send
/// again (as the row's `m` guide offers them).
#[test]
fn help_lists_the_send_keys_the_echo_actions_and_that_a_sent_message_stays() {
    use slakio_core::i18n::{I18n, Lang};
    use slakio_tui::keymap::Ctx;
    let echo =
        [PaneAction::SendAgain, PaneAction::EditUnsent, PaneAction::Delete, PaneAction::CheckAgain].map(Action::Pane);
    let words = |s: &Scripted| -> Vec<String> {
        let rows = s.d.app.help_rows();
        rows.into_iter()
            .filter_map(|r| match r {
                Row::Note { ctx: Ctx::ComposerInsert, text } => Some(text),
                _ => None,
            })
            .collect()
    };
    // This terminal (no kitty keyboard protocol) sends `Shift+Enter` as `Enter`.
    let sends = "Enter and Shift+Enter send here; Ctrl+J adds a new line; a paste never sends.";
    let picks = "@ and a name lists people: only someone picked from the list is mentioned.";
    let emoji = ": and two letters list emoji for the text; a whole :name: needs no pick.";
    let stays = "A sent message can be deleted (m d); Slack cannot bring it back.";
    for off in [false, true] {
        let mut s = Scripted::posting();
        if off {
            s.d.app.prefs.config.messages = "off".to_string();
        }
        s.writing("backend");
        s.keys("f1");
        assert_eq!(s.d.app.help_origin(), Some(Ctx::ComposerInsert));
        let want: &[&str] =
            if off { &["Sending is off: Enter keeps the text", picks, emoji] } else { &[sends, picks, emoji, stays] };
        assert_eq!(words(&s), want, "off: {off}");
        let screen = s.d.screen();
        for w in want {
            assert!(screen.contains(w), "drawn: {w}\n{screen}");
        }
        // The words come first in the composer's section, and are not counted with its keys.
        let rows = s.d.app.help_rows();
        let Row::Section { ctx: Ctx::ComposerInsert, count, .. } = rows[0] else { panic!("{rows:?}") };
        assert!(matches!(&rows[1], Row::Note { .. }), "{rows:?}");
        let keys = rows.iter().filter(|r| matches!(r, Row::Entry { ctx: Ctx::ComposerInsert, .. })).count();
        assert_eq!(count, keys);
        s.keys("f1 esc");
        assert_eq!(s.d.app.mode(), Mode::Normal);
        s.keys("?");
        assert_eq!(s.d.app.help_origin(), Some(Ctx::PaneNormal));
        let listed: Vec<Action> =
            s.d.app
                .help_rows()
                .into_iter()
                .filter_map(|r| match r {
                    Row::Entry { action, .. } => Some(action),
                    _ => None,
                })
                .collect();
        // Send again sends: listed only while messages may be sent. Edit, discard and check
        // again (on this device, or a read) always.
        for a in echo {
            let shown = !off || a != Action::Pane(PaneAction::SendAgain);
            assert_eq!(listed.contains(&a), shown, "off: {off}: {a:?} in {listed:?}");
        }
        assert!(listed.contains(&Action::Pane(PaneAction::Copy)), "a message's own actions stay");
    }
    // In Korean.
    let mut s = Scripted::posting();
    s.d.app.i18n = I18n::new(Lang::Ko);
    s.writing("backend");
    s.keys("f1");
    let said = words(&s);
    assert_eq!(said.len(), 4, "{said:?}");
    assert!(said[0].contains("Shift+Enter") && said[0].contains("Ctrl+J\u{B294} \u{C904}\u{BC14}\u{AFC8}"), "{said:?}");
    assert!(said[1].contains("\u{BA58}\u{C158}"), "{said:?}");
    assert!(said[2].contains("\u{C774}\u{BAA8}\u{C9C0}"), "{said:?}");
    assert!(said[3].contains("\u{B418}\u{B3CC}\u{B9B4}"), "{said:?}");
}

/// The help's words on sending say what this terminal does with `Shift+Enter`: without the kitty
/// keyboard protocol it sends, as `Enter` does; with the protocol they are the words of every
/// terminal that tells it apart (no warning).
#[test]
fn help_says_shift_enter_sends_only_without_the_kitty_protocol() {
    use slakio_core::i18n::{I18n, Lang};
    use slakio_tui::keymap::{Ctx, Keymap};
    let first = |s: &Scripted| -> String {
        let rows = s.d.app.help_rows();
        rows.into_iter()
            .find_map(|r| match r {
                Row::Note { ctx: Ctx::ComposerInsert, text } => Some(text),
                _ => None,
            })
            .unwrap_or_default()
    };
    let cases = [
        (false, "Enter and Shift+Enter send here; Ctrl+J adds a new line; a paste never sends."),
        (true, "Enter sends; Ctrl+J adds a new line; a paste never sends."),
    ];
    for (kitty, want) in cases {
        let mut s = Scripted::posting();
        s.d.app.keymap = Keymap::new(kitty);
        s.writing("backend");
        s.keys("f1");
        assert_eq!(first(&s), want, "kitty {kitty}");
        let screen = s.d.screen();
        assert!(screen.contains(want), "kitty {kitty}: drawn\n{screen}");
        assert_eq!(screen.contains("Shift+Enter send"), !kitty, "kitty {kitty}\n{screen}");
    }
    // In Korean, without the protocol.
    let mut s = Scripted::posting();
    s.d.app.i18n = I18n::new(Lang::Ko);
    s.writing("backend");
    s.keys("f1");
    let ko = "\u{C5EC}\u{AE30}\u{C11C}\u{B294} Enter\u{C640} Shift+Enter \u{BAA8}\u{B450} \u{BCF4}\u{B0B4}\u{AE30}, Ctrl+J\u{B294} \u{C904}\u{BC14}\u{AFC8}";
    assert!(first(&s).starts_with(ko), "{}", first(&s));
}

#[test]
fn echo_actions_never_run_from_pasted_text_or_from_the_keys_of_one_syllable() {
    let mut s = Scripted::posting();
    sent(&mut s, "refused", not_in());
    s.keys("j j");
    assert_eq!(s.d.app.selected_echo(), Some(last_client(&s)));
    s.d.now += HOLD;
    // `m s` in a burst read as pasted, and in the bursts right after it: nothing sent.
    s.burst(vec![ch('m'), ch('s'), ch('m'), ch('s')]);
    assert_eq!(posts(&s).len(), 1, "pasted text");
    s.d.now += Duration::from_millis(100);
    s.burst(vec![ch('m')]);
    s.burst(vec![ch('s')]);
    assert_eq!(posts(&s).len(), 1, "the tail of pasted text");
    // A syllable whose jamo stand for `d m s` (one key event): its `m` and `s` send nothing.
    s.d.now += HOLD;
    s.burst(vec![ch('\u{C740}')]);
    assert_eq!(posts(&s).len(), 1, "the keys of one syllable");
    // `m`, then `s`, each a key of its own: sent again.
    s.d.now += HOLD;
    s.keys("m s");
    assert_eq!(posts(&s).len(), 2);
}

#[test]
fn an_echo_action_whose_m_came_with_another_key_never_runs() {
    let mut s = Scripted::posting();
    sent(&mut s, "refused", not_in());
    s.keys("j j");
    assert_eq!(s.d.app.selected_echo(), Some(last_client(&s)));
    // U+C73C (`d m`), then U+B098 (`s k`): two key events, but the `m` came with the `d`.
    s.d.now += HOLD;
    s.burst(vec![ch('\u{C73C}')]);
    s.d.now += HOLD;
    s.burst(vec![ch('\u{B098}')]);
    assert_eq!(posts(&s).len(), 1, "an `m` that came with another key");
    // Its `k` went back to the newest message; `j` selects the row again. The jamo on `m`, then
    // the one on `s`, each a key event of its own: sent again.
    s.keys("j");
    assert_eq!(s.d.app.selected_echo(), Some(last_client(&s)));
    s.d.now += HOLD;
    s.burst(vec![ch('\u{3161}')]);
    s.d.now += HOLD;
    s.burst(vec![ch('\u{3134}')]);
    assert_eq!(posts(&s).len(), 2);
}
