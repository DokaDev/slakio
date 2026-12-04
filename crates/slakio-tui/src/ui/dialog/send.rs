//! The words of a question whose yes sends: what it asks about the message, and where the message
//! goes, named as the composer's divider names it ([`crate::app::model::destination`]: as the list
//! names it, through the same sanitiser, a DM's handle where its name is not the only one). The
//! first send's question also names the workspace (its yes is kept for that workspace) and says
//! when the message is a thread reply, and when that reply goes to its conversation too (as the
//! question before a send of what Slack may already have does); the broadcast question speaks of
//! a DM's people as everyone in the conversation, not as its members.

use crate::app::App;
use crate::app::dialog::Question;
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::{Conversation, Target};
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
            let also = pending.is_some_and(|p| p.also_channel);
            match target {
                Some(Target::Thread { .. }) if also => Msg::DialogFirstSendReplyAlso { name, workspace },
                Some(Target::Thread { .. }) => Msg::DialogFirstSendReply { name, workspace },
                _ => Msg::DialogFirstSendText { name, workspace },
            }
        }
        Question::Broadcast => {
            // A DM (or a group DM) has no members to speak of: everyone in the conversation.
            let dm = pending.and_then(|p| app.model.target(&p.target)).is_some_and(Conversation::is_dm);
            let said = match (pending.and_then(|p| p.widest).unwrap_or(BroadcastWord::Channel), dm) {
                (BroadcastWord::Here, false) => Msg::DialogBroadcastHere { name },
                (BroadcastWord::Channel, false) => Msg::DialogBroadcastChannel { name },
                (BroadcastWord::Everyone, false) => Msg::DialogBroadcastEveryone { name },
                (BroadcastWord::Here, true) => Msg::DialogBroadcastHereDm { name },
                (BroadcastWord::Channel, true) => Msg::DialogBroadcastChannelDm { name },
                (BroadcastWord::Everyone, true) => Msg::DialogBroadcastEveryoneDm { name },
            };
            let said = app.i18n.msg(&said).to_string();
            return Some(match destination.shared {
                true => format!("{said} {}", app.i18n.label(Label::DialogBroadcastShared)),
                false => said,
            });
        }
        // A reply sent to its conversation too goes there again.
        Question::SendAgain if pending.is_some_and(|p| p.also_channel) => Msg::Label(Label::DialogSendAgainTextAlso),
        Question::SendAgain => Msg::Label(Label::DialogSendAgainText),
        _ => return None,
    };
    Some(app.i18n.msg(&msg).to_string())
}
