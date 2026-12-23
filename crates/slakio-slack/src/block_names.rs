//! The names in the user's own messages that slakio does not know ([`crate::blocks::known`]):
//! types of blocks and elements, and keys. Off unless asked for
//! ([`slakio_core::diag::BLOCKS_ENV`]); then the pages and live messages slakio reads anyway are
//! looked at, and `<state>/blocks.log` says where each unknown name was found and in how many
//! messages, and how many messages were looked at. Nothing is asked of Slack for it.
//!
//! A line holds the day, names and counts only: never a text, an id, someone's name, an address, a time
//! or any other value of a message. A name that is not a plain key ([`plain`]) is `other`, and
//! what is inside an unknown element is not looked at. Every line says the totals of the run so
//! far, each message counted once, so the last line of each name is the one to read.

use crate::blocks::known::{BLOCKS, Holds, STYLES, keys};
use crate::method::Method;
use serde_json::Value;
use slakio_core::diag::{Diag, Kind, Stage};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

/// The longest name told: under the 32 characters the log's redaction takes for a secret.
const NAME_MAX: usize = 31;

/// The most digits of a name told: a key may end in a size, an id or a time has more.
const DIGITS_MAX: usize = 4;

/// The most different names counted in a run; any past that count as one, `other`.
const NAMES_MAX: usize = 200;

/// Where a block is: right in the message.
const MESSAGE: &str = "message";

/// The block everything a person writes is in. A place inside it is told without it, and without
/// the `rich_text_` its containers' names begin with (`list.section.text.style`): one of 32
/// characters or more would be taken for a secret too.
const BLOCK: &str = "rich_text";

/// An unknown name: what it is, where it was found, and the name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Unknown {
    what: &'static str,
    place: String,
    name: String,
}

/// The run's totals, of messages.
#[derive(Default)]
struct Tally {
    looked: usize,
    with_blocks: usize,
    unknown: usize,
    names: BTreeMap<Unknown, usize>,
}

/// The look at one user's messages; every clone and every user's shares the run's totals.
#[derive(Clone, Default)]
pub struct BlockNames {
    diag: Diag,
    me: String,
    tally: Arc<Mutex<Tally>>,
}

impl fmt::Debug for BlockNames {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("BlockNames").field(&self.diag).finish()
    }
}

impl BlockNames {
    /// Told to `diag`; off when it is.
    pub fn new(diag: Diag) -> Self {
        Self { diag, ..Self::default() }
    }

    /// The same look, at the messages of the user whose id is `me`.
    #[must_use]
    pub fn of(&self, me: &str) -> Self {
        Self { me: me.to_string(), ..self.clone() }
    }

    /// Look at the messages of `body`, what Slack answered to `method`.
    pub(crate) fn answered(&self, method: Method, body: &[u8]) {
        let list = match method {
            Method::ConversationsHistory | Method::ConversationsReplies => "/messages",
            Method::ConversationsView => "/history/messages",
            _ => return,
        };
        let Some(v) = self.parsed(body) else { return };
        self.look(v.pointer(list).and_then(Value::as_array).into_iter().flatten());
    }

    /// Look at the message the socket's frame `text` carries, if it does.
    pub(crate) fn live(&self, text: &str) {
        let Some(v) = self.parsed(text.as_bytes()) else { return };
        if str_of(&v, "type") != Some("message") {
            return;
        }
        let changed = matches!(str_of(&v, "subtype"), Some("message_changed" | "message_replied"));
        self.look(if changed { v.get("message") } else { Some(&v) }.into_iter());
    }

    /// `json` read; nothing is, when off.
    fn parsed(&self, json: &[u8]) -> Option<Value> {
        self.diag.on().then(|| serde_json::from_slice(json).ok()).flatten()
    }

    /// Count the user's own of `messages`, each once a run, and tell the totals that changed.
    fn look<'a>(&self, messages: impl Iterator<Item = &'a Value>) {
        let mut tally = self.tally.lock().unwrap_or_else(PoisonError::into_inner);
        let before = tally.looked;
        let mut changed = BTreeSet::new();
        for m in messages.filter(|m| self.own(m)) {
            tally.looked += 1;
            let none = |b: &Value| b.is_null() || b.as_array().is_some_and(Vec::is_empty);
            let Some(blocks) = m.get("blocks").filter(|b| !none(b)) else { continue };
            tally.with_blocks += 1;
            let mut found = BTreeSet::new();
            elements(blocks, BLOCKS, MESSAGE, "blocks", &mut found);
            tally.unknown += usize::from(!found.is_empty());
            changed.extend(tally.count(found));
        }
        if tally.looked == before {
            return;
        }
        for u in &changed {
            let n = tally.names.get(u).copied().unwrap_or_default().to_string();
            let pairs = [("in", u.place.as_str()), ("name", u.name.as_str()), ("messages", n.as_str())];
            self.diag.line(Kind::Blocks, Stage::Field, u.what, &pairs);
        }
        let known = tally.with_blocks - tally.unknown;
        let [looked, with_blocks, known, unknown] =
            [tally.looked, tally.with_blocks, known, tally.unknown].map(|n| n.to_string());
        let pairs = [
            ("looked", looked.as_str()),
            ("with_blocks", with_blocks.as_str()),
            ("all_known", known.as_str()),
            ("unknown", unknown.as_str()),
        ];
        self.diag.line(Kind::Blocks, Stage::Counted, "messages", &pairs);
    }

    /// Whether `m` is a message the user wrote (no notice of what they did, such as joining, and
    /// nothing an app posted in their name) that was not looked at yet in this run.
    fn own(&self, m: &Value) -> bool {
        let written = matches!(str_of(m, "subtype"), None | Some("me_message" | "thread_broadcast"))
            && m.get("bot_id").is_none_or(Value::is_null);
        let mine = !self.me.is_empty() && str_of(m, "user") == Some(self.me.as_str());
        let Some(ts) = str_of(m, "ts").filter(|_| written && mine) else { return false };
        self.diag.first(Kind::Blocks, Stage::Seen, &format!("{} {ts}", self.me))
    }
}

impl Tally {
    /// Count the names `found` in one message, and give them as they are counted: a new one past
    /// [`NAMES_MAX`] as one for all the rest, once for the message.
    fn count(&mut self, found: BTreeSet<Unknown>) -> BTreeSet<Unknown> {
        let mut counted = BTreeSet::new();
        for mut u in found {
            if self.names.len() >= NAMES_MAX && !self.names.contains_key(&u) {
                (u.place, u.name) = ("other".to_string(), "other".to_string());
            }
            if counted.insert(u.clone()) {
                *self.names.entry(u).or_default() += 1;
            }
        }
        counted
    }
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// `name` as a line may hold it: a short plain key (it starts with a lowercase letter, then has
/// those, digits and `_` only, and few digits), else `other`.
fn plain(name: &str) -> String {
    let ok = name.len() <= NAME_MAX
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && name.bytes().filter(u8::is_ascii_digit).count() <= DIGITS_MAX;
    if ok { name } else { "other" }.to_string()
}

fn add(found: &mut BTreeSet<Unknown>, what: &'static str, place: &str, name: &str) {
    found.insert(Unknown { what, place: place.to_string(), name: plain(name) });
}

/// What is unknown in `list`, the value of `key` in `place`: elements of the types `allowed`.
/// The table nests no deeper than an element in a list's item, so neither does this.
fn elements(list: &Value, allowed: &[&str], place: &str, key: &str, found: &mut BTreeSet<Unknown>) {
    let Some(list) = list.as_array() else { return add(found, "unknown_value", place, key) };
    for e in list {
        let kind = str_of(e, "type").unwrap_or_default();
        let Some(keys) = keys(kind).filter(|_| allowed.contains(&kind)) else {
            add(found, if place == MESSAGE { "unknown_block" } else { "unknown_element" }, place, kind);
            continue;
        };
        let here = match kind.strip_prefix("rich_text_").unwrap_or(kind) {
            short if place == MESSAGE || place == BLOCK => short.to_string(),
            short => format!("{place}.{short}"),
        };
        for (k, v) in e.as_object().into_iter().flatten().filter(|(k, _)| *k != "type") {
            let Some((_, holds)) = keys.iter().find(|(name, _)| name == k) else {
                add(found, "unknown_key", &here, k);
                continue;
            };
            let known = match holds {
                Holds::Text => v.is_string(),
                Holds::Flag => v.is_boolean(),
                Holds::Number => v.is_number(),
                Holds::OneOf(words) => v.as_str().is_some_and(|w| words.contains(&w)),
                Holds::Style => {
                    let style = format!("{here}.{k}");
                    for (flag, on) in v.as_object().into_iter().flatten() {
                        if !STYLES.contains(&flag.as_str()) {
                            add(found, "unknown_key", &style, flag);
                        } else if !on.is_boolean() {
                            add(found, "unknown_value", &style, flag);
                        }
                    }
                    v.is_object()
                }
                Holds::Elements(inner) => {
                    elements(v, inner, &here, k, found);
                    true
                }
            };
            if !known {
                add(found, "unknown_value", &here, k);
            }
        }
    }
}

#[cfg(test)]
mod tests;
