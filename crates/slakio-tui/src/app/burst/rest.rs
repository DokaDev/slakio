//! After a key closed a question that is held ([`App::asks_held`]), the keys typed on with it (the rest
//! of a `yes`, an `Enter` out of habit) are not meant for what was behind the question, where each
//! runs as a command. However long they go on
//!
//! * outside text input a key is dropped until [`RESTS_FOR`] passed without one, and the status line
//!   says so; but one that only moves ([`Action::moves`]) or quits runs at once. One that moves makes
//!   it last longer only once a key was dropped: a word typed on may hold such a letter, and what
//!   follows it is no more meant than what came before. The one that quits ends it: no word holds it,
//!   and whether to quit may be asked;
//! * in the composer the keys type, as they show there, but when typing is what closed the question
//!   ([`App::typed_on`]) an `Enter` sends nothing until [`HELD_KEY`] passed without a key: people meet
//!   that one while they write.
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

/// How long a key that does something behind the question waits after the answer and after the last
/// key dropped: longer than the pauses of someone who looks for each letter of a word.
const RESTS_FOR: Duration = Duration::from_millis(1500);

/// A key closed a question.
#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct Rest {
    /// When it did, or when the last key that belongs to it came.
    at: Instant,
    /// A key was dropped since.
    dropped: bool,
    /// It was typed on into the composer.
    typed: bool,
}

impl Rest {
    /// It is over at `now`.
    fn over(self, now: Instant) -> bool {
        now.saturating_duration_since(self.at) >= if self.typed { HELD_KEY } else { RESTS_FOR }
    }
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
        let rests = (typed || !writing) && !esc && !cancels && !self.quits(key);
        self.burst.rest = rests.then_some(Rest { at: now, dropped: false, typed });
    }

    /// `key` at `now` belongs to the ones typed on with the key that closed a question: dropped.
    pub(in crate::app) fn key_rests(&mut self, key: KeyChord, now: Instant) -> bool {
        let Some(rest) = self.burst.rest else { return false };
        if rest.over(now) || self.quits(key) {
            self.end_rest(now);
            return false;
        }
        if !rest.typed && (self.typing_text() || self.only_moves(key)) {
            if rest.dropped {
                self.burst.rest = Some(Rest { at: now, ..rest });
            }
            return false;
        }
        self.burst.rest = Some(Rest { at: now, dropped: true, ..rest });
        if !rest.typed {
            // The key that answered, held on, stays held once the rest is over.
            self.key_held(key, now);
            // The last reaction's undo stays with `u`: its words give way to these.
            let shown = self.status.notice(now).map(|n| n.msg.clone());
            self.info(Msg::Label(Label::KeysRest), now);
            self.undo_reworded(shown.as_ref(), Msg::Label(Label::KeysRest));
        }
        !rest.typed
    }

    /// Keys work again from `now` on, and nothing says otherwise.
    pub(in crate::app) fn end_rest(&mut self, now: Instant) {
        if self.burst.rest.take().is_some_and(|r| r.dropped) {
            self.status.forget(now, |m| *m == Msg::Label(Label::KeysRest));
        }
    }

    /// What `key` alone runs where the keyboard is, if it runs something.
    fn runs(&self, key: KeyChord) -> Option<Action> {
        match self.keymap.feed(&mut KeyState::default(), self.key_context(), on_qwerty(key)) {
            Resolved::Action(a) => Some(a),
            _ => None,
        }
    }

    /// `key` alone quits.
    pub(in crate::app) fn quits(&self, key: KeyChord) -> bool {
        self.runs(key) == Some(Action::App(AppAction::Quit))
    }

    /// `key` alone only moves, or says how to quit.
    fn only_moves(&self, key: KeyChord) -> bool {
        self.runs(key).is_some_and(|a| a.moves() || a == Action::App(AppAction::Interrupt))
    }

    /// An `Enter` (or a click on Send) at `now` that would send at once belongs to them: nothing is
    /// sent, and that is said. That `Enter` held on sends nothing once the rest is over either.
    pub(in crate::app) fn send_rests(&mut self, now: Instant) -> bool {
        let rests = self.burst.rest.is_some_and(|r| r.typed && !r.over(now));
        if rests {
            self.key_wrote(now);
            self.warn(Msg::Label(Label::SendTypedOn), now);
        }
        rests
    }
}
