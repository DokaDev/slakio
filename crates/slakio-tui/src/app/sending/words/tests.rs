use super::*;
use slakio_core::i18n::{I18n, Lang};
use std::time::Duration;

fn api(code: &str) -> FailKind {
    FailKind::Api { code: code.to_string() }
}

fn label(l: Label) -> Msg {
    Msg::Label(l)
}

#[test]
fn each_refusal_is_said_by_its_family() {
    let cases = [
        (FailKind::Offline, "sending messages is switched off", false, label(Label::SendOffSetting)),
        (FailKind::Offline, "writes are switched off for this run", true, label(Label::SendOffEnv)),
        (FailKind::Offline, "writes are switched off for this run", false, label(Label::SendRunOff)),
        (FailKind::Offline, "the network is switched off", false, label(Label::SendNetOff)),
        (FailKind::CapReached, "the message cap of this run is reached", false, label(Label::SendRunOff)),
        (FailKind::CapReached, "the write cap of this run is reached", false, label(Label::SendRunOff)),
        (FailKind::CapReached, "the per-minute message cap is reached", false, label(Label::SendCap)),
        (
            FailKind::CapReached,
            "messages to this conversation are sent too fast; slow down",
            false,
            label(Label::SendCap),
        ),
        (FailKind::Network, "could not connect", false, label(Label::SendUnreached)),
        (FailKind::ReadOnly, "", false, label(Label::SendNotAllowed)),
        (FailKind::ReadOnly, "a conversation not read this session", false, label(Label::SendReadAgain)),
        (FailKind::ReadOnly, "a thread not read this session", false, label(Label::SendReadAgain)),
        (api("not_in_channel"), "", false, label(Label::SendNotIn)),
        (api("channel_not_found"), "", false, label(Label::SendNotIn)),
        (api("is_archived"), "", false, label(Label::SendArchived)),
        (api("restricted_action_read_only_channel"), "", false, label(Label::SendNotAllowed)),
        (api("restricted_action_thread_locked"), "", false, label(Label::SendThreadLocked)),
        (api("restricted_action_thread_only_channel"), "", false, label(Label::SendNotAllowed)),
        (api("msg_too_long"), "", false, Msg::SendRefused { code: "msg_too_long".to_string() }),
        (FailKind::Auth, "", false, label(Label::FailAuth)),
    ];
    for (kind, detail, env, want) in cases {
        assert_eq!(refused(&kind, detail, env), want, "{kind:?} {detail:?}");
    }
    let slow = FailKind::RateLimited { retry_after: Some(Duration::from_secs(12)) };
    assert_eq!(refused(&slow, "", false), Msg::SendSlowDown { secs: "12".to_string() });
    let slow = FailKind::RateLimited { retry_after: None };
    assert_eq!(refused(&slow, "", false), Msg::SendSlowDown { secs: "30".to_string() });
    // A locked thread says so in its own words, in each language, never as posting not allowed.
    let locked = refused(&api("restricted_action_thread_locked"), "", false);
    let en = I18n::new(Lang::En);
    assert_eq!(en.msg(&locked), "This thread is locked: nothing was sent");
    for lang in [Lang::En, Lang::Ko] {
        let i18n = I18n::new(lang);
        let says = i18n.msg(&locked);
        assert_eq!(says, i18n.label(Label::SendThreadLocked), "{lang:?}");
        assert_ne!(says, i18n.label(Label::SendNotAllowed), "{lang:?}");
        assert!(lang == Lang::En || says != en.msg(&locked), "{lang:?} has words of its own");
    }
}

#[test]
fn a_code_is_sanitised_and_cut() {
    let Msg::SendRefused { code } =
        refused(&api("odd\u{1b}[2J\u{202E}code_that_goes_on_and_on_and_on_and_on"), "", false)
    else {
        panic!("a code of its own");
    };
    assert!(!code.chars().any(|c| c.is_control() || c == '\u{202E}'), "{code:?}");
    assert!(crate::text::width(&code) <= CODE_MAX, "{code:?}");
}

#[test]
fn a_reply_also_sent_refused_where_posting_is_not_allowed_says_to_try_without_it() {
    let also = |kind: &FailKind| refused_as_sent(kind, "", false, true);
    assert_eq!(also(&api("restricted_action")), label(Label::SendNotAllowedAlso));
    assert_eq!(also(&api("no_permission")), label(Label::SendNotAllowedAlso));
    // Any other reason, and a refusal of the backend's own, as for any message.
    assert_eq!(also(&FailKind::ReadOnly), label(Label::SendNotAllowed));
    assert_eq!(also(&api("not_in_channel")), label(Label::SendNotIn));
    assert_eq!(refused_as_sent(&api("restricted_action"), "", false, false), label(Label::SendNotAllowed));
}
