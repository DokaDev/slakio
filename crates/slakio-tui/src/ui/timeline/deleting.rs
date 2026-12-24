//! The row of a message asked to be deleted ([`State`]): what is known of it after its text, where
//! it fits (else on a row of its own), the text muted while it is on its way or not known.

use super::chips::Tag;
use crate::app::App;
use crate::app::deleting::State;
use crate::app::sending::echo::Check;
use crate::images::graphics;
use crate::text::{Spot, clip, width};
use ratatui::text::Span;
use slakio_core::i18n::Label;

/// Say on `rows`, a message's text `w` cells wide, what is known of its deletion (`state`; none:
/// they stay as they are). `spots`: where its links are, row by row.
pub(super) fn mark(
    app: &App,
    state: Option<State>,
    rows: &mut Vec<Vec<Span<'static>>>,
    spots: &mut Vec<Vec<Spot<Tag>>>,
    w: usize,
) {
    let Some(state) = state else { return };
    let t = &app.theme;
    let (label, style, muted) = match state {
        State::UnderWay => (Label::DeleteRowDeleting, t.muted(), true),
        State::Unsure(Check::Idle) => (Label::DeleteRowUnsure, t.muted(), true),
        State::Unsure(_) => (Label::DeleteRowChecking, t.muted(), true),
        State::Still => (Label::DeleteRowStill, t.warning(), false),
    };
    if muted {
        // A picture's cells are named by their colour, which stays.
        for span in rows.iter_mut().flatten().filter(|s| !graphics::is_placeholder(&s.content)) {
            span.style = t.muted();
        }
    }
    let words = app.i18n.label(label).to_string();
    let beside = format!(" \u{B7} {words}");
    match rows.last_mut() {
        Some(last) if last.iter().map(Span::width).sum::<usize>() + width(&beside) <= w && !last.is_empty() => {
            last.push(Span::styled(beside, style));
        }
        _ => {
            rows.push(vec![Span::styled(clip(&words, w), style)]);
            spots.push(Vec::new());
        }
    }
}
