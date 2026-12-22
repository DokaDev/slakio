//! Whom the list offers, and in what order. It lists the people of the composer's workspace
//! slakio knows, in this run or kept from earlier ones ([`crate::app::model::Model::kept_people`]),
//! whoever a message can mention ([`Mentionable`]), but the user, Slackbot, an account Slack says,
//! or last said, is deactivated, and whoever has no name left once it is sanitised. They are read
//! once, when the list opens, so nothing that comes meanwhile moves a row under the hand; what is
//! typed only leaves some out ([`find`]).
//!
//! The order: how well a name fits, people before apps, then
//!
//! 1. in a thread's composer who wrote in it, in a DM or a group DM the people in it;
//! 2. who wrote in the conversation, as far as it is loaded;
//! 3. who reacted there, or is mentioned;
//! 4. who has a DM with the user;
//! 5. everyone else met in this run;
//!
//! the one heard of last first, then by name. **Whom only an earlier run met follows them all**,
//! however well their name fits, the one Slack named last first: the more people are kept, the
//! longer the list, but it starts as it would without them, and whoever it highlights by itself
//! is the same. One kept whom the conversation names (3) is among its people.

use super::matching::{Fit, fit};
use super::names::named_by;
use crate::app::App;
use crate::text::{clip, folded};
use slakio_core::model::{ConversationKind, Org, Target, Ts, User, UserId};
use slakio_core::outgoing::{Mentionable, starts_with_broadcast};
use slakio_core::sanitize::Remote;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use unicode_segmentation::UnicodeSegmentation;

/// The most people listed at once.
pub const FOUND_MAX: usize = 50;
/// The most cells of a name shown.
const NAME_MAX: usize = 64;
/// Slack's own assistant: no person to mention.
const SLACKBOT: &str = "USLACKBOT";

/// Someone the list offers.
#[derive(Clone, PartialEq, Eq)]
pub struct Person {
    pub who: Mentionable,
    /// The name they go by, sanitised and cut to [`NAME_MAX`].
    pub name: String,
    /// Their real name, where it is another.
    pub real: Option<String>,
    /// Their handle, without its `@`.
    pub handle: String,
    pub app: bool,
    /// Of another organisation.
    pub external: bool,
    /// The composer is a DM's or a group DM's, and they are not in it.
    pub outsider: bool,
    /// Their name does not say who they are: someone else known goes by it, or it reads as a
    /// word that notifies everyone.
    pub ambiguous: bool,
    /// Only an earlier run met them, and nothing in the conversation names them.
    pub(super) later: bool,
    /// Every name they are found by.
    names: Vec<String>,
}

impl Person {
    /// What the composer shows for them once picked: `@Minsu Kim`, with the handle where the name
    /// alone does not say who they are (`@Minsu Kim (minsu.k)`).
    pub fn words(&self) -> String {
        match self.ambiguous && !self.handle.is_empty() {
            true => format!("@{} ({})", self.name, self.handle),
            false => format!("@{}", self.name),
        }
    }
}

/// What people are ordered by: whom only an earlier run met last, before them apps, then the group
/// they are in, the one heard of last first, their name, their id.
type Order<'a> = (bool, bool, u8, Reverse<Ts>, &'a str, &'a str);

/// The group of whom only an earlier run met.
const LATER: u8 = 5;

/// Which of `people` the names of fit `query`, the better first, else in their order; whom only
/// an earlier run met after the others; at most [`FOUND_MAX`].
pub fn find(people: &[Person], query: &str) -> Vec<(usize, Fit)> {
    let query = folded(query);
    let fits = |p: &Person| p.names.iter().filter_map(|n| fit(n, &query)).min();
    let mut found: Vec<(usize, Fit)> = people.iter().enumerate().filter_map(|(i, p)| Some((i, fits(p)?))).collect();
    found.sort_by_key(|(i, fit)| (people[*i].later, *fit));
    found.truncate(FOUND_MAX);
    found
}

/// `name` on one line, as it is shown after an `@`: nothing at its start that would join the `@`
/// (a combining mark), cut to [`NAME_MAX`] cells.
fn shown(name: &Remote) -> String {
    let line = name.line();
    let mut name = line.as_str().trim();
    // Nothing ASCII joins the `@`, and no character takes more cells than bytes: most names are
    // as they are, which counts with thousands of them.
    while !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii())
        && format!("@{name}").graphemes(true).next() != Some("@")
    {
        let mut chars = name.chars();
        chars.next();
        name = chars.as_str().trim_start();
    }
    if name.len() <= NAME_MAX { name.to_string() } else { clip(name, NAME_MAX) }
}

/// Person `id` may be offered: not the user (`me`) nor Slackbot.
pub(super) fn offered(id: &UserId, me: Option<&UserId>) -> bool {
    Some(id) != me && id.as_str() != SLACKBOT
}

impl App {
    /// Whom the list offers in `target`'s composer, in order.
    pub(super) fn people_to_mention(&self, target: &Target) -> Vec<Person> {
        let ws = target.workspace();
        // Each with where they are among the people kept, the name shown, and as names are compared.
        let kept = self.model.kept_people(ws).enumerate().map(|(i, u)| (u, Some(i as u64)));
        let users: Vec<(&User, Option<u64>, String, String)> = (self.model.people(ws).map(|u| (u, None)).chain(kept))
            .map(|(u, kept)| {
                let name = shown(&u.display_name);
                let key = folded(&name);
                (u, kept, name, key)
            })
            .collect();
        let mut named: HashMap<&str, usize> = HashMap::with_capacity(users.len());
        for (.., key) in &users {
            *named.entry(key).or_default() += 1;
        }
        let me = self.model.me(ws);
        let places = Places::of(self, target);
        // What this run does not say of someone is as an earlier one knew it.
        let before = |u: &User| self.model.kept(ws, &u.id);
        let gone = |u: &User| u.deactivated.or_else(|| before(u)?.deactivated) == Some(true);
        let mut out: Vec<(Order, Person)> = (users.iter())
            .filter(|(u, _, name, _)| offered(&u.id, me) && !name.is_empty() && !gone(u))
            .filter_map(|(u, kept, name, key)| {
                let who = Mentionable::new(&u.id)?;
                let (group, at) = places.of_person(&u.id, *kept);
                let handle = u.name.line().into_string();
                let real = u.real_name.as_ref().or_else(|| before(u)?.real_name.as_ref());
                let real = real.map(shown).filter(|r| !r.is_empty());
                let real = real.map(|r| (folded(&r), r));
                // One cut is found by all of it.
                let whole = if name.len() < NAME_MAX { key.clone() } else { folded(u.display_name.line().as_str()) };
                let names = [Some(whole), real.as_ref().map(|(folded, _)| folded.clone()), Some(folded(&handle))];
                let person = Person {
                    who,
                    real: real.filter(|(folded, _)| folded != key).map(|(_, real)| real),
                    ambiguous: named.get(key.as_str()).is_some_and(|n| *n > 1)
                        || starts_with_broadcast(&format!("@{name}")),
                    app: u.bot,
                    external: matches!(u.org, Org::External(_)),
                    later: group == LATER,
                    outsider: places.members.as_ref().is_some_and(|m| !m.contains(&u.id)),
                    names: names.into_iter().flatten().filter(|n| !n.is_empty()).collect(),
                    name: name.clone(),
                    handle,
                };
                Some(((person.later, u.bot, group, Reverse(at), key.as_str(), u.id.as_str()), person))
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out.into_iter().map(|(_, p)| p).collect()
    }
}

/// Where the people of a composer's conversation were heard of last.
struct Places<'a> {
    /// The people of a DM or a group DM (a thread's in one too).
    members: Option<HashSet<&'a UserId>>,
    /// Who wrote in the thread, and when last.
    thread: HashMap<&'a UserId, Ts>,
    /// Who wrote in the conversation, and when last.
    here: HashMap<&'a UserId, Ts>,
    /// Who reacted there or in the thread, or is mentioned, and at which message last.
    named: HashMap<&'a str, Ts>,
    /// Who has a DM with the user, and its newest message.
    dms: HashMap<&'a UserId, Ts>,
}

impl<'a> Places<'a> {
    fn of(app: &'a App, target: &Target) -> Self {
        let loaded = |target: &Target| app.work.timelines.get(target).map_or(&[][..], |tl| tl.items.as_slice());
        let wrote = |target: &Target| {
            let items = loaded(target);
            let mut out: HashMap<&UserId, Ts> = HashMap::new();
            for m in items {
                let at = out.entry(&m.user).or_insert(m.ts);
                *at = m.ts.max(*at);
            }
            out
        };
        let (workspace, conversation) = (target.workspace().clone(), target.conversation().clone());
        let whole = Target::Conversation { workspace, conversation };
        let mut named: HashMap<&str, Ts> = HashMap::new();
        for m in loaded(&whole).iter().chain(if *target == whole { &[] } else { loaded(target) }) {
            for id in named_by(m) {
                let at = named.entry(id).or_insert(m.ts);
                *at = m.ts.max(*at);
            }
        }
        let thread = if matches!(target, Target::Thread { .. }) { wrote(target) } else { HashMap::new() };
        let members = app.model.target(target).and_then(|c| match &c.kind {
            ConversationKind::Dm { user } => Some(HashSet::from([user])),
            ConversationKind::GroupDm { users } => Some(users.iter().collect()),
            ConversationKind::Channel { .. } => None,
        });
        let dms = (app.model.conversations().iter())
            .filter(|c| &c.workspace == target.workspace())
            .filter_map(|c| match &c.kind {
                ConversationKind::Dm { user } => Some((user, c.latest.unwrap_or_default())),
                _ => None,
            })
            .collect();
        Self { members, thread, here: wrote(&whole), named, dms }
    }

    /// The group person `id` is in, and when they were heard of last there; `kept`: where they are
    /// among the people kept from earlier runs, the last heard of first.
    fn of_person(&self, id: &UserId, kept: Option<u64>) -> (u8, Ts) {
        let here = self.here.get(id).copied();
        if let Some(at) = self.thread.get(id) {
            return (0, *at);
        }
        if self.members.as_ref().is_some_and(|m| m.contains(id)) {
            return (0, here.unwrap_or_default());
        }
        let named = self.named.get(id.as_str()).map(|at| (2, *at));
        let dm = || self.dms.get(id).map(|at| (3, *at));
        let kept = || kept.map(|i| (LATER, Ts(u64::MAX - i)));
        here.map(|at| (1, at)).or(named).or_else(dm).or_else(kept).unwrap_or((4, Ts::default()))
    }
}
