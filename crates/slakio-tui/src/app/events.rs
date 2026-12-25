//! Terminal events into the app: keys (a Hangul jamo outside text read as the QWERTY key at its
//! place), pastes, the mouse, the size and the focus; then what each event may have changed.
//! Events come in bursts ([`super::burst`]), each handled here one by one.

use super::dialog::{Question, typed};
use super::query::Overlay;
use super::{App, Guide, WHICH_KEY_DELAY};
use crate::action::{Action, AppAction, DialogAction};
use crate::input::hangul;
use crate::keymap::{Ctx, KeyChord, Resolved};
use ratatui::crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use slakio_core::i18n::Msg;
use std::time::Instant;

/// `key`, or the QWERTY key at its place when it types a jamo (one of a Korean input source): a
/// syllable stands for several keys, and stays as it is.
pub(super) fn on_qwerty(key: KeyChord) -> KeyChord {
    match key.code {
        KeyCode::Char(c) if key.mods.is_empty() => match hangul::keys(c).as_deref() {
            Some([one]) => KeyChord::char(*one),
            _ => key,
        },
        _ => key,
    }
}

impl App {
    /// Handle a terminal event at `now`: a burst of one ([`App::handle_events`]). `true` when the
    /// screen may have changed.
    pub fn handle_event(&mut self, ev: Event, now: Instant) -> bool {
        self.handle_events(vec![ev], now)
    }

    /// One event of a burst, then what it may have changed.
    pub(super) fn handle_one(&mut self, ev: Event, now: Instant) -> bool {
        let input = matches!(ev, Event::Key(_) | Event::Paste(_) | Event::Mouse(_));
        let mouse = matches!(ev, Event::Mouse(_));
        // As a key and the mouse do, these come before a key kept for whom to mention.
        if matches!(ev, Event::Paste(_) | Event::Resize(..) | Event::FocusLost) {
            self.mention_give_up();
        }
        // Pasted text is never looked at for whom to mention.
        if matches!(ev, Event::Paste(_)) {
            self.mention_end();
        }
        let notices = self.status.changes();
        let key = match &ev {
            Event::Key(k) if k.kind == KeyEventKind::Press => Some(KeyChord::from_event(k)),
            _ => None,
        };
        let asked = self.dialog.filter(|_| key.is_some());
        let changed = !key.is_some_and(|key| self.key_rests(key, now)) && self.handle_seen(ev, now);
        if let (Some(key), Some(d)) = (key, asked) {
            // The next question has a hold of its own, or rests as what was behind does.
            let next = self.dialog.is_some_and(|n| n.question == d.question || n.guard.is_some());
            if !next {
                self.key_closed_question(key, d.guard.is_some(), now);
                self.type_left_of_syllable(now);
            }
        }
        self.offer_waiting(now);
        self.mention_follow(now);
        if input {
            self.input_seen(mouse, now);
        }
        self.forget_unseen_reactions();
        self.watch_activity(now, true);
        self.forget_zoomed(now);
        self.landed(now);
        self.forget_asked(false);
        // What an event that did nothing says is drawn too (a click refused, a key dropped).
        changed || self.status.changes() != notices
    }

    /// Whatever showed every pane again (or another tab), "Zoomed" is no longer true.
    pub(in crate::app) fn forget_zoomed(&mut self, now: Instant) {
        if !self.work.zoomed() {
            self.status.forget(now, |m| matches!(m, Msg::StatusZoomed { .. }));
        }
    }

    /// [`App::handle`], but for what is typed or pasted while nothing is drawn ([`App::undrawn`]).
    fn handle_seen(&mut self, ev: Event, now: Instant) -> bool {
        match &ev {
            Event::Paste(_) if self.undrawn() => return false,
            Event::Key(k) if k.kind == KeyEventKind::Press && self.undrawn() => {
                let key = KeyChord::from_event(k);
                if !self.answers_unseen(key) {
                    return self.unseen_key(key, now);
                }
            }
            _ => {}
        }
        self.handle(ev, now)
    }

    fn handle(&mut self, ev: Event, now: Instant) -> bool {
        match ev {
            // The terminal says a key was let go: on Windows, or with a kitty flag this app never
            // asks for. Only a press does something.
            Event::Key(k) if k.kind == KeyEventKind::Release => {
                self.key_released(KeyChord::from_event(&k));
                false
            }
            Event::Key(k) if k.kind == KeyEventKind::Press => {
                let key = KeyChord::from_event(&k);
                // Whoever the key before asked for is picked first, if they were shown long enough.
                self.mention_tick(now);
                if self.key_held(key, now) {
                    // A question that is held is held on, and says an `Enter` was dropped.
                    let asks = self.asks_held();
                    if asks {
                        self.hold_question(key.is_enter(), now);
                    }
                    // Held in the composer it was the list of people that took it: said there.
                    let writing = key.is_enter() && self.key_context() == Ctx::ComposerInsert;
                    if writing {
                        self.mention_held(now);
                    }
                    return asks || writing;
                }
                self.tips.hush();
                // A question whose yes sends reads the key itself: no binding, no jamo mapping.
                // A key that types a character closes it, nothing sent, and types it in the
                // composer the message was written in, as it would there.
                if self.asks_to_send() {
                    let Some(c) = typed(key) else {
                        self.send_question_key(key, now);
                        return true;
                    };
                    if let Some(target) = self.typed_on(now) {
                        self.work.drafts.entry(&target).append(c.encode_utf8(&mut [0; 4]));
                        return true;
                    }
                }
                // So does the one before a deletion; nothing typed over it goes anywhere.
                if self.asks_held() {
                    self.delete_question_key(key, now);
                    return true;
                }
                // Outside text input, Hangul typed with a Korean input source means the QWERTY
                // keys at the same places (`j` arrives as the jamo on that key); a syllable is
                // several keys, each resolved where the previous one left off.
                let mapped = match key.code {
                    KeyCode::Char(c) if key.mods.is_empty() && !self.typing_text() => hangul::keys(c),
                    _ => None,
                };
                match mapped {
                    Some(keys) => self.type_syllable(keys, now),
                    None => self.feed(key, now),
                }
                true
            }
            // Pasted text over a question whose yes sends closes it, nothing sent, and goes into
            // the composer the message was written in, as typing does.
            Event::Paste(text) if self.asks_to_send() => {
                match self.typed_on(now) {
                    Some(target) => self.work.drafts.entry(&target).append(&text),
                    None => self.paste(text),
                }
                true
            }
            Event::Paste(_) if self.asks_held() => {
                self.hold_question(false, now);
                true
            }
            Event::Paste(text) if self.key_context() == Ctx::Search => {
                self.search_insert(&text, now);
                true
            }
            Event::Paste(text) => {
                self.paste(text);
                true
            }
            Event::Resize(w, h) => {
                self.resized(w, h, now);
                true
            }
            Event::Mouse(m) => self.mouse(m, now),
            Event::FocusLost => self.focus_changed(false, now),
            Event::FocusGained => self.focus_changed(true, now),
            _ => false,
        }
    }

    /// The `keys` of one jamo or syllable, one by one. The one that closes a question is its answer: the others
    /// were typed on with it, and are kept for [`App::type_left_of_syllable`].
    fn type_syllable(&mut self, keys: Vec<char>, now: Instant) {
        let asked = self.question();
        let mut keys = keys.into_iter();
        while let Some(k) = keys.next() {
            self.feed(KeyChord::char(k), now);
            self.burst.same_key = true;
            if asked.is_some() && self.question() != asked {
                self.burst.left_of_syllable = keys.collect();
                break;
            }
        }
        self.burst.same_key = false;
    }

    /// What is left of a syllable that answered a question, as if typed right after its answer: into the
    /// composer as the jamo typed, else held back ([`App::key_rests`]).
    fn type_left_of_syllable(&mut self, now: Instant) {
        for k in std::mem::take(&mut self.burst.left_of_syllable) {
            if self.undrawn() || self.key_rests(KeyChord::char(k), now) {
                continue;
            }
            let typed = hangul::jamo(k).filter(|_| self.typing_text());
            self.burst.same_key = true;
            self.feed(KeyChord::char(typed.unwrap_or(k)), now);
            self.burst.same_key = false;
        }
    }

    /// `key` while nothing is drawn ([`App::undrawn`]) goes where it always does: it answers whether to quit
    /// (which is drawn), goes back from another question, closes a popup (`Esc`), or is for the settings
    /// screen, which takes only what closes it then.
    fn answers_unseen(&self, key: KeyChord) -> bool {
        let esc = key.code == KeyCode::Esc;
        let cancels = (key.code, key.mods) == (KeyCode::Char('c'), KeyModifiers::CONTROL);
        match self.overlay() {
            Some(Overlay::Dialog(Question::Quit | Question::QuitConfirm) | Overlay::Settings) => true,
            Some(Overlay::Dialog(_)) => esc || cancels,
            _ => esc && !self.layers(None).is_empty(),
        }
    }

    /// Any other `key` then does nothing, but the one that quits, whatever is up: a question that
    /// is held goes with a no.
    fn unseen_key(&mut self, key: KeyChord, now: Instant) -> bool {
        if !self.quits(key) {
            return false;
        }
        if self.asks_held() {
            self.answer(DialogAction::No, now);
        }
        self.dispatch(Action::App(AppAction::Quit), now);
        true
    }

    /// Resolve one key in the current context.
    fn feed(&mut self, key: KeyChord, now: Instant) {
        if self.picker.is_some() {
            return self.pick_key(key, now);
        }
        if self.file_picker.is_some() {
            return self.file_key(key, now);
        }
        if self.menu.is_some() {
            return self.menu_key(key, now);
        }
        if self.menu_tail {
            return self.menu_tail_key(key);
        }
        if self.reactions_on_top() {
            return self.detail_key(key);
        }
        let ctx = self.key_context();
        if ctx == Ctx::ComposerInsert && self.mention_key(key, now) {
            return;
        }
        // While a sequence waits, `Backspace` takes its last key back (the popup goes up a
        // level); a `?` that ends no sequence shows every key (below).
        if !self.keys.pending().is_empty()
            && !ctx.is_text_input()
            && key.code == KeyCode::Backspace
            && key.mods.is_empty()
        {
            self.keys.back();
            if self.keys.pending().is_empty() {
                self.guide = Guide::default();
            }
            return;
        }
        let pending = self.keys.pending().len();
        // A key that begins a sequence: whether it came after another key of its jamo or
        // syllable, which the action the sequence runs is told ([`App::echo_guard`]).
        if pending == 0 || self.keys.ctx() != Some(ctx) {
            self.burst.begun_inside = self.burst.same_key;
        }
        match self.keymap.feed(&mut self.keys, ctx, key) {
            Resolved::Action(a) => {
                self.guide = Guide::default();
                self.burst.run_inside = self.burst.begun_inside;
                self.dispatch(a, now);
                self.burst.run_inside = false;
            }
            Resolved::Pending => {
                if pending == 0 {
                    self.guide = Guide { at: Some(now + WHICH_KEY_DELAY), shown: false };
                    self.want_quick_reactions();
                }
            }
            Resolved::Unbound(seq) => {
                self.guide = Guide::default();
                match seq[..] {
                    [key] if ctx == Ctx::Search => self.search_key(key.code, key.mods, now),
                    [key] => self.type_key(ctx, key, now),
                    [.., last] if last == KeyChord::char('?') => self.open_help(ctx),
                    _ => {}
                }
            }
        }
    }
}
