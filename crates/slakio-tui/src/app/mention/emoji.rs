//! The emoji that `:` lists over a composer, in the list that `@` opens ([`super`]).
//!
//! It opens for a typed `:` at the start of the text, after a blank, an opening bracket or an
//! emoji, outside code, once what follows it finds an emoji: two characters, or one Hangul
//! syllable that is an emoji's name by itself ([`complete`]). So `10:30`, `https://` and `:)` list nothing. It takes Slack's names,
//! the Korean ones and the workspace's own, the ones the user reacts with most first. It has no
//! box that says nothing is found: it goes, and is back when what is typed finds something again.
//!
//! | Key | One highlighted | None highlighted (the letters are only inside names) |
//! |---|---|---|
//! | `Enter` | picks it, once seen or meant (below) | sends, as with no list |
//! | `Tab` | picks it | highlights the first |
//! | `Up`, `Down` | highlights another | highlights the first |
//! | `Esc`, `Ctrl+C` | closes it, the text stays | the same |
//! | `:` | after a whole name: that emoji, no pick needed | the same |
//!
//! **An `Enter` picks what has been highlighted on screen for a moment ([`SEEN_FOR`]), what a hand highlighted, or
//! what is typed whole**: a name, or an everyday word for it. An input method hands over the last
//! syllable with the `Enter`: another word was not seen as an emoji, and is sent as the text it is.
//!
//! An emoji notifies no one, so it does without the rest of what keeps `@` from the wrong person: no
//! key is kept for a frame to come, and `Tab` picks at once; an `Enter` after
//! the list went, or with none highlighted, is the composer's; nothing is said of a word that
//! picked none; a press outside closes the list and does what it does there. Shared with `@`: input
//! that may be pasted opens none, an `Enter` in pasted text is a new line, and the `Enter` that
//! picked is held ([`App::key_wrote`]), so it never sends as well.
//!
//! A standard emoji goes into the text as its character: every Slack reads it, whatever it calls
//! that emoji. One of the workspace's own goes in as `:name:`, the only form it has.
//!
//! Opening it asks Slack for the workspace's own emoji if that list was never read in this run, as
//! the picker of reactions does; drawing and typing on ask for nothing more. Such a list on top of
//! one of people keeps that one under it ([`super::Mentions::under`]).

use super::list::{List, Offers};
use crate::app::App;
use crate::app::emoji_pick::{Hit, Item, WHOLE, complete};
use crate::emoji;
use crate::emoji_use::MAX;
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::WorkspaceId;
use slakio_core::outgoing::in_code;
use slakio_core::sanitize::sanitize_composer;
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;

/// How long an emoji must have been drawn highlighted for an `Enter` to pick it, unless its name was
/// typed whole: longer than an input method or a rolling hand takes from the last letter to the key,
/// shorter than a fast hand's next key.
const SEEN_FOR: Duration = Duration::from_millis(60);

/// An emoji's `:` may stand right after `before`: at the start, after a blank, an opening bracket
/// or an emoji. Not after other symbols, as `@` may: a colon follows many of them in plain text
/// (`"key":value`, `(1):text`).
fn may_begin(before: &str) -> bool {
    let Some(last) = before.graphemes(true).next_back() else { return true };
    // Looked for in the list: the crate's own lookup table would add 0.14 MiB to the binary.
    last.chars().all(char::is_whitespace)
        || matches!(last, "(" | "[" | "{")
        || emojis::iter().any(|e| e.as_str() == last)
}

/// The character of standard emoji `name`, if the composer takes it whole: it takes no tag
/// characters, and the flags made of them (England) would be a black flag.
fn character(name: &str) -> Option<&'static str> {
    emoji::get(name).filter(|e| sanitize_composer(e).as_str() == *e)
}

impl App {
    /// A `:` was typed at byte `at` of the active pane's draft, at `now`: it completes the whole
    /// name typed before it, or begins one.
    pub(in crate::app) fn emoji_colon(&mut self, at: usize, now: Instant) {
        if self.emoji_completed(at, now) || self.maybe_pasted_key() {
            return;
        }
        let Some(pane) = self.work.focused() else { return };
        let (target, blanked) = (pane.target.clone(), self.work.draft(pane).typed().blanked());
        // A composer with no room for it did not take it.
        let Some((before, _)) = blanked.split_at_checked(at).filter(|(_, rest)| rest.starts_with(':')) else { return };
        if !may_begin(before) || in_code(before) {
            return;
        }
        // A list of people follows the text to this `:` as ever, then waits under this one.
        self.mention_follow(now);
        let mut list = List::new(target, at, Offers::Emoji(Vec::new()));
        list.hidden = true;
        self.mentions.under = self.mentions.list.take();
        self.mentions.list = Some(list);
    }

    /// The `:` typed at byte `at` ends a whole name that the list is for: `true`, and a standard
    /// emoji's character stands in its place. A name of the workspace's own is written already.
    fn emoji_completed(&mut self, at: usize, now: Instant) -> bool {
        let Some(list) = self.mentions.list.as_ref().filter(|l| l.is_emoji() && l.at < at) else { return false };
        let from = list.at;
        let here = self.work.focused().filter(|p| p.target == list.target);
        let typed = here.and_then(|p| self.work.draft(p).text().get(from + 1..at)).filter(|t| *t == list.query);
        let Some(query) = typed.filter(|t| !t.is_empty()) else { return false };
        let ws = list.target.workspace();
        if let Some(tone) = query.strip_prefix("skin-tone-") {
            // Slack writes a tone as a name of its own, right after the emoji.
            let before = here.map_or("", |p| &self.work.draft(p).text()[..from]);
            let last = before.graphemes(true).next_back().unwrap_or_default();
            let Some(toned) = emoji::toned(last, tone) else { return false };
            let from = from - last.len();
            // The end of a person's name takes none, as an emoji without tones: the text stays.
            if here.is_some_and(|p| self.work.draft(p).holds_person(from)) {
                return false;
            }
            return self.emoji_put(from, toned, now);
        }
        // The one Slack knows by that name; else the one another name or a keyword whole is for: the
        // one highlighted by hand among them, or the first.
        let by_slack = emoji::get(query).is_some() || self.images.customs.has(ws, query);
        let name = by_slack.then(|| query.to_string()).or_else(|| {
            let chosen = list.on.filter(|_| list.by_hand).and_then(|on| list.emoji().get(on)).map(|i| &i.name);
            let whole: Vec<Hit> = self.emoji_found(ws, query).into_iter().filter(|h| h.0 <= WHOLE).collect();
            whole.iter().find(|h| Some(&h.1) == chosen).or(whole.first()).map(|h| h.1.clone())
        });
        let Some(text) = name.map(|n| self.emoji_text(ws, &n)) else { return false };
        self.emoji_put(from, &text, now)
    }

    /// The list goes, and `text` takes the place of the draft's from byte `from` to the cursor.
    fn emoji_put(&mut self, from: usize, text: &str, now: Instant) -> bool {
        self.mention_close();
        if self.work.draft_mut().is_some_and(|draft| !draft.complete(from, text, false)) {
            self.warn(Msg::Label(Label::SendNoRoom), now);
        }
        true
    }

    /// What the text gets for emoji `name` of workspace `ws`: a name of its own as such, though a
    /// standard emoji goes by it elsewhere (Slack calls that one something else).
    fn emoji_text(&self, ws: &WorkspaceId, name: &str) -> String {
        let standard = character(name).filter(|_| !self.images.customs.has(ws, name));
        standard.map_or_else(|| format!(":{name}:"), str::to_string)
    }

    /// The emoji `query` finds in workspace `ws`, the better first.
    fn emoji_found(&self, ws: &WorkspaceId, query: &str) -> Vec<Hit> {
        let names = self.images.customs.names(ws).unwrap_or_default();
        let mut found = complete(query, &names, &self.frequent_emoji_held(ws, MAX));
        found.retain(|h| emoji::get(&h.1).is_none() || character(&h.1).is_some() || names.contains(&h.1.as_str()));
        found
    }

    /// `list`, of emoji, searches for `query`.
    pub(super) fn emoji_search(&mut self, list: &mut List, query: String) {
        let ws = list.target.workspace().clone();
        let found = self.emoji_found(&ws, &query);
        // It reads as a name: not the number of a time, nor a letter.
        if query.contains(char::is_alphabetic) && (query.chars().count() > 1 || !query.is_ascii()) {
            self.emoji_use.want(&ws);
            if !self.images.customs.came(&ws) {
                self.images.customs.want(&ws);
            }
        }
        list.offer(query, found);
        list.hidden = list.hides();
        list.wide = list.wide.max(self.mention_rows_width(list));
    }

    /// A workspace's own emoji came at `now`, asked for when the list opened: one that found
    /// nothing has no row that could move, so it looks among them at once. Else they join at the
    /// next letter.
    pub(in crate::app) fn emoji_came(&mut self, now: Instant) {
        let Some(mut list) = self.mentions.list.take_if(|l| l.is_emoji() && l.found.is_empty()) else { return };
        let query = list.query.clone();
        self.emoji_search(&mut list, query);
        self.mentions.list = Some(list);
        self.mention_follow(now);
    }

    /// `Enter` at `now` over the list of emoji (`pasted`: in pasted text).
    pub(super) fn emoji_enter(&mut self, pasted: bool, now: Instant) -> bool {
        if pasted {
            return false;
        }
        let sure = self.mention_shown().is_some_and(|l| l.sure || l.by_hand);
        if !self.mention_highlights() || !(sure || self.mention_shown_for(SEEN_FOR, now)) {
            return self.mention_stops(now);
        }
        self.emoji_pick_highlighted(now);
        self.key_wrote(now);
        true
    }

    /// `Tab` at `now` over the list of emoji (never from pasted text): picks the one highlighted,
    /// else highlights the first.
    pub(super) fn emoji_tab(&mut self, now: Instant) {
        if self.mention_highlights() {
            self.emoji_pick_highlighted(now);
        } else if let Some(list) = self.mentions.list.as_mut() {
            list.step(true);
        }
    }

    /// The one highlighted is picked, or, scrolled off the list, shown again first.
    fn emoji_pick_highlighted(&mut self, now: Instant) {
        match self.mention_view().and_then(|v| v.on) {
            Some(on) => self.emoji_pick_offered(on, now),
            None => self.mention_scroll_to_highlight(),
        }
    }

    /// Pick emoji `i` of the list: it takes the place of the `:` and what is typed after it, and
    /// the list goes.
    pub(super) fn emoji_pick_offered(&mut self, i: usize, now: Instant) {
        let picked = self.mentions.list.as_ref().and_then(|l| {
            let text = self.emoji_text(l.target.workspace(), &l.emoji().get(i)?.name);
            Some((l.target.clone(), l.at, text))
        });
        self.mention_close();
        let (Some((target, at, text)), Some(draft)) = (picked, self.work.draft_mut()) else { return };
        if draft.complete(at, &text, true) {
            let cursor = draft.cursor();
            self.mentions.spaced = draft.text()[..cursor].ends_with(' ').then_some((target, cursor));
        } else {
            self.warn(Msg::Label(Label::SendNoRoom), now);
        }
    }

    /// The emoji the list offers, by the indices of its view; `None` while no such list shows.
    pub(crate) fn emoji_offered(&self) -> Option<(&WorkspaceId, &[Item])> {
        self.mention_shown().filter(|l| l.is_emoji()).map(|l| (l.target.workspace(), l.emoji()))
    }
}
