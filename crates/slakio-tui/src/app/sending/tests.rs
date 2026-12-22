use super::echo::{Check, Echo, EchoState};
use super::{Ask, Pending};
use crate::action::{Action, AppAction};
use crate::app::App;
use crate::app::dialog::Question;
use crate::theme::Theme;
use slakio_core::backend::{Capabilities, Command, Envelope, Event, Generation};
use slakio_core::i18n::{Label, Lang, Msg};
use slakio_core::model::{ClientMsgId, ConversationId, Target, Ts, WorkspaceId};
use slakio_core::outgoing::{Broadcast, OutgoingText, Typed};
use std::time::Instant;

fn echo(state: EchoState) -> Echo {
    let target = Target::Conversation { workspace: WorkspaceId::new("T1"), conversation: ConversationId::new("C1") };
    echo_at(state, target)
}

fn echo_at(state: EchoState, target: Target) -> Echo {
    let typed = Typed::new("hello");
    let text = OutgoingText::from_typed(&typed, Broadcast::Plain).unwrap();
    let (client, changed) = (ClientMsgId::from_bytes([7; 16]), Instant::now());
    let request = Generation(3);
    let (anchor, at, ended, also_channel) = (None, Ts(0), None, false);
    Echo { client, target, typed, text, request, state, anchor, at, changed, ended, also_channel }
}

#[test]
fn quit_asks_while_an_echo_is_sending_unknown_absent_or_failed() {
    let now = Instant::now();
    let cases = [
        (EchoState::Sending, true),
        (EchoState::Unknown { check: Check::Idle }, true),
        (EchoState::Absent, true),
        (EchoState::Failed { why: Msg::Label(Label::SendNotIn) }, true),
        (EchoState::Sent { ts: Ts(5), answered: Generation(3) }, false),
        (EchoState::SentUnplaced { check: Check::Idle }, false),
    ];
    for (state, asks) in cases {
        let mut app = App::new(Lang::En, Theme::terminal());
        app.sending.echoes.put(echo(state.clone()));
        app.dispatch(Action::App(AppAction::Quit), now);
        let (question, quit) = (app.question(), app.quit);
        assert_eq!((question, quit), if asks { (Some(Question::Quit), false) } else { (None, true) }, "{state:?}");
    }
}

#[test]
fn a_message_asked_about_debug_prints_no_text_or_ids() {
    let target = Target::Thread {
        workspace: WorkspaceId::new("TWORKSPACE"),
        conversation: ConversationId::new("CCHANNEL"),
        thread: Ts(1_700_000_000_000_001),
    };
    let typed = Typed::new("RECOGNISABLE @here");
    let id = ClientMsgId::from_bytes([9; 16]);
    let widest = slakio_core::outgoing::widest(&typed);
    let (confirmed, again, from_unknown, also_channel) = (Broadcast::Confirmed, Some(id), true, true);
    let pending = Pending { target, typed, widest, confirmed, again, from_unknown, also_channel };
    let printed = format!("{:?}", Ask { pending, next: vec![Question::Broadcast] });
    for never in ["RECOGNISABLE", "@here", "TWORKSPACE", "CCHANNEL", "1700000000", id.as_str()] {
        assert!(!printed.contains(never), "{never} in {printed}");
    }
    assert!(printed.contains("chars") && printed.contains("Broadcast"), "{printed}");
}

/// An app booted over a backend that posts, and a conversation it lists (a message may be sent
/// there).
fn booted(now: Instant) -> (App, Target) {
    let mut app = App::new(Lang::En, Theme::terminal());
    app.connect(Capabilities { demo: false, read_only: true, reactions: true, messages: true });
    let boot = app.take_commands(now).remove(0).id;
    let snapshot = slakio_world::World::demo().snapshot().clone();
    app.on_backend(Envelope { generation: boot, event: Event::Booted(Box::new(snapshot)) }, now);
    let c = &app.model.conversations()[0];
    let target = Target::Conversation { workspace: c.workspace.clone(), conversation: c.id.clone() };
    (app, target)
}

/// The posts `app` asked of the backend since last asked.
fn posted(app: &mut App, now: Instant) -> Vec<String> {
    let commands = app.take_commands(now).into_iter().map(|r| r.command);
    commands.filter_map(|c| if let Command::Post(p) = c { Some(p.text.wire().to_string()) } else { None }).collect()
}

#[test]
fn a_send_question_sends_the_text_as_it_was_when_it_opened_or_nothing() {
    let now = Instant::now();
    for changed in [true, false] {
        let (mut app, target) = booted(now);
        app.work.drafts.entry(&target).insert("as asked");
        let pending = Pending {
            target: target.clone(),
            typed: Typed::new("as asked"),
            widest: None,
            confirmed: Broadcast::Plain,
            again: None,
            from_unknown: false,
            also_channel: false,
        };
        app.ask_next(Ask { pending, next: vec![Question::FirstSend] }, now);
        assert_eq!(app.question(), Some(Question::FirstSend));
        if changed {
            app.work.drafts.entry(&target).insert(" and more");
        }
        app.dialog = None;
        app.answer_send(Question::FirstSend, true, now);
        let held = app.work.drafts.get(&target).map(|c| c.text().to_string());
        match changed {
            // The draft changed while asked: its yes sends nothing, and the text stays.
            true => assert_eq!((posted(&mut app, now), held.as_deref()), (vec![], Some("as asked and more"))),
            false => assert_eq!((posted(&mut app, now), held.as_deref()), (vec!["as asked".to_string()], Some(""))),
        }
    }
}

/// The same words, no one picked in them when it was asked, someone since: another message.
#[test]
fn a_yes_sends_nothing_once_someone_is_picked_in_the_words_asked_about() {
    let now = Instant::now();
    let (mut app, target) = booted(now);
    let ann = slakio_core::outgoing::Mentionable::new(&slakio_core::model::UserId::new("U0ANN")).unwrap();
    app.work.drafts.entry(&target).insert("@Ann ");
    let pending = Pending {
        target: target.clone(),
        typed: app.work.drafts.typed(&target),
        widest: None,
        confirmed: Broadcast::Plain,
        again: None,
        from_unknown: false,
        also_channel: false,
    };
    app.ask_next(Ask { pending, next: vec![Question::FirstSend] }, now);
    app.work.drafts.take(&target);
    app.work.drafts.entry(&target).insert("@an");
    assert!(app.work.drafts.entry(&target).mention(0, ann, "@Ann"));
    app.dialog = None;
    app.answer_send(Question::FirstSend, true, now);
    let draft = app.work.drafts.typed(&target);
    assert_eq!((posted(&mut app, now), draft.text(), draft.mentions().len()), (vec![], "@Ann ", 1));
}

#[test]
fn a_second_post_with_a_pending_client_msg_id_is_never_asked() {
    let now = Instant::now();
    // Booted, so a message may be sent to a conversation it lists.
    let (mut app, target) = booted(now);
    let echo = |state: EchoState| echo_at(state, target.clone());
    let id = echo(EchoState::Sending).client;
    let again = |app: &mut App| {
        let typed = Typed::new("hello");
        let confirmed = Broadcast::Plain;
        let (again, from_unknown, also_channel) = (Some(id), false, false);
        let pending =
            Pending { target: target.clone(), typed, widest: None, confirmed, again, from_unknown, also_channel };
        app.post(pending, now);
        app.take_commands(now).into_iter().filter(|r| matches!(r.command, Command::Post(_))).collect::<Vec<_>>()
    };
    // On its way, sent, or not known: never asked again with its id.
    let unknown = EchoState::Unknown { check: Check::Idle };
    let placed = EchoState::SentUnplaced { check: Check::Idle };
    for state in [EchoState::Sending, EchoState::Sent { ts: Ts(5), answered: Generation(3) }, placed, unknown] {
        app.sending.echoes.put(echo(state.clone()));
        assert!(again(&mut app).is_empty(), "{state:?}");
        assert_eq!(app.sending.echoes.get(id).map(|e| e.state.clone()), Some(state));
    }
    // Known not to be in Slack: sent again with the same id, once.
    app.sending.echoes.put(echo(EchoState::Failed { why: Msg::Label(Label::SendNotIn) }));
    let posts = again(&mut app);
    assert_eq!(posts.len(), 1);
    let Command::Post(p) = &posts[0].command else { unreachable!() };
    assert_eq!(p.client, id);
    assert!(again(&mut app).is_empty(), "now on its way");
}
