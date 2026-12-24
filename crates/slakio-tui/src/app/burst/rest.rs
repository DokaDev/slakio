//! After a key closed a question that is held ([`App::asks_held`]), the keys typed on with it (the rest
//! of a `yes`, an `Enter` out of habit) are not meant for what was behind the question, where each
//! runs as a command. Until [`HELD_KEY`] passed without one, and for [`REST_MAX`] at most
//!
//! * outside text input a key is dropped, but one that only moves ([`Action::moves`]) or quits: those
//!   run at once and do not make it last longer;
//! * in the composer the keys type, as they show there, but an `Enter` sends nothing when typing is
//!   what closed the question ([`App::typed_on`]).
//!
//! Nobody types a word after `Esc` or `Ctrl+C`: nothing rests after them. A hand's click ends the rest
//! ([`App::drops_button`]). The key that closed the question does nothing more while it is held
//! ([`App::key_held`]), however long.

use super::{App, HELD_KEY};
use crate::action::{Action, AppAction};
use crate::app::events::on_qwerty;
use crate::keymap::{KeyChord, KeyState, Resolved};
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use slakio_core::i18n::{Label, Msg};
use std::time::{Duration, Instant};

/// The longest a rest lasts, however many keys come: `yes` and `Enter` typed slowly fit in.
const REST_MAX: Duration = Duration::from_secs(2);

/// A key closed a question.
#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct Rest {
    /// When it did.
    since: Instant,
    /// When the last key that belongs to it came.
    at: Instant,
    /// It was typed on into the composer.
    typed: bool,
}

impl App {
    /// `key` at `now` closed a question that was held.
    pub(in crate::app) fn key_closed_question(&mut self, key: KeyChord, now: Instant) {
        let writing = self.typing_text();
        let typed = self.burst.typed_on && writing;
        let esc = key.code == KeyCode::Esc;
        let cancels = key.code == KeyCode::Char('c') && key.mods == KeyModifiers::CONTROL;
        if esc || !(writing || cancels) {
            self.key_wrote(now);
        }
        // Back in the composer by another key, what is typed is the text.
        let rests = (typed || !writing) && !esc && !cancels;
        self.burst.rest = rests.then_some(Rest { since: now, at: now, typed });
    }

    /// `key` at `now` belongs to the ones typed on with the key that closed a question: dropped.
    pub(in crate::app) fn key_rests(&mut self, key: KeyChord, now: Instant) -> bool {
        let Some(rest) = self.burst.rest else { return false };
        let since = |at: Instant| now.saturating_duration_since(at);
        if since(rest.at) >= HELD_KEY || since(rest.since) >= REST_MAX {
            self.burst.rest = None;
            return false;
        }
        if !rest.typed && (self.typing_text() || self.moves_or_quits(key)) {
            return false;
        }
        self.burst.rest = Some(Rest { at: now, ..rest });
        if !rest.typed {
            // The key that answered, held on, stays held once the rest is over.
            self.key_held(key, now);
        }
        !rest.typed
    }

    /// What `key` alone runs where the keyboard is only moves, or quits (or says how to).
    fn moves_or_quits(&self, key: KeyChord) -> bool {
        let runs = self.keymap.feed(&mut KeyState::default(), self.key_context(), on_qwerty(key));
        match runs {
            Resolved::Action(Action::App(AppAction::Quit | AppAction::Interrupt)) => true,
            Resolved::Action(a) => a.moves(),
            _ => false,
        }
    }

    /// An `Enter` (or a click on Send) at `now` that would send at once belongs to them: nothing is
    /// sent, and that is said. That `Enter` held on sends nothing once the rest is over either.
    pub(in crate::app) fn send_rests(&mut self, now: Instant) -> bool {
        let since = |at: Instant| now.saturating_duration_since(at);
        let rests = self.burst.rest.is_some_and(|r| r.typed && since(r.at) < HELD_KEY && since(r.since) < REST_MAX);
        if rests {
            self.key_wrote(now);
            self.warn(Msg::Label(Label::SendTypedOn), now);
        }
        rests
    }
}
