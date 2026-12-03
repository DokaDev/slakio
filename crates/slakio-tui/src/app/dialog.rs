//! A question with two answers, over the screen: quit (with a message not sent, or after a
//! click), use Nerd Font icons (asked once), clear a saved item, open a file just downloaded,
//! or send a message (the first in a workspace, one that notifies everyone, one Slack may have
//! already). The safe answer has the focus, so `Enter` alone never does the risky thing; `y` and
//! `n` answer directly.
//!
//! A question whose yes sends ([`Question::sends`]) has the focus on yes instead (`Enter` sends,
//! as it did in the composer), takes only a plain `Enter` (yes) and `Esc` or `Ctrl+C` (no, back
//! to editing), and is held against keys meant for what came before it: no answer is taken from
//! the input that opened it nor from pasted text, and `Enter` only once [`SEND_GUARD`] passed
//! since it appeared or since the last key it did not take. A key that types a character (`y`,
//! `n`, a jamo or syllable, the next line typed on; in the input that opened it too) or a paste
//! closes it and sends nothing: the keyboard goes back to the composer, and the text goes there
//! as typed ([`App::typed_on`]). Any other key (one that moves the focus, a held `Enter`) answers
//! nothing and starts the hold again. So typing on, pasting or a held `Enter` never sends, and
//! no key typed is lost.

use super::query::Focus;
use super::{App, Effect};
use crate::action::DialogAction;
use crate::keymap::KeyChord;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::Target;
use std::time::{Duration, Instant};

/// How long a question whose yes sends holds its sending answers after it appears, and after
/// each one it dropped.
pub const SEND_GUARD: Duration = Duration::from_millis(300);

/// What is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    /// A composer holds text that was not sent, or a message sent may not be in Slack: quit
    /// anyway?
    Quit,
    /// Quit? (Nothing is lost; asked when a click asked to quit.)
    QuitConfirm,
    /// Does the terminal's font show Nerd Font icons? (The answer is saved.)
    Icons,
    /// Clear the saved item under the cursor? (It leaves To-dos and Saved.)
    Clear,
    /// Open a link whose text names another host than the one it goes to?
    Open,
    /// A Slack link that does not open here: open it in the browser?
    Browser,
    /// A file just saved: open it?
    File,
    /// The first message sent in a workspace: `Enter` sends to Slack as the user now. Send it?
    FirstSend,
    /// The message notifies everyone in the conversation (`@here`, `@channel`, `@everyone`):
    /// send it and notify them?
    Broadcast,
    /// Slack may have the message already: send it again?
    SendAgain,
}

impl Question {
    /// Its yes sends a message to Slack.
    pub fn sends(self) -> bool {
        matches!(self, Self::FirstSend | Self::Broadcast | Self::SendAgain)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dialog {
    pub question: Question,
    /// The focus is on "yes".
    pub yes: bool,
    /// What a question whose yes sends drops ([`Dialog::sending`]).
    pub guard: Option<Guard>,
}

/// The keys a question whose yes sends drops: those of input `burst` (the one that opened it),
/// and an answer that sends before `until`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guard {
    pub burst: u64,
    pub until: Instant,
}

impl Dialog {
    pub fn new(question: Question) -> Self {
        Self { question, yes: false, guard: None }
    }

    /// `question`, whose yes sends, opened by input `burst` at `now`: the focus on yes (`Enter`
    /// sends), the keys of `burst` dropped, and an answer that sends held for [`SEND_GUARD`].
    pub fn sending(question: Question, burst: u64, now: Instant) -> Self {
        debug_assert!(question.sends(), "only a question whose yes sends is held");
        Self { question, yes: true, guard: Some(Guard { burst, until: now + SEND_GUARD }) }
    }

    /// Answer `a`, from input `burst` (`pasted`: read as pasted text) at `now`, is taken. A
    /// question whose yes sends takes nothing from the input that opened it nor from pasted
    /// text, a no at once, and a yes only from `Enter` (the focus stays on it) once the hold
    /// ended; whatever it does not take holds it for [`SEND_GUARD`] more, as a held key repeats.
    fn takes(&mut self, a: DialogAction, burst: u64, pasted: bool, now: Instant) -> bool {
        let Some(g) = self.guard.as_mut() else { return true };
        if burst == g.burst {
            return false;
        }
        let takes = !pasted
            && match a {
                DialogAction::No => true,
                DialogAction::Choose => now >= g.until,
                DialogAction::Yes | DialogAction::Toggle => false,
            };
        if !takes {
            g.until = now + SEND_GUARD;
        }
        takes
    }

    /// A key that answers nothing came at `now`: a question whose yes sends holds it for
    /// [`SEND_GUARD`] more.
    fn hold(&mut self, now: Instant) {
        if let Some(g) = self.guard.as_mut() {
            g.until = now + SEND_GUARD;
        }
    }
}

impl App {
    /// What is asked, while it is.
    pub fn question(&self) -> Option<Question> {
        self.dialog.map(|d| d.question)
    }

    /// A question whose yes sends is asked: it takes the keys, not the key map
    /// ([`App::send_question_key`]).
    pub(super) fn asks_to_send(&self) -> bool {
        self.key_context() == crate::keymap::Ctx::Dialog && self.dialog.is_some_and(|d| d.guard.is_some())
    }

    /// `key`, which types no character ([`typed`]), at `now` while a question whose yes sends is
    /// asked: a plain `Enter` chooses (the focus stays on yes), `Esc` or `Ctrl+C` says no; any
    /// other key answers nothing and holds the question on (never a key of the key map).
    pub(super) fn send_question_key(&mut self, key: KeyChord, now: Instant) {
        let a = match (key.code, key.mods) {
            (KeyCode::Enter, KeyModifiers::NONE) => DialogAction::Choose,
            (KeyCode::Esc, KeyModifiers::NONE) => DialogAction::No,
            (KeyCode::Char('c'), KeyModifiers::CONTROL) => DialogAction::No,
            _ => return self.hold_send_question(now),
        };
        self.answer(a, now);
    }

    /// Something that answers nothing came at `now` while a question whose yes sends is asked (a
    /// key it does not take): its yes is held for [`SEND_GUARD`] more.
    pub(super) fn hold_send_question(&mut self, now: Instant) {
        if let Some(d) = self.dialog.as_mut() {
            d.hold(now);
        }
    }

    /// Text typed or pasted at `now` while a question whose yes sends is asked: the question goes
    /// and nothing is sent (the next `Enter` asks again). The keyboard goes back, in Insert, to
    /// the composer the message was written in, for the text to go there as typed (`None`), and
    /// an `Enter` later in the same input is a new line ([`App::enter_after_typed_on`]); should
    /// another pane have the keyboard, the target whose draft takes the text instead, at its end.
    pub(super) fn typed_on(&mut self, now: Instant) -> Option<Target> {
        self.dialog = None;
        self.burst.typed_on = true;
        let target = self.sending.asking.take()?.pending.target;
        // Nothing was sent: said as a warning, which a notice of less weight does not hide.
        self.warn(Msg::Label(Label::SendTypedOn), now);
        let here = matches!(self.focus(), Focus::Pane(_)) && self.work.focused().is_some_and(|p| p.target == target);
        if here && self.can_compose(&target).is_ok() {
            self.work.set_insert(true);
            return None;
        }
        Some(target)
    }

    /// An answer to the question asked (`Tab` moves the focus between the answers).
    pub(super) fn answer(&mut self, a: DialogAction, now: Instant) {
        let Some(mut d) = self.dialog else { return };
        if !d.takes(a, self.burst.id, self.burst.paste, now) {
            self.dialog = Some(d);
            return;
        }
        let yes = match a {
            DialogAction::Yes => true,
            DialogAction::No => false,
            DialogAction::Choose => d.yes,
            DialogAction::Toggle => {
                d.yes = !d.yes;
                if d.question == Question::Icons {
                    // The view switcher shows the answer that has the focus.
                    self.settings.icons = d.yes;
                }
                self.dialog = Some(d);
                return;
            }
        };
        self.dialog = None;
        match d.question {
            Question::Quit | Question::QuitConfirm => self.quit = yes,
            Question::Clear => self.answer_clear(yes),
            Question::Open => self.answer_open(yes, now),
            Question::Browser => self.answer_browser(yes, now),
            Question::File => self.answer_file(yes),
            Question::Icons => {
                self.settings.icons = yes;
                self.effects.push(Effect::Save { key: "icons", value: if yes { "on" } else { "off" }.to_string() });
            }
            Question::FirstSend | Question::Broadcast | Question::SendAgain => self.answer_send(d.question, yes, now),
        }
    }
}

/// The character `key` types, if it types one: `Shift` may be held, `Ctrl` and `Alt` not.
pub(super) fn typed(key: KeyChord) -> Option<char> {
    match key.code {
        KeyCode::Char(c) if !key.mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => Some(c),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
