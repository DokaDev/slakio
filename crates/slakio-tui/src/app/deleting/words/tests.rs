use super::*;
use crate::text::width;
use slakio_core::i18n::{I18n, Lang};
use slakio_slack::governor;

fn api(code: &str) -> FailKind {
    FailKind::Api { code: code.to_string() }
}

#[test]
fn each_refusal_has_words_of_its_own_that_fit_the_status_line() {
    let detail = |e: &slakio_slack::SlackError| e.detail();
    let slow = |after| FailKind::RateLimited { retry_after: after };
    let waits = |secs: &str| Msg::DeleteSlowDown { secs: secs.to_string() };
    let label = Msg::Label;
    let cases = [
        // The backend's own words for its switches and ceilings, so that neither changes alone.
        (FailKind::Offline, detail(&governor::MESSAGES_OFF), label(Label::DeleteOffSetting)),
        (FailKind::Offline, detail(&governor::WRITES_LOCKED), label(Label::DeleteWritesOff)),
        (FailKind::CapReached, governor::DELETE_RUN_REACHED.to_string(), label(Label::DeleteRunOff)),
        (FailKind::CapReached, governor::WRITE_RUN_REACHED.to_string(), label(Label::DeleteWritesOff)),
        (FailKind::Offline, "the network is switched off".into(), label(Label::DeleteNetOff)),
        (FailKind::CapReached, "the per-minute deletion cap is reached".into(), label(Label::DeleteCap)),
        (slow(Some(std::time::Duration::from_secs(12))), String::new(), waits("12")),
        (slow(None), String::new(), waits("30")),
        (FailKind::Network, String::new(), label(Label::DeleteUnreached)),
        (FailKind::Busy, String::new(), label(Label::DeleteBusy)),
        (FailKind::Auth, String::new(), label(Label::DeleteSignedOut)),
        (FailKind::ReadOnly, slakio_core::backend::UNREAD_THREAD.into(), label(Label::DeleteReadAgain)),
        (api("message_not_found"), String::new(), label(Label::DeleteGone)),
        (api("channel_not_found"), String::new(), label(Label::DeleteNotIn)),
        (api("cant_delete_message"), String::new(), label(Label::DeleteNotAllowed)),
        (api("two_factor\u{1b}[31m"), String::new(), Msg::DeleteRefused { code: "two_factor".into() }),
    ];
    let mut said: Vec<Msg> = Vec::new();
    for (kind, detail, want) in cases {
        let got = refused(&kind, &detail, None);
        assert_eq!(got, want, "{kind:?} {detail:?}");
        said.push(got);
    }
    // The look at the message comes before whatever its refusal is called.
    use NotChanged::*;
    for why in [NotChecked, Gone, NotYours, NotThisKind, ChangedMeanwhile] {
        let got = refused(&FailKind::ReadOnly, "", Some(why));
        assert_eq!(got, refused(&FailKind::Busy, "", Some(why)));
        said.push(got);
    }
    said.extend([Label::DeleteUnsure, Label::DeleteDone, Label::DeleteStill, Label::DeleteUnderWay].map(Msg::Label));
    said.push(Msg::DeleteUnchecked { keys: "m l".into() });
    // What an 80 column status line has room for.
    for lang in [Lang::En, Lang::Ko] {
        for msg in &said {
            let words = I18n::new(lang).msg(msg).to_string();
            assert!(width(&words) <= 40, "{lang:?}: {} cells: {words}", width(&words));
        }
    }
}
