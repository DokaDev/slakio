//! The words of a question whose yes sends: what it asks about the message, and where the message
//! goes, named as the composer's divider names it ([`crate::app::model::destination`]: as the list
//! names it, through the same sanitiser, a DM's handle where its name is not the only one). The
//! first send's question also names the workspace (its yes is kept for that workspace) and says
//! when the message is a thread reply.

use crate::app::App;
use crate::app::dialog::Question;
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::Target;
use slakio_core::outgoing::BroadcastWord;

/// The title, the no and the yes of send question `q`; `None` for any other question.
pub(super) fn labels(q: Question) -> Option<(Label, Label, Label)> {
    Some(match q {
        Question::FirstSend => (Label::DialogFirstSendTitle, Label::DialogFirstSendNo, Label::DialogFirstSendYes),
        Question::Broadcast => (Label::DialogBroadcastTitle, Label::DialogBroadcastNo, Label::DialogBroadcastYes),
        Question::SendAgain => (Label::DialogSendAgainTitle, Label::DialogSendAgainNo, Label::DialogSendAgainYes),
        _ => return None,
    })
}

/// What send question `q` says of the message it asks about; `None` for any other question.
pub(super) fn text(app: &App, q: Question) -> Option<String> {
    let pending = app.sending.asking.as_ref().map(|a| &a.pending);
    let destination = pending.map(|p| app.model.destination(&app.i18n, &p.target)).unwrap_or_default();
    let name = destination.named();
    let msg = match q {
        Question::FirstSend => {
            let target = pending.map(|p| &p.target);
            let ws = target.and_then(|t| app.model.workspace(t.workspace()));
            let workspace = ws.map(|w| w.name.line().into_string()).unwrap_or_default();
            match target {
                Some(Target::Thread { .. }) => Msg::DialogFirstSendReply { name, workspace },
                _ => Msg::DialogFirstSendText { name, workspace },
            }
        }
        Question::Broadcast => {
            let said = match pending.and_then(|p| p.widest).unwrap_or(BroadcastWord::Channel) {
                BroadcastWord::Here => Msg::DialogBroadcastHere { name },
                BroadcastWord::Channel => Msg::DialogBroadcastChannel { name },
                BroadcastWord::Everyone => Msg::DialogBroadcastEveryone { name },
            };
            let said = app.i18n.msg(&said).to_string();
            return Some(match destination.shared {
                true => format!("{said} {}", app.i18n.label(Label::DialogBroadcastShared)),
                false => said,
            });
        }
        Question::SendAgain => Msg::Label(Label::DialogSendAgainText),
        _ => return None,
    };
    Some(app.i18n.msg(&msg).to_string())
}
