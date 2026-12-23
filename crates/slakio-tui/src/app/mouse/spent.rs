//! A click that closed what it was on (an answer of a question before a send, a row of the lists over
//! the composer, of a message's menu or of the reaction picker) is over with its release. A second
//! one of a double click would land on what was behind: select a message, open a conversation, leave
//! the composer, so that what is typed next runs as commands. So for [`SPENT_FOR`] no press does
//! anything, and after that none on the same place does until the pointer was seen off it. A
//! terminal that reports no moves is not stuck: a press anywhere else works, and ends it.

use crate::app::App;
use ratatui::layout::{Position, Rect};
use std::time::{Duration, Instant};

/// How long after such a click no press does anything: longer than the clicks of a double click
/// are apart.
pub const SPENT_FOR: Duration = Duration::from_millis(500);

/// The last such click: the place it was on, and when.
#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct Spent {
    place: Rect,
    at: Instant,
}

impl App {
    /// A click at `now` closed what it was on, which was at `place`.
    pub(in crate::app) fn click_spent(&mut self, place: Rect, now: Instant) {
        self.pointer.spent = Some(Spent { place, at: now });
    }

    /// The pointer moved to `at`: off the place of such a click, a press there counts again.
    pub(super) fn spent_left(&mut self, at: Position) {
        if let Some(s) = self.pointer.spent.as_mut().filter(|s| !s.place.contains(at)) {
            s.place = Rect::ZERO;
        }
    }

    /// A press at `at` belongs to such a click. The next question before a send may be where the one
    /// answered was: it has a hold of its own, so there only the time counts.
    pub(super) fn press_spent(&mut self, at: Position, now: Instant) -> bool {
        let Some(s) = self.pointer.spent else { return false };
        let spent = now.duration_since(s.at) < SPENT_FOR || (s.place.contains(at) && !self.asks_to_send());
        if !spent {
            self.pointer.spent = None;
        }
        spent
    }
}
