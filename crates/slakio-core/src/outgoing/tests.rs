use super::*;
use proptest::prelude::*;

fn wire(s: &str) -> String {
    OutgoingText::from_typed(&Typed::new(s), Broadcast::Plain).unwrap().wire().to_string()
}

/// Undo [`escape`] (the reader's decoding of Slack's three entities).
fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

proptest! {
    #[test]
    fn escape_leaves_no_angle_brackets_and_round_trips(s in "\\PC*") {
        let e = escape(&s);
        prop_assert!(!e.contains('<') && !e.contains('>'));
        prop_assert_eq!(unescape(&e), s);
    }
}

#[test]
fn a_pasted_channel_or_user_mention_is_sent_as_literal_text() {
    assert_eq!(
        wire("<!channel> hi <@U123> & <#C1|x> <https://a.b|c>"),
        "&lt;!channel&gt; hi &lt;@U123&gt; &amp; &lt;#C1|x&gt; &lt;https://a.b|c&gt;"
    );
    assert_eq!(wire("&lt;!here&gt;"), "&amp;lt;!here&amp;gt;", "an entity typed is text too");
    // Confirmed, only the bare words are encoded; a pasted sequence stays text.
    let t = OutgoingText::from_typed(&Typed::new("<!everyone> @here"), Broadcast::Confirmed).unwrap();
    assert_eq!(t.wire(), "&lt;!everyone&gt; <!here>");
}

#[test]
fn typed_and_outgoing_text_are_kept_apart_and_edit_gives_back_typed() {
    let typed = Typed::new("  a < b & @channel\r\n\n");
    let out = OutgoingText::from_typed(&typed, Broadcast::Confirmed).unwrap();
    assert_eq!(out.wire(), "  a &lt; b &amp; <!channel>");
    assert_eq!(typed.text(), "  a < b & @channel\r\n\n", "the typed content is untouched");
    // Debug prints lengths only.
    let shown = format!("{typed:?} {out:?}");
    assert!(!shown.contains("channel") && !shown.contains('<'), "{shown}");
}

#[test]
fn broadcast_words_are_found_case_insensitive_by_punctuation_and_never_in_code() {
    let words = |s: &str| broadcast_words(s).into_iter().map(|(r, w)| (s[r].to_string(), w)).collect::<Vec<_>>();
    use BroadcastWord::{Channel, Everyone, Here};
    let cases: &[(&str, &[(&str, BroadcastWord)])] = &[
        ("@here", &[("@here", Here)]),
        ("hi @Channel!", &[("@Channel", Channel)]),
        ("(@EVERYONE)", &[("@EVERYONE", Everyone)]),
        ("@channel, @here.", &[("@channel", Channel), ("@here", Here)]),
        ("「@here」", &[("@here", Here)]),
        ("line\n@here\n", &[("@here", Here)]),
        ("name@channel", &[]),
        ("@channels @heres @everyone_x x@here", &[]),
        ("`@here` and ``` @channel\n@everyone ```", &[]),
        ("`@here and @channel", &[("@here", Here), ("@channel", Channel)]),
        ("```\n@here", &[("@here", Here)]),
        ("@", &[]),
        ("@her", &[]),
    ];
    for (text, want) in cases {
        let want: Vec<(String, BroadcastWord)> = want.iter().map(|(s, w)| ((*s).to_string(), *w)).collect();
        assert_eq!(words(text), want, "{text:?}");
    }
    // Without confirmation the words go as typed.
    assert_eq!(wire("@here @Channel"), "@here @Channel");
}

#[test]
fn trailing_blank_lines_are_trimmed_and_blank_text_is_not_sendable() {
    assert_eq!(wire("\n \n  code\nx  \n\n \t"), "  code\nx");
    assert_eq!(wire("a\r\nb\rc"), "a\nb\nc");
    for blank in ["", " ", "\n\n", " \t\r\n "] {
        assert_eq!(
            OutgoingText::from_typed(&Typed::new(blank), Broadcast::Plain),
            Err(NotSendable::Empty),
            "{blank:?}"
        );
    }
}

#[test]
fn two_texts_go_out_as_one_message_only_when_equal_once_trimmed_as_sent() {
    let typed = Typed::new("  hello\nthere");
    for same in ["  hello\nthere", "  hello\nthere \n\n", "\n \n  hello\r\nthere\t"] {
        assert!(typed.sends_as(same), "{same:?}");
    }
    for other in ["hello\nthere", "  hello\nthere!", "  hello there", "  hello\n\nthere", ""] {
        assert!(!typed.sends_as(other), "{other:?}");
    }
}

#[test]
fn the_escaped_length_is_what_the_40000_limit_counts() {
    let fits = "a".repeat(TEXT_MAX);
    assert_eq!(OutgoingText::from_typed(&Typed::new(fits), Broadcast::Plain).map(|t| t.chars()), Ok(TEXT_MAX));
    // 39,999 characters typed, one of them `<`: four more once escaped.
    let over = format!("{}<", "a".repeat(TEXT_MAX - 2));
    assert_eq!(over.chars().count(), TEXT_MAX - 1);
    assert_eq!(OutgoingText::from_typed(&Typed::new(over), Broadcast::Plain), Err(NotSendable::TooLong { over: 2 }));
    // Characters, not bytes.
    // A Hangul syllable: three bytes, one character.
    let hangul = "\u{d55c}".repeat(TEXT_MAX);
    assert!(OutgoingText::from_typed(&Typed::new(hangul), Broadcast::Plain).is_ok());
}

#[test]
fn only_the_users_own_copy_in_the_same_place_with_the_id_or_ts_settles_a_sent_message() {
    use crate::model::{ClientMsgId, ConversationId, Message, Target, Ts, UserId, WorkspaceId};
    use crate::sanitize::Remote;
    let id = ClientMsgId::parse("0f8e2c1a-5b3d-4e6f-9a7b-1c2d3e4f5a6b").unwrap();
    let other_id = ClientMsgId::parse("6b5a4f3e-2d1c-4b7a-8f6e-5d4c3b2a1f0e").unwrap();
    let (me, them) = (UserId::new("UME"), UserId::new("UTHEM"));
    let ws = WorkspaceId::new("T1");
    let here = Target::Conversation { workspace: ws.clone(), conversation: ConversationId::new("C1") };
    let elsewhere = Target::Conversation { workspace: ws.clone(), conversation: ConversationId::new("C2") };
    let thread = Target::Thread { workspace: ws, conversation: ConversationId::new("C1"), thread: Ts(5) };
    let msg = |user: &UserId, client: Option<ClientMsgId>, ts: u64| Message {
        ts: Ts(ts),
        user: user.clone(),
        text: Remote::new("same text"),
        thread: None,
        reactions: Vec::new(),
        edited: false,
        files: Vec::new(),
        emoji_pictures: Vec::new(),
        system: None,
        client_msg_id: client,
        parent: None,
    };
    let sending = Sent { target: &here, client: id, ts: None };
    let placed = Sent { target: &here, client: id, ts: Some(Ts(9)) };
    // The user's own, here, by the id; once placed, by the ts too (a copy without an id).
    assert!(sending.settled_by(&me, &here, &msg(&me, Some(id), 9)));
    assert!(placed.settled_by(&me, &here, &msg(&me, None, 9)));
    // Never someone else's, even with the id copied and the same ts.
    assert!(!sending.settled_by(&me, &here, &msg(&them, Some(id), 9)));
    assert!(!placed.settled_by(&me, &here, &msg(&them, Some(id), 9)));
    // Never another place: another conversation, or a thread of the same one.
    assert!(!sending.settled_by(&me, &elsewhere, &msg(&me, Some(id), 9)));
    assert!(!sending.settled_by(&me, &thread, &msg(&me, Some(id), 9)));
    // Never another id, a missing one before the ts is known, or the text alone.
    assert!(!sending.settled_by(&me, &here, &msg(&me, Some(other_id), 9)));
    assert!(!sending.settled_by(&me, &here, &msg(&me, None, 9)));
    assert!(!placed.settled_by(&me, &here, &msg(&me, Some(other_id), 10)));
    // Its Debug print names nothing.
    let shown = format!("{placed:?}");
    assert!(!shown.contains("C1") && !shown.contains("0f8e") && !shown.contains('9'), "{shown}");
}

#[test]
fn the_widest_broadcast_word_is_everyone_then_channel_then_here() {
    use BroadcastWord::{Channel, Everyone, Here};
    assert!(Here < Channel && Channel < Everyone, "ordered by how many they notify");
    assert_eq!([Here, Channel, Everyone].map(BroadcastWord::word), ["@here", "@channel", "@everyone"]);
    assert_eq!(widest("nothing to tell anyone, name@here"), None);
    assert_eq!(widest("(@here)"), Some(Here));
    assert_eq!(widest("@channel, then @here"), Some(Channel));
    assert_eq!(widest("@here ... @EVERYONE and @Channel"), Some(Everyone), "any case, any order");
    assert_eq!(widest("`@everyone` and ```@channel``` but @here"), Some(Here), "never in code");
}

proptest! {
    #[test]
    fn escaped_chars_is_the_length_of_the_wire_text_as_sent(
        s in "([ a-z<>&@`\n\r\t\u{AC00}]|@here|@channel|@everyone){0,30}"
    ) {
        let n = escaped_chars(&Typed::new(s.clone()));
        // A broadcast word goes only as confirmed (there is no plain choice for it); without one
        // the two are the same text.
        match OutgoingText::from_typed(&Typed::new(s), Broadcast::Confirmed) {
            Ok(t) => prop_assert_eq!(n, t.chars()),
            Err(NotSendable::Empty) => prop_assert_eq!(n, 0),
            Err(NotSendable::TooLong { over }) => prop_assert_eq!(n, TEXT_MAX + over),
        }
    }
}

#[test]
fn escaped_chars_counts_what_the_limits_count() {
    assert_eq!(escaped_chars(&Typed::new("")), 0);
    assert_eq!(escaped_chars(&Typed::new(" \n\t\r\n ")), 0, "blank");
    assert_eq!(escaped_chars(&Typed::new("a < b & c")), "a &lt; b &amp; c".chars().count());
    // Trimmed as it is sent: blank lines first and blank space last are not counted, a line
    // end is one character, the first line's indent is.
    assert_eq!(escaped_chars(&Typed::new("\n\n  x\r\ny \n")), "  x\ny".chars().count());
    assert_eq!(escaped_chars(&Typed::new("\u{AC00}\u{AC01}")), 2, "characters, not bytes");
    // Each `&` is five once escaped: at the message limit, and one over.
    let at = "&".repeat(MESSAGE_MAX / 5);
    assert_eq!(escaped_chars(&Typed::new(at.clone())), MESSAGE_MAX);
    assert_eq!(escaped_chars(&Typed::new(format!("{at}x"))), MESSAGE_MAX + 1);
    // Past what Slack keeps: the count says by how much, as the encoder refuses it.
    let long = "<".repeat(TEXT_MAX / 4 + 1);
    assert_eq!(escaped_chars(&Typed::new(long.clone())), TEXT_MAX + 4);
    assert_eq!(OutgoingText::from_typed(&Typed::new(long), Broadcast::Plain), Err(NotSendable::TooLong { over: 4 }));
}

#[test]
fn escaped_chars_counts_a_broadcast_word_as_the_sequence_it_is_sent_as() {
    // 4,000 typed: `@channel` goes as `<!channel>`, two more.
    let typed = Typed::new(format!("@channel {}", "a".repeat(MESSAGE_MAX - 9)));
    assert_eq!(typed.text().chars().count(), MESSAGE_MAX);
    assert_eq!(escaped_chars(&typed), MESSAGE_MAX + 2);
    assert_eq!(escaped_chars(&typed), OutgoingText::from_typed(&typed, Broadcast::Confirmed).unwrap().chars());
    // Each word is two more, whichever it is, in any case.
    assert_eq!(
        escaped_chars(&Typed::new("@here @Everyone & @CHANNEL")),
        "<!here> <!everyone> &amp; <!channel>".chars().count()
    );
    // In a code span it is no broadcast word: counted as typed.
    assert_eq!(escaped_chars(&Typed::new("`@here`")), 7);
    assert_eq!(escaped_chars(&Typed::new("name@channel @channels")), 22, "not a word on its own");
}
