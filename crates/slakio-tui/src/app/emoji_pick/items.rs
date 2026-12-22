//! What the emoji picker lists. With nothing typed: the selected message's own reactions ("On
//! this message", the user's own marked), the emoji the user reacts with most ("Frequently
//! used", [`crate::emoji_use`]) and the workspace's own emoji ("Custom", asked for once while
//! its list has not come). With words typed: what they find ("Results"), by prefix before
//! substring, any case, over Slack's names and their aliases, the Korean names
//! ([`slakio_core::emoji_name::ko_names`]) and the workspace's own names (Hangul ones in their
//! composed form); a name its list may lack (a list cut at its cap) is offered as typed.

use super::super::App;
use crate::emoji;
use slakio_core::emoji_name::{ALIASES, EmojiName, ko_names, nfc, standard};
use slakio_core::i18n::Label;
use slakio_core::model::WorkspaceId;
use std::collections::HashSet;

/// The most results listed.
pub const RESULTS_MAX: usize = 200;

/// The most emoji [`complete`] finds.
const COMPLETE_MAX: usize = 50;

/// The most of a workspace's own emoji listed with nothing typed (typing finds every one).
pub const CUSTOM_MAX: usize = 1_000;

/// How many "Frequently used" lists.
pub const FREQUENT: usize = 8;

/// A part of the picker's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// The selected message's own reactions.
    Message,
    Frequent,
    Custom,
    /// What the words typed found.
    Results,
}

impl Section {
    pub fn label(self) -> Label {
        match self {
            Section::Message => Label::EmojiPickOnMessage,
            Section::Frequent => Label::EmojiPickFrequent,
            Section::Custom => Label::EmojiPickCustom,
            Section::Results => Label::EmojiPickResults,
        }
    }
}

/// An emoji to pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The name a reaction carries (Slack's, without colons).
    pub name: String,
    /// How many reacted with it ("On this message" only, else 0).
    pub count: u32,
    /// The user reacted with it on the message: picking it takes the reaction back.
    pub mine: bool,
    /// The Korean name it was found by.
    pub korean: Option<&'static str>,
    /// A name typed that the picker does not know: offered as "Use :name:".
    pub typed: bool,
}

/// A section: its emoji, or what it says instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub section: Section,
    pub items: Vec<Item>,
    pub note: Option<Label>,
}

/// The emoji of `blocks`, in the order they show (the highlight's order).
pub fn flat(blocks: &[Block]) -> impl Iterator<Item = &Item> {
    blocks.iter().flat_map(|b| &b.items)
}

/// How `name` matches `q` (both lowercase): 0 its start, 1 inside it.
fn tier(name: &str, q: &str) -> Option<u8> {
    if name.starts_with(q) {
        Some(0)
    } else if name.contains(q) {
        Some(1)
    } else {
        None
    }
}

/// An emoji found: how well (as `tier` told, the lower the better), its name as Slack keeps it,
/// and the Korean name it was found by.
pub type Hit = (u8, String, Option<&'static str>);

/// The emoji a name of which `tier` takes for `q` (lowercase and composed), in no order; one found
/// by several names may be there more than once. `custom` is the workspace's own names.
fn hits(q: &str, custom: &[&str], tier: impl Fn(&str, &str) -> Option<u8>) -> Vec<Hit> {
    let mut hits: Vec<Hit> = Vec::new();
    for e in emojis::iter() {
        let Some(name) = e.shortcode().and_then(EmojiName::parse) else { continue };
        let latin = e.shortcodes().filter_map(|n| tier(n, q)).chain(tier(name.as_str(), q)).min();
        let korean = (ko_names(e.as_str()).into_iter().flat_map(|k| k.split(" | ")))
            .filter_map(|k| Some((tier(k, q)?, k)))
            .min_by_key(|(t, _)| *t);
        let hit = match (latin, korean) {
            (Some(t), Some((k, term))) if k < t => (k, Some(term)),
            (Some(t), _) => (t, None),
            (None, Some((k, term))) => (k, Some(term)),
            (None, None) => continue,
        };
        hits.push((hit.0, name.as_str().to_string(), hit.1));
    }
    for (alias, to) in ALIASES {
        if let (Some(t), Some(name)) = (tier(alias, q), EmojiName::parse(to)) {
            hits.push((t, name.as_str().to_string(), None));
        }
    }
    for name in custom {
        if let Some(t) = tier(&nfc(&name.to_lowercase()), q) {
            hits.push((t, (*name).to_string(), None));
        }
    }
    hits
}

/// The emoji `query` finds, as Slack names them, and the Korean name each one was found by:
/// prefix matches before the others, then shorter names first; at most [`RESULTS_MAX`].
/// `custom` is the workspace's own names.
pub fn search(query: &str, custom: &[&str]) -> Vec<(String, Option<&'static str>)> {
    let q = nfc(&query.to_lowercase()).into_owned();
    let mut hits = hits(&q, custom, tier);
    hits.sort_by(|a, b| (a.0, a.1.len(), &a.1).cmp(&(b.0, b.1.len(), &b.1)));
    let mut seen = HashSet::new();
    hits.retain(|h| seen.insert(h.1.clone()));
    hits.truncate(RESULTS_MAX);
    hits.into_iter().map(|(_, name, korean)| (name, korean)).collect()
}

/// A name fits what is typed after a `:` whole, better than any other way ([`complete`]).
pub const WHOLE: u8 = 0;
/// What is typed is only inside a word of the name.
pub const INSIDE: u8 = 3;

/// How `name` fits `q` (both lowercase): [`WHOLE`], 1 its start, 2 the start of a word in it, or
/// [`INSIDE`].
fn fit(name: &str, q: &str) -> Option<u8> {
    let word = |(at, _): (usize, &str)| !name[..at].ends_with(char::is_alphanumeric);
    match name.strip_prefix(q) {
        Some("") => Some(WHOLE),
        Some(_) => Some(1),
        None if name.match_indices(q).any(word) => Some(2),
        None => name.contains(q).then_some(INSIDE),
    }
}

/// The emoji `query`, typed after a `:` in a text, stands for: the one Slack or the workspace
/// names so, then what begins a name or a word of one, then letters inside one, in each those of
/// `frequent` first, in its order, then the closer fit and the shorter name; at most
/// [`COMPLETE_MAX`]. A Korean keyword whole goes with what begins a name: many emoji share one. `custom` is the
/// workspace's own names. Text that only looks like a name finds nothing: a single letter, a
/// number that is no whole name (`:30`), what begins with a sign (but `+1`, `-1`), and two letters
/// that begin nothing. One Hangul syllable is enough to begin a name.
pub fn complete(query: &str, custom: &[&str], frequent: &[String]) -> Vec<Hit> {
    let q = nfc(&query.to_lowercase()).into_owned();
    let (n, hangul) = (q.chars().count(), q.contains(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c)));
    let unsigned = q.strip_prefix(['+', '-']).filter(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
    let number = unsigned.unwrap_or(&q).chars().all(|c| c.is_ascii_digit());
    if (n < 2 && !hangul) || !unsigned.unwrap_or(&q).starts_with(char::is_alphanumeric) {
        return Vec::new();
    }
    let most = match (number, n > 2 || (hangul && n == 2)) {
        (true, _) => WHOLE,
        (false, true) => INSIDE,
        (false, false) => INSIDE - 1,
    };
    let mut hits = hits(&q, custom, |name, q| fit(name, q).filter(|t| *t <= most));
    let order = |(fit, name, korean): &Hit| {
        let used = frequent.iter().position(|f| f == name).unwrap_or(usize::MAX);
        let group = match *fit {
            WHOLE if korean.is_none() => WHOLE,
            INSIDE => INSIDE,
            _ => 1,
        };
        (group, used, *fit, name.len(), name.clone())
    };
    hits.sort_by_cached_key(order);
    let mut seen = HashSet::new();
    hits.retain(|h| seen.insert(h.1.clone()));
    hits.truncate(COMPLETE_MAX);
    hits
}

/// What the picker's list is built from, each cheap to read: the list is built (searched and
/// laid out) again only when one of them changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inputs {
    pub ws: WorkspaceId,
    /// The words typed, without the colons around them.
    pub query: String,
    /// The message's reactions as drawn: name as Slack keeps it, how many, the user's own.
    pub drawn: Vec<(String, u32, bool)>,
    /// "Frequently used", in order.
    pub frequent: Vec<String>,
    /// How far the workspaces' own emoji lists have changed ([`crate::images::custom::Customs::rev`]).
    pub customs: u64,
    pub size: ratatui::layout::Rect,
    /// Pictures are drawn.
    pub pictures: bool,
}

impl App {
    /// What the picker's list is built from now; `None` while it is closed, or once its
    /// message is gone (its pane closed or showing another conversation too).
    pub(super) fn emoji_pick_inputs(&self) -> Option<Inputs> {
        let pick = self.reacting.pick.as_ref()?;
        let p = self.work.pane(pick.pane).filter(|p| p.target == pick.target)?;
        let m = self.work.timeline(p).items.iter().find(|m| m.ts == pick.ts)?;
        let ws = p.target.workspace().clone();
        let canonical = |name: &str| EmojiName::parse(name).map(|n| n.as_str().to_string());
        let drawn = (self.drawn_reactions(&p.target, m).iter())
            .filter_map(|r| Some((canonical(r.name.as_str())?, r.count, r.mine)))
            .collect();
        let frequent = self.frequent_emoji(&ws, FREQUENT);
        let query = pick.query.trim().trim_matches(':').to_string();
        let customs = self.images.customs.rev();
        Some(Inputs { ws, query, drawn, frequent, customs, size: self.size, pictures: self.images.on })
    }

    /// The `n` emoji the user of workspace `ws` reacts with most ([`crate::emoji_use::EmojiUse::top`]),
    /// for "Frequently used" and the quick reactions.
    pub(in crate::app) fn frequent_emoji(&self, ws: &WorkspaceId, n: usize) -> Vec<String> {
        if !self.images.customs.came(ws) {
            // Asked once; a failed list again once its wait is over.
            self.images.customs.want(ws);
        }
        self.frequent_emoji_held(ws, n)
    }

    /// [`App::frequent_emoji`] from what is held, the workspace's own emoji list never asked
    /// for (the quick reactions of the strip, the guide and the menu ask for nothing).
    pub(in crate::app) fn frequent_emoji_held(&self, ws: &WorkspaceId, n: usize) -> Vec<String> {
        let customs = &self.images.customs;
        let came = customs.came(ws);
        // A workspace's own emoji its list no longer has is left out (kept while it has not come,
        // and while the list is cut at its cap, when it may be one sent as typed).
        let cut = customs.truncated(ws);
        let lacked = |n: &str| cut && EmojiName::parse(n).is_some_and(|e| e.write_safe());
        let keep = |n: &str| emoji::get(n).is_some() || !came || customs.has(ws, n) || lacked(n);
        self.emoji_use.top(ws, n, self.now_ts().secs(), keep)
    }

    /// What the picker lists for `inputs`.
    pub(super) fn emoji_pick_blocks(&self, inputs: &Inputs) -> Vec<Block> {
        let ws = &inputs.ws;
        let mine: HashSet<&str> = inputs.drawn.iter().filter(|r| r.2).map(|r| r.0.as_str()).collect();
        let item =
            |name: String| Item { mine: mine.contains(name.as_str()), name, count: 0, korean: None, typed: false };
        let customs = &self.images.customs;
        let names = customs.names(ws);
        let query = inputs.query.as_str();
        if !query.is_empty() {
            let found = search(query, names.as_deref().unwrap_or_default());
            let mut items: Vec<Item> = found.into_iter().map(|(name, korean)| Item { korean, ..item(name) }).collect();
            if let Some(typed) = self.typed_name(ws, query).filter(|t| !items.iter().any(|i| i.name == *t)) {
                items.push(Item { typed: true, ..item(typed) });
            }
            let note = items.is_empty().then_some(Label::EmojiPickNothing);
            return vec![Block { section: Section::Results, items, note }];
        }
        let mut blocks = Vec::new();
        let on_message: Vec<Item> = (inputs.drawn.iter())
            .map(|(name, count, mine)| Item { count: *count, mine: *mine, ..item(name.clone()) })
            .collect();
        if !on_message.is_empty() {
            blocks.push(Block { section: Section::Message, items: on_message, note: None });
        }
        let frequent = inputs.frequent.iter().cloned().map(item).collect();
        blocks.push(Block { section: Section::Frequent, items: frequent, note: None });
        let (custom, note) = match &names {
            Some(all) => (all.iter().take(CUSTOM_MAX).map(|n| item((*n).to_string())).collect(), None),
            None if customs.unavailable(ws) => (Vec::new(), Some(Label::EmojiPickUnavailable)),
            None => (Vec::new(), Some(Label::EmojiPickLoading)),
        };
        if !custom.is_empty() || note.is_some() {
            blocks.push(Block { section: Section::Custom, items: custom, note });
        }
        blocks
    }

    /// `query` as a name to send as typed: one a reaction may carry, neither a standard emoji's
    /// nor in the workspace's list, while that list is cut at its cap (Slack decides).
    fn typed_name(&self, ws: &WorkspaceId, query: &str) -> Option<String> {
        let name = EmojiName::parse(query)?;
        let customs = &self.images.customs;
        let unknown = standard(name.base()).is_none() && !customs.has(ws, name.base());
        (customs.truncated(ws) && name.write_safe() && unknown).then(|| name.as_str().to_string())
    }
}
