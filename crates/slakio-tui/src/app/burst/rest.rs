//! After a key closed a question ([`super::super::dialog`]), the keys typed on with it (the rest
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
//! * so it is after a question that holds no key (quit, open, clear, icons), asked while one wrote: there
//!   the `Enter` waits for [`RESTS_FOR`], as no letter typed on was the answer; one more sends sooner.
//!
//! Nobody types a word after `Esc` or `Ctrl+C`: nothing rests after them. A hand's click ends the rest
//! ([`App::drops_button`]). The key that closed the question does nothing more while it is held
//! ([`App::key_held`]), however long.

use super::{App, HELD_KEY};
use crate::action::{Action, AppAction};
use crate::app::dialog::typed as typed_by;
use crate::app::events::on_qwerty;
use crate::app::status::Level;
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
    /// What is typed on goes into the composer.
    typed: bool,
    /// An `Enter` in the composer was refused, and nothing was typed since: one more sends.
    refused: bool,
    /// How long no key that belongs to it has to come for it to be over.
    long: Duration,
}

/// `key` types a character.
fn typed_char(key: KeyChord) -> bool {
    typed_by(key).is_some()
}

impl Rest {
    /// It is over at `now`.
    fn over(self, now: Instant) -> bool {
        now.saturating_duration_since(self.at) >= self.long
    }
}

impl App {
    /// `key` at `now` closed a question (`held`: one that holds keys).
    pub(in crate::app) fn key_closed_question(&mut self, key: KeyChord, held: bool, now: Instant) {
        let writing = self.typing_text();
        let typed = writing && (self.burst.typed_on || !held);
        let esc = key.code == KeyCode::Esc;
        let cancels = key.code == KeyCode::Char('c') && key.mods == KeyModifiers::CONTROL;
        // While one writes, a letter that comes again is one of the text.
        if esc || !(writing || cancels) || !(held || typed_char(key)) {
            self.key_wrote(now);
        }
        // Back in the composer by another key, what is typed is the text.
        let rests = (typed || !writing) && !esc && !cancels && !self.quits(key);
        let long = if typed && held { HELD_KEY } else { RESTS_FOR };
        self.burst.rest = rests.then_some(Rest { at: now, dropped: false, typed, refused: false, long });
    }

    /// `key` at `now` belongs to the ones typed on with the key that closed a question: dropped.
    pub(in crate::app) fn key_rests(&mut self, key: KeyChord, now: Instant) -> bool {
        let Some(rest) = self.burst.rest else { return false };
        if rest.over(now) || self.quits(key) {
            self.end_rest(now);
            return false;
        }
        if !rest.typed && (self.typing_text() || self.only_moves(key) || self.goes_back(key)) {
            if rest.dropped {
                self.burst.rest = Some(Rest { at: now, ..rest });
            }
            return false;
        }
        let refused = rest.refused && !typed_char(key);
        if rest.refused && !refused {
            self.status.forget(now, |m| *m == Msg::Label(Label::SendEnterAgain));
        }
        self.burst.rest = Some(Rest { at: now, dropped: true, refused, ..rest });
        if !rest.typed {
            // The key that answered, held on, stays held once the rest is over.
            self.key_held(key, now);
            // The last reaction's undo stays with `u`: its words give way to these.
            let shown = self.status.notice(now).map(|n| n.msg.clone());
            self.status.show_for(Msg::Label(Label::KeysRest), Level::Info, RESTS_FOR, now);
            self.undo_reworded(shown.as_ref(), Msg::Label(Label::KeysRest));
        }
        !rest.typed
    }

    /// A question comes at `now` right after a key that was not meant for it: the keys after it rest.
    pub(in crate::app) fn rest_from(&mut self, now: Instant) {
        self.burst.rest = Some(Rest { at: now, dropped: false, typed: false, refused: false, long: RESTS_FOR });
    }

    /// What was typed on closed a question before a send: a click on Send may be meant for it still.
    pub(in crate::app) fn send_was_asked(&self) -> bool {
        self.burst.rest.is_some_and(|r| r.typed && r.long == HELD_KEY)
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

    /// `key` is the `Esc` or `Ctrl+C` that goes back from a question that came right after the one
    /// answered.
    fn goes_back(&self, key: KeyChord) -> bool {
        let cancels = key.code == KeyCode::Char('c') && key.mods == KeyModifiers::CONTROL;
        (key.code == KeyCode::Esc || cancels) && self.dialog.is_some()
    }

    /// `key` alone only moves, or says how to quit.
    fn only_moves(&self, key: KeyChord) -> bool {
        self.runs(key).is_some_and(|a| a.moves() || a == Action::App(AppAction::Interrupt))
    }

    /// An `Enter` (or a click on Send) at `now` that would send at once belongs to them: nothing is
    /// sent, and that is said. That `Enter` held on sends nothing once the rest is over either. After a
    /// question that asked for no send only the first is refused: the next one that is a press of its
    /// own ([`App::key_held`]) sends.
    pub(in crate::app) fn send_rests(&mut self, now: Instant) -> bool {
        let Some(rest) = self.burst.rest.filter(|r| r.typed && !r.over(now)) else { return false };
        if rest.refused {
            self.burst.rest = None;
            return false;
        }
        self.key_wrote(now);
        if rest.long == HELD_KEY {
            self.warn(Msg::Label(Label::SendTypedOn), now);
        } else {
            self.burst.rest = Some(Rest { refused: true, ..rest });
            self.warn(Msg::Label(Label::SendEnterAgain), now);
        }
        true
    }
}
