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
        assert!(typed.sends_as(&Typed::new(same)), "{same:?}");
    }
    for other in ["hello\nthere", "  hello\nthere!", "  hello there", "  hello\n\nthere", ""] {
        assert!(!typed.sends_as(&Typed::new(other)), "{other:?}");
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
    let widest = |s: &str| widest(&Typed::new(s));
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

fn person(id: &str) -> Mentionable {
    Mentionable::new(&UserId::new(id)).expect("a person's id")
}

/// `text` with each of `picked` (the words shown, the id) at its first place in it.
fn picked(text: &str, picked: &[(&str, &str)]) -> Typed {
    let at = |shown: &str| text.find(shown).expect("the words are in the text");
    let mentions =
        picked.iter().map(|(shown, id)| Mention { at: at(shown), who: person(id), shown: shown.to_string() });
    let typed = Typed::with_mentions(text, mentions.collect());
    assert_eq!(typed.mentions().len(), picked.len(), "each stands over its words");
    typed
}

fn sent(typed: &Typed, broadcast: Broadcast) -> String {
    OutgoingText::from_typed(typed, broadcast).unwrap().wire().to_string()
}

#[test]
fn a_picked_mention_goes_out_as_its_id_and_the_text_around_it_escaped() {
    let typed = picked("\n a < b, @Minsu Kim & @Ann: <@U9> \r\n", &[("@Minsu Kim", "U012AB3CD"), ("@Ann", "W77")]);
    assert_eq!(sent(&typed, Broadcast::Plain), " a &lt; b, <@U012AB3CD> &amp; <@W77>: &lt;@U9&gt;");
    assert_eq!(typed.text(), "\n a < b, @Minsu Kim & @Ann: <@U9> \r\n", "what is shown stays");
    // Alone it is a message, and what is written against it stays against it.
    assert_eq!(sent(&picked("@Ann", &[("@Ann", "U77")]), Broadcast::Plain), "<@U77>");
    assert_eq!(sent(&picked("cc @Ann\u{B2D8}!", &[("@Ann", "U77")]), Broadcast::Plain), "cc <@U77>\u{B2D8}!");
    // On a first line of its own it is no blank line.
    assert_eq!(sent(&picked("@Ann\nhi", &[("@Ann", "U77")]), Broadcast::Plain), "<@U77>\nhi");
}

#[test]
fn a_person_named_channel_asks_nothing_and_is_never_a_broadcast() {
    for shown in ["@channel", "@Channel (minsu.k)", "@here", "@everyone", "@Ann @here", "@a `@everyone"] {
        let text = format!("hi {shown} there");
        let typed = picked(&text, &[(shown, "U77")]);
        assert_eq!(widest(&typed), None, "{shown}");
        // Even with a yes meant for something else.
        assert_eq!(sent(&typed, Broadcast::Confirmed), "hi <@U77> there", "{shown}");
    }
}

#[test]
fn a_broadcast_word_next_to_a_mention_still_asks() {
    use BroadcastWord::{Channel, Everyone, Here};
    // (before, after, the word asked about, as sent once confirmed)
    let cases = [
        ("@here ", "", Here, "<!here> <@U77>"),
        ("", " @channel", Channel, "<@U77> <!channel>"),
        ("@here", "", Here, "<!here><@U77>"),
        ("", "@channel", Channel, "<@U77><!channel>"),
        ("@everyone", "@here", Everyone, "<!everyone><@U77><!here>"),
        ("`", "` @here", Here, "`<@U77>` <!here>"),
    ];
    for shown in ["@Ann", "@channel", "@x`y", "@```", "@_"] {
        for (before, after, word, wire) in cases {
            let at = before.len();
            let mention = Mention { at, who: person("U77"), shown: shown.to_string() };
            let typed = Typed::with_mentions(format!("{before}{shown}{after}"), vec![mention]);
            assert_eq!(widest(&typed), Some(word), "{shown} in {wire}");
            assert_eq!(sent(&typed, Broadcast::Confirmed), wire, "{shown}");
        }
    }
}

#[test]
fn the_count_is_of_the_mention_as_sent() {
    let long = format!("@{}", "n".repeat(60));
    let typed = picked(&format!("{long} hi"), &[(&long, "U012AB3CD")]);
    assert_eq!(escaped_chars(&typed), "<@U012AB3CD> hi".chars().count());
    // Text over the limit by a name alone is not over it.
    let text = format!("{long}{}", "a".repeat(MESSAGE_MAX - 12));
    assert_eq!(escaped_chars(&picked(&text, &[(&long, "U012AB3CD")])), MESSAGE_MAX);
}

#[test]
fn the_same_words_with_and_without_a_mention_are_two_messages() {
    let plain = Typed::new("hi @Ann");
    let ann = picked("hi @Ann", &[("@Ann", "U77")]);
    assert!(!plain.sends_as(&ann) && !ann.sends_as(&plain) && plain != ann);
    // Another person of the same name is another message; the same person by another name is not.
    assert!(!ann.sends_as(&picked("hi @Ann", &[("@Ann", "U78")])));
    assert!(ann.sends_as(&picked("hi @Ann (ann.lee) \n", &[("@Ann (ann.lee)", "U77")])));
    // What is typed never passes for one.
    assert!(!ann.sends_as(&Typed::new("hi <@U77>")));
}

#[test]
fn a_span_that_does_not_fit_its_text_becomes_text() {
    let at = |at: usize, shown: &str| Mention { at, who: person("U77"), shown: shown.to_string() };
    let hangul = "\u{BBFC}\u{C218}";
    let text = format!("a @Ann @Bob {hangul}");
    let cases = [
        ("past the end", vec![at(100, "@Ann")]),
        ("ends past the end", vec![at(12, "@Annabel Lee")]),
        ("over other words", vec![at(2, "@Bob"), at(7, "@Ann")]),
        ("inside a character", vec![at(13, "@")]),
        ("no `@` first", vec![at(12, hangul)]),
        ("nothing", vec![at(2, "")]),
    ];
    for (what, mentions) in cases {
        let typed = Typed::with_mentions(text.clone(), mentions);
        assert_eq!(typed, Typed::new(text.clone()), "{what}");
        assert_eq!(sent(&typed, Broadcast::Plain), text, "{what}");
    }
    // Two over the same words: the first; in any order given.
    let typed = Typed::with_mentions(text.clone(), vec![at(7, "@Bob"), at(2, "@Ann @Bob"), at(2, "@Ann")]);
    assert_eq!(typed.mentions(), [at(2, "@Ann @Bob")]);
}

#[test]
fn only_u_and_w_ids_can_be_mentioned() {
    let longest = format!("U{}", "A".repeat(31));
    for id in ["U012AB3CD", "W77", "USLACKBOT", &longest] {
        assert!(Mentionable::new(&UserId::new(id)).is_some(), "{id}");
    }
    let over = format!("{longest}A");
    let refused = [
        "",
        "U",
        "U1",
        "B012AB3CD",
        "B1~0f3a",
        "U1~0f3a",
        "C012AB3CD",
        "S012AB3CD",
        "u012ab3cd",
        "U012ab3cd",
        "U12 3",
        "U12>",
        "U12|x",
        "!here",
        "U12\n3",
        "U12\u{BBFC}",
        &over,
    ];
    for id in refused {
        assert!(Mentionable::new(&UserId::new(id)).is_none(), "{id:?}");
    }
}

#[test]
fn typed_and_mentions_print_no_text_name_or_id() {
    let typed = picked("hi @Minsu Kim", &[("@Minsu Kim", "U012AB3CD")]);
    let out = OutgoingText::from_typed(&typed, Broadcast::Plain).unwrap();
    let shown = format!("{typed:?} {out:?} {:?} {:?}", typed.mentions(), typed.mentions()[0].who);
    assert!(!shown.contains("hi") && !shown.contains("insu") && !shown.contains("012"), "{shown}");
    assert!(shown.contains("13 chars") && shown.contains("1 mentions"), "how much is said: {shown}");
}

#[test]
fn code_open_at_the_end_is_told_from_code_closed_or_on_another_line() {
    for open in ["`", "a `b", "```", "```\nlet a = `b`;\n", "`a` and `", "``` a ``` ```b", "x\n`y"] {
        assert!(in_code(open), "{open:?}");
    }
    for closed in ["", "a", "`a`", "`a\n", "```a```", "``` ` ``` b", "a `b` c `d` "] {
        assert!(!in_code(closed), "{closed:?}");
    }
}

/// What a name may hold, and what may stand beside it.
const HOSTILE: &str = "([ -~\n\t\u{202E}\u{301}\u{BBFC}]|<!channel>|<@U1>|@here|@channel|`|```|&amp;){0,12}";

proptest! {
    #[test]
    fn whatever_a_name_holds_the_wire_has_only_the_id(before in HOSTILE, name in HOSTILE, after in HOSTILE) {
        let shown = format!("@{name}");
        let mention = Mention { at: before.len(), who: person("U012AB3CD"), shown: shown.clone() };
        let typed = Typed::with_mentions(format!("{before}{shown}{after}"), vec![mention]);
        prop_assert_eq!(typed.mentions().len(), 1);
        // As if a one-letter name were shown: no byte of the name decides anything.
        let short = Mention { at: before.len(), who: person("U012AB3CD"), shown: "@x".to_string() };
        let short = Typed::with_mentions(format!("{before}@x{after}"), vec![short]);
        for broadcast in [Broadcast::Plain, Broadcast::Confirmed] {
            prop_assert_eq!(sent(&typed, broadcast), sent(&short, broadcast));
        }
        prop_assert_eq!(widest(&typed), widest(&short));
        prop_assert_eq!(sent(&typed, Broadcast::Plain).matches("<@U012AB3CD>").count(), 1);
        prop_assert_eq!(sent(&typed, Broadcast::Plain).matches('<').count(), 1);
    }

    #[test]
    fn no_text_typed_or_pasted_ever_goes_out_as_a_mention(s in HOSTILE) {
        for broadcast in [Broadcast::Plain, Broadcast::Confirmed] {
            if let Ok(out) = OutgoingText::from_typed(&Typed::new(s.clone()), broadcast) {
                let known = ["<!here>", "<!channel>", "<!everyone>"];
                let rest = known.iter().fold(out.wire().to_string(), |t, k| t.replace(k, ""));
                prop_assert!(!rest.contains('<'), "{rest:?}");
                prop_assert!(!out.wire().contains("<@"));
            }
        }
    }
}

#[test]
fn text_is_parted_into_code_and_the_rest() {
    let cases: &[(&str, &[(bool, &str)])] = &[
        ("", &[]),
        ("a :b: c", &[(false, "a :b: c")]),
        ("a `b` c", &[(false, "a "), (true, "`b`"), (false, " c")]),
        ("`a``b`", &[(true, "`a`"), (true, "`b`")]),
        ("```a\n`b```c", &[(true, "```a\n`b```"), (false, "c")]),
        ("open `a\nb` c", &[(false, "open `a\nb` c")]),
        ("open ```a `b`", &[(false, "open ```a "), (true, "`b`")]),
    ];
    for (text, parts) in cases {
        assert_eq!(code_parts(text), *parts, "{text}");
    }
}
