//! After a key closed a question that is held ([`App::asks_held`]), the keys typed on with it (the rest
//! of a `yes`, an `Enter` out of habit) are not meant for what was behind the question, where each
//! runs as a command. Until [`HELD_KEY`] passed without a key
//!
//! * outside text input every key is dropped, but those that quit ([`quits`]);
//! * in the composer the keys type, as they show there, but an `Enter` sends nothing when typing is
//!   what closed the question ([`App::typed_on`]); at most for [`TYPED_ON_FOR`], since one who writes on
//!   means what is written.
//!
//! A hand's click ends it ([`App::drops_button`]).

use super::{App, HELD_KEY};
use crate::action::{Action, AppAction};
use crate::keymap::{Ctx, KeyChord, Keymap};
use slakio_core::i18n::{Label, Msg};
use std::time::{Duration, Instant};

/// The longest an `Enter` sends nothing after typing closed a question.
const TYPED_ON_FOR: Duration = Duration::from_secs(3);

/// A key closed a question.
#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct Rest {
    /// When it did.
    since: Instant,
    /// When the last key came since.
    at: Instant,
    /// It was typed on into the composer.
    typed: bool,
}

/// `key` alone quits, or cancels and says how to.
fn quits(km: &Keymap, key: KeyChord) -> bool {
    let quit = |a: Action| matches!(a, Action::App(AppAction::Quit | AppAction::Interrupt));
    km.bindings(Ctx::Root).any(|(k, a)| *k == [key] && quit(a))
}

impl App {
    /// The key at `now` closed a question that was held.
    pub(in crate::app) fn key_closed_question(&mut self, now: Instant) {
        let typed = self.burst.typed_on && self.typing_text();
        // Back in the composer by another key, what is typed is the text.
        self.burst.rest = (typed || !self.typing_text()).then_some(Rest { since: now, at: now, typed });
    }

    /// `key` at `now` belongs to the ones typed on with the key that closed a question: dropped.
    pub(in crate::app) fn key_rests(&mut self, key: KeyChord, now: Instant) -> bool {
        let Some(rest) = self.burst.rest.as_mut() else { return false };
        if now.saturating_duration_since(rest.at) >= HELD_KEY {
            self.burst.rest = None;
            return false;
        }
        rest.at = now;
        !rest.typed && !self.typing_text() && !quits(&self.keymap, key)
    }

    /// An `Enter` at `now` that would send at once belongs to them: nothing is sent, and that is
    /// said.
    pub(in crate::app) fn send_rests(&mut self, now: Instant) -> bool {
        let rests = self.burst.rest.is_some_and(|r| r.typed && now.saturating_duration_since(r.since) < TYPED_ON_FOR);
        if rests {
            self.warn(Msg::Label(Label::SendTypedOn), now);
        }
        rests
    }
}
