//! A click that closed what it was on (an answer of a question before a send, a row of the lists over the
//! composer, of a message's menu or of the reaction picker, of the palette, the search, the workspace
//! switcher or the lists of links and files; beside those last five, which closes them, too) is over with its release. A second
//! one of a double click would land on what was behind: select a message, open a conversation, leave
//! the composer, so that what is typed next runs as commands. So for [`SPENT_FOR`] no press does
//! anything, and none on the same place does for [`PLACE_FOR`], unless the pointer was seen off it. A
//! press swallowed on that place starts both again, so clicks that follow each other quickly are one
//! gesture however many they are; a later one is meant, and works.

use crate::app::App;
use ratatui::layout::{Position, Rect};
use slakio_core::i18n::{Label, Msg};
use std::time::{Duration, Instant};

/// How long after such a click no press does anything: longer than the clicks of a double click
/// are apart.
pub const SPENT_FOR: Duration = Duration::from_millis(500);
/// How long none on the same place does: a slow second click.
pub const PLACE_FOR: Duration = Duration::from_secs(1);

/// The last such click: the place it was on, and when it or the last press swallowed was.
#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct Spent {
    place: Rect,
    at: Instant,
    /// The button of the press that did so (one swallowed, or one that closed a popup) is down still.
    down: bool,
}

impl App {
    /// A click at `now` closed what it was on, which was at `place`.
    pub(in crate::app) fn click_spent(&mut self, place: Rect, now: Instant) {
        self.pointer.spent = Some(Spent { place, at: now, down: false });
    }

    /// A press at `at`, `now`, ran the row of `list` there (`height` lines each) or, beside it, closed its
    /// popup: the time counts again from when the button is let go.
    pub(in crate::app) fn press_closed(&mut self, list: Rect, height: u16, at: Position, now: Instant) {
        let y = at.y - at.y.saturating_sub(list.y) % height;
        let row = Rect { y, height, ..list };
        let place = if list.contains(at) { row } else { Rect::new(at.x, at.y, 1, 1) };
        self.pointer.spent = Some(Spent { place, at: now, down: true });
    }

    /// The pointer moved to `at`: off the place of such a click, a press there counts again.
    pub(super) fn spent_left(&mut self, at: Position) {
        if let Some(s) = self.pointer.spent.as_mut().filter(|s| !s.place.contains(at)) {
            s.place = Rect::ZERO;
        }
    }

    /// A button was let go at `now`: after such a press the time counts from here, however long
    /// it was down.
    pub(super) fn spent_let_go(&mut self, now: Instant) {
        if let Some(s) = self.pointer.spent.as_mut().filter(|s| s.down) {
            (s.at, s.down) = (now, false);
        }
    }

    /// A press at `at` belongs to such a click. The next question may be where the one
    /// answered was, or the row that asked it: a click waits there of its own, so there the place does not count, but any press
    /// swallowed starts the time again, and it is said, so that quick clicks never reach its answer.
    pub(super) fn press_spent(&mut self, at: Position, now: Instant) -> bool {
        let Some(s) = self.pointer.spent else { return false };
        let (here, asks, since) = (s.place.contains(at), self.asks_held(), now.duration_since(s.at));
        let spent = since < SPENT_FOR || (here && !asks && since < PLACE_FOR);
        self.pointer.spent = match spent {
            true if here || asks => Some(Spent { at: now, down: true, ..s }),
            true => Some(Spent { down: false, ..s }),
            false => None,
        };
        if spent && asks {
            self.info(Msg::Label(Label::SendTooSoon), now);
        }
        spent
    }
}
