use super::echo::{Check, Echo, EchoState};
use crate::action::{Action, AppAction};
use crate::app::App;
use crate::app::dialog::Question;
use crate::theme::Theme;
use slakio_core::backend::Generation;
use slakio_core::i18n::{Label, Lang, Msg};
use slakio_core::model::{ClientMsgId, ConversationId, Target, Ts, WorkspaceId};
use slakio_core::outgoing::{Broadcast, OutgoingText, Typed};
use std::time::Instant;

fn echo(state: EchoState) -> Echo {
    let typed = Typed::new("hello");
    let text = OutgoingText::from_typed(&typed, Broadcast::Plain).unwrap();
    let target = Target::Conversation { workspace: WorkspaceId::new("T1"), conversation: ConversationId::new("C1") };
    let (client, changed) = (ClientMsgId::from_bytes([7; 16]), Instant::now());
    Echo { client, target, typed, text, request: Generation(3), state, anchor: None, changed, ended: None }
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
