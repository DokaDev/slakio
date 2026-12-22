//! The keys of the list of people (and those it shares with the list of emoji), and what an `Enter` or `Tab` may pick ([`super`]'s table).

use super::{Gone, List, Offers, SHOWN_FOR};
use crate::app::App;
use crate::app::burst::HELD_KEY;
use crate::keymap::KeyChord;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use slakio_core::i18n::{Label, Msg};
use std::time::{Duration, Instant};

/// Notice `msg` says that an `@` mentions no one, after an `Enter`.
fn says_no_one(msg: &Msg) -> bool {
    use Label::{MentionNoOne, MentionNoOneHeld, MentionNoOneOff, MentionNoOneTap};
    matches!(msg, Msg::Label(MentionNoOne | MentionNoOneHeld | MentionNoOneOff | MentionNoOneTap))
}

impl App {
    /// `key` at `now`, for the composer written in, before it has it: `true` when the list took
    /// it. Only a list that is as it was drawn over this composer takes one: a pane an answer
    /// closed meanwhile, or a text changed, leaves the key to the composer.
    pub(in crate::app) fn mention_key(&mut self, key: KeyChord, now: Instant) -> bool {
        let spaced = self.mentions.spaced.take();
        // A key kept is given up for the next one.
        self.mention_give_up();
        if key.is_enter() {
            return self.mention_enter(now);
        }
        let shown = self.mention_shown();
        let found = shown.is_some_and(|l| !l.found.is_empty());
        let plain = key.mods.is_empty();
        match key.code {
            KeyCode::Char(' ') if plain => {
                let draft = self.work.focused().map(|p| (p.target.clone(), self.work.draft(p).cursor()));
                spaced.is_some() && spaced == draft
            }
            KeyCode::Tab if plain && shown.is_some_and(List::is_emoji) => {
                let typed = !self.enter_is_pasted();
                if typed {
                    self.emoji_tab(now);
                }
                typed
            }
            KeyCode::Tab if plain && shown.is_some() => {
                if self.mention_picks(now) {
                    return true;
                }
                if found && !self.mention_highlights() {
                    self.info(Msg::Label(Label::MentionChoose), now);
                }
                self.mention_miss();
                true
            }
            KeyCode::Up | KeyCode::Down if plain && found => {
                if let Some(list) = self.mentions.list.as_mut() {
                    list.step(key.code == KeyCode::Down);
                }
                self.mention_scroll_to_highlight();
                true
            }
            // Said to be text: nothing it was meant for is missed.
            KeyCode::Esc if found => self.mention_keep_text(),
            KeyCode::Char('c') if key.mods == KeyModifiers::CONTROL && found => self.mention_keep_text(),
            KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End | KeyCode::Up | KeyCode::Down => {
                self.mention_leave(now);
                false
            }
            _ => false,
        }
    }

    /// `Enter` at `now` ([`super`]'s table). `false`: the composer's (it sends, or in pasted text
    /// is a new line).
    fn mention_enter(&mut self, now: Instant) -> bool {
        let pasted = self.enter_is_pasted();
        let Some(list) = self.mention_shown() else {
            return !pasted && self.mention_stops(now);
        };
        if list.is_emoji() {
            return self.emoji_enter(pasted, now);
        }
        if list.found.is_empty() {
            let word = list.word();
            if pasted {
                // The new line leaves the word; an `Enter` right after it was meant for the list.
                self.mention_leave(now);
                return false;
            }
            self.mention_no_one(Some(word), now);
            return true;
        }
        if self.mention_picks(now) {
            self.key_wrote(now);
            return true;
        }
        let on = self.mention_highlights();
        // Told to choose already, and no one chosen: the text is meant as it is.
        if !on && !self.maybe_pasted_key() && self.mention_missed() {
            self.mention_no_one(None, now);
            return true;
        }
        self.mention_miss();
        self.mention_scroll_to_highlight();
        self.info(Msg::Label(if on { Label::MentionHeld } else { Label::MentionChoose }), now);
        self.key_wrote(now);
        true
    }

    /// An `Enter` at `now`, no list showing, that would send: `true` when it is stopped, the
    /// status line saying that no one is mentioned. It was meant for a list that went just
    /// before it, or the draft holds a word that an earlier one was meant to pick someone for.
    pub(super) fn mention_stops(&mut self, now: Instant) -> bool {
        let here = self.work.focused().map(|p| &p.target);
        let just = |g: &Gone| Some(&g.target) == here && now.saturating_duration_since(g.at) < HELD_KEY;
        let word = self.mentions.gone.take_if(|g| just(g)).map(|g| g.word);
        let stops = word.is_some() || self.mention_missed();
        if stops {
            self.mention_no_one(word, now);
        }
        stops
    }

    /// [`App::mention_stops`] for a click on a Send button: only a word missed stops it (a hand
    /// takes longer to the button than a list that went is waited for).
    pub(in crate::app) fn mention_stops_click(&mut self, now: Instant) -> bool {
        let stops = self.mention_missed();
        if stops {
            self.info(Msg::Label(Label::MentionNoOneClick), now);
        }
        stops
    }

    /// The list goes, the text stays as typed: no one is mentioned by it, which is said. A hand
    /// that wrote on without a look at it may still mean `word`, the list's own.
    fn mention_no_one(&mut self, word: Option<String>, now: Instant) {
        self.mention_keep_text();
        if let (Some(word), Some(pane)) = (word, self.work.focused()) {
            let target = pane.target.clone();
            self.work.drafts.miss_said(&target, word);
        }
        self.key_wrote(now);
        let sends = self.messages_allowed();
        self.info(Msg::Label(if sends { Label::MentionNoOne } else { Label::MentionNoOneOff }), now);
    }

    /// An `Enter` at `now`, held on after one the list took, was dropped ([`App::key_held`]): the
    /// status line says what the next one needs and does, and still that no one is mentioned, or
    /// to choose someone. A key held down may read as tapped once: it is always told to let go.
    pub(in crate::app) fn mention_held(&mut self, now: Instant) {
        let (tap, sends) = (self.next_tap_counts(), self.messages_allowed());
        let no_one = self.status.notice(now).is_some_and(|n| says_no_one(&n.msg));
        let label = match self.mention_shown().map(|l| l.on.is_some()) {
            Some(false) => Label::MentionChoose,
            Some(true) if tap => Label::MentionTapPick,
            None if no_one && !sends => Label::MentionNoOneOff,
            None if no_one && tap => Label::MentionNoOneTap,
            None if no_one => Label::MentionNoOneHeld,
            None if tap && sends => Label::MentionTapSend,
            _ => Label::MentionHeld,
        };
        self.info(Msg::Label(label), now);
    }

    /// A message went at `now`: what was said of the `Enter` or the click before it is over.
    pub(in crate::app) fn mention_words_over(&mut self, now: Instant) {
        use Label::{MentionChoose, MentionHeld, MentionNoOneClick, MentionTapPick, MentionTapSend};
        let asks = |m: &Msg| {
            use Msg::Label as Said;
            matches!(m, Said(MentionChoose | MentionHeld | MentionNoOneClick | MentionTapPick | MentionTapSend))
        };
        self.status.forget(now, |m| says_no_one(m) || asks(m));
    }

    /// The list goes for good, and its word is text the user means. `true`.
    fn mention_keep_text(&mut self) -> bool {
        if self.mention_shown().is_some_and(List::is_emoji) {
            self.mention_close();
            return true;
        }
        self.mention_end();
        if let Some(target) = self.work.focused().map(|p| p.target.clone()) {
            self.work.drafts.forget_missed(&target);
        }
        true
    }

    /// The word of the list showing was to be picked for, and was not.
    fn mention_miss(&mut self) {
        if let Some((target, word)) = self.mention_shown().map(|l| (l.target.clone(), l.word())) {
            self.work.drafts.miss(&target, word);
        }
    }

    /// The draft written in holds a word that was missed ([`App::mention_miss`]); told once.
    pub(super) fn mention_missed(&mut self) -> bool {
        let target = self.work.focused().map(|p| p.target.clone());
        target.is_some_and(|t| self.work.drafts.missed(&t))
    }

    /// An `Enter` or `Tab` read at `now` picks the one highlighted: at once when they were on
    /// screen long enough, else it is kept until they are ([`App::mention_tick`]).
    fn mention_picks(&mut self, now: Instant) -> bool {
        if self.maybe_pasted_key() {
            return false;
        }
        if self.mention_shown_for(SHOWN_FOR, now) {
            self.mention_pick_highlighted(now);
            return true;
        }
        let keeps = self.mention_keeps(now);
        if let Some(list) = self.mentions.list.as_mut().filter(|_| keeps) {
            list.kept = true;
        }
        keeps
    }

    /// The one highlighted has been drawn so for `least` at `now`.
    pub(super) fn mention_shown_for(&self, least: Duration, now: Instant) -> bool {
        self.mention_since().is_some_and(|since| now.saturating_duration_since(since) >= least)
    }

    /// Since when the one highlighted has been drawn so, on a row of the list.
    fn mention_since(&self) -> Option<Instant> {
        let (list, on) = (self.mention_shown()?, self.mention_view()?.on?);
        let drawn = list.drawn.borrow();
        drawn.as_ref().filter(|d| d.on == Some(on)).map(|d| d.on_since)
    }

    /// An `Enter` or `Tab` at `now` came too early for the one highlighted, but not for the list:
    /// it had been on screen for [`SHOWN_FOR`] before it, as when a hand types the `@`, then a
    /// syllable that comes with the key. Someone highlighted that no row shows is not kept for,
    /// nor is whom only an earlier run met: the hand has not seen them, and may mean someone
    /// slakio does not know. The key is taken, they stay highlighted, and the next one picks.
    fn mention_keeps(&self, now: Instant) -> bool {
        let (Some(list), Some(view)) = (self.mention_shown(), self.mention_view()) else { return false };
        let drawn = list.drawn.borrow();
        let up = drawn.as_ref().is_some_and(|d| now.saturating_duration_since(d.since) >= SHOWN_FOR);
        up && view.on.is_some_and(|on| !list.people()[on].later)
    }

    /// When whoever a kept key asked for has been drawn long enough; `None` while no key is kept,
    /// or until the frame that draws them (one follows every key).
    pub(in crate::app) fn mention_due(&self) -> Option<Instant> {
        self.mentions.list.as_ref().filter(|l| l.kept)?;
        self.mention_since().map(|since| since + SHOWN_FOR)
    }

    /// The loop woke, or a key was read, at `now`: whoever a kept key asked for is picked, once
    /// drawn long enough. `true` when they were.
    pub(in crate::app) fn mention_tick(&mut self, now: Instant) -> bool {
        let due = self.mention_due().is_some_and(|at| at <= now);
        if due {
            self.mention_pick_highlighted(now);
        }
        due
    }

    /// Something else came before a kept key could pick: it picks no one, and its word is missed.
    pub(in crate::app) fn mention_give_up(&mut self) {
        if self.mentions.list.as_mut().is_some_and(|l| std::mem::take(&mut l.kept)) {
            self.mention_miss();
        }
    }

    fn mention_pick_highlighted(&mut self, now: Instant) {
        if let Some(on) = self.mentions.list.as_ref().and_then(|l| l.on) {
            self.mention_pick(on, now);
        }
    }

    /// Pick `person` (an index into the list's people): their name takes the place of the `@` and
    /// what is typed after it, and the list goes.
    pub(super) fn mention_pick(&mut self, person: usize, now: Instant) {
        let Some(List { offers: Offers::People(people), at, target, .. }) = self.mentions.list.take() else { return };
        self.mentions.gone = None;
        let Some(person) = people.get(person) else { return };
        let words = person.words();
        let Some(draft) = self.work.draft_mut() else { return };
        if draft.mention(at, person.who.clone(), &words) {
            let cursor = draft.cursor();
            self.mentions.spaced = draft.text()[..cursor].ends_with(' ').then_some((target.clone(), cursor));
            self.mentions.picked = Some((target, person.who.clone()));
            self.info(Msg::MentionPicked { name: words.trim_start_matches('@').to_string() }, now);
        } else {
            self.warn(Msg::Label(Label::SendNoRoom), now);
        }
    }

    /// Notice `msg` as the status line shows it: the words about the last pick say what takes them
    /// out from where the cursor is now, only whom once more is written, and nothing once they are
    /// out of the draft (sent, deleted) or another one is written in.
    pub(in crate::app) fn mention_words(&self, msg: Msg) -> Option<Msg> {
        let Msg::MentionPicked { name } = msg else { return Some(msg) };
        let (target, who) = self.mentions.picked.as_ref()?;
        let draft = self.work.draft(self.work.focused().filter(|p| &p.target == target)?);
        let (typed, cursor) = (draft.typed(), draft.cursor());
        let end = typed.mentions().iter().rev().find(|m| &m.who == who)?.range().end;
        Some(match typed.text().get(end..cursor) {
            Some("") => Msg::MentionPickedOnce { name },
            Some(" ") => Msg::MentionPicked { name },
            _ => Msg::MentionPickedOnly { name },
        })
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
