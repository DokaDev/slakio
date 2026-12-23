//! The list open over a composer ([`super`]): the word it searches for, what it offers and what of
//! that is found, highlighted and shown.

use super::matching::Fit;
use super::{Gone, Person, QUERY_MAX, mouse, rank, view};
use crate::app::emoji_pick::{EXACT, Hit, INSIDE, Item};
use crate::text::folded;
use slakio_core::model::Target;
use slakio_core::outgoing::starts_with_broadcast;
use std::cell::RefCell;
use std::time::Instant;

/// What a list offers.
pub(super) enum Offers {
    /// Everyone it may offer, in order, as when it opened.
    People(Vec<Person>),
    /// The emoji found last ([`super::emoji`]).
    Emoji(Vec<Item>),
}

/// An open list.
pub(super) struct List {
    /// The composer it is over.
    pub(super) target: Target,
    /// The byte of its draft where the `@` (or the `:`) is.
    pub(super) at: usize,
    /// What is typed after it.
    pub(super) query: String,
    pub(super) offers: Offers,
    /// Those `query` finds (indices into what it offers), the better first.
    pub(super) found: Vec<(usize, Fit)>,
    /// The one highlighted (an index into what it offers), and whether by hand.
    pub(super) on: Option<usize>,
    pub(super) by_hand: bool,
    /// An `Enter` or `Tab` asked for the one highlighted before they had been drawn long enough:
    /// they are picked once they have (`App::mention_tick`).
    pub(super) kept: bool,
    /// The first of those found that is shown.
    pub(super) top: usize,
    /// The most cells a row of those found so far takes: the box only grows.
    pub(super) wide: usize,
    pub(super) hidden: bool,
    /// Of emoji: what is typed is a whole name of the first one, or an everyday word for it.
    pub(super) sure: bool,
    /// People became known since it opened whom it does not offer.
    pub(super) came: bool,
    pub(super) press: Option<mouse::Press>,
    pub(super) drawn: RefCell<Option<view::Drawn>>,
}

impl List {
    /// The list over `target`'s composer for the character at byte `at`: it has searched nothing.
    pub(super) fn new(target: Target, at: usize, offers: Offers) -> Self {
        Self {
            target,
            at,
            query: String::new(),
            offers,
            found: Vec::new(),
            on: None,
            by_hand: false,
            kept: false,
            top: 0,
            wide: 0,
            hidden: false,
            sure: false,
            came: false,
            press: None,
            drawn: RefCell::default(),
        }
    }

    /// The people it may offer.
    pub(super) fn people(&self) -> &[Person] {
        if let Offers::People(people) = &self.offers { people } else { &[] }
    }

    /// The emoji it offers.
    pub(super) fn emoji(&self) -> &[Item] {
        if let Offers::Emoji(emoji) = &self.offers { emoji } else { &[] }
    }

    pub(super) fn is_emoji(&self) -> bool {
        matches!(self.offers, Offers::Emoji(_))
    }

    /// The character that opened it.
    pub(super) fn mark(&self) -> char {
        if self.is_emoji() { ':' } else { '@' }
    }

    /// `query` found the emoji `found`: they are what it offers now. The one highlighted by hand
    /// stays so while found; else the first one, if a name or a word of one begins so.
    pub(super) fn offer(&mut self, query: String, found: Vec<Hit>) {
        let was = self.on.and_then(|on| self.emoji().get(on)).map(|i| i.name.clone());
        let chosen = was.clone().filter(|_| self.by_hand);
        let fits = |h: &Hit| if h.0 == INSIDE { Fit::Inside } else { Fit::Start };
        self.found = found.iter().map(fits).enumerate().collect();
        let on = chosen.and_then(|name| found.iter().position(|h| h.1 == name));
        self.by_hand = on.is_some();
        if on.is_none() {
            self.top = 0;
        }
        self.on = on.or_else(|| self.found.first().filter(|(_, fit)| *fit != Fit::Inside).map(|(i, _)| *i));
        self.sure = found.first().is_some_and(|h| h.0 <= EXACT);
        let same = self.on.is_some_and(|on| was.as_ref() == Some(&found[on].1));
        let items =
            found.into_iter().map(|(_, name, korean)| Item { name, count: 0, mine: false, korean, typed: false });
        self.offers = Offers::Emoji(items.collect());
        // Another emoji may stand on the same row now: a click waits for the rows to have been drawn,
        // and only the one highlighted still has been on screen as long as it was.
        let kept = self.drawn.take().filter(|_| same).map(|mut d| {
            (d.on, d.view.shown) = (self.on, Vec::new());
            d
        });
        (self.query, self.press, self.drawn) = (query, None, RefCell::new(kept));
    }

    /// Where offer `i` is among those found.
    pub(super) fn position(&self, i: usize) -> Option<usize> {
        self.found.iter().position(|(k, _)| *k == i)
    }

    /// Search for `query`; `true` when people were looked through. Whoever is highlighted by hand
    /// stays so while found; else the first one, if a name of theirs begins so.
    pub(super) fn search(&mut self, query: String) -> bool {
        // Typed on after a blank and no one found, it finds no one either (compared as names are:
        // a mark typed apart changes the letter before it); nor does one too long.
        let longer = |query: &str| folded(query).starts_with(&folded(&self.query));
        let none = || self.found.is_empty() && self.query.contains(char::is_whitespace) && longer(&query);
        let looks = query.chars().count() <= QUERY_MAX && !none();
        self.found = if looks { rank::find(self.people(), &query) } else { Vec::new() };
        self.by_hand &= self.on.is_some_and(|on| self.found.iter().any(|(i, _)| *i == on));
        if !self.by_hand {
            let first = self.found.first().filter(|(_, fit)| !query.is_empty() && *fit != Fit::Inside);
            self.on = first.map(|(i, _)| *i);
            self.top = 0;
        }
        (self.query, self.press, self.kept) = (query, None, false);
        looks
    }

    /// Highlight `person` (an index into what it offers), by hand.
    pub(super) fn choose(&mut self, person: usize) {
        (self.on, self.by_hand, self.press, self.kept) = (Some(person), true, None, false);
    }

    /// Highlight the one below (`down`) or above, the first when no one is.
    pub(super) fn step(&mut self, down: bool) {
        let at = self.on.and_then(|on| self.position(on));
        let to = match at {
            None => 0,
            Some(at) if down => (at + 1).min(self.found.len().saturating_sub(1)),
            Some(at) => at.saturating_sub(1),
        };
        if let Some(&(person, _)) = self.found.get(to) {
            self.choose(person);
        }
    }

    /// It has nothing to show: with `query` as it is, no list helps.
    pub(super) fn hides(&self) -> bool {
        let none = self.found.is_empty();
        if self.is_emoji() {
            return none;
        }
        none && (self.query.is_empty() || self.query.contains(char::is_whitespace))
            || self.query.chars().count() > QUERY_MAX
            || starts_with_broadcast(&self.word())
    }

    /// The `@` and what is typed after it.
    pub(super) fn word(&self) -> String {
        format!("@{}", self.query)
    }

    /// It went at `now`.
    pub(super) fn gone(&self, now: Instant) -> Gone {
        Gone { target: self.target.clone(), at: now, word: self.word() }
    }
}
