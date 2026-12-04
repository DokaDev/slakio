use super::{ECHO_ACTIONS, EchoKind};
use crate::action::{Action, PaneAction};
use crate::app::actions::{ActionCtx, MESSAGE_ACTIONS, offered};
use crate::keymap::{Ctx, KeyState, Keymap, Resolved, parse_keys};

/// What `keys` run in a pane in the default key map.
fn runs(km: &Keymap, keys: &str) -> Option<Action> {
    let mut state = KeyState::default();
    let mut last = None;
    for k in parse_keys(keys).ok()? {
        last = Some(km.feed(&mut state, Ctx::PaneNormal, k));
    }
    match last? {
        Resolved::Action(a) => Some(a),
        _ => None,
    }
}

#[test]
fn every_echo_action_runs_under_m_only_and_k_is_none_of_them() {
    let km = Keymap::default();
    for a in ECHO_ACTIONS {
        assert_eq!(runs(&km, &format!("m {}", a.key)), Some(a.action), "m {}", a.key);
        // No key of its own, but copy: a stray key never sends a message again.
        assert_eq!(a.direct.is_some(), a.action == Action::Pane(PaneAction::Copy), "{a:?}");
        // `k` moves up in the menu, `j` down: never an action's key there.
        assert!(!["j", "k", "q", "o"].contains(&a.key), "{a:?}");
        // A key the message actions use runs the same action on a message.
        if let Some(m) = MESSAGE_ACTIONS.iter().find(|m| m.key == a.key) {
            assert_eq!(m.action, a.action, "m {}", a.key);
        }
    }
    for single in ["s", "d"] {
        assert_ne!(runs(&km, single), Some(Action::Pane(PaneAction::SendAgain)), "{single}");
        assert_ne!(runs(&km, single), Some(Action::Pane(PaneAction::DiscardUnsent)), "{single}");
    }
}

#[test]
fn each_row_offers_what_its_state_allows_and_send_again_only_while_messages_may_be_sent() {
    let names = |echo: EchoKind, writes: bool| -> Vec<&str> {
        let ctx = ActionCtx { writes, echo: Some(echo), ..ActionCtx::default() };
        offered(ctx).map(|a| a.key).collect()
    };
    assert_eq!(names(EchoKind::Failed, true), ["s", "i", "d", "y", "m"]);
    assert_eq!(names(EchoKind::Absent, true), ["s", "i", "d", "y", "m"]);
    assert_eq!(names(EchoKind::Failed, false), ["i", "d", "y", "m"]);
    assert_eq!(names(EchoKind::Unknown { idle: false }, true), ["i", "y", "m"]);
    assert_eq!(names(EchoKind::Unknown { idle: true }, true), ["i", "l", "y", "m"]);
    assert_eq!(names(EchoKind::Unplaced { idle: true }, true), ["l", "y", "m"]);
    assert_eq!(names(EchoKind::Unplaced { idle: false }, true), ["y", "m"]);
    assert_eq!(names(EchoKind::Sent, true), ["y", "m"]);
    assert!(names(EchoKind::Sending, true).is_empty(), "nothing while it is on its way");
    // A message's own table is not offered on a row.
    let message = ActionCtx { writes: true, echo: None, ..ActionCtx::default() };
    assert!(
        offered(message).all(|a| !ECHO_ACTIONS.iter().any(|e| e.action == a.action && e.key != "y" && e.key != "m"))
    );
}
