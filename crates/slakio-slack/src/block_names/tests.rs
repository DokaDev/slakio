use super::*;
use serde_json::json;

const ME: &str = "U0SECRETME";

fn log(name: &str) -> (BlockNames, Diag, std::path::PathBuf) {
    let path = crate::scratch::folder(&format!("block-names-{name}")).join("blocks.log");
    let diag = Diag::to(path.clone());
    (BlockNames::new(diag.clone()).of(ME), diag, path)
}

/// What the file says, without the time each line starts with.
fn lines(diag: &Diag, path: &std::path::Path) -> Vec<String> {
    diag.flush();
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines().map(|l| l.split_once(' ').unwrap().1.to_string()).collect()
}

fn page(messages: &Value) -> Vec<u8> {
    json!({"ok": true, "messages": messages}).to_string().into_bytes()
}

/// A message of the user's at second `n`, of `blocks`.
fn mine(n: usize, blocks: &Value) -> Value {
    json!({"type": "message", "user": ME, "ts": format!("17000000{n:02}.000100"), "text": "x", "blocks": blocks})
}

fn rich(elements: &Value) -> Value {
    json!([{"type": "rich_text", "block_id": "a1B2", "elements": elements}])
}

/// A message of one section holding `element`.
fn section(n: usize, element: &Value) -> Value {
    mine(n, &rich(&json!([{"type": "rich_text_section", "elements": [element]}])))
}

#[test]
fn everything_documented_is_known_in_lists_and_quotes_too() {
    let (names, diag, path) = log("known");
    let style = json!({"bold": true, "italic": true, "strike": false, "underline": true, "code": true,
        "highlight": true, "client_highlight": true, "unlink": true});
    let inline = json!([
        {"type": "text", "text": "words", "style": style},
        {"type": "link", "url": "https://a.example", "text": "t", "unsafe": true, "from_llm": false,
         "is_slack_url": false, "truncated": false, "style": style},
        {"type": "user", "user_id": "U1", "from_llm": false, "style": style},
        {"type": "channel", "channel_id": "C1", "tab_id": "T", "from_llm": false, "style": style},
        {"type": "usergroup", "usergroup_id": "S1", "style": style},
        {"type": "broadcast", "range": "here", "style": style},
        {"type": "emoji", "name": "wave", "unicode": "1f44b", "skin_tone": 2, "style": style},
        {"type": "date", "timestamp": 1, "format": "{date}", "timezone": "UTC", "url": "u", "fallback": "f"},
        {"type": "color", "value": "#ffffff"},
        {"type": "team", "team_id": "T1"},
    ]);
    let item = json!({"type": "rich_text_section", "elements": inline});
    let blocks = rich(&json!([
        item,
        {"type": "rich_text_list", "style": "bullet", "indent": 0, "border": 0, "elements": [item, item]},
        {"type": "rich_text_list", "style": "ordered", "indent": 1, "offset": 2, "elements": [item]},
        {"type": "rich_text_quote", "border": 1, "elements": inline},
        {"type": "rich_text_preformatted", "border": 0, "language": "rust",
         "elements": [{"type": "text", "text": "x"}, {"type": "link", "url": "u"}]},
    ]));
    names.answered(Method::ConversationsHistory, &page(&json!([mine(1, &blocks)])));
    assert_eq!(lines(&diag, &path), ["blocks counted messages looked=1 with_blocks=1 all_known=1 unknown=0"]);
}

#[test]
fn each_unknown_name_is_told_with_its_place_and_how_many_messages_have_it() {
    let (names, diag, path) = log("unknown");
    let text = json!({"type": "text", "text": "a", "new_key": 1, "style": {"bold": true, "glow": true, "code": 1}});
    let nested = rich(&json!([
        {"type": "rich_text_list", "style": "dashed", "elements": [
            {"type": "rich_text_section", "elements": [text, text]},
            {"type": "rich_text_quote", "elements": []},
        ]},
        {"type": "rich_text_quote", "elements": [{"type": "canvas", "inside": "never looked at"}]},
        {"type": "rich_text_preformatted", "elements": [{"type": "user", "user_id": "U1"}]},
    ]));
    let messages = json!([
        mine(1, &nested),
        section(2, &json!({"type": "text", "text": "b", "new_key": "x"})),
        section(3, &json!({"type": "text", "text": "plain"})),
        mine(4, &json!([{"type": "section", "text": {}}])),
        mine(5, &json!("not a list")),
        json!({"user": ME, "ts": "1700000006.000100", "text": "no blocks"}),
        mine(7, &json!([])),
    ]);
    names.answered(Method::ConversationsReplies, &page(&messages));
    let got = lines(&diag, &path);
    let want = [
        "blocks field unknown_block in=message name=section messages=1",
        "blocks field unknown_element in=list name=rich_text_quote messages=1",
        "blocks field unknown_element in=preformatted name=user messages=1",
        "blocks field unknown_element in=quote name=canvas messages=1",
        "blocks field unknown_key in=list.section.text name=new_key messages=1",
        "blocks field unknown_key in=list.section.text.style name=glow messages=1",
        "blocks field unknown_key in=section.text name=new_key messages=1",
        "blocks field unknown_value in=list name=style messages=1",
        "blocks field unknown_value in=list.section.text.style name=code messages=1",
        "blocks field unknown_value in=message name=blocks messages=1",
        "blocks counted messages looked=7 with_blocks=5 all_known=1 unknown=4",
    ];
    assert_eq!(got, want, "{got:#?}");
}

#[test]
fn a_message_counts_once_a_run_and_the_last_lines_hold_the_totals_of_every_user() {
    let (names, diag, path) = log("once");
    let odd = |n| section(n, &json!({"type": "text", "text": "b", "new_key": 1}));
    let body = page(&json!([odd(1), odd(2)]));
    names.answered(Method::ConversationsHistory, &body);
    names.answered(Method::ConversationsHistory, &body);
    names.live(&odd(2).to_string());
    assert_eq!(lines(&diag, &path).len(), 2, "read again: nothing new to say");
    let view = json!({"ok": true, "history": {"messages": [odd(3)]}}).to_string();
    names.answered(Method::ConversationsView, view.as_bytes());
    let mut other = odd(1);
    other["user"] = json!("U0OTHERTEAM");
    names.of("U0OTHERTEAM").live(&other.to_string());
    let got = lines(&diag, &path);
    let want = [
        "blocks field unknown_key in=section.text name=new_key messages=4",
        "blocks counted messages looked=4 with_blocks=4 all_known=0 unknown=4",
    ];
    assert_eq!(got[got.len() - 2..], want, "{got:#?}");
}

#[test]
fn others_messages_and_notices_are_not_looked_at() {
    let (names, diag, path) = log("others");
    let odd = json!({"type": "text", "text": "b", "new_key": 1});
    let mut theirs = section(1, &odd);
    theirs["user"] = json!("U0THEIRS");
    let mut joined = section(2, &odd);
    joined["subtype"] = json!("channel_join");
    let mut nobody = section(3, &odd);
    nobody.as_object_mut().unwrap().remove("user");
    let mut app = section(6, &odd);
    app["bot_id"] = json!("B0SECRET");
    names.answered(Method::ConversationsHistory, &page(&json!([theirs, joined, nobody, app])));
    names.live(&theirs.to_string());
    names.live(&json!({"type": "message", "subtype": "message_changed", "message": theirs}).to_string());
    // Before anyone is signed in no message is the user's, not even one that names nobody.
    let mut empty = section(4, &odd);
    empty["user"] = json!("");
    BlockNames::new(diag.clone()).live(&empty.to_string());
    // What is no list of messages, or no JSON.
    names.answered(Method::UsersInfo, &page(&json!([section(5, &odd)])));
    names.answered(Method::ConversationsHistory, b"<html>");
    names.live("{");
    diag.flush();
    assert!(!path.exists(), "{:?}", lines(&diag, &path));
}

/// A live message is told the moment it comes, so a line's time would be the message's.
#[test]
fn live_messages_posted_or_changed_are_told_with_the_day_only() {
    let (names, diag, path) = log("live");
    names.live(&section(1, &json!({"type": "text", "text": "b", "new_key": 1})).to_string());
    let edited = section(2, &json!({"type": "text", "text": "b", "newer_key": 1}));
    let changed = json!({"type": "message", "subtype": "message_changed", "channel": "C1", "message": edited});
    names.live(&changed.to_string());
    let got = lines(&diag, &path);
    let want = [
        "blocks field unknown_key in=section.text name=new_key messages=1",
        "blocks counted messages looked=1 with_blocks=1 all_known=0 unknown=1",
        "blocks field unknown_key in=section.text name=newer_key messages=1",
        "blocks counted messages looked=2 with_blocks=2 all_known=0 unknown=2",
    ];
    assert_eq!(got, want, "{got:#?}");
    let text = std::fs::read_to_string(&path).unwrap();
    for line in text.lines() {
        let day = line.split(' ').next().unwrap();
        let form: String = day.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
        assert_eq!(form, "0000-00-00", "{line}");
        assert!(!line.contains(':'), "{line}");
    }
}

#[test]
fn off_nothing_is_even_parsed() {
    let (names, ..) = log("parsed");
    assert!(names.parsed(b"{}").is_some());
    assert!(BlockNames::default().of(ME).parsed(b"{}").is_none());
}

#[test]
fn names_that_are_no_plain_key_are_other() {
    for name in ["style", "is_slack_url", "canvas_message_unfurl", "image_1024", "a"] {
        assert_eq!(plain(name), name);
    }
    for name in [
        "",
        "U0SECRET",
        "u0123456789",
        "1700000001",
        "1700000001.000100",
        "Secret",
        "two words",
        "a-b",
        "a.b",
        "https://secret.example/x",
        concat!("me", "@secret.example"),
        "caf\u{e9}",
        "\u{1b}[31mred",
        "a\nb",
        "_private",
        "averyveryveryveryverylongname_32",
    ] {
        assert_eq!(plain(name), "other", "{name:?}");
    }
}

/// Keys, types and values that try to carry words, ids, names, addresses and times out: none of
/// it is in the file, and every line is of the few forms there are.
#[test]
fn nothing_of_a_message_but_plain_names_reaches_the_file() {
    let (names, diag, path) = log("leaks");
    let secrets = [
        "Secret words",
        "U0SECRETID",
        "C0SECRETID",
        "https://secret.example/path?q=1",
        concat!("secret", "@mail.example"),
        "1700000009.123456",
        "Kim Secret",
        "secret-channel",
        "line\nblocks counted messages looked=999",
        concat!("xo", "xc-1-2-SECRET"),
    ];
    let mut messages = Vec::new();
    for (n, s) in secrets.iter().enumerate() {
        let mut text = json!({"type": "text", "text": s, "style": {"bold": s}, "plain_name": s});
        text[*s] = json!(s);
        text["style"][*s] = json!(true);
        let list = json!([
            {"type": "rich_text_list", "style": s, "indent": s, "elements": [
                {"type": "rich_text_section", "elements": [text, {"type": s, "text": s}]}]},
            {"type": "rich_text_quote", "elements": s},
            {"type": "rich_text_section", "elements": [
                {"type": "broadcast", "range": s},
                {"type": "emoji", "name": {"secretname": s}},
                {"type": "unheard_of", "secretinside": s}]},
            s,
        ]);
        let mut m = mine(n, &rich(&list));
        m["blocks"][0][*s] = json!(s);
        m["text"] = json!(s);
        m["secretkey"] = json!(s);
        messages.push(m);
    }
    names.answered(Method::ConversationsHistory, &page(&json!(messages)));
    let got = lines(&diag, &path);
    let text = got.join("\n");
    for s in secrets.iter().copied().chain(["ecret", "SECRET", "999", "17000000", "mail", "[", ME]) {
        assert!(!text.contains(s), "`{s}` in\n{text}");
    }
    assert!(text.contains("unknown_key in=list.section.text name=plain_name messages=10"));
    assert!(text.contains("unknown_key in=rich_text name=other messages=10"), "{text}");
    for line in &got {
        let words: Vec<&str> = line.split(' ').collect();
        let form = match words[..] {
            ["blocks", "field", what, place, name, n] => {
                ["unknown_block", "unknown_element", "unknown_key", "unknown_value"].contains(&what)
                    && ["in=rich_text", "in=list", "in=quote", "in=section"].iter().any(|p| place.starts_with(p))
                    && name.starts_with("name=")
                    && n == "messages=10"
            }
            ["blocks", "counted", "messages", ..] => line.ends_with("looked=10 with_blocks=10 all_known=0 unknown=10"),
            _ => false,
        };
        assert!(form, "{line}");
    }
}

#[test]
fn past_the_most_names_the_rest_count_as_one() {
    let (names, diag, path) = log("many");
    let letters = |n: usize| [n / 26, n % 26].map(|i| char::from(b'a' + u8::try_from(i).unwrap())).iter().collect();
    let mut text = json!({"type": "text", "text": "x"});
    for n in 0..NAMES_MAX + 50 {
        let name: String = letters(n);
        text[format!("key_{name}")] = json!(1);
    }
    names.answered(Method::ConversationsHistory, &page(&json!([section(1, &text), section(2, &text)])));
    let got = lines(&diag, &path);
    assert!(got.len() <= NAMES_MAX + 5, "{}", got.len());
    assert!(got.contains(&"blocks field unknown_key in=other name=other messages=2".to_string()), "{got:#?}");
}

#[test]
fn the_longest_place_is_told_whole() {
    let (names, diag, path) = log("place");
    let e = json!({"type": "usergroup", "usergroup_id": "S1", "style": {"glow": true}});
    let item = json!({"type": "rich_text_section", "elements": [e]});
    let list = json!([{"type": "rich_text_list", "style": "bullet", "elements": [item]}]);
    names.answered(Method::ConversationsHistory, &page(&json!([mine(1, &rich(&list))])));
    let want = "blocks field unknown_key in=list.section.usergroup.style name=glow messages=1";
    assert_eq!(lines(&diag, &path)[0], want);
}
