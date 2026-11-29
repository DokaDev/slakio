use super::*;
use serde_json::json;

fn me() -> UserId {
    UserId::new("U1")
}

fn of(v: &serde_json::Value) -> Frame {
    frame(&v.to_string(), Some(&me()))
}

#[test]
fn hello_goodbye_and_what_is_not_read() {
    assert_eq!(of(&json!({"type": "hello"})), Frame::Hello);
    assert_eq!(of(&json!({"type": "goodbye"})), Frame::Goodbye);
    for v in [
        json!({"type": "user_typing", "channel": "C1", "user": "U2"}),
        json!({"type": "presence_change", "user": "U2", "presence": "away"}),
        json!({"type": "reaction_added", "item": {"channel": "C1", "ts": "1.000001"}}),
        json!({"no": "type"}),
    ] {
        assert_eq!(of(&v), Frame::Other, "{v}");
    }
    assert_eq!(frame("{not json", None), Frame::Other);
}

#[test]
fn a_new_message_a_reply_and_a_broadcast() {
    let Frame::Message { conversation, thread, broadcast, changed, mention, message, .. } = of(&json!({
        "type": "message", "channel": "C1", "user": "U2", "text": "hi <@U1>", "ts": "1700000000.000100",
        "unknown_field": [1, 2]
    })) else {
        panic!("a message")
    };
    assert_eq!((conversation.as_str(), thread, broadcast, changed, mention), ("C1", None, false, false, true));
    assert_eq!((message.ts, message.user.as_str()), (Ts(1_700_000_000_000_100), "U2"));
    let Frame::Message { thread, broadcast, mention, .. } = of(&json!({
        "type": "message", "channel": "C1", "user": "U2", "text": "<@U12> not me", "ts": "1700000001.000000",
        "thread_ts": "1700000000.000100"
    })) else {
        panic!("a reply")
    };
    assert_eq!((thread, broadcast, mention), (Some(Ts(1_700_000_000_000_100)), false, false));
    let Frame::Message { thread, broadcast, .. } = of(&json!({
        "type": "message", "subtype": "thread_broadcast", "channel": "C1", "user": "U2", "text": "also",
        "ts": "1700000002.000000", "thread_ts": "1700000000.000100"
    })) else {
        panic!("a broadcast")
    };
    assert_eq!((thread, broadcast), (Some(Ts(1_700_000_000_000_100)), true));
    // A thread's own message names itself as its thread: not a reply.
    let Frame::Message { thread, .. } = of(&json!({
        "type": "message", "channel": "C1", "user": "U2", "text": "parent", "ts": "1700000000.000100",
        "thread_ts": "1700000000.000100"
    })) else {
        panic!("a parent")
    };
    assert_eq!(thread, None);
}

#[test]
fn everyone_mentions_count_and_a_longer_id_does_not() {
    for (text, mention) in [
        ("<@U1>", true),
        ("<@U1|minsu>", true),
        ("<@U12>", false),
        ("<!here> deploy", true),
        ("<!channel>", true),
        ("<!everyone>", true),
        ("U1 plain", false),
    ] {
        let v = json!({"type": "message", "channel": "C1", "user": "U2", "text": text, "ts": "1.000001"});
        let Frame::Message { mention: got, .. } = of(&v) else { panic!("{text}") };
        assert_eq!(got, mention, "{text}");
    }
}

#[test]
fn an_edit_and_a_reply_count_are_new_copies_and_a_deletion_names_its_thread() {
    let Frame::Message { changed, message, thread, .. } = of(&json!({
        "type": "message", "subtype": "message_changed", "channel": "C1", "hidden": true, "ts": "9.000000",
        "message": {"user": "U2", "text": "fixed", "ts": "1.000001", "edited": {"user": "U2", "ts": "9.000000"},
            "thread_ts": "0.500000"}
    })) else {
        panic!("an edit")
    };
    assert!(changed && message.edited);
    assert_eq!((message.ts, thread), (Ts(1_000_001), Some(Ts(500_000))));
    let Frame::Message { changed, message, .. } = of(&json!({
        "type": "message", "subtype": "message_replied", "channel": "C1", "hidden": true,
        "message": {"user": "U2", "text": "parent", "ts": "1.000001", "reply_count": 3, "latest_reply": "4.000000"}
    })) else {
        panic!("replies changed")
    };
    assert!(changed);
    assert_eq!(message.thread.map(|t| t.replies), Some(3));
    assert_eq!(
        of(&json!({"type": "message", "subtype": "message_deleted", "channel": "C1", "deleted_ts": "2.000000",
            "previous_message": {"ts": "2.000000", "thread_ts": "1.000001"}})),
        Frame::Deleted { conversation: "C1".into(), thread: Some(Ts(1_000_001)), ts: Ts(2_000_000) }
    );
    assert_eq!(
        of(&json!({"type": "message", "subtype": "message_deleted", "channel": "C1", "deleted_ts": "2.000000"})),
        Frame::Deleted { conversation: "C1".into(), thread: None, ts: Ts(2_000_000) }
    );
}

#[test]
fn what_cannot_be_placed_or_is_for_a_moment_is_left_out() {
    for v in [
        json!({"type": "message", "user": "U2", "text": "no channel", "ts": "1.000001"}),
        json!({"type": "message", "channel": "", "user": "U2", "text": "empty channel", "ts": "1.000001"}),
        json!({"type": "message", "channel": "C1", "user": "U2", "text": "no ts"}),
        json!({"type": "message", "channel": "C1", "user": "U2", "text": "e", "ts": "1.000001", "is_ephemeral": true}),
        json!({"type": "message", "subtype": "message_changed", "channel": "C1"}),
        json!({"type": "message", "subtype": "message_changed", "channel": "C1",
            "message": {"user": "U2", "text": "e", "ts": "1.000001", "is_ephemeral": true}}),
        json!({"type": "message", "subtype": "message_deleted", "channel": "C1"}),
    ] {
        assert_eq!(of(&v), Frame::Other, "{v}");
    }
}

#[test]
fn a_bot_is_named_as_it_posts() {
    let Frame::Message { message, bots, .. } = of(&json!({
        "type": "message", "subtype": "bot_message", "channel": "C1", "bot_id": "B1", "username": "deploy",
        "text": "done", "ts": "1.000001"
    })) else {
        panic!("a bot's message")
    };
    assert!(message.user.as_str().starts_with("B1~"));
    assert_eq!(bots.get(message.user.as_str()).map(|b| b.name.as_str()), Some("deploy"));
}

#[test]
fn read_elsewhere_carries_both_counts_or_is_left_out() {
    for kind in ["channel_marked", "im_marked", "group_marked", "mpim_marked"] {
        let v = json!({"type": kind, "channel": "D1", "ts": "1.000001", "unread_count_display": 2, "mention_count": 1});
        assert_eq!(of(&v), Frame::Marked { conversation: "D1".into(), unread: 2, mentions: 1 }, "{kind}");
    }
    // Unknown is not zero: without the counts it says nothing.
    assert_eq!(of(&json!({"type": "channel_marked", "channel": "C1", "ts": "1.000001"})), Frame::Other);
    let more = json!({"type": "channel_marked", "channel": "C1", "unread_count_display": 0, "mention_count": 3});
    assert_eq!(of(&more), Frame::Marked { conversation: "C1".into(), unread: 3, mentions: 3 });
}

#[test]
fn a_profile_change_carries_the_person_s_record_or_is_left_out() {
    let user = json!({"id": "U2", "team_id": "T1", "name": "minsu",
        "profile": {"display_name": "Minsu", "image_original": "x", "is_custom_image": false}});
    for kind in ["user_change", "user_profile_changed"] {
        let Frame::Person(p) = of(&json!({"type": kind, "user": user})) else { panic!("{kind}: a person") };
        assert_eq!(p.id, "U2", "{kind}");
        assert!(p.profile.as_ref().is_some_and(wire::Profile::not_custom), "{kind}");
    }
    for v in [
        json!({"type": "user_change"}),
        json!({"type": "user_change", "user": "U2"}),
        json!({"type": "user_change", "user": {"id": ""}}),
        json!({"type": "user_profile_changed", "user": {"name": "no id"}}),
    ] {
        assert_eq!(of(&v), Frame::Other, "{v}");
    }
}

#[test]
fn a_live_notice_is_a_system_message_and_an_unknown_one_is_plain() {
    use slakio_core::model::System;
    let Frame::Message { message, .. } = of(&json!({
        "type": "message", "subtype": "channel_topic", "channel": "C1", "user": "U2",
        "text": "set the channel topic: Deploys", "topic": "Deploys", "ts": "1700000000.000100"
    })) else {
        panic!("a notice")
    };
    assert_eq!(message.system.as_deref(), Some(&System::Topic(slakio_core::sanitize::Remote::new("Deploys"))));
    let Frame::Message { message, .. } = of(&json!({
        "type": "message", "subtype": "group_join", "channel": "G1", "user": "U2", "ts": "1700000001.000000"
    })) else {
        panic!("a join")
    };
    assert_eq!(message.system.as_deref(), Some(&System::Joined));
    let Frame::Message { message, .. } = of(&json!({
        "type": "message", "subtype": "something_new", "channel": "C1", "user": "U2", "text": "hi",
        "ts": "1700000002.000000"
    })) else {
        panic!("a message")
    };
    assert_eq!(message.system, None);
}

fn pic(name: &str) -> String {
    format!("https://{}/T1/{name}/abc123.png", slakio_core::images::EMOJI_HOSTS[0])
}

#[test]
fn an_emoji_added_removed_renamed_or_aliased() {
    let add = |name: &str, value: &str| {
        of(&json!({"type": "emoji_changed", "subtype": "add", "name": name, "value": value, "event_ts": "1.0"}))
    };
    assert_eq!(
        add("sand-cat", &pic("sand-cat")),
        Frame::Emoji(Change::Added { name: "sand-cat".into(), value: pic("sand-cat") })
    );
    assert_eq!(
        add("cat2", "alias:sand-cat"),
        Frame::Emoji(Change::Added { name: "cat2".into(), value: "alias:sand-cat".into() })
    );
    let removed =
        of(&json!({"type": "emoji_changed", "subtype": "remove", "names": ["sand-cat", "cat2", 7, "no space"]}));
    assert_eq!(removed, Frame::Emoji(Change::Removed { names: vec!["sand-cat".into(), "cat2".into()] }));
    let renamed = of(&json!({
        "type": "emoji_changed", "subtype": "rename", "old_name": "sand-cat", "new_name": "dune-cat", "value": pic("dune-cat")
    }));
    assert_eq!(
        renamed,
        Frame::Emoji(Change::Renamed { from: "sand-cat".into(), to: "dune-cat".into(), value: pic("dune-cat") })
    );
    // A name written in jamo is read as its syllables.
    let (nfc, nfd) = ("\u{AC10}\u{C0AC}", "\u{1100}\u{1161}\u{11B7}\u{1109}\u{1161}");
    assert_eq!(add(nfd, &pic("thanks")), Frame::Emoji(Change::Added { name: nfc.into(), value: pic("thanks") }));
}

#[test]
fn an_emoji_change_to_another_host_or_an_odd_value_removes_the_name_instead() {
    let add = |value: serde_json::Value| {
        of(&json!({"type": "emoji_changed", "subtype": "add", "name": "far", "value": value}))
    };
    let gone = Frame::Emoji(Change::Removed { names: vec!["far".into()] });
    let plain = pic("far").replacen("https", "http", 1);
    let long = format!("{}?{}", pic("far"), "a".repeat(slakio_core::images::ADDRESS_MAX));
    for value in
        ["https://evil.example/far.png", plain.as_str(), long.as_str(), "alias:no space", "alias:", "javascript:x"]
    {
        assert_eq!(add(json!(value)), gone, "{value}");
    }
    assert_eq!(add(json!(12)), Frame::Emoji(Change::Unread), "a value that is not text: not read");
    let renamed = of(&json!({
        "type": "emoji_changed", "subtype": "rename", "old_name": "cat", "new_name": "far", "value": "https://evil.example/far.png"
    }));
    assert_eq!(renamed, Frame::Emoji(Change::Removed { names: vec!["cat".into(), "far".into()] }));
}

#[test]
fn an_emoji_change_too_large_or_not_known_is_read_as_unread() {
    let many: Vec<String> = (0..=slakio_core::images::emoji::CHANGED_MAX).map(|k| format!("e{k}")).collect();
    let long = "a".repeat(slakio_core::images::emoji::SHORTCODE_BYTES + 1);
    for v in [
        json!({"type": "emoji_changed", "subtype": "remove", "names": many}),
        json!({"type": "emoji_changed", "subtype": "remove"}),
        json!({"type": "emoji_changed", "subtype": "remove", "names": "e1"}),
        json!({"type": "emoji_changed", "subtype": "add", "name": "x"}),
        json!({"type": "emoji_changed", "subtype": "rename", "old_name": "x", "value": pic("x")}),
        json!({"type": "emoji_changed", "subtype": "upload"}),
        json!({"type": "emoji_changed"}),
    ] {
        assert_eq!(of(&v), Frame::Emoji(Change::Unread), "{v}");
    }
    let at_cap: Vec<String> = many[..slakio_core::images::emoji::CHANGED_MAX].to_vec();
    let Frame::Emoji(Change::Removed { names }) =
        of(&json!({"type": "emoji_changed", "subtype": "remove", "names": at_cap}))
    else {
        panic!("read")
    };
    assert_eq!(names.len(), slakio_core::images::emoji::CHANGED_MAX);
    let add = of(&json!({"type": "emoji_changed", "subtype": "add", "name": long, "value": pic("x")}));
    assert_eq!(add, Frame::Emoji(Change::Removed { names: Vec::new() }), "a name no shortcode has: nothing to add");
}
