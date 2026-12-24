use super::*;
use crate::action::spec;
use crate::app::sending::echo::Check;
use crate::keymap::{Ctx, DEFAULTS, KeyState, Keymap, Resolved, parse_keys};
use slakio_core::i18n::{I18n, Lang};

/// What `keys` typed on a message runs in the default key map.
fn runs(km: &Keymap, keys: &str) -> Option<Action> {
    let mut st = KeyState::default();
    let mut last = None;
    for k in parse_keys(keys).expect("valid notation") {
        last = Some(km.feed(&mut st, Ctx::PaneNormal, k));
    }
    match last? {
        Resolved::Action(a) => Some(a),
        _ => None,
    }
}

#[test]
fn every_action_has_an_en_and_ko_label_a_key_and_a_glyph_or_none() {
    let (en, ko) = (I18n::new(Lang::En), I18n::new(Lang::Ko));
    for a in MESSAGE_ACTIONS {
        let label = spec(a.action).label;
        assert!(!en.label(label).is_empty(), "{a:?}");
        assert!(!ko.label(label).is_empty(), "{a:?}");
        assert_ne!(en.label(label), ko.label(label), "{a:?} has a Korean label of its own");
        assert!(parse_keys(a.key).is_ok_and(|k| k.len() == 1), "{a:?}");
        // A strip item has something to draw, or is a quick reaction (drawn as its emoji).
        let quick = matches!(a.action, Action::Pane(PaneAction::QuickReact(_)));
        assert!(!a.strip || quick || (!a.glyph.is_empty() && !a.ascii.is_empty()), "{a:?}");
    }
}

#[test]
fn every_registry_key_resolves_to_its_action_in_the_default_keymap_and_none_collide() {
    let km = Keymap::default();
    let mut seen = Vec::new();
    for a in MESSAGE_ACTIONS {
        assert_eq!(runs(&km, &format!("m {}", a.key)), Some(a.action), "m {}", a.key);
        if let Some(direct) = a.direct {
            assert_eq!(runs(&km, direct), Some(a.action), "{direct}");
        }
        assert!(!seen.contains(&a.key), "m {} twice", a.key);
        seen.push(a.key);
    }
    assert_eq!(runs(&km, "w"), Some(Action::Pane(PaneAction::Reactions)), "w: who reacted");
    assert_eq!(runs(&km, "K"), Some(Action::Pane(PaneAction::Reactions)), "K stays");
    assert!(crate::keymap::check(km.all(), false).is_empty(), "the key checker finds no conflict");
}

#[test]
fn no_new_action_key_is_a_capital_letter() {
    let new = [PaneAction::CopyLink, PaneAction::MessageMenu, PaneAction::QuickReact(1)];
    for a in MESSAGE_ACTIONS {
        assert!(!a.key.chars().chain(a.direct.unwrap_or("").chars()).any(char::is_uppercase), "{a:?}");
    }
    let bound = DEFAULTS.iter().filter(|b| {
        new.iter().any(|n| Action::Pane(*n) == b.action)
            || (b.keys.starts_with("m ") && message_action(b.action).is_some())
            || b.keys == "w"
    });
    for b in bound {
        assert!(!b.keys.chars().any(|c| c.is_ascii_uppercase()), "{b:?}");
    }
}

#[test]
fn a_write_is_offered_only_while_writes_are_allowed_and_each_action_only_where_it_applies() {
    let all = ActionCtx {
        writes: true,
        thread_pane: false,
        reactions: true,
        links: true,
        files: true,
        thread: true,
        host: true,
        undo: true,
        notice: false,
        echo: None,
        post: true,
        own: true,
        deletion: Some(State::Still),
    };
    assert_eq!(offered(all).count(), MESSAGE_ACTIONS.len(), "everything applies");
    let notice: Vec<Action> = offered(ActionCtx { notice: true, ..all }).map(|a| a.action).collect();
    assert!(!notice.iter().any(|a| matches!(a, Action::Pane(PaneAction::QuickReact(_) | PaneAction::EmojiPick))));
    assert!(notice.contains(&Action::Pane(PaneAction::Copy)), "{notice:?}");
    let off: Vec<Action> = offered(ActionCtx { writes: false, post: false, ..all }).map(|a| a.action).collect();
    assert!(off.iter().all(|a| crate::app::palette::react::gate(*a).is_none()), "{off:?}");
    assert!(MESSAGE_ACTIONS.iter().filter(|a| a.write).all(|a| !off.contains(&a.action)));
    let bare: Vec<Action> =
        offered(ActionCtx { thread_pane: true, ..ActionCtx::default() }).map(|a| a.action).collect();
    assert_eq!(bare, [Action::Pane(PaneAction::Copy), MENU], "a plain reply with writes off");
    let main: Vec<Action> = offered(ActionCtx::default()).map(|a| a.action).collect();
    assert!(main.contains(&Action::Pane(PaneAction::OpenThread)), "the main pane opens threads");
}

#[test]
fn reply_in_thread_is_offered_only_on_a_main_pane_message_a_reply_could_be_sent_to() {
    let reply = Action::Pane(PaneAction::ReplyInThread);
    let all = ActionCtx { post: true, host: true, ..ActionCtx::default() };
    let offers = |c: ActionCtx| offered(c).any(|a| a.action == reply);
    assert!(offers(all), "a message of the main pane where a reply could be sent");
    assert!(offers(ActionCtx { writes: false, ..all }), "reactions off: a reply is no reaction");
    assert!(!offers(ActionCtx { post: false, ..all }), "nothing may be sent there");
    assert!(!offers(ActionCtx { notice: true, ..all }), "one of Slack's notices");
    assert!(!offers(ActionCtx { thread_pane: true, ..all }), "a thread has no threads of its own");
    let echo = Some(crate::app::sending::actions::EchoKind::Failed);
    assert!(!offers(ActionCtx { echo, writes: true, ..all }), "the row of a message not settled yet");
    let row = message_action(reply).expect("a message action");
    assert!(!row.write && !row.strip, "it sends nothing, and the strip keeps its thread item alone");
    assert_eq!(crate::app::palette::react::gate(reply), Some(crate::app::palette::react::Gate::Messages));
}

#[test]
fn delete_is_offered_on_ones_own_message_where_one_may_be_sent_and_check_only_after_a_deletion() {
    let (delete, check) = (Action::Pane(PaneAction::Delete), Action::Pane(PaneAction::CheckAgain));
    let own = ActionCtx { own: true, post: true, ..ActionCtx::default() };
    let offers = |c: ActionCtx, what: Action| offered(c).any(|a| a.action == what);
    assert!(offers(own, delete) && offers(ActionCtx { thread_pane: true, ..own }, delete));
    assert!(!offers(ActionCtx { own: false, ..own }, delete), "someone else's");
    assert!(!offers(ActionCtx { post: false, ..own }, delete), "nothing may be sent there");
    assert!(!offers(ActionCtx { notice: true, ..own }, delete), "one of Slack's notices");
    let states = [
        (None, true, false),
        (Some(State::UnderWay), false, false),
        (Some(State::Unsure(Check::Asked(Default::default()))), true, false),
        (Some(State::Unsure(Check::Idle)), true, true),
        (Some(State::Still), true, true),
    ];
    for (deletion, deletes, checks) in states {
        let c = ActionCtx { deletion, ..own };
        assert_eq!((offers(c, delete), offers(c, check)), (deletes, checks), "{deletion:?}");
    }
    let row = message_action(delete).expect("a message action");
    assert!(!row.write && !row.strip && row.direct.is_none(), "it asks first, under `m` only");
    // On the row of one not sent it only drops the row, and says so.
    assert_eq!(label_on(delete, true), Label::ActionPaneDiscardUnsent);
    assert_eq!(label_on(delete, false), Label::ActionPaneDelete);
}
