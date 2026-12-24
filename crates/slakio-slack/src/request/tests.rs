//! Golden tests: the exact requests, against synthetic credentials and fixed ids and time.

use super::*;

/// A synthetic token (spelled in two parts so no file holds a token-shaped string).
const TOKEN: &str = concat!("xo", "xc-TEST");

struct FixedIds;

impl Ids for FixedIds {
    fn hex(&mut self, bytes: usize) -> String {
        "ab".repeat(bytes)
    }
}

fn setup(team: Option<&str>) -> (Credentials, Session, Endpoints) {
    let mut session = Session::new(&mut FixedIds);
    if let Some(t) = team {
        session.set_team(t);
    }
    let endpoints = Endpoints::local("127.0.0.1:9".parse().unwrap()).unwrap();
    (Credentials::new(TOKEN, "cookie-TEST%2F1"), session, endpoints)
}

const MAC_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Safari/537.36";

fn header_names(p: &Prepared) -> Vec<&'static str> {
    p.headers.iter().map(|(n, _)| *n).collect()
}

#[test]
fn a_boot_request_before_sign_in_matches_the_web_client() {
    let (creds, session, endpoints) = setup(None);
    let call = Call::form(
        Method::ClientUserBoot,
        &[("version_all_channels", "false"), ("return_all_relevant_mpdms", "true"), ("omit_extras", "a,b")],
    );
    let p = prepare(&call, &creds, &session, &endpoints, 1_767_603_600_042, &mut FixedIds, Os::Mac).unwrap();
    assert_eq!(
        p.url,
        "http://127.0.0.1:9/api/client.userBoot?_x_id=noversion-1767603600.042&_x_version_ts=1785403654\
         &_x_foreground=true&_x_frontend_build_type=current&_x_desktop_ia=4&_x_gantry=true&fp=6e&_x_num_retries=0"
    );
    assert_eq!(
        p.body,
        format!(
            "token={TOKEN}&version_all_channels=false&return_all_relevant_mpdms=true&omit_extras=a%2Cb\
             &_x_reason=initial-data&_x_sonic=true&_x_app_name=client"
        )
    );
    assert_eq!(
        p.headers,
        vec![
            ("User-Agent", MAC_UA.to_string()),
            ("Accept", "*/*".to_string()),
            ("Accept-Language", "en-US,en;q=0.9".to_string()),
            ("Origin", "https://app.slack.com".to_string()),
            ("Sec-Fetch-Site", "same-site".to_string()),
            ("Sec-Fetch-Mode", "cors".to_string()),
            ("Sec-Fetch-Dest", "empty".to_string()),
            ("Sec-Ch-Ua", "\"Not;A=Brand\";v=\"8\", \"Chromium\";v=\"150\", \"Google Chrome\";v=\"150\"".to_string()),
            ("Sec-Ch-Ua-Mobile", "?0".to_string()),
            ("Sec-Ch-Ua-Platform", "\"macOS\"".to_string()),
            ("Cache-Control", "no-cache".to_string()),
            ("Pragma", "no-cache".to_string()),
            ("Priority", "u=1, i".to_string()),
            ("Content-Type", "application/x-www-form-urlencoded".to_string()),
            ("Cookie", "d=cookie-TEST%2F1".to_string()),
        ]
    );
}

#[test]
fn after_sign_in_the_query_carries_the_session_route_and_trace() {
    let (creds, session, endpoints) = setup(Some("T0TEST"));
    let call = Call::form(Method::ClientCounts, &[]);
    let p = prepare(&call, &creds, &session, &endpoints, 1_767_603_600_005, &mut FixedIds, Os::Linux).unwrap();
    let trace = "ab".repeat(16);
    let span = "ab".repeat(8);
    assert_eq!(
        p.url,
        format!(
            "http://127.0.0.1:9/api/client.counts?_x_id=abababab-1767603600.005&_x_csid=abababababa\
             &slack_route=T0TEST&_x_version_ts=1785403654&_x_foreground=true&_x_frontend_build_type=current\
             &_x_desktop_ia=4&_x_gantry=true&_x_b3_traceid={trace}&_x_b3_spanid={span}&_x_b3_sampled=1\
             &fp=6e&_x_num_retries=0"
        )
    );
    assert_eq!(
        p.body,
        format!("token={TOKEN}&_x_reason=fetchClientCountsOnConnect&_x_mode=online&_x_sonic=true&_x_app_name=client")
    );
    assert!(p.headers.iter().any(|h| *h == ("Sec-Ch-Ua-Platform", "\"Linux\"".to_string())));
}

#[test]
fn a_view_sends_no_reason_and_no_mode() {
    let (creds, session, endpoints) = setup(Some("T0TEST"));
    let call = Call::form(Method::ConversationsView, &[("channel", "C0TEST"), ("count", "28")]);
    let p = prepare(&call, &creds, &session, &endpoints, 0, &mut FixedIds, Os::Mac).unwrap();
    assert_eq!(p.body, format!("token={TOKEN}&channel=C0TEST&count=28&_x_sonic=true&_x_app_name=client"));
}

#[test]
fn the_token_is_never_a_header_and_no_referer_or_encoding_is_sent() {
    let (creds, session, endpoints) = setup(Some("T0TEST"));
    for m in Method::ALL {
        let call = if m.edge() { Call::json(*m, serde_json::Map::new()) } else { Call::form(*m, &[]) };
        let p = prepare(&call, &creds, &session, &endpoints, 0, &mut FixedIds, Os::Mac).unwrap();
        let names = header_names(&p);
        for absent in ["Authorization", "Referer", "Accept-Encoding"] {
            assert!(!names.contains(&absent), "{m:?} sends {absent}");
        }
        assert!(p.headers.iter().all(|(_, v)| !v.contains(TOKEN)), "{m:?}");
        assert!(!p.url.contains(TOKEN), "{m:?}");
        assert!(p.body.contains(TOKEN), "{m:?}");
    }
}

#[test]
fn an_edge_lookup_has_the_small_query_and_a_sorted_json_body() {
    let (creds, session, endpoints) = setup(Some("T0TEST"));
    let mut body = serde_json::Map::new();
    body.insert("updated_ids".into(), serde_json::json!({"C0TEST": 1}));
    body.insert("check_interaction".into(), serde_json::json!(true));
    let p =
        prepare(&Call::json(Method::EdgeChannelsInfo, body), &creds, &session, &endpoints, 0, &mut FixedIds, Os::Mac)
            .unwrap();
    let (trace, span) = ("ab".repeat(16), "ab".repeat(8));
    assert_eq!(
        p.url,
        format!(
            "http://127.0.0.1:9/cache/T0TEST/channels/info?_x_app_name=client&_x_b3_traceid={trace}\
             &_x_b3_spanid={span}&_x_b3_sampled=1&fp=6e&_x_num_retries=0"
        )
    );
    assert_eq!(
        p.body,
        format!("{{\"check_interaction\":true,\"token\":\"{TOKEN}\",\"updated_ids\":{{\"C0TEST\":1}}}}")
    );
    assert!(p.headers.contains(&("Content-Type", "text/plain;charset=UTF-8".to_string())));
}

#[test]
fn an_edge_lookup_before_sign_in_is_refused() {
    let (creds, session, endpoints) = setup(None);
    let call = Call::json(Method::EdgeUsersInfo, serde_json::Map::new());
    assert!(prepare(&call, &creds, &session, &endpoints, 0, &mut FixedIds, Os::Mac).is_err());
}

#[test]
fn only_a_loopback_address_is_an_endpoint() {
    assert!(Endpoints::local("127.0.0.1:1".parse().unwrap()).is_some());
    assert!(Endpoints::local("[::1]:1".parse().unwrap()).is_some());
    assert!(Endpoints::local("192.0.2.1:443".parse().unwrap()).is_none());
}

#[test]
fn form_encoding_is_the_browsers() {
    assert_eq!(encode("a b,c/d~e_f.g-h"), "a+b%2Cc%2Fd~e_f.g-h");
    assert_eq!(encode("\u{e9}"), "%C3%A9");
}

#[test]
fn random_ids_have_the_asked_length() {
    let mut ids = RandomIds::default();
    let (a, b) = (ids.hex(16), ids.hex(16));
    assert_eq!(a.len(), 32);
    assert_ne!(a, b);
    assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn a_prepared_request_never_prints_its_token_or_cookie() {
    let (creds, session, endpoints) = setup(Some("T0TEST"));
    let p = prepare(&Call::form(Method::ClientCounts, &[]), &creds, &session, &endpoints, 0, &mut FixedIds, Os::Mac)
        .unwrap();
    let printed = format!("{p:?}");
    assert!(!printed.contains(TOKEN), "{printed}");
    assert!(!printed.contains("cookie-TEST"), "{printed}");
    assert!(printed.contains("client.counts") && printed.contains("<redacted>"), "{printed}");
}

#[test]
fn only_a_workspaces_own_host_is_a_workspace() {
    for ok in ["example.slack.com", "my-team.slack.com", "org.enterprise.slack.com"] {
        assert!(Endpoints::workspace(ok).is_some(), "{ok}");
    }
    for no in [
        "enterprise.slack.com",
        "app.enterprise.slack.com",
        "edgeapi.slack.com",
        "wss-primary.slack.com",
        "wss-backup.slack.com",
        "downloads.slack.com",
        "slack.com",
        "a.b.slack.com",
    ] {
        assert!(Endpoints::workspace(no).is_none(), "{no}");
    }
}

#[test]
fn the_socket_opens_as_the_web_client_opens_it() {
    let (creds, session, _) = setup(Some("T1"));
    let endpoints = Endpoints::workspace("example.slack.com").unwrap();
    let with_ds = Credentials::new(TOKEN, "cookie-TEST%2F1").with_ds("ds-TEST");
    let o = opening(&with_ds, &session, &endpoints, &mut FixedIds, Os::Mac).unwrap();
    assert_eq!(
        o.url,
        format!(
            "wss://wss-primary.slack.com/?token={TOKEN}&sync_desync=1&slack_client=desktop&start_args=%3Fagent%3Dclient\
             %26org_wide_aware%3Dtrue%26agent_version%3D1785403654%26eac_cache_ts%3Dtrue%26cache_ts%3D0\
             %26name_tagging%3Dtrue%26only_self_subteams%3Dtrue%26connect_only%3Dtrue%26ms_latest%3Dtrue\
             &no_query_on_subscribe=1&flannel=3&lazy_channels=1&gateway_server=T1-1&batch_presence_aware=1"
        )
    );
    // 16 random bytes, in base64.
    assert_eq!(o.key, "q6urq6urq6urq6urq6urqw==");
    assert_eq!(
        o.headers,
        vec![
            ("Connection", "Upgrade".to_string()),
            ("Pragma", "no-cache".to_string()),
            ("Cache-Control", "no-cache".to_string()),
            ("User-Agent", MAC_UA.to_string()),
            ("Upgrade", "websocket".to_string()),
            ("Origin", "https://app.slack.com".to_string()),
            ("Sec-WebSocket-Version", "13".to_string()),
            ("Accept-Language", "en-US,en;q=0.9".to_string()),
            ("Cookie", "d=cookie-TEST%2F1; d-s=ds-TEST".to_string()),
            ("Sec-WebSocket-Key", "q6urq6urq6urq6urq6urqw==".to_string()),
        ]
    );
    // No token or cookie in its debug print.
    let printed = format!("{o:?}");
    assert!(!printed.contains(TOKEN) && !printed.contains("cookie-TEST"), "{printed}");
    // On this machine: the fake's address.
    let local = Endpoints::local("127.0.0.1:9".parse().unwrap()).unwrap();
    let o = opening(&creds, &session, &local, &mut FixedIds, Os::Mac).unwrap();
    assert!(o.url.starts_with("ws://127.0.0.1:9/?token="), "{}", o.url);
}

#[test]
fn the_socket_needs_a_signed_in_workspace() {
    let (creds, session, endpoints) = setup(None);
    assert!(matches!(opening(&creds, &session, &endpoints, &mut FixedIds, Os::Mac), Err(SlackError::Offline { .. })));
}

/// A write of `name` on the message at a fixed time in `C0TEST`, added or removed.
fn write(add: bool, name: &str) -> WriteCall {
    let (channel, name) = (ConversationId::new("C0TEST"), EmojiName::parse(name).unwrap());
    let ts = Ts(1_767_603_600_000_100);
    if add { WriteCall::react(&channel, ts, &name) } else { WriteCall::unreact(&channel, ts, &name) }
}

fn prepare_write_at(
    call: &WriteCall,
    creds: &Credentials,
    session: &Session,
    endpoints: &Endpoints,
) -> Result<Prepared, SlackError> {
    let at = At { credentials: creds, session, endpoints, now_ms: 0, os: Os::Mac };
    prepare_write(call, &at, &mut FixedIds)
}

#[test]
fn prepared_can_only_be_built_through_wire() {
    // Every read and every write is built by the one constructor.
    let (creds, session, endpoints) = setup(Some("T0TEST"));
    for m in Method::ALL {
        let call = if m.edge() { Call::json(*m, Map::new()) } else { Call::form(*m, &[]) };
        let p = prepare(&call, &creds, &session, &endpoints, 0, &mut FixedIds, Os::Mac).unwrap();
        assert!(p.url().contains(m.name()), "{m:?}");
    }
    for add in [true, false] {
        let p = prepare_write_at(&write(add, "eyes"), &creds, &session, &endpoints).unwrap();
        assert!(p.url().contains(if add { "/api/reactions.add?" } else { "/api/reactions.remove?" }), "{p:?}");
    }
    // And by nothing else: no other file of the crate spells a `Prepared` out, and the one here
    // builds it once, in its constructor.
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![src];
    let mut built = 0;
    while let Some(path) = files.pop() {
        if path.is_dir() {
            files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            continue;
        }
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        // A literal: the type's name, its brace, then one of its fields (or `..`).
        for (at, _) in text.match_indices(concat!("Prepared", " {")) {
            let after = text[at + 10..].trim_start();
            let declared = text[..at].ends_with("struct ");
            let literal = !declared && ["url", "headers", "body", ".."].iter().any(|f| after.starts_with(f));
            assert!(!literal, "{} builds a Prepared by hand", path.display());
        }
        if path.ends_with("request.rs") {
            built += text.matches("Ok(Self { url, headers, body })").count();
        }
    }
    assert_eq!(built, 1, "one constructor");
}

#[test]
fn a_reaction_write_has_channel_timestamp_name_and_no_x_reason() {
    let (creds, session, endpoints) = setup(Some("T0TEST"));
    for (add, method) in [(true, "reactions.add"), (false, "reactions.remove")] {
        let p = prepare_write_at(&write(add, "+1::skin-tone-3"), &creds, &session, &endpoints).unwrap();
        assert!(p.url().starts_with(&format!("http://127.0.0.1:9/api/{method}?_x_id=")), "{}", p.url());
        assert!(p.url().ends_with("&fp=6e&_x_num_retries=0"), "{}", p.url());
        assert_eq!(
            p.body(),
            format!(
                "token={TOKEN}&channel=C0TEST&timestamp=1767603600.000100&name=%2B1%3A%3Askin-tone-3\
                 &_x_sonic=true&_x_app_name=client"
            )
        );
        assert!(!p.body().contains("_x_reason") && !p.body().contains("_x_mode"), "{}", p.body());
        // The canonical name is what goes out.
        let p = prepare_write_at(&write(add, "thumbsup"), &creds, &session, &endpoints).unwrap();
        assert!(p.body().contains("&name=%2B1&"), "{}", p.body());
    }
    assert_eq!(format!("{:?}", write(true, "eyes")), "WriteCall { method: \"reactions.add\", .. }");
}

#[test]
fn a_writes_header_names_and_order_equal_a_reads() {
    let (creds, session, endpoints) = setup(Some("T0TEST"));
    let read = prepare(&Call::form(Method::ClientCounts, &[]), &creds, &session, &endpoints, 0, &mut FixedIds, Os::Mac)
        .unwrap();
    for add in [true, false] {
        let p = prepare_write_at(&write(add, "eyes"), &creds, &session, &endpoints).unwrap();
        assert_eq!(header_names(&p), header_names(&read));
        assert_eq!(p.headers(), read.headers(), "the same values too");
    }
}

#[test]
fn a_write_is_never_prepared_for_the_edge_cache_or_without_a_team() {
    let (creds, session, endpoints) = setup(None);
    let refused = prepare_write_at(&write(true, "eyes"), &creds, &session, &endpoints);
    assert!(matches!(refused, Err(SlackError::Offline { .. })), "{refused:?}");
    let (_, session, _) = setup(Some("T0TEST"));
    let endpoints = Endpoints::workspace("example.slack.com").unwrap();
    for add in [true, false] {
        let p = prepare_write_at(&write(add, "eyes"), &creds, &session, &endpoints).unwrap();
        assert!(p.url().starts_with("https://example.slack.com/api/reactions."), "{}", p.url());
        assert!(!p.url().contains(EDGE_HOST) && !p.url().contains("/cache/"), "{}", p.url());
    }
}

const CLIENT_ID: &str = "0f8e2c1a-5b3d-4e6f-9a7b-1c2d3e4f5a6b";

fn post(text: &str, thread: Option<Ts>, broadcast: bool) -> PostCall {
    use slakio_core::outgoing::{Broadcast, OutgoingText, Typed};
    let text = OutgoingText::from_typed(&Typed::new(text), Broadcast::Plain).unwrap();
    let client = slakio_core::model::ClientMsgId::parse(CLIENT_ID).unwrap();
    PostCall::new(&ConversationId::new("C0TEST"), &text, thread, broadcast, client).unwrap()
}

fn prepare_post_at(call: &PostCall, session: &Session) -> Result<Prepared, SlackError> {
    let (creds, _, endpoints) = setup(None);
    let at = At { credentials: &creds, session, endpoints: &endpoints, now_ms: 0, os: Os::Mac };
    prepare_post(call, &at, &mut FixedIds)
}

/// The body's field names, in order.
fn field_names(p: &Prepared) -> Vec<String> {
    p.body().split('&').map(|kv| kv.split_once('=').map_or(kv, |(k, _)| k).to_string()).collect()
}

#[test]
fn a_post_has_exactly_token_channel_text_client_msg_id_and_the_envelope_in_order() {
    let (_, session, _) = setup(Some("T0TEST"));
    let p = prepare_post_at(&post("hi <you> & @here", None, false), &session).unwrap();
    assert!(p.url().starts_with("http://127.0.0.1:9/api/chat.postMessage?_x_id="), "{}", p.url());
    assert!(p.url().ends_with("&fp=6e&_x_num_retries=0"), "{}", p.url());
    assert_eq!(
        p.body(),
        format!(
            "token={TOKEN}&channel=C0TEST&text=hi+%26lt%3Byou%26gt%3B+%26amp%3B+%40here&parse=none\
             &client_msg_id={CLIENT_ID}&_x_sonic=true&_x_app_name=client"
        )
    );
}

#[test]
fn a_reply_adds_thread_ts_and_a_broadcast_adds_reply_broadcast_true_only() {
    let (_, session, _) = setup(Some("T0TEST"));
    let root = Ts(1_767_603_600_000_100);
    let reply = prepare_post_at(&post("ok", Some(root), false), &session).unwrap();
    assert_eq!(
        field_names(&reply),
        ["token", "channel", "text", "parse", "thread_ts", "client_msg_id", "_x_sonic", "_x_app_name"]
    );
    assert!(reply.body().contains("&thread_ts=1767603600.000100&"), "{}", reply.body());
    let also = prepare_post_at(&post("ok", Some(root), true), &session).unwrap();
    assert_eq!(
        field_names(&also),
        [
            "token",
            "channel",
            "text",
            "parse",
            "thread_ts",
            "reply_broadcast",
            "client_msg_id",
            "_x_sonic",
            "_x_app_name"
        ]
    );
    assert!(also.body().contains("&reply_broadcast=true&"), "{}", also.body());
    // Broadcast without a thread is not a call at all.
    use slakio_core::outgoing::{Broadcast, OutgoingText, Typed};
    let text = OutgoingText::from_typed(&Typed::new("x"), Broadcast::Plain).unwrap();
    let client = slakio_core::model::ClientMsgId::parse(CLIENT_ID).unwrap();
    assert!(PostCall::new(&ConversationId::new("C0TEST"), &text, None, true, client).is_err());
}

#[test]
fn every_post_carries_parse_none() {
    let (_, session, _) = setup(Some("T0TEST"));
    for (thread, broadcast) in [(None, false), (Some(Ts(1)), false), (Some(Ts(1)), true)] {
        let p = prepare_post_at(&post("@channel", thread, broadcast), &session).unwrap();
        let parse: Vec<&str> = p.body().split('&').filter(|kv| kv.starts_with("parse=")).collect();
        assert_eq!(parse, ["parse=none"], "{}", p.body());
    }
}

#[test]
fn a_post_never_carries_link_names_blocks_unfurl_or_as_user() {
    let (_, session, _) = setup(Some("T0TEST"));
    let allowed = [
        "token",
        "channel",
        "text",
        "parse",
        "thread_ts",
        "reply_broadcast",
        "client_msg_id",
        "_x_sonic",
        "_x_app_name",
    ];
    for (thread, broadcast) in [(None, false), (Some(Ts(1)), true)] {
        let p = prepare_post_at(&post("<https://x.y|z> *b*", thread, broadcast), &session).unwrap();
        for name in field_names(&p) {
            assert!(allowed.contains(&name.as_str()), "{name}");
        }
        for never in [
            "link_names",
            "blocks",
            "attachments",
            "unfurl",
            "as_user",
            "username",
            "icon_",
            "mrkdwn",
            "_x_reason",
            "_x_mode",
        ] {
            assert!(!p.body().contains(never) && !p.url().contains(never), "{never}");
        }
    }
    // Its Debug print names no text, conversation or id.
    let shown = format!("{:?}", post("secret words", Some(Ts(1)), true));
    assert_eq!(shown, "PostCall { method: \"chat.postMessage\", reply: true, broadcast: true, text_chars: 12, .. }");
}

#[test]
fn a_posts_header_names_and_order_equal_a_reads() {
    let (creds, session, endpoints) = setup(Some("T0TEST"));
    let read = prepare(&Call::form(Method::ClientCounts, &[]), &creds, &session, &endpoints, 0, &mut FixedIds, Os::Mac)
        .unwrap();
    let p = prepare_post_at(&post("hi", None, false), &session).unwrap();
    assert_eq!(header_names(&p), header_names(&read));
    assert_eq!(p.headers(), read.headers(), "the same values too");
}

#[test]
fn a_post_is_never_prepared_for_the_edge_cache_or_without_a_team() {
    let (_, session, _) = setup(None);
    let refused = prepare_post_at(&post("hi", None, false), &session);
    assert!(matches!(refused, Err(SlackError::Offline { .. })), "{refused:?}");
    let (creds, session, _) = setup(Some("T0TEST"));
    let endpoints = Endpoints::workspace("example.slack.com").unwrap();
    let at = At { credentials: &creds, session: &session, endpoints: &endpoints, now_ms: 0, os: Os::Mac };
    let p = prepare_post(&post("hi", None, false), &at, &mut FixedIds).unwrap();
    assert!(p.url().starts_with("https://example.slack.com/api/chat.postMessage?"), "{}", p.url());
    assert!(!p.url().contains(EDGE_HOST) && !p.url().contains("/cache/"), "{}", p.url());
}

#[test]
fn a_deletion_has_exactly_token_channel_ts_and_the_envelope_on_the_api_host() {
    let (creds, session, local) = setup(Some("T0TEST"));
    let call = DeleteCall::new(&ConversationId::new("C0TEST"), Ts(1_767_603_600_000_100));
    let build = |session: &Session, endpoints: &Endpoints| {
        prepare_delete(&call, &At { credentials: &creds, session, endpoints, now_ms: 0, os: Os::Mac }, &mut FixedIds)
    };
    let p = build(&session, &local).unwrap();
    assert!(p.url().starts_with("http://127.0.0.1:9/api/chat.delete?_x_id="), "{}", p.url());
    let body = format!("token={TOKEN}&channel=C0TEST&ts=1767603600.000100&_x_sonic=true&_x_app_name=client");
    assert_eq!(p.body(), body);
    let real = build(&session, &Endpoints::workspace("example.slack.com").unwrap()).unwrap();
    assert!(real.url().starts_with("https://example.slack.com/api/chat.delete?"), "{}", real.url());
    let read = Call::form(Method::ConversationsHistory, &[]);
    let read = prepare(&read, &creds, &session, &local, 0, &mut FixedIds, Os::Mac).unwrap();
    assert_eq!(header_names(&p), header_names(&read), "a read's headers, in its order");
    let (_, nobody, _) = setup(None);
    assert!(matches!(build(&nobody, &local), Err(SlackError::Offline { .. })), "never without a team");
    let printed = format!("{call:?}");
    assert!(printed.contains("chat.delete") && !printed.contains("C0TEST") && !printed.contains("17676"), "{printed}");
}
