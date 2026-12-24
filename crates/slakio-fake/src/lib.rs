//! A fake Slack for tests: an HTTP/1.1 server on `127.0.0.1:0`, in the test's own process,
//! that answers the read methods from the shared fake world ([`slakio_world::World`]) in the
//! shapes of Slack's answers, and logs every request exactly as it came off the wire (headers
//! in their order). Faults can be queued per method. Never a product dependency.
//!
//! The fake serves one workspace of the world, the first unless told another
//! ([`FakeSlack::start_team`]): two fakes serve a user signed in to two workspaces. Its answers add fields no decoder knows and
//! leave optional ones out now and then, so tolerant decoding is tested all the time.
//!
//! It also opens the live updates' socket ([`FakeSlack::push`] and the controls beside it, the
//! frames of [`frames`] among what it pushes); its opening requests are kept apart from the
//! API's ([`FakeSlack::upgrades`]).
//!
//! It serves the files the world's messages share at their download addresses' paths
//! (`/files-pri/…`, [`FILES`] for their faults), the bytes [`slakio_world::files::content`]
//! makes, so a download is tested end to end.
//!
//! It answers the two reaction writes, `reactions.add` and `reactions.remove` ([`reactions`]),
//! as the public docs describe them: it keeps the change, and pushes its frame to the open
//! sockets ([`FakeSlack::set_reaction_echo`]). It answers `chat.postMessage` ([`posts`]) the
//! same way, the worst case where the docs leave the outcome open, and `chat.delete` ([`changes`]).
//!
//! A session token can be revoked ([`FakeSlack::revoke`]), as when the user signs out of the
//! workspace elsewhere: every request carrying it is answered `invalid_auth` (and still logged),
//! a socket opened with it is refused `401`.

pub mod changes;
pub mod frames;
pub mod posts;
pub mod reactions;
mod shapes;
mod sidebar;
mod socket;

pub use changes::Placeholder;
pub use posts::Broadcast;
pub use reactions::Echo;
pub use socket::ClientFrame;

use slakio_world::World;
use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// The user groups `usergroups.list` answers with, invented: each one's id and handle.
pub const USERGROUPS: &[(&str, &str)] = &[("S0FAKE1", "fake-handle"), ("S0FAKE2", "fake-oncall")];

/// A request as the server received it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Logged {
    /// The path without the query (`/api/client.userBoot`).
    pub path: String,
    pub query: String,
    /// In the order received, names as sent.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Logged {
    /// The method: the last part of an `/api/` path, or the edge cache's `kind/name`.
    pub fn method(&self) -> &str {
        if self.path.starts_with("/files-pri/") {
            return FILES;
        }
        if self.path.starts_with("/files-tmb/")
            || slakio_world::pictures::is_avatar_path(&self.path)
            || slakio_world::emoji::is_path(&self.path)
        {
            return PICTURES;
        }
        match self.path.strip_prefix("/api/") {
            Some(m) => m,
            None => self.path.splitn(4, '/').nth(3).unwrap_or(&self.path),
        }
    }

    /// What kind of picture it asks for: `thumb` (a file's smaller copy), `avatar` (a profile
    /// photo) or `emoji`; `None` when it is not a picture.
    pub fn picture_kind(&self) -> Option<&'static str> {
        if self.path.starts_with("/files-tmb/") {
            Some("thumb")
        } else if slakio_world::emoji::is_path(&self.path) {
            Some("emoji")
        } else if slakio_world::pictures::is_avatar_path(&self.path) {
            Some("avatar")
        } else {
            None
        }
    }

    /// The form body's fields, in order (values left encoded).
    pub fn fields(&self) -> Vec<(&str, &str)> {
        self.body.split('&').filter_map(|kv| kv.split_once('=')).collect()
    }
}

/// What to answer instead of the world's data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// An HTTP status with an HTML body, and a `Retry-After` when given.
    Status { status: u16, retry_after: Option<String> },
    /// `{"ok": false, "error": code}`.
    Api(String),
    /// A body that is not JSON.
    Malformed,
    /// Never answer: the connection stays open until the client closes it
    /// ([`FakeSlack::hangs_closed`] counts those).
    Hang,
    /// This answer (a test's own synthetic one) instead of the world's.
    Answer(serde_json::Value),
    /// The world's own answer: a place in the queue, so the fault after it is the next request's.
    Pass,
    /// The world's own answer, after this long (one slow answer).
    Late(std::time::Duration),
    /// This status, these headers (a `location`, a `content-type`, a `content-length` that may
    /// lie) and these bytes, as they are.
    Raw { status: u16, headers: Vec<(String, String)>, body: Vec<u8> },
    /// A file's answer that says it is `length` bytes, sends `body` (fewer), then neither sends
    /// more nor closes until the client does: a download stalled in the middle (an API method
    /// is not answered at all, as [`Fault::Hang`]).
    Partial { length: u64, body: Vec<u8> },
    /// The method's own answer made (a write kept and its frames pushed, as when answered), then
    /// never sent, as [`Fault::Hang`]: a write applied whose answer is lost. A write refused
    /// whose answer is lost is plain [`Fault::Hang`].
    AppliedThenHang,
}

/// The name file downloads go by in [`FakeSlack::fail_next`] and [`Logged::method`].
pub const FILES: &str = "files";

/// The name the pictures go by (files' smaller copies, `/files-tmb/…`, profile photos,
/// dated or `/avatars/…` ([`slakio_world::pictures::is_avatar_path`]), and emoji,
/// `/<team>/<name>/<hex>.png`, all made by [`slakio_world::pictures`]).
pub const PICTURES: &str = "pictures";

/// The most bytes of a file the fake serves.
const FILE_SERVED_MAX: u64 = 8 * 1024 * 1024;

#[derive(Default)]
struct Shared {
    log: Vec<Logged>,
    hangs_closed: usize,
    faults: HashMap<String, VecDeque<Fault>>,
    /// How long every answer waits before it is sent (a slow network).
    delay: std::time::Duration,
    /// The live updates sockets' opening requests, apart from [`Shared::log`] (the API's).
    upgrades: Vec<Logged>,
    /// The open sockets, to push to.
    sockets: Vec<tokio::sync::mpsc::UnboundedSender<socket::Push>>,
    /// How many of the next openings are refused (`503`, or `429` with this `Retry-After`).
    refuse_sockets: usize,
    refuse_retry_after: Option<String>,
    /// A socket says hello when it opens (the default).
    hello: bool,
    /// The start bundle's own profile leaves its photo out (a user without one of their own).
    no_own_photo: bool,
    /// The sidebar's sections come in the older spelling, two pages ([`sidebar::paged`]).
    sections_paged: bool,
    client_frames: Vec<ClientFrame>,
    /// Session tokens no longer accepted.
    revoked: Vec<String>,
    /// The reactions the writes changed, and when their frames are pushed.
    written: reactions::Written,
    echo: Echo,
    /// The posts kept, and how posts are answered.
    posted: posts::Posted,
    /// The messages changed and deleted, and how deletions are answered.
    changes: changes::Changes,
}

impl Shared {
    /// `logged` carries a revoked token (in its body or its address).
    fn revoked(&self, logged: &Logged) -> bool {
        self.revoked.iter().any(|t| logged.body.contains(t.as_str()) || logged.query.contains(t.as_str()))
    }
}

/// A running fake Slack; it stops when dropped.
pub struct FakeSlack {
    addr: SocketAddr,
    world: Arc<World>,
    shared: Arc<Mutex<Shared>>,
    task: JoinHandle<()>,
}

impl Drop for FakeSlack {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeSlack {
    /// Start serving `world`'s first workspace (inside a Tokio runtime).
    pub async fn start(world: World) -> std::io::Result<Self> {
        Self::start_team(world, 0).await
    }

    /// Start serving `world`'s `team`-th workspace (inside a Tokio runtime).
    pub async fn start_team(world: World, team: usize) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let shared = Arc::new(Mutex::new(Shared { hello: true, ..Shared::default() }));
        let world = Arc::new(world);
        let task = {
            let (shared, world) = (Arc::clone(&shared), Arc::clone(&world));
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    tokio::spawn(serve(stream, Arc::clone(&world), team, Arc::clone(&shared)));
                }
            })
        };
        Ok(Self { addr, world, shared, task })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Every request so far, in the order received.
    pub fn log(&self) -> Vec<Logged> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).log.clone()
    }

    /// The methods asked for so far, in order.
    pub fn methods(&self) -> Vec<String> {
        self.log().iter().map(|l| l.method().to_string()).collect()
    }

    /// How many requests answered with [`Fault::Hang`] the client has closed.
    pub fn hangs_closed(&self) -> usize {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).hangs_closed
    }

    /// Every answer from now on waits `delay` first (a slow network); zero for none.
    pub fn set_delay(&self, delay: std::time::Duration) {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).delay = delay;
    }

    /// The live updates sockets asked for so far (their opening requests), refused ones too.
    pub fn upgrades(&self) -> Vec<Logged> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).upgrades.clone()
    }

    /// The sockets open now.
    pub fn open_sockets(&self) -> usize {
        let mut s = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        s.sockets.retain(|t| !t.is_closed());
        s.sockets.len()
    }

    /// Send `event` (a synthetic one, as JSON) over every open socket.
    pub fn push(&self, event: &serde_json::Value) {
        self.to_sockets(&socket::Push::Text(event.to_string()));
    }

    /// Ping every open socket.
    pub fn ping(&self, payload: &[u8]) {
        self.to_sockets(&socket::Push::Ping(payload.to_vec()));
    }

    /// Close every open socket with a close frame.
    pub fn close_sockets(&self) {
        self.to_sockets(&socket::Push::Close);
    }

    /// End every open socket's connection without a word (the network went away).
    pub fn drop_sockets(&self) {
        self.to_sockets(&socket::Push::Drop);
    }

    /// Accept `token` no more: requests carrying it are answered `invalid_auth`, sockets opened
    /// with it are refused `401`. With `close`, the open sockets are closed too (Slack ends the
    /// session's socket); without, they stay open until the client closes them.
    pub fn revoke(&self, token: &str, close: bool) {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).revoked.push(token.to_string());
        if close {
            self.close_sockets();
        }
    }

    /// Refuse the next `n` openings (`503`).
    pub fn refuse_sockets(&self, n: usize) {
        let mut s = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        (s.refuse_sockets, s.refuse_retry_after) = (n, None);
    }

    /// Refuse the next `n` openings as too many (`429`), asking to wait `retry_after` seconds.
    pub fn rate_limit_sockets(&self, n: usize, retry_after: &str) {
        let mut s = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        (s.refuse_sockets, s.refuse_retry_after) = (n, Some(retry_after.to_string()));
    }

    /// Whether a socket says hello when it opens (it does unless told otherwise).
    pub fn set_hello(&self, hello: bool) {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).hello = hello;
    }

    /// Whether the start bundle's own profile carries the user's photo (it does unless told
    /// otherwise): without it, the user's photo is looked up.
    pub fn set_own_photo(&self, photo: bool) {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).no_own_photo = !photo;
    }

    /// Whether the sidebar's sections come in the older spelling, two pages named by
    /// `response_metadata.next_cursor` (they come as one page, as Slack gives them now, unless
    /// told otherwise).
    pub fn set_sections_paged(&self, paged: bool) {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).sections_paged = paged;
    }

    /// Every frame the clients sent over their sockets, in order.
    pub fn client_frames(&self) -> Vec<ClientFrame> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).client_frames.clone()
    }

    fn to_sockets(&self, push: &socket::Push) {
        let mut s = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        s.sockets.retain(|t| t.send(push.clone()).is_ok());
    }

    /// When a reaction write's frame reaches the open sockets (right after it is answered,
    /// unless told otherwise).
    pub fn set_reaction_echo(&self, echo: Echo) {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).echo = echo;
    }

    /// Answer the next picture of `kind` ([`Logged::picture_kind`]) with `fault`, before any
    /// fault queued for every picture ([`PICTURES`]).
    pub fn fail_next_picture(&self, kind: &str, fault: Fault) {
        self.fail_next(&format!("{PICTURES}:{kind}"), fault);
    }

    /// Answer the next request for `method` with `fault` (faults queue up per method).
    pub fn fail_next(&self, method: &str, fault: Fault) {
        let mut s = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        s.faults.entry(method.to_string()).or_default().push_back(fault);
    }
}

/// Read one request from `stream` and answer it.
async fn serve(mut stream: TcpStream, world: Arc<World>, team: usize, shared: Arc<Mutex<Shared>>) {
    let Some(logged) = read_request(&mut stream).await else { return };
    let upgrade =
        logged.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("upgrade") && v.eq_ignore_ascii_case("websocket"));
    if upgrade {
        return socket::serve(stream, logged, shared).await;
    }
    let (fault, delay, no_own_photo, paged) = {
        let mut s = shared.lock().unwrap_or_else(PoisonError::into_inner);
        s.log.push(logged.clone());
        let revoked = s.revoked(&logged).then(|| Fault::Api("invalid_auth".to_string()));
        let kind = logged.picture_kind().map(|k| format!("{PICTURES}:{k}"));
        let fault = revoked
            .or_else(|| kind.and_then(|k| s.faults.get_mut(&k).and_then(VecDeque::pop_front)))
            .or_else(|| s.faults.get_mut(logged.method()).and_then(VecDeque::pop_front));
        (fault, s.delay, s.no_own_photo, s.sections_paged)
    };
    if !delay.is_zero() {
        tokio::time::sleep(delay).await;
    }
    let fault = match fault {
        Some(Fault::Late(late)) => {
            tokio::time::sleep(late).await;
            None
        }
        other => other,
    };
    if logged.method() == FILES {
        return serve_file(stream, &world, &logged, fault).await;
    }
    if logged.method() == PICTURES {
        return serve_picture(stream, &logged, fault).await;
    }
    let (status, extra, body) = match fault {
        Some(f @ (Fault::Hang | Fault::Partial { .. } | Fault::AppliedThenHang)) => {
            if f == Fault::AppliedThenHang {
                world_answer(&world, team, &logged, &shared, paged, no_own_photo);
            }
            let mut byte = [0u8; 1];
            while stream.read(&mut byte).await.is_ok_and(|n| n > 0) {}
            shared.lock().unwrap_or_else(PoisonError::into_inner).hangs_closed += 1;
            return;
        }
        Some(Fault::Status { status, retry_after }) => {
            let extra = retry_after.map(|r| format!("retry-after: {r}\r\n")).unwrap_or_default();
            (status, extra, "<html><body>error</body></html>".to_string())
        }
        Some(Fault::Api(code)) => (200, String::new(), serde_json::json!({"ok": false, "error": code}).to_string()),
        Some(Fault::Malformed) => (200, String::new(), "{\"ok\": tr".to_string()),
        Some(Fault::Answer(v)) => (200, String::new(), v.to_string()),
        Some(Fault::Raw { status, headers, body }) => {
            return write_raw(stream, status, &headers, &body).await;
        }
        None | Some(Fault::Pass | Fault::Late(_)) => {
            (200, String::new(), world_answer(&world, team, &logged, &shared, paged, no_own_photo).to_string())
        }
    };
    let head = format!(
        "HTTP/1.1 {status} FAKE\r\ncontent-type: application/json; charset=utf-8\r\ncontent-length: {}\r\n{extra}connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// The answer from the world (and the writes kept) to `logged`: a write applied, a read showing
/// the writes.
fn world_answer(
    world: &World,
    team: usize,
    logged: &Logged,
    shared: &Arc<Mutex<Shared>>,
    paged: bool,
    no_own_photo: bool,
) -> serde_json::Value {
    let mut answer = if paged && logged.method() == "users.channelSections.list" {
        sidebar::paged(world, team, logged)
    } else if let Some(written) = reactions::answer(world, team, logged, shared) {
        written
    } else if let Some(posted) = posts::answer(world, team, logged, shared) {
        posted
    } else if let Some(deleted) = changes::answer(world, team, logged, shared) {
        deleted
    } else {
        shapes::answer(world, team, logged)
    };
    {
        let s = shared.lock().unwrap_or_else(PoisonError::into_inner);
        posts::show(&s.posted, logged, &mut answer);
        changes::show(&s.changes, logged, &mut answer, &|older| {
            let mut answer = shapes::answer(world, team, older);
            posts::show(&s.posted, older, &mut answer);
            answer
        });
        reactions::show(world, team, &s.written, logged, &mut answer);
    }
    if no_own_photo && let Some(p) = answer.pointer_mut("/self/profile").and_then(|p| p.as_object_mut()) {
        p.retain(|k, _| !k.starts_with("image_") && k != "is_custom_image");
    }
    answer
}

/// Answer a file's download: the world's file its path names (`/files-pri/<team>-<id>/…`),
/// or `fault`.
async fn serve_file(stream: TcpStream, world: &World, logged: &Logged, fault: Option<Fault>) {
    if let Some(Fault::Raw { status, headers, body }) = fault {
        return write_raw(stream, status, &headers, &body).await;
    }
    if let Some(Fault::Status { status, .. }) = fault {
        return write_raw(stream, status, &[], b"<html>error</html>").await;
    }
    if let Some(Fault::Partial { length, body }) = fault {
        let mut stream = stream;
        let head =
            format!("HTTP/1.1 200 FAKE\r\ncontent-type: application/octet-stream\r\ncontent-length: {length}\r\n\r\n");
        let _ = stream.write_all(head.as_bytes()).await;
        let _ = stream.write_all(&body).await;
        let _ = stream.flush().await;
        let mut byte = [0u8; 1];
        while stream.read(&mut byte).await.is_ok_and(|n| n > 0) {}
        return;
    }
    let id = logged.path.split('/').nth(2).and_then(|s| s.split_once('-')).map(|(_, id)| id.to_string());
    let file = id.and_then(|id| shapes::file_of(world, &id));
    match file {
        Some(f) => {
            let body = slakio_world::files::content(&f.id, f.size.unwrap_or(0), FILE_SERVED_MAX);
            let headers = [("content-type".to_string(), "application/octet-stream".to_string())];
            write_raw(stream, 200, &headers, &body).await;
        }
        None => write_raw(stream, 404, &[], b"<html>not found</html>").await,
    }
}

/// Answer a picture: the world's PNG its path names, or `fault` (a status, or a raw answer).
async fn serve_picture(stream: TcpStream, logged: &Logged, fault: Option<Fault>) {
    match fault {
        Some(Fault::Raw { status, headers, body }) => write_raw(stream, status, &headers, &body).await,
        Some(Fault::Partial { length, body }) => {
            let mut stream = stream;
            let head = format!("HTTP/1.1 200 FAKE\r\ncontent-type: image/png\r\ncontent-length: {length}\r\n\r\n");
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.write_all(&body).await;
            let _ = stream.flush().await;
            let mut byte = [0u8; 1];
            while stream.read(&mut byte).await.is_ok_and(|n| n > 0) {}
        }
        Some(Fault::Status { status, retry_after }) => {
            let headers: Vec<(String, String)> =
                retry_after.map(|r| ("retry-after".to_string(), r)).into_iter().collect();
            write_raw(stream, status, &headers, b"<html>error</html>").await;
        }
        _ => match slakio_world::pictures::served(&logged.path) {
            Some(png) => write_raw(stream, 200, &[("content-type".to_string(), "image/png".to_string())], &png).await,
            None => write_raw(stream, 404, &[], b"<html>not found</html>").await,
        },
    }
}

/// An answer of `status`, `headers` (a `content-length` among them is used as it is, else the
/// body's own) and `body`.
async fn write_raw(mut stream: TcpStream, status: u16, headers: &[(String, String)], body: &[u8]) {
    let mut head = format!("HTTP/1.1 {status} FAKE\r\n");
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-length")) {
        head.push_str(&format!("content-length: {}\r\n", body.len()));
    }
    head.push_str("connection: close\r\n\r\n");
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body).await;
    let _ = stream.shutdown().await;
}

/// The request line, headers and body (by `Content-Length`) of one HTTP/1.1 request.
async fn read_request(stream: &mut TcpStream) -> Option<Logged> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        let n = stream.read(&mut chunk).await.ok().filter(|n| *n > 0)?;
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8(buf[..head_end].to_vec()).ok()?;
    let mut lines = head.split("\r\n");
    let target = lines.next()?.split(' ').nth(1)?.to_string();
    let headers: Vec<(String, String)> =
        lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect();
    let length: usize = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < length {
        let n = stream.read(&mut chunk).await.ok().filter(|n| *n > 0)?;
        body.extend_from_slice(&chunk[..n]);
    }
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    Some(Logged {
        path: path.to_string(),
        query: query.to_string(),
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}
