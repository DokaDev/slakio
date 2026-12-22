//! The list of people that `@` opens over a composer. Picking someone from it is the only way a
//! message mentions a person: the text typed after the `@` gives way to their name, as one unit
//! ([`super::composer`]), sent as Slack's mention of their id; typed or pasted, `@name` is text.
//!
//! It opens for a typed `@` where a word may begin, outside code, and never from input that may
//! be pasted. It holds no text of its own: what is written from the `@` to the cursor searches
//! ([`matching`], [`rank`]), and stays in the composer. The keyboard stays there too: the list
//! takes only the keys below, every other one is the composer's, and the list follows the text
//! ([`App::mention_follow`]).
//!
//! | Key | Someone found | No one found |
//! |---|---|---|
//! | `Enter` | picks who is highlighted | closes it, says that no one is mentioned; the next one sends |
//! | `Tab` | picks who is highlighted | nothing |
//! | `Up`, `Down` | highlights another | leaves the word |
//! | `Esc`, `Ctrl+C` | closes it, the text stays | stops typing, as ever |
//!
//! Someone is highlighted by a key or a press, or by itself when what is typed begins a name of
//! theirs (or is its initial consonants): with nothing typed, or only letters inside a name, no
//! one is until a key says so. One highlighted by hand stays so while they are found.
//!
//! **An `Enter` acts only on what was on screen**: it picks the one highlighted once drawn so
//! for [`SHOWN_FOR`] when it was read, never in input that may be pasted. Any other `Enter` the
//! list swallows, and stays. It never sends: one that picks, closes the list or is swallowed is
//! held on ([`App::key_wrote`]), so a held `Enter` does nothing more.
//!
//! It goes for good once someone is picked, it is closed, or the cursor leaves the word. Once a
//! blank follows a name no one has, or after [`QUERY_MAX`] characters, it hides, back when what
//! is typed finds someone again; an `Enter` within [`HELD_KEY`] of that was meant for it: it
//! says that no one is mentioned, and sends nothing. So was none after a lone `@` and a blank.
//! While what is typed is a word that notifies everyone (`@here`), it hides: that `Enter` sends,
//! which asks first.

mod matching;
mod mouse;
mod rank;
mod view;

pub(crate) use rank::Person;
pub(crate) use view::MentionView;

use super::burst::HELD_KEY;
use super::{App, Layer};
use crate::keymap::{Ctx, KeyChord};
use matching::Fit;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::Target;
use slakio_core::outgoing::{in_code, starts_with_broadcast};
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// How long someone must have been drawn highlighted for a key to pick them: longer than the
/// gaps a terminal leaves inside a short paste, or between a syllable committed and its `Enter`.
const SHOWN_FOR: Duration = Duration::from_millis(40);
/// The most characters typed after the `@` that search.
const QUERY_MAX: usize = 40;

/// The list over a composer, if one is up.
#[derive(Default)]
pub(crate) struct Mentions {
    list: Option<List>,
    /// Where and when a list hid by itself as its word was typed on, until an `Enter`.
    gone: Option<(Target, Instant)>,
}

/// An open list.
struct List {
    /// The composer it is over.
    target: Target,
    /// The byte of its draft where the `@` is.
    at: usize,
    /// What is typed after it.
    query: String,
    /// Everyone it may offer, in order, as when it opened.
    people: Vec<Person>,
    /// Those `query` finds (indices into `people`), the better first.
    found: Vec<(usize, Fit)>,
    /// The one highlighted (an index into `people`), and whether by hand.
    on: Option<usize>,
    by_hand: bool,
    /// The first of those found that is shown.
    top: usize,
    hidden: bool,
    press: Option<mouse::Press>,
    drawn: RefCell<Option<view::Drawn>>,
}

impl List {
    /// Search for `query`. Whoever is highlighted by hand stays so while found; else the first
    /// one, if a name of theirs begins so.
    fn search(&mut self, query: String) {
        self.found = rank::find(&self.people, &query);
        self.by_hand &= self.on.is_some_and(|on| self.found.iter().any(|(i, _)| *i == on));
        if !self.by_hand {
            let first = self.found.first().filter(|(_, fit)| !query.is_empty() && *fit != Fit::Inside);
            self.on = first.map(|(i, _)| *i);
            self.top = 0;
        }
        (self.query, self.press) = (query, None);
    }

    /// Highlight `person` (an index into `people`), by hand.
    fn choose(&mut self, person: usize) {
        (self.on, self.by_hand) = (Some(person), true);
    }

    /// Highlight the one below (`down`) or above, the first when no one is.
    fn step(&mut self, down: bool) {
        let at = self.on.and_then(|on| self.found.iter().position(|(i, _)| *i == on));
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
    fn hides(&self) -> bool {
        let none = self.found.is_empty();
        none && (self.query.is_empty() || self.query.contains(char::is_whitespace))
            || self.query.chars().count() > QUERY_MAX
            || starts_with_broadcast(&format!("@{}", self.query))
    }
}

impl App {
    /// An `@` was typed at byte `at` of the active pane's draft: the list opens where a word may
    /// begin (after nothing, a blank, a symbol or someone picked; never in an address), outside
    /// code, with room to draw it, from a key a hand pressed.
    pub(super) fn mention_open(&mut self, at: usize) {
        self.mentions = Mentions::default();
        let Some(pane) = self.work.focused().filter(|_| !self.maybe_pasted_key()) else { return };
        let (target, typed) = (pane.target.clone(), self.work.draft(pane).typed());
        let blanked = typed.blanked();
        // A composer with no room for it did not take it.
        let Some((before, _)) = blanked.split_at_checked(at).filter(|(_, rest)| rest.starts_with('@')) else { return };
        let joined = before.chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_');
        if joined || in_code(before) {
            return;
        }
        let people = self.people_to_mention(&target);
        let mut list = List {
            target,
            at,
            query: String::new(),
            people,
            found: Vec::new(),
            on: None,
            by_hand: false,
            top: 0,
            hidden: false,
            press: None,
            drawn: RefCell::default(),
        };
        list.search(String::new());
        list.hidden = list.hides();
        self.mentions.list = Some(list);
        if self.mention_view().is_none() {
            self.mentions.list = None;
        }
    }

    /// What is typed after the `@` of the list open, while the cursor is in that word of that
    /// composer, written in.
    fn mention_query(&self) -> Option<&str> {
        let list = self.mentions.list.as_ref().filter(|_| self.region_context() == Ctx::ComposerInsert)?;
        let pane = self.work.focused().filter(|p| p.target == list.target)?;
        let draft = self.work.draft(pane);
        let query = draft.text().get(list.at..draft.cursor())?.strip_prefix('@')?;
        (!query.starts_with(char::is_whitespace) && !query.contains('\n')).then_some(query)
    }

    /// The list, while it shows: it is over the composer written in now, and lists what its text
    /// finds.
    fn mention_shown(&self) -> Option<&List> {
        let list = self.mentions.list.as_ref().filter(|l| !l.hidden)?;
        (self.mention_query() == Some(list.query.as_str())).then_some(list)
    }

    /// The list shows.
    pub(crate) fn mentioning(&self) -> bool {
        self.mention_shown().is_some()
    }

    /// The list goes for good.
    pub(super) fn mention_end(&mut self) {
        self.mentions = Mentions::default();
    }

    /// After an event at `now`: the list follows the text, hides, or goes with its place (its
    /// word left, its pane, a popup over it, no room to draw it).
    pub(super) fn mention_follow(&mut self, now: Instant) {
        if self.mentions.list.is_none() {
            return;
        }
        let on_top = self.layers(None).first().is_none_or(|l| *l == Layer::Mention);
        let Some(query) = self.mention_query().filter(|_| on_top).map(str::to_string) else {
            return self.mentions.list = None;
        };
        let Some(list) = self.mentions.list.as_mut() else { return };
        let was = list.hidden;
        if query != list.query {
            list.search(query);
            list.hidden = list.hides();
        }
        let hidden = list.hidden;
        let drawn = hidden || self.mention_view().is_some();
        let Some(list) = self.mentions.list.as_ref() else { return };
        let went = (hidden || !drawn) && !was && !list.query.is_empty();
        if !hidden {
            self.mentions.gone = None;
        }
        if went && !starts_with_broadcast(&format!("@{}", list.query)) {
            self.mentions.gone = Some((list.target.clone(), now));
        }
        if !drawn {
            self.mentions.list = None;
        }
    }

    /// `key` at `now`, for the composer written in, before it has it: `true` when the list took
    /// it. Only a list that is as it was drawn over this composer takes one: a pane an answer
    /// closed meanwhile, or a text changed, leaves the key to the composer.
    pub(super) fn mention_key(&mut self, key: KeyChord, now: Instant) -> bool {
        if key.is_enter() {
            return self.mention_enter(now);
        }
        let shown = self.mention_shown();
        let found = shown.is_some_and(|l| !l.found.is_empty());
        let plain = key.mods.is_empty();
        match key.code {
            KeyCode::Tab if plain && shown.is_some() => {
                if self.mention_ready(now) {
                    self.mention_pick(now);
                } else if found && !self.mention_highlights() {
                    self.info(Msg::Label(Label::MentionChoose), now);
                }
                true
            }
            KeyCode::Up | KeyCode::Down if plain && found => {
                if let Some(list) = self.mentions.list.as_mut() {
                    list.step(key.code == KeyCode::Down);
                }
                self.mention_scroll_to_highlight();
                true
            }
            KeyCode::Esc if found => {
                self.mention_end();
                true
            }
            KeyCode::Char('c') if key.mods == KeyModifiers::CONTROL && found => {
                self.mention_end();
                true
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End | KeyCode::Up | KeyCode::Down => {
                self.mention_end();
                false
            }
            _ => false,
        }
    }

    /// `Enter` at `now`: with someone found it picks the one highlighted, or nothing (swallowed);
    /// with no one, or just after the list hid by itself, it closes the list and says that no one
    /// is mentioned. `false`: the composer's (it sends, or in pasted text is a new line).
    fn mention_enter(&mut self, now: Instant) -> bool {
        let pasted = self.enter_is_pasted();
        let Some(list) = self.mention_shown() else {
            let here = self.work.focused().map(|p| &p.target);
            let gone = self.mentions.gone.as_ref();
            let just = gone.is_some_and(|(t, at)| Some(t) == here && now.saturating_duration_since(*at) < HELD_KEY);
            if pasted || !just {
                return false;
            }
            self.mention_no_one(now);
            return true;
        };
        if list.found.is_empty() {
            if pasted {
                // The new line leaves the word; an `Enter` right after it was meant for the list.
                self.mentions = Mentions { list: None, gone: Some((list.target.clone(), now)) };
                return false;
            }
            self.mention_no_one(now);
            return true;
        }
        if self.mention_ready(now) {
            self.mention_pick(now);
        } else {
            let on = list.on.is_some();
            self.mention_scroll_to_highlight();
            self.info(Msg::Label(if on { Label::MentionHeld } else { Label::MentionChoose }), now);
        }
        self.key_wrote(now);
        true
    }

    /// The list goes, the text stays as typed: no one is mentioned by it.
    fn mention_no_one(&mut self, now: Instant) {
        self.mention_end();
        self.key_wrote(now);
        self.info(Msg::Label(Label::MentionNoOne), now);
    }

    /// A key read at `now` may pick the one highlighted: on screen, drawn so for [`SHOWN_FOR`],
    /// and not from input that may be pasted.
    fn mention_ready(&self, now: Instant) -> bool {
        let (Some(list), Some(on)) = (self.mention_shown(), self.mention_view().and_then(|v| v.on)) else {
            return false;
        };
        let drawn = list.drawn.borrow();
        let since = drawn.as_ref().filter(|d| d.on == Some(on)).map(|d| d.on_since);
        since.is_some_and(|t| now.saturating_duration_since(t) >= SHOWN_FOR) && !self.maybe_pasted_key()
    }

    /// Pick the one highlighted: their name takes the place of the `@` and what is typed after it.
    fn mention_pick(&mut self, now: Instant) {
        let Some(list) = self.mentions.list.take() else { return };
        self.mentions.gone = None;
        let Some(person) = list.on.and_then(|i| list.people.get(i)) else { return };
        let words = person.words();
        let picked = self.work.draft_mut().is_some_and(|c| c.mention(list.at, person.who.clone(), &words));
        if !picked {
            self.warn(Msg::Label(Label::SendNoRoom), now);
        }
    }

    /// Someone is highlighted: `Enter` picks them.
    pub(crate) fn mention_highlights(&self) -> bool {
        self.mention_shown().is_some_and(|l| l.on.is_some())
    }

    /// The keys of the status line's hints while the list shows, with what each does.
    pub(crate) fn mention_hints(&self) -> Option<Vec<(String, Label)>> {
        let list = self.mention_shown()?;
        let hints = match (list.found.is_empty(), list.on.is_some()) {
            (true, _) => [("Enter", Label::HintKeepText), ("Esc", Label::HintStop)],
            (false, true) => [("Enter", Label::HintPick), ("Esc", Label::HintKeepText)],
            (false, false) => [("\u{2191}/\u{2193}", Label::HintChoose), ("Esc", Label::HintKeepText)],
        };
        Some(hints.map(|(keys, label)| (keys.to_string(), label)).to_vec())
    }
}
