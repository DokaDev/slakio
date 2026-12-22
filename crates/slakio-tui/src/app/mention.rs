//! The list of people that `@` opens over a composer. Picking someone from it is the only way a
//! message mentions a person: the text typed after the `@` gives way to their name, as one unit
//! ([`super::composer`]), sent as Slack's mention of their id; typed or pasted, `@name` is text.
//!
//! It lists the people of this run, and after them those kept from earlier ones ([`rank`]). Slack is asked at
//! most once per conversation who the people named there by id only are ([`names`]).
//!
//! It opens for a typed `@` where a word may begin, outside code, and never from input that may
//! be pasted. It holds no text of its own: what is written from the `@` to the cursor searches
//! ([`matching`], [`rank`]), and stays in the composer. The keyboard stays there too: the list
//! takes only the keys below, every other one is the composer's, and the list follows the text
//! ([`App::mention_follow`]).
//!
//! | Key | Someone highlighted | No one highlighted | No one found |
//! |---|---|---|---|
//! | `Enter` | picks them | says to choose; the next one closes it, as with no one found | closes it, says that no one is mentioned; the next one sends |
//! | `Tab` | picks them | says to choose | nothing |
//! | `Up`, `Down` | highlights another | highlights the first | leaves the word |
//! | `Esc`, `Ctrl+C` | closes it, the text stays | the same | stops typing, as ever |
//!
//! Someone is highlighted by a key or a press, or by itself when what is typed begins a name of
//! theirs (or is its initial consonants): with nothing typed, or only letters inside a name, no
//! one is until a key says so. One highlighted by hand stays so while they are found.
//!
//! **An `Enter` or `Tab` picks only what was on screen**: the one highlighted once drawn so for
//! [`SHOWN_FOR`]. An input method hands over a word's last syllable together with the key that
//! ends it, so the key may come before the list shows what that syllable found: it is kept
//! ([`App::mention_keeps`]), and picks once they have been drawn that long, unless another key, the
//! mouse (but a move), a new size or the terminal losing the focus comes first. Not whom only an
//! earlier run met and nothing here names: such a key is taken, the list stays with them
//! highlighted, and the next one picks. Input that may be pasted picks no one, then or later.
//!
//! **An `Enter` the list takes never sends**: one that picks, closes the list or is swallowed is
//! held on ([`App::key_wrote`]), so a held `Enter` does nothing more. A word it was meant for and
//! picked no one ([`super::drafts::DraftStore::miss`]) is not forgotten, however long is typed
//! on: while the draft has it still, the next `Enter` (or click on Send) that would send says
//! once that no one is mentioned, and only the one after that sends. So it does for a word the
//! list said that of already, once the draft is written on.
//!
//! A pick says for a moment whom it mentions and how to take them out ([`App::mention_words`]):
//! after one syllable the one on top may be someone else than meant.
//!
//! The list goes for good once someone is picked, it is closed, or the cursor leaves the word.
//! Once a blank follows a name no one has, or after [`QUERY_MAX`] characters, it hides and
//! searches no more, back when what is typed finds someone again. An `Enter` within [`HELD_KEY`]
//! of it hiding, or of an arrow or a press outside closing it, was meant for it: it says that no
//! one is mentioned, and sends nothing. So was none after a lone `@` and a blank, or after `Esc`.
//! While what is typed is a word that notifies everyone (`@here`), it hides: that `Enter` sends,
//! which asks first.
//!
//! A `:` opens such a list too, of emoji, with fewer rules of its own ([`emoji`]).

mod emoji;
mod keys;
mod list;
mod matching;
mod mouse;
mod names;
mod rank;
mod view;

pub(crate) use rank::Person;
pub(crate) use view::{GAP, MentionView};

use super::{App, Layer};
use crate::keymap::Ctx;
use list::{List, Offers};
use slakio_core::images::emoji::shortcode;
use slakio_core::model::{Target, WorkspaceId};
use slakio_core::outgoing::{Mentionable, in_code, starts_with_broadcast, word_may_begin};
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// How long someone must have been drawn highlighted for a key to pick them: longer than the
/// gaps a terminal leaves inside a short paste.
const SHOWN_FOR: Duration = Duration::from_millis(40);
/// The most characters typed after the `@` that search.
const QUERY_MAX: usize = 40;

/// The list over a composer, if one is up.
#[derive(Default)]
pub(crate) struct Mentions {
    list: Option<List>,
    /// The list of people that one of emoji stands on: a `:` typed further on in the text its `@`
    /// began. It is back once that one is gone.
    under: Option<List>,
    /// The list that went last without a pick as its word was typed, until an `Enter`.
    gone: Option<Gone>,
    /// Whom the last pick put in which draft, for the words about it ([`App::mention_words`]).
    picked: Option<(Target, Mentionable)>,
    /// The draft someone was just picked in and the cursor after the blank put after them: a blank
    /// typed there next is that one.
    spaced: Option<(Target, usize)>,
    /// The conversations whose people Slack was asked for in this run ([`names`]).
    asked: names::Asked,
    /// How many times people were searched.
    searches: u64,
}

impl Mentions {
    /// Workspace `ws` is signed in to as someone else: what was asked for it is not theirs.
    pub(super) fn forget_workspace(&mut self, ws: &WorkspaceId) {
        self.asked.retain(|(w, _), _| w != ws);
    }
}

/// A list that went: over which composer, when, and the word it was for.
struct Gone {
    target: Target,
    at: Instant,
    word: String,
}

impl App {
    /// An `@` was typed at byte `at` of the active pane's draft: the list opens where a word may
    /// begin (after nothing, a blank, a symbol or someone picked; never in an address), outside
    /// code, with room to draw it, from a key a hand pressed.
    pub(super) fn mention_open(&mut self, at: usize) {
        self.mention_end();
        let Some(pane) = self.work.focused().filter(|_| !self.maybe_pasted_key()) else { return };
        let (target, typed) = (pane.target.clone(), self.work.draft(pane).typed());
        let blanked = typed.blanked();
        // A composer with no room for it did not take it.
        let Some((before, _)) = blanked.split_at_checked(at).filter(|(_, rest)| rest.starts_with('@')) else { return };
        if !word_may_begin(before) || in_code(before) {
            return;
        }
        let people = self.people_to_mention(&target);
        let mut list = List::new(target, at, Offers::People(people));
        list.search(String::new());
        list.hidden = list.hides();
        list.wide = self.mention_rows_width(&list);
        let target = list.target.clone();
        self.mentions.list = Some(list);
        if self.mention_view().is_none() {
            self.mentions.list = None;
        }
        // With nobody to list yet too: whom the messages name is listed at the next `@`.
        self.mention_ask_names(&target);
    }

    /// People became known. The list open is as when it opened, but one that says no one is found
    /// has no row that could move: it shows whom it finds now, or as soon as what is typed leaves
    /// it none ([`App::mention_follow`]). A key says who of them is meant, an `Enter` on its way
    /// was for no one: none is highlighted until then.
    pub(super) fn mention_fill(&mut self) {
        let empty = self.mention_shown().is_some_and(|l| !l.is_emoji() && l.found.is_empty());
        if let Some(list) = self.mentions.under.as_mut() {
            list.came = true;
        }
        let Some(mut list) = self.mentions.list.take() else { return };
        list.came = true;
        if empty {
            self.mention_refill(&mut list);
            list.on = None;
            list.wide = list.wide.max(self.mention_rows_width(&list));
        }
        self.mentions.list = Some(list);
    }

    /// `list`, which finds no one, offers everyone known now. It is as good as another list: a key
    /// picks from it only once it has been on screen itself.
    fn mention_refill(&mut self, list: &mut List) {
        list.offers = Offers::People(self.people_to_mention(&list.target));
        self.mentions.searches += u64::from(list.search(list.query.clone()));
        (list.came, list.drawn) = (false, RefCell::default());
    }

    /// What is typed after the `@` or `:` of the list open, while the cursor is in that word of
    /// that composer, written in.
    fn mention_query(&self) -> Option<&str> {
        let list = self.mentions.list.as_ref().filter(|_| self.region_context() == Ctx::ComposerInsert)?;
        let pane = self.work.focused().filter(|p| p.target == list.target)?;
        let draft = self.work.draft(pane);
        let query = draft.text().get(list.at..draft.cursor())?.strip_prefix(list.mark())?;
        let inside = match list.is_emoji() {
            true => query.is_empty() || shortcode(query),
            false => !query.starts_with(char::is_whitespace) && !query.contains('\n'),
        };
        inside.then_some(query)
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

    /// The list goes for good, and an `Enter` after it is the composer's.
    pub(super) fn mention_end(&mut self) {
        (self.mentions.list, self.mentions.under, self.mentions.gone) = (None, None, None);
    }

    /// The list goes, and the one under it is back.
    fn mention_close(&mut self) {
        self.mentions.list = self.mentions.under.take();
    }

    /// The list goes for good at `now`, by a key or a press that is not about it. One that showed
    /// may have been meant for the `Enter` that comes next; when one hid before is remembered.
    fn mention_leave(&mut self, now: Instant) {
        self.mentions.under = None;
        if let Some(list) = self.mentions.list.take().filter(|l| !l.is_emoji() && !l.hidden && !l.query.is_empty()) {
            self.mentions.gone = Some(list.gone(now));
        }
    }

    /// After an event at `now`: the list follows the text, hides, or goes with its place (its
    /// word left, its pane, a popup over it, no room to draw it).
    pub(super) fn mention_follow(&mut self, now: Instant) {
        if self.mentions.list.is_none() {
            return;
        }
        let on_top = self.layers(None).first().is_none_or(|l| *l == Layer::Mention);
        let Some(query) = self.mention_query().filter(|_| on_top).map(str::to_string) else {
            self.mention_close();
            return self.mention_follow(now);
        };
        let Some(mut list) = self.mentions.list.take() else { return };
        let was = list.hidden;
        if query != list.query && list.is_emoji() {
            self.emoji_search(&mut list, query);
            list.hidden = list.hides();
            list.wide = list.wide.max(self.mention_rows_width(&list));
        } else if query != list.query {
            self.mentions.searches += u64::from(list.search(query));
            if list.came && !was && list.found.is_empty() {
                self.mention_refill(&mut list);
            }
            list.hidden = list.hides();
            list.wide = list.wide.max(self.mention_rows_width(&list));
        }
        let hidden = list.hidden;
        self.mentions.list = Some(list);
        let drawn = hidden || self.mention_view().is_some();
        let Some(list) = self.mentions.list.as_ref() else { return };
        if list.is_emoji() {
            if !drawn {
                self.mention_close();
            }
            return;
        }
        let went = (hidden || !drawn) && !was && !list.query.is_empty();
        if !hidden {
            self.mentions.gone = None;
        }
        if went && !starts_with_broadcast(&list.word()) {
            self.mentions.gone = Some(list.gone(now));
        }
        if !drawn {
            self.mentions.list = None;
        }
    }

    /// Test driver: how many times people were searched for what is typed after an `@`.
    #[doc(hidden)]
    pub fn mention_searches(&self) -> u64 {
        self.mentions.searches
    }
}
