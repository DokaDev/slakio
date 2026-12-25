//! Terminal input read in bursts: every event already waiting when the first of them arrived,
//! read together and judged before any of it runs. A person types one key at a time; several
//! keys at once are an input method committing a syllable (one to three characters), or text
//! pasted without bracketed paste.
//!
//! An Enter in the composer sends only when its burst reads as typed ([`read`]): at most
//! [`AROUND`] printable keys before it and after it, nothing but printable keys on either side
//! (before it, no other key, so nothing that edits or leaves the text, moves the cursor or the
//! keyboard, and no click), and no bracketed paste in the burst. Otherwise the whole burst is
//! pasted text and every Enter in it is a new line; so is every burst read within
//! [`PASTE_TAIL`] of the end of a pasted one (a paste the terminal delivered in several reads).
//! Pasted text is never sent: a paste without bracketed paste comes as keys, and only
//! [`AROUND`] characters and an Enter, as an input method commits them, read as typed.
//!
//! A click on what writes (a Send button, a reaction chip, a quick reaction, the row under a
//! thread's composer) and `Ctrl+T` look at pasted input ([`App::pasted_input`]): a burst that
//! reads as pasted, holds a bracketed paste or more than [`HAND_EVENTS`] events, and every burst
//! read within [`PASTE_TAIL`] of the end of such a one. It is kept apart from how an
//! `Enter` reads: an `Enter` typed right after a bracketed paste sends.
//!
//! A key that writes (a reaction, its undo, a message sent again) is judged where the write goes
//! out ([`App::drops_write`]). It writes nothing
//!
//! * in a burst pasted on its own evidence (as above, but for the tail), or within
//!   [`PASTE_TAIL`] of the end of one;
//! * once an event before it in its burst may have moved the keyboard ([`strays`]) or did (out
//!   of the composer, into a popup), or within [`STRAY_TAIL`] of the end of such a burst;
//! * while bursts keep coming faster than a hand types ([`RUSH`]) after either.
//!
//! What a hand types meanwhile never makes that last longer, so steady typing writes again soon.
//! Not told from typing: up to [`AROUND`] printable keys alone, and a paste the terminal hands
//! over with longer pauses.
//!
//! When the Enter sends, the keys right after it that type a character outside ASCII (an input
//! method's commit, which some terminals deliver after the Enter) join the text first, so they
//! go with it to the conversation it is sent to; whatever follows them, an ASCII key typed after
//! the Enter included, runs after the Enter (in the composer: the next draft).
//!
//! Judged whole, a burst still runs an event at a time ([`App::next_event`]), each in a turn of
//! the binary's loop of its own, as keys read one by one: the backend has its turn and a frame
//! is drawn between them, so a command typed after a key that asked the backend something sees
//! its answer, and outside the composer and the send questions a burst does what its keys typed
//! one by one do. The Enter of a typed burst sends from the pane that had the keyboard when the
//! burst was read: should anything move the keyboard to another pane between its turns, it is a
//! new line there, and nothing is sent.

mod rest;

use super::App;
use super::composer::Composer;
use crate::keymap::{Ctx, KeyChord};
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEventKind};
use ratatui::layout::Position;
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::Target;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The most printable keys on either side of an Enter that sends: an input method's commit.
pub(crate) const AROUND: usize = 3;
/// A burst read this soon after a pasted one ran out is pasted text too.
pub(crate) const PASTE_TAIL: Duration = Duration::from_millis(200);
/// After a burst that may have moved the keyboard, a key read this soon writes nothing: longer
/// than the gaps a terminal leaves inside a short paste, shorter than a hand takes from `Esc`, a
/// click or the key that opens a popup to the key that writes.
const STRAY_TAIL: Duration = Duration::from_millis(40);
/// The least time a hand takes for a key or a button (the fastest key repeat: 15 ms): bursts that
/// come faster than this for each one they hold belong together.
const RUSH: Duration = Duration::from_millis(10);
/// The most events, of any kind, a burst of a hand's holds: the loop reads as events come, so a
/// hand's press or release comes with a few moves at most (more only when a stalled loop queued
/// them: that click does nothing, and is clicked again); a paste larger than one read fills it.
const HAND_EVENTS: usize = 16;
/// How soon after the key that wrote (or the last one dropped since) the same key is still held:
/// terminals repeat a held key as presses, first after a delay (about half a second by default,
/// on every system), then many times a second. Each is dropped, so it writes once and what is
/// under a popup that closed never takes it; the same key after a pause this long, another key or
/// a click is the user's again.
pub(crate) const HELD_KEY: Duration = Duration::from_millis(700);

/// The least time between two presses that says a hand made them, where it comes twice in a row:
/// a held key has one long gap, before its first repeat, then only the short ones between
/// repeats. That first gap always counts, so one repeat that comes later than this right after it
/// reads as a hand: longer than slow repeats (180 ms), and than a usual one that comes 100 ms late.
const TAP_GAP: Duration = Duration::from_millis(250);

/// The key that wrote last: when it was pressed last, and how many of its presses in a row came
/// more than [`TAP_GAP`] after the one before.
#[derive(Clone, Copy, Debug)]
struct Wrote {
    key: KeyChord,
    at: Instant,
    taps: u32,
}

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
#[derive(Default)]
pub(crate) struct Burst {
    /// The burst's number, counted from the first.
    pub(crate) id: u64,
    /// It reads as pasted text.
    pub(crate) paste: bool,
    /// Its input is pasted ([`App::pasted_input`]).
    input_pasted: bool,
    /// It was read within [`PASTE_TAIL`] of the end of pasted input, or of another such burst.
    chained: bool,
    /// When the last burst that was pasted input or `chained` ran out.
    chained_at: Option<Instant>,
    /// Until when the buttons of a burst are pasted input ([`Burst::hold`]).
    clicks_until: Option<Instant>,
    /// How long a hand takes for its events at least ([`RUSH`] each), when it came within that
    /// of the burst before it.
    streamed: Option<Duration>,
    /// When the last burst was read, and how many events it held.
    last_any: Option<(Instant, u32)>,
    /// How many key presses it holds.
    pub(crate) keys: usize,
    /// When the last pasted burst was read, then when its last event ran.
    pub(crate) paste_at: Option<Instant>,
    /// The key being handled is not the first of the keys one Hangul jamo or syllable stands
    /// for: the key before it came in the same key event.
    pub(crate) same_key: bool,
    /// The key sequence waiting began with such a key (the `m` of U+C73C, after its `d`).
    pub(crate) begun_inside: bool,
    /// The action running was resolved from such a sequence (true only while it runs).
    pub(crate) run_inside: bool,
    /// Keys typed in it closed a question whose yes sends ([`App::typed_on`]): an `Enter` in the
    /// composer after them is a new line.
    pub(crate) typed_on: bool,
    /// An event of it that ran may have moved the keyboard ([`strays`]), or did: nothing after it
    /// writes ([`App::drops_write`]).
    strayed: bool,
    /// It is pasted on its own evidence, not only read soon after one that was.
    evident: bool,
    /// Its keys write nothing: it is `evident`, or was read before `held_until`.
    held: bool,
    /// Until when the keys of a burst write nothing ([`Burst::hold`]).
    held_until: Option<Instant>,
    /// It came right after the one before it, faster than a hand ([`RUSH`]).
    rushed: bool,
    /// When the last burst holding a key, a button or a paste was read, and how many it held.
    last: Option<(Instant, u32)>,
    /// How many such bursts in a row were each read within [`STRAY_TAIL`] of the one before: from
    /// two on, no hand's (an input method hands over one, a syllable, right before its `Enter`).
    quick: u32,
    /// The key running, if the event running is one.
    key: Option<KeyChord>,
    /// The key that wrote last ([`App::key_held`]).
    wrote: Option<Wrote>,
    /// The keys left of the syllable one of whose keys closed a question ([`App::type_syllable`]).
    pub(crate) left_of_syllable: Vec<char>,
    /// A key closed a question a moment ago ([`rest`]).
    rest: Option<rest::Rest>,
    /// What is left of it to run.
    left: Left,
}

/// The events of the burst taken that have not run yet, when it was read, how many of them come
/// before the `Enter` that sends (a typed burst), and where the pane that had the keyboard then
/// sends (that `Enter` sends from it only).
#[derive(Default)]
struct Left {
    events: VecDeque<Event>,
    at: Option<Instant>,
    send_at: Option<usize>,
    from: Option<Target>,
}

impl Burst {
    /// This burst of `events` was read at `now`: whether its keys may write, and whether its
    /// input is pasted. Soon after a paste a button read with other events is no hand's, however
    /// long such bursts go on; one read alone is, once `clicks_until` is over.
    fn judge(&mut self, events: &[Event], evident: bool, now: Instant) {
        let acts = events.iter().filter(|ev| printable(ev) || strays(ev)).count() as u32;
        self.evident = evident;
        self.held = evident || self.held_until.is_some_and(|until| now <= until);
        self.rushed = self.last.is_some_and(|(at, n)| now.saturating_duration_since(at) <= RUSH * n);
        if acts > 0 {
            let soon = self.last.is_some_and(|(at, _)| now.saturating_duration_since(at) < STRAY_TAIL);
            self.quick = if soon { self.quick + 1 } else { 0 };
            self.last = Some((now, acts));
        }
        let span = |n: u32| RUSH * n;
        let count = events.len() as u32;
        self.streamed = (self.last_any.replace((now, count)))
            .filter(|(at, n)| now.saturating_duration_since(*at) <= span(*n))
            .map(|_| span(count));
        self.chained = self.chained_at.is_some_and(|at| now.saturating_duration_since(at) <= PASTE_TAIL);
        self.input_pasted = evident
            || self.clicks_until.is_some_and(|until| now <= until)
            || ((self.chained || self.paste) && count > 1);
    }

    /// This burst ran out at `now`: how long the keys read after it write nothing, and the
    /// buttons are pasted input. Only its own evidence holds them for [`PASTE_TAIL`]; one held
    /// that a hand may have made adds nothing.
    fn hold(&mut self, now: Instant) {
        if self.evident || self.chained || self.paste {
            self.chained_at = Some(now);
        }
        let clicks = match self.streamed {
            _ if self.evident => Some(PASTE_TAIL),
            Some(span) if self.input_pasted => Some(span.max(STRAY_TAIL)),
            _ => None,
        };
        self.clicks_until = self.clicks_until.max(clicks.map(|tail| now + tail));
        let tail = match self.evident {
            true => PASTE_TAIL,
            false if self.strayed || (self.held && self.rushed) => STRAY_TAIL,
            false => return,
        };
        self.held_until = self.held_until.max(Some(now + tail));
    }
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

/// An `Enter` the key map reads as `Enter` ([`KeyChord::is_enter`]), the key that sends: a
/// plain one, or one with a modifier that is no part of a chord (`Super`, `Hyper`, `Meta`).
fn enter(ev: &Event) -> bool {
    press(ev).is_some_and(|k| KeyChord::from_event(k).is_enter())
}

/// What may come before the `Enter` that sends, in its burst: a key that types a character, or
/// an event that is no key press and changes nothing where the keys go (a pointer move, the
/// size, the terminal's focus). Any other key (a new line, `Esc`, an arrow, `Tab`, `Backspace`,
/// a `Ctrl` or `Alt` chord, a function key) or a click may edit the text or move the keyboard.
fn quiet(ev: &Event) -> bool {
    match ev {
        Event::Key(_) => printable(ev) || press(ev).is_none(),
        Event::Mouse(m) => m.kind == MouseEventKind::Moved,
        Event::Paste(_) => false,
        Event::Resize(..) | Event::FocusGained | Event::FocusLost => true,
    }
}

/// After `ev` no key of its burst writes: a key that types no character, a mouse button or a
/// paste, which may leave the composer, open a popup or select another message.
fn strays(ev: &Event) -> bool {
    match ev {
        Event::Key(_) => press(ev).is_some() && !printable(ev),
        Event::Mouse(m) => matches!(m.kind, MouseEventKind::Down(_) | MouseEventKind::Up(_)),
        Event::Paste(_) => true,
        Event::Resize(..) | Event::FocusGained | Event::FocusLost => false,
    }
}

/// How `events`, one burst, read, judged on the whole burst before any of it runs. Its first
/// `Enter` ([`enter`]) sends when at most [`AROUND`] printable keys come before it and after
/// it, only printable keys or what changes nothing where the keys go come before it
/// ([`quiet`]), only printable keys come after it (there other events, the mouse, the size and
/// the focus, neither count nor stop it: they run after the send) and the burst holds no
/// bracketed paste. A burst without an `Enter` reads as pasted when it holds more printable keys
/// than that.
pub(crate) fn read(events: &[Event]) -> Read {
    let printables = |evs: &[Event]| evs.iter().filter(|ev| printable(ev)).count();
    let Some(e) = events.iter().position(enter) else {
        return if printables(events) > AROUND { Read::Paste } else { Read::NoEnter };
    };
    let (before, after) = (&events[..e], &events[e + 1..]);
    let typed = printables(before) <= AROUND
        && before.iter().all(quiet)
        && printables(after) <= AROUND
        && after.iter().all(|ev| press(ev).is_none() || printable(ev))
        && !events.iter().any(|ev| matches!(ev, Event::Paste(_)));
    if typed { Read::SendAt(e) } else { Read::Paste }
}

impl App {
    /// Handle the terminal events read together at `now` (one burst), in order, each as
    /// [`App::handle_event`] alone would but for the burst's reading ([`App::take_events`]).
    /// `true` when the screen may have changed.
    pub fn handle_events(&mut self, events: Vec<Event>, now: Instant) -> bool {
        self.take_events(events, now);
        let mut changed = false;
        while let Some(c) = self.next_event(now) {
            changed |= c;
        }
        changed
    }

    /// Take the terminal events read together at `now` (one burst: every event already waiting
    /// when the first arrived), judged on the whole burst before any of it runs: an `Enter` in
    /// the composer sends only when the burst reads as typed ([`read`]; else it is a new line),
    /// and only from the pane that has the keyboard now; the keys an input method commits right
    /// after an `Enter` that sends run before it. [`App::next_event`] runs them, one a call.
    pub fn take_events(&mut self, events: Vec<Event>, now: Instant) {
        debug_assert!(self.burst.left.events.is_empty(), "the burst before ran whole");
        let read = read(&events);
        self.begin_burst(read, now);
        let evident =
            read == Read::Paste || events.len() > HAND_EVENTS || events.iter().any(|ev| matches!(ev, Event::Paste(_)));
        let b = &mut self.burst;
        b.judge(&events, evident, now);
        b.keys = events.iter().filter(|ev| press(ev).is_some()).count();
        let send_at = match read {
            Read::SendAt(e) if !self.burst.paste => Some(e),
            _ => None,
        };
        let from = send_at.and_then(|_| self.work.focused()).map(|p| p.target.clone());
        self.burst.left = Left { events: events.into(), at: Some(now), send_at, from };
    }

    /// Run the next event of the burst taken, as [`App::handle_event`] alone would but for the
    /// burst's reading (at the time it was read); `None` once none is left. `Some(true)` when the
    /// screen may have changed. `now`: when this is called; a pasted burst's [`PASTE_TAIL`]
    /// counts from when its last event ran, as it may take a while to run.
    pub fn next_event(&mut self, now: Instant) -> Option<bool> {
        let at = self.burst.left.at?;
        // The `Enter` that sends from the composer is next: the keys an input method commits
        // right after it run first.
        if self.burst.left.send_at == Some(0) && self.key_context() == Ctx::ComposerInsert {
            let events = &mut self.burst.left.events;
            let ime = events.iter().skip(1).take_while(|ev| committed(ev)).count();
            if let Some(enter) = events.pop_front() {
                events.insert(ime, enter);
            }
        }
        let left = &mut self.burst.left;
        left.send_at = left.send_at.and_then(|n| n.checked_sub(1));
        let changed = left.events.pop_front().map(|ev| {
            let (strays, place) = (strays(&ev), self.keys_go());
            self.burst.key = press(&ev).map(KeyChord::from_event);
            let changed = self.handle_one(ev, at);
            self.burst.key = None;
            self.burst.strayed |= strays || place != self.keys_go();
            changed
        });
        if self.burst.left.events.is_empty() {
            (self.burst.left.at, self.burst.left.from) = (None, None);
            if self.burst.paste {
                self.burst.paste_at = Some(now);
            }
            self.burst.hold(now);
            (self.burst.paste, self.burst.input_pasted, self.burst.typed_on) = (false, false, false);
            (self.burst.strayed, self.burst.held, self.burst.chained) = (false, false, false);
        }
        changed
    }

    /// An `Enter` in the composer now is a new line, not a send: its burst reads as pasted, or
    /// the keyboard moved to another pane since the burst was read.
    pub(super) fn enter_is_pasted(&self) -> bool {
        let from = self.burst.left.from.as_ref();
        self.burst.paste || from.is_some_and(|t| self.work.focused().map(|p| &p.target) != Some(t))
    }

    /// The input of the burst being handled is pasted: it reads as pasted, holds a bracketed
    /// paste or more than [`HAND_EVENTS`] events, or may be the rest of such a paste the terminal
    /// delivered in several reads ([`Burst::judge`]): within [`PASTE_TAIL`] of it, longer while
    /// reads come faster than a hand's, or with a button among other events. A press on what
    /// writes (a Send button, a reaction chip, a quick reaction) in it is never armed. An `Enter`
    /// does not look at it ([`Burst::paste`]).
    pub(super) fn pasted_input(&self) -> bool {
        self.burst.input_pasted
    }

    /// The input of the burst being handled may be pasted, as a click that can post a message, or
    /// what changes where one goes (the row under a thread's composer, `Ctrl+T`), takes it:
    /// [`App::pasted_input`], or read within [`PASTE_TAIL`] of any read of such input,
    /// whatever it holds. A hand that never rests on its way from a paste to the button cannot be
    /// told from a paste handed over slowly: its click is ignored until the pointer rested.
    pub(super) fn pasted_post(&self) -> bool {
        let b = &self.burst;
        b.input_pasted || b.paste || b.chained
    }

    /// The button at `at` (`left`: the left one) is ignored: it is pasted input, or may be and
    /// could post a message there ([`App::posts_at`]), which the status line says. One that
    /// cannot be pasted lets the key that wrote write again ([`App::key_held`]), but while a
    /// question that is held is asked (a click ends no hold there), or in a composer, where
    /// the key held is an `Enter` that would send.
    pub(super) fn drops_button(&mut self, at: Position, left: bool, now: Instant) -> bool {
        if !self.pasted_post() && !self.burst.strayed && !self.asks_held() {
            if !self.work.insert() {
                self.burst.wrote = None;
            }
            if !self.work.insert() || !self.send_was_asked() {
                self.end_rest(now);
            }
        }
        let posts = left && self.pasted_post() && self.posts_at(at);
        if posts {
            self.info(Msg::Label(Label::WritePastedClick), now);
        }
        posts || self.pasted_input()
    }

    /// The message a click (no key) sends again is not sent: the click may be pasted
    /// ([`App::pasted_post`]). The status line says so.
    pub(super) fn drops_posting_click(&mut self, now: Instant) -> bool {
        let drops = self.burst.key.is_none() && self.pasted_post();
        if drops {
            self.info(Msg::Label(Label::WritePastedClick), now);
        }
        drops
    }

    /// The write the event running asks for is dropped, and the status line says so: it may come
    /// from a paste (a key: [`Burst::held`]; a click: [`App::pasted_input`]), or an event before
    /// it in its burst may have moved the keyboard ([`Burst::strayed`]). Asked where a reaction
    /// goes out or a message is sent again, whatever asked for it; a popup asks first, to stay
    /// open for the key typed again. The last reaction's undo stays with `u`: its words give way
    /// to these.
    pub(super) fn drops_write(&mut self, now: Instant) -> bool {
        let drops = self.may_stray();
        if drops {
            let shown = self.status.notice(now).map(|n| n.msg.clone());
            self.info(Msg::Label(Label::WritePasted), now);
            self.undo_reworded(shown.as_ref(), Msg::Label(Label::WritePasted));
        }
        drops
    }

    /// The rule of [`App::drops_write`].
    fn may_stray(&self) -> bool {
        let b = &self.burst;
        b.strayed || if b.key.is_some() { b.held } else { b.input_pasted }
    }

    /// The event running may not be meant for what cannot be undone: [`App::drops_write`] would drop
    /// it, or other keys were read with it (a short word pasted, or keys a stalled loop queued).
    pub(super) fn write_may_stray(&self) -> bool {
        self.may_stray() || self.burst.keys > 1
    }

    /// The event running may be pasted, or the keyboard may have moved just before it
    /// ([`App::drops_write`]'s rule, a burst read soon after a pasted one, or the third of a run
    /// that comes faster than a hand types): no list of people opens for it, and it picks no one
    /// from one ([`super::mention`]).
    pub(super) fn maybe_pasted_key(&self) -> bool {
        let b = &self.burst;
        b.paste || b.held || b.strayed || b.quick >= 2
    }

    /// The key running wrote (a reaction, its undo, a message sent again), or was an `Enter` the
    /// list of people to mention took: held on, it does nothing more ([`App::key_held`]).
    pub(super) fn key_wrote(&mut self, now: Instant) {
        if let Some(key) = self.burst.key {
            self.burst.wrote = Some(Wrote { key, at: now, taps: 0 });
        }
    }

    /// `key`, at `now`, is the one that wrote, still held: dropped. Any other key, the same one
    /// after [`HELD_KEY`], or a hand's click ([`App::drops_button`]) ends that. In a composer,
    /// where it is an `Enter` the list of people took, so does the second press in a row that
    /// came more than [`TAP_GAP`] after the one before: a hand tapping, no key held. What asks
    /// before a send keeps its own, longer hold ([`super::dialog`]).
    pub(super) fn key_held(&mut self, key: KeyChord, now: Instant) -> bool {
        let Some(wrote) = self.burst.wrote.take().filter(|w| w.key == key) else { return false };
        let gap = now.saturating_duration_since(wrote.at);
        let taps = if gap > TAP_GAP && self.key_context() == Ctx::ComposerInsert { wrote.taps + 1 } else { 0 };
        let held = gap < HELD_KEY && taps < 2;
        self.burst.wrote = held.then_some(Wrote { key, at: now, taps });
        held
    }

    /// The press [`App::key_held`] just dropped may be a hand's tap: the next one, more than
    /// [`TAP_GAP`] after it, counts. So may the first repeat of a key held down.
    pub(super) fn next_tap_counts(&self) -> bool {
        self.burst.wrote.is_some_and(|w| w.taps > 0)
    }

    /// `key` was let go ([`App::key_released`]): its next press is a new one.
    pub(super) fn forget_held(&mut self, key: KeyChord) {
        self.burst.wrote = self.burst.wrote.filter(|w| w.key != key);
    }

    /// Where a key goes: its context, and whether the message menu takes it first.
    fn keys_go(&self) -> (Ctx, bool) {
        (self.key_context(), self.message_menu().is_some())
    }

    /// A release now of a press read in burst `pressed` is a hand's: read in a later burst than
    /// the press, in no pasted input. Bytes typed or pasted bring a press and its release in one
    /// read; a hand lets go in a later one (one a busy loop read together with its press does
    /// nothing, and is clicked again).
    pub(super) fn released_apart(&self, pressed: u64) -> bool {
        !self.pasted_input() && self.burst.id != pressed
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

    /// An `Enter` in the composer after keys of its burst closed a question whose yes sends: a new
    /// line, never a send of the text they changed.
    pub(super) fn enter_after_typed_on(&self) -> bool {
        self.burst.typed_on
    }

    /// An `Enter` in pasted text: a new line, and the word that pasted text is not sent.
    pub(super) fn pasted_newline(&mut self, now: Instant) {
        self.work.with_draft(Composer::newline);
        self.info(Msg::Label(Label::SendPasted), now);
    }
}

#[cfg(test)]
mod tests;
