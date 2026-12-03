//! Terminal input read in bursts: every event already waiting when the first of them arrived,
//! read together and judged before any of it runs. A person types one key at a time; several
//! keys at once are an input method committing a syllable (one to three characters), or text
//! pasted without bracketed paste.
//!
//! An Enter in the composer sends only when its burst reads as typed ([`read`]): at most
//! [`AROUND`] printable keys before it and after it, nothing but printable keys after it, no new
//! line key before it and no bracketed paste in the burst. Otherwise the whole burst is pasted
//! text and every Enter in it is a new line; so is every burst read within [`PASTE_TAIL`] of a
//! pasted one (a paste the terminal delivered in several reads). Pasted text is never sent.
//!
//! When the Enter sends, the keys right after it that type a character outside ASCII (an input
//! method's commit, which some terminals deliver after the Enter) join the text first, so they
//! go with it to the conversation it is sent to; whatever follows them, an ASCII key typed after
//! the Enter included, runs after the Enter (in the composer: the next draft).

use super::App;
use super::composer::Composer;
use crate::keymap::Ctx;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use slakio_core::i18n::{Label, Msg};
use std::time::{Duration, Instant};

/// The most printable keys on either side of an Enter that sends: an input method's commit.
pub(crate) const AROUND: usize = 3;
/// A burst read this soon after a pasted one is pasted text too.
pub(crate) const PASTE_TAIL: Duration = Duration::from_millis(200);

/// How a burst reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    /// No Enter, and nothing that reads as pasted.
    NoEnter,
    /// Typed: the Enter at this index sends.
    SendAt(usize),
    /// Pasted text: an Enter in it is a new line.
    Paste,
}

/// The burst being handled, and when the last pasted one was read.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Burst {
    /// The burst's number, counted from the first.
    pub(crate) id: u64,
    /// It reads as pasted text.
    pub(crate) paste: bool,
    /// When the last pasted burst was read.
    pub(crate) paste_at: Option<Instant>,
    /// The key being handled is not the first of the keys one Hangul jamo or syllable stands
    /// for: the key before it came in the same key event.
    pub(crate) same_key: bool,
    /// The key sequence waiting began with such a key (the `m` of U+C73C, after its `d`).
    pub(crate) begun_inside: bool,
    /// The action running was resolved from such a sequence (true only while it runs).
    pub(crate) run_inside: bool,
}

/// A key press (the only key events this app asks the terminal for).
fn press(ev: &Event) -> Option<&KeyEvent> {
    match ev {
        Event::Key(k) if k.kind == KeyEventKind::Press => Some(k),
        _ => None,
    }
}

/// A key that types a character: `Shift` may be held, `Ctrl` and `Alt` not.
fn printable(ev: &Event) -> bool {
    press(ev).is_some_and(|k| {
        matches!(k.code, KeyCode::Char(_)) && !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    })
}

/// A key that types a character outside ASCII: what an input method commits.
fn committed(ev: &Event) -> bool {
    printable(ev) && press(ev).is_some_and(|k| matches!(k.code, KeyCode::Char(c) if !c.is_ascii()))
}

/// A plain `Enter`: the key that sends.
fn enter(ev: &Event) -> bool {
    press(ev).is_some_and(|k| k.code == KeyCode::Enter && k.modifiers.is_empty())
}

/// A key that ends a line: `Enter` with any modifier, `Ctrl+J` (a line feed).
fn line_end(ev: &Event) -> bool {
    press(ev).is_some_and(|k| {
        k.code == KeyCode::Enter || (k.code == KeyCode::Char('j') && k.modifiers.contains(KeyModifiers::CONTROL))
    })
}

/// How `events`, one burst, read, judged on the whole burst before any of it runs. Its first
/// plain `Enter` sends when at most [`AROUND`] printable keys come before it and after it, no
/// line end comes before it, only printable keys come after it (other events, the mouse, the
/// size and the focus, neither count nor stop it) and the burst holds no bracketed paste. A
/// burst without an `Enter` reads as pasted when it holds more printable keys than that.
pub(crate) fn read(events: &[Event]) -> Read {
    let printables = |evs: &[Event]| evs.iter().filter(|ev| printable(ev)).count();
    let Some(e) = events.iter().position(enter) else {
        return if printables(events) > AROUND { Read::Paste } else { Read::NoEnter };
    };
    let (before, after) = (&events[..e], &events[e + 1..]);
    let typed = printables(before) <= AROUND
        && !before.iter().any(line_end)
        && printables(after) <= AROUND
        && after.iter().all(|ev| press(ev).is_none() || printable(ev))
        && !events.iter().any(|ev| matches!(ev, Event::Paste(_)));
    if typed { Read::SendAt(e) } else { Read::Paste }
}

impl App {
    /// Handle the terminal events read together at `now` (one burst: every event already
    /// waiting when the first arrived), in order, each as [`App::handle_event`] alone would,
    /// except that an `Enter` in the composer sends only when the burst reads as typed
    /// ([`read`]; else it is a new line), and the keys an input method commits right after an
    /// `Enter` that sends run before it. `true` when the screen may have changed.
    pub fn handle_events(&mut self, events: Vec<Event>, now: Instant) -> bool {
        let read = read(&events);
        self.begin_burst(read, now);
        let changed = match read {
            Read::SendAt(e) if !self.burst.paste => self.run_typed(events, e, now),
            _ => self.run_events(events, now),
        };
        self.burst.paste = false;
        changed
    }

    /// A new burst that reads `read`, at `now`.
    fn begin_burst(&mut self, read: Read, now: Instant) {
        let b = &mut self.burst;
        b.id += 1;
        b.paste = read == Read::Paste || b.paste_at.is_some_and(|at| now.saturating_duration_since(at) <= PASTE_TAIL);
        if b.paste {
            b.paste_at = Some(now);
        }
    }

    fn run_events(&mut self, events: Vec<Event>, now: Instant) -> bool {
        events.into_iter().fold(false, |changed, ev| self.handle_one(ev, now) | changed)
    }

    /// A typed burst whose `Enter` at `e` sends: what comes before it runs first; then, where it
    /// sends from the composer, the keys right after it that an input method commits (outside
    /// ASCII); then the `Enter`; then the rest.
    fn run_typed(&mut self, mut events: Vec<Event>, e: usize, now: Instant) -> bool {
        let mut after = events.split_off(e + 1);
        let Some(enter) = events.pop() else { return false };
        let mut changed = self.run_events(events, now);
        if self.key_context() == Ctx::ComposerInsert {
            let rest = after.split_off(after.iter().take_while(|ev| committed(ev)).count());
            changed |= self.run_events(after, now);
            after = rest;
        }
        changed |= self.handle_one(enter, now);
        self.run_events(after, now) | changed
    }

    /// An `Enter` in pasted text: a new line, and the word that pasted text is not sent.
    pub(super) fn pasted_newline(&mut self, now: Instant) {
        self.work.with_draft(Composer::newline);
        self.info(Msg::Label(Label::SendPasted), now);
    }
}

#[cfg(test)]
mod tests;
