//! A question with two answers, over the screen: quit (with a message not sent, or after a
//! click), use Nerd Font icons (asked once), clear a saved item, open a file just downloaded,
//! or send a message (the first in a workspace, one that notifies everyone, one Slack may have
//! already). The safe answer has the focus, so `Enter` alone never does the risky thing; `y` and
//! `n` answer directly, and so does a click on an answer ([`super::mouse::answer`]).
//!
//! A question whose yes sends ([`Question::sends`]) has the focus on yes instead (`Enter` sends,
//! as it did in the composer), takes only a plain `Enter` (yes) and `Esc` or `Ctrl+C` (no, back
//! to editing), and is held against keys meant for what came before it: no answer is taken from
//! the input that opened it nor from pasted text, and `Enter` only once [`HELD_KEY`] passed
//! since it appeared or since the last key it did not take: longer than a held key takes to
//! repeat, whichever key or click opened it. An `Enter` dropped so is said in the question. A key that types a character (`y`,
//! `n`, a jamo or syllable, the next line typed on; in the input that opened it too) or a paste
//! closes it and sends nothing: the keyboard goes back to the composer, and the text goes there
//! as typed ([`App::typed_on`]). Any other key (one that moves the focus, a held `Enter`) answers
//! nothing and starts the hold again. So typing on, pasting or a held `Enter` never sends, and
//! no key typed is lost. A click on one of its answers gives it, a yes only once the hold ended
//! ([`super::mouse::answer`]); a click anywhere else does nothing. On a screen
//! too small to draw it nothing answers it with yes, and it is held anew once it is drawn again.
//!
//! The question before a message is deleted ([`Question::Delete`]) is held by the same rules, with the
//! focus on no and keys of its own ([`super::deleting::ask`]): what is typed or pasted over it goes
//! nowhere.

use super::burst::HELD_KEY;
use super::query::Focus;
use super::{App, Effect};
use crate::action::DialogAction;
use crate::keymap::KeyChord;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::Target;
use std::time::{Duration, Instant};

/// The least time from the last key to an `Enter` that sends, where the terminal said that the
/// `Enter` before it was let go ([`App::key_released`]; without that word it is [`HELD_KEY`]);
/// and from a row's last change to a key that acts on it.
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
    /// Delete a message of the user's own in Slack?
    Delete,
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
    /// What a question whose yes sends or deletes drops ([`Dialog::sending`], [`Dialog::careful`]).
    pub guard: Option<Guard>,
    /// A yes (or an `Enter`) came while it was held: the question says to let go and press it again.
    pub dropped: bool,
}

/// The keys a question whose yes sends or deletes drops: those of input `burst` (the one that opened it),
/// and an answer that sends before `until` ([`HELD_KEY`] from `last`, when it appeared or the last
/// key came that it did not take).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guard {
    pub burst: u64,
    pub until: Instant,
    pub last: Instant,
}

impl Guard {
    /// From `now` on, held for [`HELD_KEY`].
    fn hold(&mut self, now: Instant) {
        (self.until, self.last) = (now + HELD_KEY, now);
    }
}

impl Dialog {
    pub fn new(question: Question) -> Self {
        Self { question, yes: false, guard: None, dropped: false }
    }

    /// `question`, whose yes sends, opened by input `burst` at `now`: the focus on yes (`Enter`
    /// sends), the keys of `burst` dropped, and an answer that sends held for [`HELD_KEY`].
    pub fn sending(question: Question, burst: u64, now: Instant) -> Self {
        debug_assert!(question.sends(), "only a question whose yes sends is held");
        let guard = Guard { burst, until: now + HELD_KEY, last: now };
        Self { question, yes: true, guard: Some(guard), dropped: false }
    }

    /// `question`, whose yes cannot be undone, opened by input `burst` at `now`: held as
    /// [`Dialog::sending`] is, but with the focus on no.
    pub fn careful(question: Question, burst: u64, now: Instant) -> Self {
        let guard = Guard { burst, until: now + HELD_KEY, last: now };
        Self { question, yes: false, guard: Some(guard), dropped: false }
    }

    /// Answer `a`, from input `burst` (`pasted`: read as pasted text) at `now`, is taken. A
    /// question whose yes sends takes nothing from the input that opened it nor from pasted
    /// text, a no at once, and a yes only from `Enter` (the focus stays on it) once the hold
    /// ended; one whose yes deletes also a yes of its own and a move of the focus. Whatever it does
    /// not take holds it for [`HELD_KEY`] more, as a held key repeats.
    fn takes(&mut self, a: DialogAction, burst: u64, pasted: bool, now: Instant) -> bool {
        let sends = self.question.sends();
        let Some(g) = self.guard.as_mut() else { return true };
        if burst == g.burst {
            return false;
        }
        let takes = !pasted
            && match a {
                DialogAction::No => true,
                DialogAction::Choose => now >= g.until,
                DialogAction::Yes => !sends && now >= g.until,
                DialogAction::Toggle => !sends,
            };
        if !takes {
            g.hold(now);
            self.dropped |= a == DialogAction::Choose || (a == DialogAction::Yes && !sends);
        }
        takes
    }

    /// A key that answers nothing came at `now` (`enter`: an `Enter` still held): a question that
    /// is held holds its yes for [`HELD_KEY`] more.
    fn hold(&mut self, enter: bool, now: Instant) {
        if let Some(g) = self.guard.as_mut() {
            g.hold(now);
            self.dropped |= enter;
        }
    }

    /// The `Enter` pressed last was let go: its yes is held only for [`SEND_GUARD`] from the last
    /// key. One that cannot be undone keeps its whole hold.
    fn let_go(&mut self) {
        if let Some(g) = self.guard.as_mut().filter(|_| self.question.sends()) {
            g.until = g.until.min(g.last + SEND_GUARD);
        }
    }
}

impl App {
    /// What is asked, while it is.
    pub fn question(&self) -> Option<Question> {
        self.dialog.map(|d| d.question)
    }

    /// Ask `question`, which is not held. Where the answers of one before it were, nothing is yet: a
    /// click waits for its own to be drawn.
    pub(super) fn ask(&mut self, question: Question) {
        self.dialog = Some(Dialog::new(question));
        self.pointer.answers.set(None);
        self.pointer.answer = None;
    }

    /// A question that is held against keys and clicks meant for what came before it is asked: one
    /// whose yes sends or deletes. It takes the keys, not the key map.
    pub(super) fn asks_held(&self) -> bool {
        self.key_context() == crate::keymap::Ctx::Dialog && self.dialog.is_some_and(|d| d.guard.is_some())
    }

    /// A question whose yes sends is asked ([`App::send_question_key`]).
    pub(super) fn asks_to_send(&self) -> bool {
        self.asks_held() && self.dialog.is_some_and(|d| d.question.sends())
    }

    /// `key`, which types no character ([`typed`]), at `now` while a question whose yes sends is
    /// asked: a plain `Enter` chooses (the focus stays on yes), `Esc` or `Ctrl+C` says no; any
    /// other key answers nothing and holds the question on (never a key of the key map).
    pub(super) fn send_question_key(&mut self, key: KeyChord, now: Instant) {
        let a = match (key.code, key.mods) {
            (KeyCode::Enter, KeyModifiers::NONE) => DialogAction::Choose,
            (KeyCode::Esc, KeyModifiers::NONE) => DialogAction::No,
            (KeyCode::Char('c'), KeyModifiers::CONTROL) => DialogAction::No,
            _ => return self.hold_question(false, now),
        };
        self.answer(a, now);
    }

    /// Something that answers nothing came at `now` while a question that is held is asked (a key
    /// it does not take; `enter`: an `Enter` still held), or what it asks about just showed: its
    /// yes is held for [`HELD_KEY`] more.
    pub(super) fn hold_question(&mut self, enter: bool, now: Instant) {
        if let Some(d) = self.dialog.as_mut() {
            d.hold(enter, now);
        }
    }

    /// The terminal says `key` was let go (few do): it is held no more. Not taken from input that
    /// may be pasted.
    pub(super) fn key_released(&mut self, key: KeyChord) {
        if self.pasted_post() {
            return;
        }
        self.forget_held(key);
        if let Some(d) = self.dialog.as_mut().filter(|_| key.is_enter()) {
            d.let_go();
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

    /// The screen is too small to draw the question asked, which nothing answers with yes then.
    pub(super) fn question_unseen(&self) -> bool {
        crate::screen::too_small(self.size)
    }

    /// The terminal has a new size, `w`×`h`, at `now`. A question that is held and was not drawn
    /// (the screen was too small) and is again is held as if it had just appeared, and a press from
    /// before that is over.
    pub(super) fn resized(&mut self, w: u16, h: u16, now: Instant) {
        let unseen = self.question_unseen();
        self.resize(w, h);
        if unseen && !self.question_unseen() {
            self.hold_question(false, now);
            self.pointer.answers.set(None);
            self.pointer.answer = None;
        }
    }

    /// An answer to the question asked (`Tab` moves the focus between the answers).
    pub(super) fn answer(&mut self, a: DialogAction, now: Instant) {
        let Some(mut d) = self.dialog else { return };
        if d.guard.is_some() && a != DialogAction::No && self.question_unseen() {
            return self.hold_question(false, now);
        }
        let mut pasted = self.burst.paste;
        if d.question == Question::Delete {
            let yes = a == DialogAction::Yes || (a == DialogAction::Choose && d.yes);
            if !self.delete_takes(a, yes) {
                // A yes before the message shows is said to be too soon once it does.
                return self.hold_question(yes && self.delete_reads(), now);
            }
            pasted |= a != DialogAction::No && self.write_may_stray();
        }
        if !d.takes(a, self.burst.id, pasted, now) {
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
            Question::Delete => self.answer_delete(yes, now),
        }
    }

    /// The answer clicked (`yes`: that one), whichever has the focus.
    pub(super) fn answer_clicked(&mut self, yes: bool, now: Instant) {
        let Some(d) = self.dialog.as_mut() else { return };
        let was = *d;
        d.yes |= yes;
        self.answer(if yes { DialogAction::Choose } else { DialogAction::No }, now);
        // Not taken (only one that is held refuses): the focus stays where it was, so no `Enter` gives
        // the answer refused.
        let same = |d: &&mut Dialog| d.guard.is_some_and(|g| was.guard.is_some_and(|w| w.burst == g.burst));
        if let Some(d) = self.dialog.as_mut().filter(same) {
            d.yes = was.yes;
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
