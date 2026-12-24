//! One message read as Slack has it now, against the in-process fake Slack.

use super::super::change::tests::{Run, rt};
use super::*;
use serde_json::json;
use slakio_core::backend::{Command, FailKind, MessageAt};
use slakio_fake::Fault;

const AT: Ts = Ts(1_700_000_000_000_100);

fn me() -> UserId {
    UserId::new("U0ME")
}

fn raw() -> Value {
    json!({"type": "message", "ts": AT.to_string(), "user": "U0ME", "text": "hello",
        "blocks": [{"type": "rich_text", "block_id": "a1", "elements": [
            {"type": "rich_text_section", "elements": [{"type": "text", "text": "hello", "style": {"bold": true}}]}]}],
        "files": [{"id": "F1", "name": "a"}], "edited": {"user": "U0ME", "ts": "1700000001.000000"}})
}

fn basis_of(m: Value) -> Basis {
    match found(&json!({"ok": true, "messages": [m]}), AT, None, &me()) {
        Ok(Is::Found(current)) => current.basis,
        other => panic!("{:?}", other.err()),
    }
}

#[test]
fn a_message_is_the_same_until_someone_changes_it() {
    let was = basis_of(raw());
    let with = |at: &str, v: Value| {
        let mut m = raw();
        match at.rsplit_once('/') {
            Some((parent, key)) => m.pointer_mut(parent).unwrap()[key] = v,
            None => m[at] = v,
        }
        basis_of(m)
    };
    for (at, v) in [
        ("reactions", json!([{"name": "eyes", "count": 1, "users": ["U1"]}])),
        ("reply_count", json!(3)),
        ("attachments", json!([{"title": "a preview"}])),
        ("language", json!("en")),
        ("/blocks/0/block_id", json!("b2")),
        ("/files/0/name", json!("b")),
    ] {
        assert!(with(at, v) == was, "{at} is no change");
    }
    for (at, v) in [
        ("text", json!("hello!")),
        ("user", json!("U0OTHER")),
        ("edited", json!({"user": "U0ME", "ts": "1700000002.000000"})),
        ("files", json!([{"id": "F2", "name": "a"}])),
        ("files", json!([])),
        ("blocks", json!([])),
        ("/blocks/0/elements/0/elements/0/text", json!("Hello")),
        ("/blocks/0/elements/0/elements/0/style", json!({"italic": true})),
    ] {
        assert!(with(at, v.clone()) != was, "{at} {v} is a change");
    }
}

#[test]
fn a_message_is_gone_only_when_its_place_is_listed_without_it() {
    let read = |answer: Value| found(&answer, AT, None, &me());
    let older = json!({"type": "message", "ts": "1690000000.000100", "user": "U1", "text": "x"});
    for listed in [json!([]), json!([older])] {
        assert!(matches!(read(json!({"ok": true, "messages": listed})), Ok(Is::Gone)));
    }
    let mut unreadable = raw();
    unreadable["reply_count"] = json!("many");
    let mut hidden = raw();
    hidden["hidden"] = json!(true);
    for answer in [
        json!({"ok": true}),
        json!({"ok": true, "messages": null}),
        json!({"ok": true, "messages": [older, {"text": "no time"}]}),
        json!({"ok": true, "messages": [raw(), raw()]}),
        json!({"ok": true, "messages": [unreadable]}),
        json!({"ok": true, "messages": [hidden]}),
    ] {
        assert!(read(answer.clone()).is_err(), "{answer}");
    }
}

#[test]
fn a_placeholder_is_one_whatever_else_it_says() {
    for (hidden, more) in [(true, json!({})), (false, json!({})), (true, json!({"thread_ts": AT.to_string()}))] {
        let mut m = json!({"type": "message", "subtype": "tombstone", "ts": AT.to_string(), "user": "U0ME",
            "text": "This message was deleted.", "hidden": hidden});
        m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let read = found(&json!({"ok": true, "messages": [m]}), AT, None, &me());
        assert!(matches!(read, Ok(Is::Placeholder(_))), "{m}");
    }
}

#[test]
fn a_thread_not_found_is_gone_for_its_own_message_and_a_failed_read_for_a_reply() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let (root, reply) = r.own_root().await;
        for ts in [reply, root] {
            assert!(r.fake.delete_elsewhere(r.channel.as_str(), ts));
        }
        let read = r.original(r.thread(root), root).await;
        assert!(read.is == Is::Gone && read.deleted());
        r.told.clear();
        match r.ask(Command::Original(MessageAt::new(r.thread(root), reply, None))).await {
            Event::Failed { kind: FailKind::Api { code }, .. } => assert_eq!(code, "thread_not_found"),
            other => panic!("{other:?}"),
        }
        assert!(r.told.is_empty(), "nothing is told of a read that failed");
    });
}

#[test]
fn a_failed_read_tells_nothing_and_asks_once() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let ts = r.own(r.at()).await;
        let before = r.fake.log().len();
        for fault in [Fault::Answer(json!({"ok": true})), Fault::Malformed] {
            r.fake.fail_next("conversations.history", fault);
            let e = r.ask(Command::Original(MessageAt::new(r.at(), ts, None))).await;
            assert!(matches!(e, Event::Failed { .. }), "{e:?}");
        }
        assert_eq!((r.fake.log().len() - before, r.told.len()), (2, 0));
    });
}

#[test]
fn a_reply_is_gone_only_when_its_thread_is_listed_whole_without_it() {
    const ROOT: Ts = Ts(1_690_000_000_000_100);
    let m = |ts: Ts| json!({"type": "message", "ts": ts.to_string(), "user": "U1", "text": "x"});
    let (root, other) = (m(ROOT), m(Ts(AT.0 + 1)));
    let read = |answer: Value| found(&answer, AT, Some(ROOT), &me());
    for whole in [json!({"messages": [root]}), json!({"messages": [root], "has_more": false})] {
        assert!(matches!(read(whole.clone()), Ok(Is::Gone)), "{whole}");
    }
    for partial in [
        json!({"messages": [root], "has_more": true}),
        json!({"messages": [root, other], "has_more": true}),
        json!({"messages": [root], "has_more": "no"}),
        json!({"messages": [], "has_more": true}),
        json!({"messages": []}),
        json!({"messages": [other], "has_more": false}),
    ] {
        assert!(read(partial.clone()).is_err(), "{partial}");
    }
    // Nor is a conversation's message on an empty page that says there is more.
    assert!(found(&json!({"messages": [], "has_more": true}), AT, None, &me()).is_err());
}

/// One that Slack does not list whole is told to nobody.
#[test]
fn a_reply_not_listed_whole_keeps_its_row() {
    rt().block_on(async {
        let mut r = Run::new().await;
        let (root, reply) = r.own_root().await;
        let answer = json!({"ok": true, "has_more": true, "messages": [
            {"type": "message", "ts": root.to_string(), "user": r.me, "text": "mine"}]});
        r.fake.fail_next("conversations.replies", Fault::Answer(answer));
        let e = r.ask(Command::Original(MessageAt::new(r.thread(root), reply, None))).await;
        assert!(matches!(e, Event::Failed { .. }) && r.told.is_empty(), "{e:?}");
    });
}
