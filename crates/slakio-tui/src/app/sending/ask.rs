//! The questions a message calls for before it is sent ([`Question::sends`]), asked one at a
//! time in a fixed order, each holding the keys meant for before it ([`Dialog::sending`]): yes to
//! the last sends it, the text as it was when the first was asked; `Esc` on any sends nothing
//! (the text stays in the composer, and the next `Enter` asks again), and neither does typing on
//! or a paste, which goes into the text ([`App::typed_on`]).

use super::Ask;
use crate::app::App;
use crate::app::dialog::{Dialog, Question};
use slakio_core::outgoing::Broadcast;
use std::time::Instant;

impl App {
    /// Ask the next question `ask` calls for, or, with none left, send its message.
    pub(super) fn ask_next(&mut self, mut ask: Ask, now: Instant) {
        if ask.next.is_empty() {
            return self.post(ask.pending, now);
        }
        let q = ask.next.remove(0);
        self.help = None;
        // A press on a Send button never sends while it is asked, nor after; nor does one on an
        // answer of the question before.
        self.pointer.send.end();
        self.pointer.answer = None;
        self.dialog = Some(Dialog::sending(q, self.burst.id, now));
        self.sending.asking = Some(ask);
    }

    /// Send question `q` was answered (`yes`: on to the next, or send). The first send's yes is
    /// kept for its workspace; a broadcast's yes lets its words notify.
    pub(in crate::app) fn answer_send(&mut self, q: Question, yes: bool, now: Instant) {
        let Some(mut ask) = self.sending.asking.take() else { return };
        if !yes {
            return;
        }
        match q {
            Question::FirstSend => self.first_send.accept(ask.pending.target.workspace()),
            Question::Broadcast => ask.pending.confirmed = Broadcast::Confirmed,
            _ => {}
        }
        self.ask_next(ask, now);
    }
}
