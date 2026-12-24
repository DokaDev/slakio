//! The post the fake answers, `chat.postMessage`, as the public docs describe it, and where they
//! leave the outcome open, as the worst case a client may meet. The form's fields are checked
//! (a field outside [`ALLOWED`] is refused and kept, [`crate::FakeSlack::post_extra_fields`]),
//! the post kept (the reads after it list it: a top-level post or a broadcast in the history, a
//! reply in its thread, the thread's root counting it), `ok` answered with the stored message,
//! and its frames pushed to the open sockets ([`crate::FakeSlack::set_post_echo`]).
//!
//! A text longer than [`TEXT_MAX`] characters is cut there and answered `ok` with the warning
//! `message_truncated`. Unless `parse` is `none`, the text is parsed the worst way: a bare
//! `@here`, `@channel` or `@everyone` (any case) becomes a broadcast, and a bare address a link.
//! A `<!channel>` token is a broadcast whatever `parse` says. Every broadcast is kept
//! ([`crate::FakeSlack::broadcasts`]).

use crate::reactions::{Echo, push_as};
use crate::shapes::{field, limit, ts_of};
use crate::{FakeSlack, Logged, Shared};
use serde_json::{Value, json};
use slakio_core::model::{ConversationId, Ts};
use slakio_world::World;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

/// The form fields a post may carry: the call's own and the client's trailing ones.
pub const ALLOWED: &[&str] =
    &["token", "channel", "text", "parse", "thread_ts", "reply_broadcast", "client_msg_id", "_x_sonic", "_x_app_name"];

/// The most characters of a post's text Slack keeps.
pub const TEXT_MAX: usize = 40_000;

/// The words that notify a whole conversation.
const BROADCAST_WORDS: [&str; 3] = ["here", "channel", "everyone"];

/// A broadcast a post made: in which conversation, the word (`here`, `channel` or `everyone`,
/// lower case), and whether the text carried Slack's own token for it (`<!channel>`) rather than
/// a bare word the worst-case parsing turned into one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broadcast {
    pub conversation: String,
    pub word: String,
    pub token: bool,
}

/// A message the fake keeps beside the world's: a post, or one a test filled in.
#[derive(Clone, Debug)]
struct Kept {
    conversation: String,
    ts: Ts,
    message: Value,
}

impl Kept {
    /// The thread it replies in, if it is a reply.
    fn thread(&self) -> Option<Ts> {
        self.message.get("thread_ts").and_then(Value::as_str).and_then(ts_of)
    }

    /// The history lists it: a top-level message, or a reply sent to the conversation too.
    fn in_history(&self) -> bool {
        self.thread().is_none() || self.message["subtype"] == "thread_broadcast"
    }
}

/// What the posts changed and the controls of how they are answered.
#[derive(Debug, Default)]
pub(crate) struct Posted {
    /// In the order kept, which is each conversation's time order.
    kept: Vec<Kept>,
    extra_fields: Vec<String>,
    broadcasts: Vec<Broadcast>,
    not_member: HashSet<String>,
    archived: HashSet<String>,
    restricted: HashSet<String>,
    echo: Echo,
    /// Seconds added to the clock that times new posts.
    clock_offset: i64,
}

impl Posted {
    fn of<'a>(&'a self, conversation: &'a str) -> impl DoubleEndedIterator<Item = &'a Kept> + 'a {
        self.kept.iter().filter(move |k| k.conversation == conversation)
    }

    /// The message kept at `ts` of `conversation`.
    pub(crate) fn message(&self, conversation: &str, ts: Ts) -> Option<&Value> {
        self.kept.iter().find(|k| k.conversation == conversation && k.ts == ts).map(|k| &k.message)
    }

    /// The replies kept in the thread under `root`, oldest first.
    fn replies<'a>(&'a self, conversation: &'a str, root: Ts) -> Vec<&'a Kept> {
        self.of(conversation).filter(|k| k.thread() == Some(root)).collect()
    }

    /// A time for a new message of `conversation`: the clock's (offset as asked), but always
    /// after the conversation's newest message, its newest's thread and every message kept.
    fn next_ts(&self, world: &World, conversation: &str) -> Ts {
        let c = ConversationId::new(conversation);
        let last = world.message_count(&c).checked_sub(1).and_then(|i| world.message(&c, i));
        let world_newest = last.map_or(0, |m| m.thread.map_or(m.ts.0, |t| t.last_reply.0.max(m.ts.0)));
        let kept_newest = self.of(conversation).map(|k| k.ts.0).max().unwrap_or(0);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let now = u64::try_from(now.as_micros()).unwrap_or(u64::MAX);
        let clock = now.saturating_add_signed(self.clock_offset.saturating_mul(1_000_000));
        Ts(clock.max(world_newest.max(kept_newest) + 1))
    }
}

/// The answer to `request` when it is a post (`None` for any other method): the post kept and
/// its frames pushed as the post [`Echo`] says.
pub(crate) fn answer(world: &World, team: usize, request: &Logged, shared: &Arc<Mutex<Shared>>) -> Option<Value> {
    if request.method() != "chat.postMessage" {
        return None;
    }
    let (answer, frames, echo) = {
        let mut s = shared.lock().unwrap_or_else(PoisonError::into_inner);
        let echo = s.posted.echo;
        match apply(world, team, request, &mut s.posted) {
            Ok((answer, frames)) => (answer, frames, echo),
            Err(code) => (json!({"ok": false, "error": code}), Vec::new(), echo),
        }
    };
    push_as(shared, echo, frames);
    Some(answer)
}

/// Check and keep one post: its answer and frames, or the docs' error code.
fn apply(
    world: &World,
    team: usize,
    request: &Logged,
    posted: &mut Posted,
) -> Result<(Value, Vec<Value>), &'static str> {
    let extra: Vec<String> =
        request.fields().iter().map(|(k, _)| k.to_string()).filter(|k| !ALLOWED.contains(&k.as_str())).collect();
    if !extra.is_empty() {
        posted.extra_fields.extend(extra);
        return Err("invalid_arguments");
    }
    let ws = world.snapshot().workspaces.get(team).ok_or("invalid_auth")?;
    let me = world.me(&ws.id).ok_or("invalid_auth")?;
    let conversations = &world.snapshot().conversations;
    let channel = field(request, "channel")
        .filter(|c| conversations.iter().any(|x| x.workspace == ws.id && x.id.as_str() == c))
        .ok_or("channel_not_found")?;
    for (set, code) in [
        (&posted.not_member, "not_in_channel"),
        (&posted.archived, "is_archived"),
        (&posted.restricted, "restricted_action"),
    ] {
        if set.contains(&channel) {
            return Err(code);
        }
    }
    let text = field(request, "text").filter(|t| !t.trim().is_empty()).ok_or("no_text")?;
    let thread = match field(request, "thread_ts") {
        None => None,
        Some(t) => Some(ts_of(&t).filter(|ts| is_root(world, posted, &channel, *ts)).ok_or("invalid_arguments")?),
    };
    let broadcast = match field(request, "reply_broadcast").as_deref() {
        None => false,
        Some("true") if thread.is_some() => true,
        Some(_) => return Err("invalid_arguments"),
    };
    let client_msg_id = field(request, "client_msg_id");
    if client_msg_id.as_deref().is_some_and(|id| !is_uuid(id)) {
        return Err("invalid_arguments");
    }
    let truncated = text.chars().count() > TEXT_MAX;
    let text: String = text.chars().take(TEXT_MAX).collect();
    let (text, found) = parsed(&text, field(request, "parse").as_deref() != Some("none"));
    let ts = posted.next_ts(world, &channel);
    let mut message =
        json!({"type": "message", "user": me.as_str(), "text": text, "ts": ts.to_string(), "team": ws.id.as_str()});
    if let Some(id) = client_msg_id {
        message["client_msg_id"] = json!(id);
    }
    if let Some(t) = thread {
        message["thread_ts"] = json!(t.to_string());
    }
    if broadcast {
        message["subtype"] = json!("thread_broadcast");
    }
    let words = found.into_iter().map(|(word, token)| Broadcast { conversation: channel.clone(), word, token });
    posted.broadcasts.extend(words);
    posted.kept.push(Kept { conversation: channel.clone(), ts, message: message.clone() });
    let frames = frames(world, posted, &channel, &message, thread);
    let mut answer = json!({"ok": true, "channel": channel, "ts": ts.to_string(), "message": message,
        "fake_unknown_field": {"nested": [1, "two", null]}});
    if truncated {
        answer["warning"] = json!("message_truncated");
    }
    Ok((answer, frames))
}

/// `ts` is a top-level message of `channel`: the world's, or one kept.
fn is_root(world: &World, posted: &Posted, channel: &str, ts: Ts) -> bool {
    world.index_of(&ConversationId::new(channel), ts).is_some()
        || posted.of(channel).any(|k| k.ts == ts && k.thread().is_none())
}

/// A lower-case UUID as text: 36 characters, hyphens at 8, 13, 18 and 23, hex digits elsewhere.
fn is_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
        })
}

/// The text as kept, and the broadcasts it makes (word, whether a token). Tokens (`<...>`) are
/// kept as they are; with `parse`, a bare broadcast word becomes its token and a bare address a
/// link.
fn parsed(text: &str, parse: bool) -> (String, Vec<(String, bool)>) {
    let mut out = String::with_capacity(text.len());
    let mut found = Vec::new();
    let mut prev: Option<char> = None;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let bare = parse && !prev.is_some_and(word_char);
        let (stored, used) = if c == '<'
            && let Some(end) = rest.find('>')
        {
            let inner = rest[1..end].strip_prefix('!').and_then(|w| w.split('|').next()).map(str::to_lowercase);
            if let Some(word) = inner.filter(|w| BROADCAST_WORDS.contains(&w.as_str())) {
                found.push((word, true));
            }
            (rest[..=end].to_string(), end + 1)
        } else if bare && let Some(word) = bare_word(rest) {
            found.push((word.to_string(), false));
            (format!("<!{word}>"), word.len() + 1)
        } else if bare && let Some(url) = bare_url(rest) {
            (format!("<{url}>"), url.len())
        } else {
            (c.to_string(), c.len_utf8())
        };
        out.push_str(&stored);
        prev = rest[..used].chars().last();
        rest = &rest[used..];
    }
    (out, found)
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The broadcast word `rest` starts with as `@word` (any case), ending there.
fn bare_word(rest: &str) -> Option<&'static str> {
    let after = rest.strip_prefix('@')?;
    BROADCAST_WORDS.into_iter().find(|w| {
        after.get(..w.len()).is_some_and(|s| s.eq_ignore_ascii_case(w))
            && !after[w.len()..].chars().next().is_some_and(word_char)
    })
}

/// The web address `rest` starts with, up to a space or a bracket.
fn bare_url(rest: &str) -> Option<&str> {
    let scheme =
        ["http://", "https://"].into_iter().find(|s| rest.get(..s.len()).is_some_and(|r| r.eq_ignore_ascii_case(s)))?;
    let end = rest.find(|c: char| c.is_whitespace() || c == '<' || c == '>').unwrap_or(rest.len());
    (end > scheme.len()).then(|| &rest[..end])
}

/// The frames a post pushes: its message (with its root when broadcast), and for a reply the
/// root's change (`message_replied`).
fn frames(world: &World, posted: &Posted, channel: &str, message: &Value, thread: Option<Ts>) -> Vec<Value> {
    let mut frame = message.clone();
    frame["channel"] = json!(channel);
    frame["event_ts"] = message["ts"].clone();
    let Some(root_ts) = thread else { return vec![frame] };
    let root = root(world, posted, channel, root_ts);
    if message["subtype"] == "thread_broadcast" {
        frame["root"] = root.clone();
    }
    let replied = json!({"type": "message", "subtype": "message_replied", "hidden": true, "channel": channel,
        "ts": message["ts"], "event_ts": message["ts"], "message": root});
    vec![frame, replied]
}

/// The thread's root at `ts` of `channel` as the reads show it, counting the replies kept.
fn root(world: &World, posted: &Posted, channel: &str, ts: Ts) -> Value {
    let c = ConversationId::new(channel);
    let mut v = match world.index_of(&c, ts).and_then(|i| world.message(&c, i)) {
        Some(m) => crate::shapes::message(&m, 0),
        None => {
            posted.of(channel).find(|k| k.ts == ts).map_or_else(|| json!({"ts": ts.to_string()}), |k| k.message.clone())
        }
    };
    counted(posted, channel, &mut v);
    v
}

/// When `v` is a thread's root with replies kept, its counts and newest reply include them.
pub(crate) fn counted(posted: &Posted, channel: &str, v: &mut Value) {
    let Some(ts) = v.get("ts").and_then(Value::as_str).and_then(ts_of) else { return };
    let replies = posted.replies(channel, ts);
    let Some(last) = replies.last() else { return };
    let before = v.get("reply_count").and_then(Value::as_u64).unwrap_or(0);
    v["reply_count"] = json!(before + replies.len() as u64);
    v["latest_reply"] = json!(last.ts.to_string());
    v["thread_ts"] = json!(ts.to_string());
}

/// A read's `answer` to `request` shows what was kept: a history lists the top-level posts and
/// broadcasts within its bounds (newest first, `has_more` when they push the world's past its
/// limit), a thread its replies after the world's last page, and a root its counts.
pub(crate) fn show(posted: &Posted, request: &Logged, answer: &mut Value) {
    let Some(channel) = field(request, "channel") else { return };
    match request.method() {
        "conversations.history" => listed(posted, &channel, request, answer, "limit", true),
        "conversations.view" => {
            if let Some(history) = answer.get_mut("history") {
                listed(posted, &channel, request, history, "count", false);
            }
        }
        "conversations.replies" => threaded(posted, &channel, request, answer),
        _ => {}
    }
}

/// The history `page` with the messages kept for it (bounded by `oldest` and `latest` when
/// `bounded`), at most the request's `key` messages. A bounded one (`conversations.history`)
/// pages as Slack does: newest first, the `cursor` of the page after it naming how many came
/// before (the world's page holds that many more for it, `shapes::history`).
fn listed(posted: &Posted, channel: &str, request: &Logged, page: &mut Value, key: &str, bounded: bool) {
    let inclusive = field(request, "inclusive").as_deref() == Some("true");
    let bound = |k: &str| if bounded { field(request, k).as_deref().and_then(ts_of) } else { None };
    let (oldest, latest) = (bound("oldest"), bound("latest"));
    let mut list: Vec<Value> = posted
        .of(channel)
        .filter(|k| k.in_history())
        .filter(|k| oldest.is_none_or(|o| k.ts > o || (inclusive && k.ts == o)))
        .filter(|k| latest.is_none_or(|l| k.ts < l || (inclusive && k.ts == l)))
        .rev()
        .map(|k| k.message.clone())
        .collect();
    let world_more = page["has_more"] == true;
    let Some(world) = page.get_mut("messages").and_then(Value::as_array_mut) else { return };
    list.append(world);
    let skip = if bounded { crate::shapes::history_cursor(request).unwrap_or(0) } else { 0 };
    let max = limit(request, key);
    let more = world_more || list.len() > skip + max;
    let mut list: Vec<Value> = list.into_iter().skip(skip).take(max).collect();
    list.iter_mut().for_each(|m| counted(posted, channel, m));
    page["messages"] = Value::Array(list);
    page["has_more"] = json!(more);
    if bounded {
        let next = if more { format!("{}{}", crate::shapes::HISTORY_CURSOR, skip + max) } else { String::new() };
        page["response_metadata"] = json!({"next_cursor": next});
    }
}

/// A thread's answer with the replies kept: after the world's last page, or the whole thread
/// when its root is a post.
fn threaded(posted: &Posted, channel: &str, request: &Logged, answer: &mut Value) {
    let Some(ts) = field(request, "ts").as_deref().and_then(ts_of) else { return };
    let oldest = field(request, "oldest").as_deref().and_then(ts_of);
    let latest = field(request, "latest").as_deref().and_then(ts_of);
    let within = |k: &&Kept| oldest.is_none_or(|o| k.ts >= o) && latest.is_none_or(|l| k.ts <= l);
    let replies = posted.replies(channel, ts).into_iter().filter(within);
    let replies: Vec<Value> = replies.map(|k| k.message.clone()).collect();
    if answer["ok"] != true {
        let Some(root) = posted.of(channel).find(|k| k.ts == ts && k.thread().is_none()) else { return };
        if let Some(o) = answer.as_object_mut() {
            o.remove("error");
        }
        answer["ok"] = json!(true);
        answer["messages"] = json!([root.message]);
        answer["has_more"] = json!(false);
        answer["response_metadata"] = json!({"next_cursor": ""});
    }
    let last_page = answer["has_more"] == false;
    let Some(list) = answer.get_mut("messages").and_then(Value::as_array_mut) else { return };
    if last_page {
        list.extend(replies);
    }
    list.iter_mut().for_each(|m| counted(posted, channel, m));
}

impl FakeSlack {
    fn posted<T>(&self, f: impl FnOnce(&mut Posted) -> T) -> T {
        f(&mut self.shared.lock().unwrap_or_else(PoisonError::into_inner).posted)
    }

    /// The names of every field outside [`ALLOWED`] a post carried, in order (each post with one
    /// was refused `invalid_arguments`).
    pub fn post_extra_fields(&self) -> Vec<String> {
        self.posted(|p| p.extra_fields.clone())
    }

    /// Every broadcast the posts made, in order.
    pub fn broadcasts(&self) -> Vec<Broadcast> {
        self.posted(|p| p.broadcasts.clone())
    }

    /// Every message kept (posts and those [`FakeSlack::fill`] added), in order: its
    /// conversation and the message as stored.
    pub fn posts(&self) -> Vec<(String, Value)> {
        self.posted(|p| p.kept.iter().map(|k| (k.conversation.clone(), k.message.clone())).collect())
    }

    /// Posts to `conversation` are refused `not_in_channel` from now on.
    pub fn set_not_member(&self, conversation: &str) {
        self.posted(|p| p.not_member.insert(conversation.to_string()));
    }

    /// Posts to `conversation` are refused `is_archived` from now on.
    pub fn set_archived(&self, conversation: &str) {
        self.posted(|p| p.archived.insert(conversation.to_string()));
    }

    /// Posts to `conversation` are refused `restricted_action` from now on.
    pub fn set_restricted(&self, conversation: &str) {
        self.posted(|p| p.restricted.insert(conversation.to_string()));
    }

    /// When a post's frames reach the open sockets (right after it is answered, unless told
    /// otherwise).
    pub fn set_post_echo(&self, echo: Echo) {
        self.posted(|p| p.echo = echo);
    }

    /// New posts are timed `secs` seconds off the clock (a server clock apart from the
    /// client's), still after their conversation's newest message.
    pub fn set_post_clock_offset(&self, secs: i64) {
        self.posted(|p| p.clock_offset = secs);
    }

    /// Add `n` messages by someone else (`filler 1`, `filler 2`, ...) to `conversation` after its
    /// newest message so far, as if they arrived unseen (no frame): their times, oldest first.
    pub fn fill(&self, conversation: &str, n: usize) -> Vec<String> {
        let world = &self.world;
        let c = ConversationId::new(conversation);
        let me = world.snapshot().conversations.iter().find(|x| x.id == c).and_then(|x| world.me(&x.workspace));
        let other = (0..world.message_count(&c))
            .rev()
            .filter_map(|i| world.message(&c, i))
            .find(|m| Some(&m.user) != me && m.system.is_none())
            .map_or_else(|| "U0FAKEOTHER".to_string(), |m| m.user.as_str().to_string());
        self.posted(|p| {
            (1..=n)
                .map(|i| {
                    let ts = p.next_ts(world, conversation);
                    let message = json!({"type": "message", "user": other, "text": format!("filler {i}"),
                        "ts": ts.to_string()});
                    p.kept.push(Kept { conversation: conversation.to_string(), ts, message });
                    ts.to_string()
                })
                .collect()
        })
    }
}
