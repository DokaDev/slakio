//! Requests in the format of Slack's official web client: the browser's header set in its
//! order, the token in the form body (never an `Authorization` header), and the client's own
//! `_x_*` parameters in the order it sends them (by hand: a sorted query is not what a browser
//! sends).
//!
//! Derived from gammons/slk (MIT, Copyright (c) 2026 Grant Ammons): the header set and order,
//! the query and body parameter order, and the `_x_reason` / `_x_mode` tables
//! ([`Method::reason`], [`Method::sends_mode`]).

use crate::error::SlackError;
use crate::method::{Method, WriteMethod};
use serde_json::{Map, Value};
use slakio_core::emoji_name::EmojiName;
use slakio_core::model::{ConversationId, Ts};
use slakio_core::secret::Credentials;
use std::net::SocketAddr;

/// The Chrome version the headers name; the client hints carry the same number.
const CHROME_MAJOR: &str = "150";

/// The `_x_version_ts` sent until Slack names a newer build.
pub const DEFAULT_VERSION_TS: &str = "1785403654";

/// Where requests go: one workspace's Slack hosts, over TLS ([`Endpoints::workspace`]), or a
/// server on this machine (the tests' fake Slack, [`Endpoints::local`]). There is no way to
/// name any other address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoints {
    api: String,
    edge: String,
    /// Where the live updates' socket opens (`wss://…/` or, on this machine, `ws://…/`).
    pub(crate) socket: String,
    pub(crate) server: Server,
}

/// The server behind [`Endpoints`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Server {
    /// Plain HTTP to a loopback address.
    Local(std::net::SocketAddr),
    /// TLS to the workspace's host (the API) and the edge cache's.
    Slack { api_host: String },
}

/// The edge cache's host.
pub const EDGE_HOST: &str = "edgeapi.slack.com";

/// The live updates' host: the web client's socket. Nothing is sent to it but the opening
/// request and what the socket's protocol needs to stay open (answers to its pings, a close).
pub const SOCKET_HOST: &str = "wss-primary.slack.com";

/// Host names under `slack.com` that are Slack's own, never a workspace's.
const NOT_WORKSPACES: &[&str] = &[
    "app",
    "api",
    "edgeapi",
    "enterprise",
    "files",
    "status",
    "www",
    "slack",
    "my",
    "join",
    "downloads",
    "wss-primary",
    "wss-backup",
    "wss-mobile-primary",
    "wss-mobile-backup",
];

/// `host` is a workspace's: `<name>.slack.com` or `<name>.enterprise.slack.com`, `<name>` one
/// lowercase label that is not one of Slack's own hosts.
pub fn workspace_host(host: &str) -> bool {
    let name = host.strip_suffix(".enterprise.slack.com").or_else(|| host.strip_suffix(".slack.com"));
    name.is_some_and(|n| {
        !n.is_empty()
            && n.len() <= 63
            && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !n.starts_with('-')
            && !n.ends_with('-')
            && !NOT_WORKSPACES.contains(&n)
    })
}

impl Endpoints {
    /// A server on the loopback address `addr`; `None` for any other address.
    pub fn local(addr: SocketAddr) -> Option<Self> {
        addr.ip().is_loopback().then(|| Self {
            api: format!("http://{addr}/api/"),
            edge: format!("http://{addr}"),
            socket: format!("ws://{addr}/"),
            server: Server::Local(addr),
        })
    }

    /// The workspace at `host` (`example.slack.com`), over TLS; `None` for a host that is not a
    /// workspace's ([`workspace_host`]).
    pub fn workspace(host: &str) -> Option<Self> {
        workspace_host(host).then(|| Self {
            api: format!("https://{host}/api/"),
            edge: format!("https://{EDGE_HOST}"),
            socket: format!("wss://{SOCKET_HOST}/"),
            server: Server::Slack { api_host: host.to_string() },
        })
    }
}

/// The operating system the browser headers claim, as the real one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    Linux,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(target_os = "windows") {
            Os::Windows
        } else {
            Os::Linux
        }
    }

    pub(crate) fn user_agent(self) -> String {
        let platform = match self {
            Os::Mac => "Macintosh; Intel Mac OS X 10_15_7",
            Os::Windows => "Windows NT 10.0; Win64; x64",
            Os::Linux => "X11; Linux x86_64",
        };
        format!(
            "Mozilla/5.0 ({platform}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{CHROME_MAJOR}.0.0.0 Safari/537.36"
        )
    }

    fn hint_platform(self) -> &'static str {
        match self {
            Os::Mac => "\"macOS\"",
            Os::Windows => "\"Windows\"",
            Os::Linux => "\"Linux\"",
        }
    }
}

/// Random ids of the request envelope (trace ids, the process's client and session ids).
pub(crate) trait Ids: Send {
    /// `bytes` random bytes as lowercase hex.
    fn hex(&mut self, bytes: usize) -> String;
}

/// Ids from the standard library's per-process random hash keys: unpredictable enough for
/// trace ids, which secure nothing.
#[derive(Debug, Default)]
pub(crate) struct RandomIds {
    n: u64,
}

impl Ids for RandomIds {
    fn hex(&mut self, bytes: usize) -> String {
        use std::hash::{BuildHasher, Hasher};
        let mut out = String::with_capacity(bytes * 2);
        while out.len() < bytes * 2 {
            self.n += 1;
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u64(self.n);
            out.push_str(&format!("{:016x}", h.finish()));
        }
        out.truncate(bytes * 2);
        out
    }
}

/// What the envelope keeps for the life of the process: the client id (`_x_id`'s prefix), the
/// session id (`_x_csid`), the team once signed in (`slack_route`) and Slack's build
/// (`_x_version_ts`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Session {
    client_id: String,
    session_id: String,
    team: Option<String>,
    version_ts: String,
}

impl Session {
    pub(crate) fn new(ids: &mut dyn Ids) -> Self {
        // 8 hex characters, and 11 URL-safe characters (the length of 8 bytes in base64).
        let client_id = ids.hex(4);
        let session_id = ids.hex(6).chars().take(11).collect();
        Self { client_id, session_id, team: None, version_ts: DEFAULT_VERSION_TS.to_string() }
    }

    /// Whether the requests carry the post-boot parameters (signed in to a team).
    pub(crate) fn signed_in(&self) -> bool {
        self.team.is_some()
    }

    /// The team signed in to, once signed in.
    pub(crate) fn team(&self) -> Option<&str> {
        self.team.as_deref()
    }

    /// Signed in to `team`: the requests after it carry the post-boot parameters.
    pub(crate) fn set_team(&mut self, team: &str) {
        if !team.is_empty() {
            self.team = Some(team.to_string());
        }
    }
}

/// A call: an allowed method and its own parameters, in the order they are sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub method: Method,
    form: Vec<(String, String)>,
    json: Map<String, Value>,
    /// A read the workspace does without ([`Call::no_sign_out`]): Slack refusing it never ends
    /// the sign-in.
    pub(crate) no_sign_out: bool,
}

impl Call {
    /// A workspace API call with form parameters.
    pub fn form(method: Method, params: &[(&str, &str)]) -> Self {
        Self {
            method,
            form: params.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect(),
            json: Map::new(),
            no_sign_out: false,
        }
    }

    /// An edge cache call with a JSON body.
    pub fn json(method: Method, body: Map<String, Value>) -> Self {
        Self { method, form: Vec::new(), json: body, no_sign_out: false }
    }

    /// The same call, as a read the workspace does without (the sidebar's sections): a refusal
    /// of it is a line of the diagnostics, never the end of the sign-in (any other call refused
    /// ends it, whatever its method).
    #[must_use]
    pub fn no_sign_out(mut self) -> Self {
        self.no_sign_out = true;
        self
    }
}

/// What a request is: a read of an allowed [`Method`], or one of the few writes
/// ([`WriteMethod`]). A [`Prepared`] is built from one of these, and from nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wire {
    Read(Method),
    Write(WriteMethod),
}

impl Wire {
    fn name(self) -> &'static str {
        match self {
            Wire::Read(m) => m.name(),
            Wire::Write(w) => w.name(),
        }
    }

    fn edge(self) -> bool {
        matches!(self, Wire::Read(m) if m.edge())
    }

    /// A write sends no `_x_reason`: a read's would misdescribe it.
    fn reason(self) -> Option<&'static str> {
        match self {
            Wire::Read(m) => m.reason(),
            Wire::Write(_) => None,
        }
    }

    fn sends_mode(self) -> bool {
        matches!(self, Wire::Read(m) if m.sends_mode())
    }
}

/// A write: what it changes, by typed ids only (the conversation, the message's timestamp, a
/// checked emoji name). Built by [`WriteCall::react`] and [`WriteCall::unreact`] alone, sent by
/// the client's write alone. Its `Debug` print names the method and nothing else.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct WriteCall {
    method: WriteMethod,
    channel: ConversationId,
    timestamp: Ts,
    name: EmojiName,
}

impl WriteCall {
    /// Add the user's reaction `name` to the message at `ts` in `channel` (a reply by its own
    /// `ts`, in the same channel).
    pub(crate) fn react(channel: &ConversationId, ts: Ts, name: &EmojiName) -> Self {
        Self { method: WriteMethod::ReactionsAdd, channel: channel.clone(), timestamp: ts, name: name.clone() }
    }

    /// Remove the user's reaction `name` from the message at `ts` in `channel`.
    pub(crate) fn unreact(channel: &ConversationId, ts: Ts, name: &EmojiName) -> Self {
        Self { method: WriteMethod::ReactionsRemove, channel: channel.clone(), timestamp: ts, name: name.clone() }
    }

    pub(crate) fn method(&self) -> WriteMethod {
        self.method
    }

    pub(crate) fn channel(&self) -> &ConversationId {
        &self.channel
    }
}

impl std::fmt::Debug for WriteCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WriteCall").field("method", &self.method.name()).finish_non_exhaustive()
    }
}

/// A request ready to send: everything the wire carries, in order. Crate-private, with private
/// fields and one constructor ([`Prepared::new`], from a [`Wire`]): a request leaves only
/// through [`crate::Client`], past the allowlist and the governor. Its `Debug` print leaves out
/// the body (the token) and the cookie.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Prepared {
    url: String,
    /// In the order sent.
    headers: Vec<(&'static str, String)>,
    body: String,
}

impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(n, v)| match n.to_ascii_lowercase().as_str() {
                "cookie" | "authorization" => (*n, "<redacted>"),
                _ => (*n, v.as_str()),
            })
            .collect();
        f.debug_struct("Prepared")
            .field("url", &self.url)
            .field("headers", &headers)
            .field("body", &format_args!("<{} bytes redacted>", self.body.len()))
            .finish()
    }
}

/// The browser's headers of an API request (`Fetch` from `app.slack.com`), in order. No
/// `Referer`, no `Accept-Encoding`.
pub(crate) fn browser_headers(os: Os) -> Vec<(&'static str, String)> {
    let hint =
        format!("\"Not;A=Brand\";v=\"8\", \"Chromium\";v=\"{CHROME_MAJOR}\", \"Google Chrome\";v=\"{CHROME_MAJOR}\"");
    vec![
        ("User-Agent", os.user_agent()),
        ("Accept", "*/*".to_string()),
        ("Accept-Language", "en-US,en;q=0.9".to_string()),
        ("Origin", "https://app.slack.com".to_string()),
        ("Sec-Fetch-Site", "same-site".to_string()),
        ("Sec-Fetch-Mode", "cors".to_string()),
        ("Sec-Fetch-Dest", "empty".to_string()),
        ("Sec-Ch-Ua", hint),
        ("Sec-Ch-Ua-Mobile", "?0".to_string()),
        ("Sec-Ch-Ua-Platform", os.hint_platform().to_string()),
        ("Cache-Control", "no-cache".to_string()),
        ("Pragma", "no-cache".to_string()),
        ("Priority", "u=1, i".to_string()),
    ]
}

/// Who a request is built for, and when: the credentials, the session's envelope, the server,
/// the time (milliseconds since the Unix epoch) and the system the headers claim.
pub(crate) struct At<'a> {
    pub(crate) credentials: &'a Credentials,
    pub(crate) session: &'a Session,
    pub(crate) endpoints: &'a Endpoints,
    pub(crate) now_ms: u64,
    pub(crate) os: Os,
}

/// Build `call` for `credentials`, at `now_ms` (milliseconds since the Unix epoch).
pub(crate) fn prepare(
    call: &Call,
    credentials: &Credentials,
    session: &Session,
    endpoints: &Endpoints,
    now_ms: u64,
    ids: &mut dyn Ids,
    os: Os,
) -> Result<Prepared, SlackError> {
    let at = At { credentials, session, endpoints, now_ms, os };
    let form: Vec<(&str, &str)> = call.form.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    Prepared::new(Wire::Read(call.method), &form, &call.json, &at, ids)
}

/// Build write `call`: on the workspace's own API host only, and only once signed in to a team.
pub(crate) fn prepare_write(call: &WriteCall, at: &At<'_>, ids: &mut dyn Ids) -> Result<Prepared, SlackError> {
    let timestamp = call.timestamp.to_string();
    let form = [("channel", call.channel.as_str()), ("timestamp", timestamp.as_str()), ("name", call.name.as_str())];
    Prepared::new(Wire::Write(call.method), &form, &Map::new(), at, ids)
}

impl Prepared {
    /// The one way a request is built: from what it is (`wire`) and its own parameters (`form`
    /// in the order sent, or `json` for the edge cache).
    fn new(
        wire: Wire,
        form: &[(&str, &str)],
        json: &Map<String, Value>,
        at: &At<'_>,
        ids: &mut dyn Ids,
    ) -> Result<Self, SlackError> {
        let (credentials, session, endpoints) = (at.credentials, at.session, at.endpoints);
        if matches!(wire, Wire::Write(_)) && session.team.is_none() {
            return Err(SlackError::Offline { why: "a write needs a signed-in workspace" });
        }
        let mut query: Vec<(&str, String)> = Vec::new();
        let signed_in = session.team.is_some();
        let url = if wire.edge() {
            let Some(team) = &session.team else {
                return Err(SlackError::Offline { why: "the edge cache needs a signed-in workspace" });
            };
            query.push(("_x_app_name", "client".to_string()));
            format!("{}/cache/{}/{}", endpoints.edge, encode(team), wire.name())
        } else {
            let prefix = if signed_in { session.client_id.as_str() } else { "noversion" };
            query.push(("_x_id", format!("{prefix}-{}.{:03}", at.now_ms / 1000, at.now_ms % 1000)));
            if let Some(team) = &session.team {
                query.push(("_x_csid", session.session_id.clone()));
                query.push(("slack_route", team.clone()));
            }
            query.push(("_x_version_ts", session.version_ts.clone()));
            query.push(("_x_foreground", "true".to_string()));
            query.push(("_x_frontend_build_type", "current".to_string()));
            query.push(("_x_desktop_ia", "4".to_string()));
            query.push(("_x_gantry", "true".to_string()));
            format!("{}{}", endpoints.api, wire.name())
        };
        if signed_in {
            query.push(("_x_b3_traceid", ids.hex(16)));
            query.push(("_x_b3_spanid", ids.hex(8)));
            query.push(("_x_b3_sampled", "1".to_string()));
        }
        query.push(("fp", "6e".to_string()));
        query.push(("_x_num_retries", "0".to_string()));
        let url = format!("{url}?{}", pairs(query.iter().map(|(k, v)| (*k, v.as_str()))));

        let (content_type, body) = if wire.edge() {
            // The edge cache takes JSON as text, keys sorted, without any `_x_*` field.
            let mut body = json.clone();
            body.insert("token".to_string(), Value::String(credentials.token().to_string()));
            let sorted: std::collections::BTreeMap<_, _> = body.into_iter().collect();
            ("text/plain;charset=UTF-8", serde_json::to_string(&sorted).unwrap_or_default())
        } else {
            // The token first, then the call's own parameters, then the client's trailing fields.
            let mut fields: Vec<(&str, &str)> = vec![("token", credentials.token())];
            fields.extend(form.iter().copied());
            if let Some(reason) = wire.reason() {
                fields.push(("_x_reason", reason));
            }
            if wire.sends_mode() {
                fields.push(("_x_mode", "online"));
            }
            fields.push(("_x_sonic", "true"));
            fields.push(("_x_app_name", "client"));
            ("application/x-www-form-urlencoded", pairs(fields.into_iter()))
        };
        let mut headers = browser_headers(at.os);
        headers.push(("Content-Type", content_type.to_string()));
        let cookie = match credentials.cookie_ds() {
            Some(ds) => format!("d={}; d-s={ds}", credentials.cookie()),
            None => format!("d={}", credentials.cookie()),
        };
        headers.push(("Cookie", cookie));
        Ok(Self { url, headers, body })
    }

    /// The address, with its query.
    pub(crate) fn url(&self) -> &str {
        &self.url
    }

    /// The headers, in the order sent.
    pub(crate) fn headers(&self) -> &[(&'static str, String)] {
        &self.headers
    }

    pub(crate) fn body(&self) -> &str {
        &self.body
    }

    /// A request built as any other, then sent to `url` instead: what the wire's own check must
    /// refuse (tests only).
    #[cfg(test)]
    pub(crate) fn forged(url: &str) -> Self {
        let (credentials, endpoints) = (Credentials::new("t", "c"), Endpoints::local(([127, 0, 0, 1], 9).into()));
        let session = Session::new(&mut RandomIds::default());
        let endpoints = endpoints.expect("a loopback address");
        let at = At { credentials: &credentials, session: &session, endpoints: &endpoints, now_ms: 0, os: Os::Mac };
        let mut forged = Self::new(Wire::Read(Method::ClientCounts), &[], &Map::new(), &at, &mut RandomIds::default())
            .expect("a read before sign-in is built");
        forged.url = url.to_string();
        forged
    }
}

/// `k=v&k=v`, form-encoded.
fn pairs<'a>(items: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    items.map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect::<Vec<_>>().join("&")
}

/// Form encoding (`application/x-www-form-urlencoded`): letters, digits and `-_.~` as they are,
/// a space as `+`, every other byte as `%XX`.
pub(crate) fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(char::from(b)),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

mod opening;
pub(crate) use opening::{Opening, opening};

mod delete;
pub(crate) use delete::{DeleteCall, prepare_delete};
mod post;
pub use post::PostCall;
pub(crate) use post::prepare_post;

#[cfg(test)]
mod tests;
