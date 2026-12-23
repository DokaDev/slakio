use super::*;
use serde_json::json;
use slakio_core::model::System;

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

/// A thread's own message deleted with replies under it comes as a new copy, `hidden` or not; one
/// with nothing under it is gone.
#[test]
fn a_deleted_threads_own_message_is_a_placeholder_hidden_or_not() {
    let changed = |inner: serde_json::Value| {
        let mut message = json!({"subtype": "tombstone", "user": "USLACKBOT", "text": "This message was deleted.",
            "ts": "1.000001"});
        message.as_object_mut().unwrap().extend(inner.as_object().unwrap().clone());
        of(&json!({"type": "message", "subtype": "message_changed", "hidden": true, "channel": "C1",
            "message": message}))
    };
    let replies = json!({"reply_count": 2, "latest_reply": "4.000000"});
    let root = json!({"thread_ts": "1.000001"});
    for (mut inner, hidden) in [(replies.clone(), true), (replies, false), (root.clone(), true), (root, false)] {
        inner["hidden"] = json!(hidden);
        let Frame::Message { changed, thread, message, .. } = changed(inner) else { panic!("a new copy") };
        assert!(changed && thread.is_none());
        assert_eq!(message.system.as_deref(), Some(&System::Deleted));
    }
    let gone = Frame::Deleted { conversation: "C1".into(), thread: None, ts: Ts(1_000_001) };
    assert_eq!(changed(json!({"hidden": true})), gone);
    let reply = Frame::Deleted { conversation: "C1".into(), thread: Some(Ts(500_000)), ts: Ts(1_000_001) };
    assert_eq!(changed(json!({"hidden": true, "thread_ts": "0.500000"})), reply);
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

/// A reaction frame as the docs show it (synthetic ids), its fields replaced by `with`.
fn reaction_frame(kind: &str, with: serde_json::Value) -> serde_json::Value {
    let mut v = json!({"type": kind, "user": "U0000000003", "reaction": "eyes", "item_user": "U0000000002",
        "item": {"type": "message", "channel": "C0000000001", "ts": "1700000000.000100"},
        "event_ts": "1700000100.000200"});
    for (key, value) in with.as_object().unwrap() {
        let (at, key) = match key.strip_prefix("item.") {
            Some(k) => (&mut v["item"], k),
            None => (&mut v, key.as_str()),
        };
        if value.is_null() {
            at.as_object_mut().unwrap().remove(key);
        } else {
            at[key] = value.clone();
        }
    }
    v
}

#[test]
fn a_reaction_frame_on_a_file_or_without_item_ts_is_ignored() {
    let read = of(&reaction_frame("reaction_added", json!({})));
    assert!(matches!(read, Frame::Reaction { added: true, .. }), "{read:?}");
    for with in [
        json!({"item.type": "file", "item.file": "F0000000001", "item.channel": null, "item.ts": null}),
        json!({"item.type": "file_comment", "item.file_comment": "Fc0000000001", "item.file": "F0000000001"}),
        json!({"item.type": "file"}),
        json!({"item.type": null}),
        json!({"item.ts": null}),
        json!({"item.ts": "not a ts"}),
        json!({"item.ts": 1_700_000_000}),
        json!({"item.channel": null}),
        json!({"item.channel": ""}),
        json!({"item": null}),
        json!({"item": "C0000000001"}),
        json!({"user": null}),
        json!({"user": ""}),
        json!({"user": "U 1"}),
        json!({"reaction": null}),
        json!({"reaction": ""}),
        json!({"reaction": "a b"}),
        json!({"reaction": "a:b"}),
        json!({"reaction": "eyes::skin-tone-9"}),
        json!({"reaction": "x\u{202E}y"}),
        json!({"reaction": "a/b"}),
        json!({"reaction": "a".repeat(101)}),
    ] {
        for kind in ["reaction_added", "reaction_removed"] {
            let v = reaction_frame(kind, with.clone());
            assert_eq!(of(&v), Frame::Other, "{v}");
        }
    }
    // What is not read changes nothing: who wrote the message, when the event happened.
    let bare = reaction_frame("reaction_removed", json!({"item_user": null, "event_ts": null}));
    assert_eq!(of(&bare), of(&reaction_frame("reaction_removed", json!({}))));
}

#[test]
fn a_reaction_frame_on_an_implausible_channel_is_ignored() {
    for channel in ["C1:1700000000.000100", "C 1", "C<script>", "C\u{202E}1", "C/../1", &"C".repeat(33)] {
        let v = reaction_frame("reaction_added", json!({"item.channel": channel}));
        assert_eq!(of(&v), Frame::Other, "{v}");
    }
    for channel in ["C0000000001", "D0123ABCD", "G1", &"C".repeat(32)] {
        let v = reaction_frame("reaction_added", json!({"item.channel": channel}));
        assert!(matches!(of(&v), Frame::Reaction { .. }), "{v}");
    }
}

#[test]
fn an_alias_in_a_frame_is_matched_by_its_canonical_name() {
    let name = |raw: &str| match of(&reaction_frame("reaction_added", json!({"reaction": raw}))) {
        Frame::Reaction { name, .. } => name,
        other => panic!("{raw}: {other:?}"),
    };
    assert_eq!(name("thumbsup"), name("+1"));
    assert_eq!(name("thumbsup").as_str(), "+1");
    assert_eq!(name("simple_smile").as_str(), "slightly_smiling_face");
    assert_eq!(name("thumbsup::skin-tone-3").as_str(), "+1::skin-tone-3");
    assert_ne!(name("+1::skin-tone-3"), name("+1"), "a skin tone is a reaction of its own");
    // Decomposed Hangul is its syllables; a workspace's own name stays as it is.
    assert_eq!(name("\u{1100}\u{1161}\u{11B7}\u{1109}\u{1161}").as_str(), "\u{AC10}\u{C0AC}");
    assert_eq!(name("party-blob").as_str(), "party-blob");
    let Frame::Reaction { conversation, ts, user, added, .. } =
        of(&reaction_frame("reaction_removed", json!({"reaction": "thumbsup"})))
    else {
        panic!("a reaction")
    };
    assert_eq!(
        (conversation.as_str(), ts, user.as_str(), added),
        ("C0000000001", Ts(1_700_000_000_000_100), "U0000000003", false)
    );
}

/// A live message carries its `client_msg_id` (a new one, a broadcast reply with its `root`, and
/// the inner message of an edit or a reply count); outer ids are not the message's, and a bad
/// one is none.
#[test]
fn an_edited_or_replied_frame_keeps_the_inner_client_msg_id() {
    let id = "0f8e2c1a-5b3d-4e6f-9a7b-1c2d3e4f5a6b";
    let other = "6b5a4f3e-2d1c-4b7a-8f6e-5d4c3b2a1f0e";
    let of_id = |v: serde_json::Value| match of(&v) {
        Frame::Message { message, broadcast, .. } => (message.client_msg_id.map(|c| c.as_str().to_string()), broadcast),
        other => panic!("{other:?}"),
    };
    let new = json!({"type": "message", "channel": "C1", "user": "U2", "text": "hi", "ts": "1.000001",
        "client_msg_id": id, "team": "T1"});
    assert_eq!(of_id(new), (Some(id.to_string()), false));
    let broadcast = json!({"type": "message", "subtype": "thread_broadcast", "channel": "C1", "user": "U2",
        "text": "also", "ts": "2.000000", "thread_ts": "1.000001", "client_msg_id": id,
        "root": {"type": "message", "ts": "1.000001", "client_msg_id": other, "user": "U2", "text": "root"},
        "blocks": [{"type": "rich_text", "elements": []}]});
    assert_eq!(of_id(broadcast), (Some(id.to_string()), true));
    let edit = json!({"type": "message", "subtype": "message_changed", "channel": "C1", "hidden": true,
        "ts": "9.000000", "client_msg_id": other,
        "message": {"user": "U2", "text": "fixed", "ts": "1.000001", "client_msg_id": id,
            "edited": {"user": "U2", "ts": "9.000000"}}});
    assert_eq!(of_id(edit).0.as_deref(), Some(id));
    let replied = json!({"type": "message", "subtype": "message_replied", "channel": "C1", "hidden": true,
        "client_msg_id": other,
        "message": {"user": "U2", "text": "parent", "ts": "1.000001", "reply_count": 1, "latest_reply": "2.000000"}});
    assert_eq!(of_id(replied).0, None, "the outer id is not the message's");
    let bad = json!({"type": "message", "channel": "C1", "user": "U2", "text": "hi", "ts": "3.000000",
        "client_msg_id": {"x": 1}});
    assert_eq!(of_id(bad).0, None, "read, with no id");
}

/// A live message names its thread's own message as its parent, as its frame's thread: a reply,
/// a reply also sent to the channel and an edit of one; a new message, a thread's own message, a
/// thread whose replies changed and a reply whose `thread_ts` cannot be read have none.
#[test]
fn a_live_reply_names_its_thread_as_parent_and_others_none() {
    let root = Some(Ts(1_000_001));
    let of_parent = |v: serde_json::Value| match of(&v) {
        Frame::Message { message, thread, .. } => {
            assert_eq!(message.parent, thread, "the frame's thread and the message's parent agree: {v}");
            message.parent
        }
        other => panic!("{other:?}"),
    };
    let new = json!({"type": "message", "channel": "C1", "user": "U2", "text": "hi", "ts": "1.000001"});
    assert_eq!(of_parent(new), None);
    let own = json!({"type": "message", "channel": "C1", "user": "U2", "text": "parent", "ts": "1.000001",
        "thread_ts": "1.000001"});
    assert_eq!(of_parent(own), None, "a thread's own message");
    let reply = json!({"type": "message", "channel": "C1", "user": "U2", "text": "re", "ts": "2.000000",
        "thread_ts": "1.000001"});
    assert_eq!(of_parent(reply), root);
    let broadcast = json!({"type": "message", "subtype": "thread_broadcast", "channel": "C1", "user": "U2",
        "text": "also", "ts": "3.000000", "thread_ts": "1.000001",
        "root": {"type": "message", "ts": "1.000001", "user": "U2", "text": "root", "thread_ts": "1.000001"}});
    assert_eq!(of_parent(broadcast), root);
    let edit = json!({"type": "message", "subtype": "message_changed", "channel": "C1", "hidden": true,
        "ts": "9.000000", "message": {"subtype": "thread_broadcast", "user": "U2", "text": "fixed",
            "ts": "3.000000", "thread_ts": "1.000001", "edited": {"user": "U2", "ts": "9.000000"}}});
    assert_eq!(of_parent(edit), root, "an edit of a reply also sent to the channel");
    let replied = json!({"type": "message", "subtype": "message_replied", "channel": "C1", "hidden": true,
        "ts": "3.000000", "thread_ts": "1.000001", "message": {"user": "U2", "text": "parent", "ts": "1.000001",
            "thread_ts": "1.000001", "reply_count": 2, "latest_reply": "3.000000"}});
    assert_eq!(of_parent(replied), None, "the thread's own message, whose replies changed");
    for bad in [json!(1), json!("soon"), json!({"ts": "1.000001"})] {
        let v = json!({"type": "message", "channel": "C1", "user": "U2", "text": "odd", "ts": "4.000000",
            "thread_ts": bad});
        assert_eq!(of_parent(v), None, "read, with no parent");
    }
}
