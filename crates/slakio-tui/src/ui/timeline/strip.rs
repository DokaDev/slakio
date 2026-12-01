//! The strip of a message's actions ([`crate::app::actions`]): a few small buttons drawn into the
//! cells its first row leaves blank at its right end (the header row, the stacked compact
//! header; in a compact row the blank before the time; a grouped message's first text row),
//! right-aligned with one cell of margin and at least two blank cells after what the row shows.
//! It is part of the row, not an overlay: it never covers text and clears nothing.
//!
//! ```text
//!  Minsu Kim  10:42                         ee ee ee [+] ↳ ⋯   ee = an emoji (two cells)
//! ```
//!
//! One strip per pane: on the message under the pointer while it is over the pane's messages,
//! else on the selected one; none while a popup is up, the terminal is away or the screen is too
//! small ([`App::strip_allowed`]). Its items are what the message offers ([`offered`]) of the
//! strip's: up to three quick reactions (the user's own ones in their chip look), add reaction,
//! the thread (not in a thread's pane) and the menu, in `muted`. Where they do not all fit they
//! go from the left, the menu last; a wide glyph never shows cut. A workspace's own quick
//! reaction is its picture only when the terminal holds it already (never asked for), else its
//! name cut to [`NAME_MAX`] cells. The quick reactions stay as they were while the strip stays
//! on one message. Each item leaves a tip spot ([`Tip::Action`]) over its cells.

use crate::action::{Action, PaneAction};
use crate::app::App;
use crate::app::actions::offered;
use crate::app::pane::{Hit, Pane, Tip, TipSpot};
use crate::emoji;
use crate::images::graphics;
use crate::text::{clip, width};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use slakio_core::images::emoji::Custom;
use slakio_core::model::Ts;

/// The widest a quick reaction drawn as its name is.
pub const NAME_MAX: usize = 6;
/// Blank cells kept after what the row shows, and at the row's end.
const GAP: u16 = 2;
const MARGIN: u16 = 1;

/// One item: what it runs, its text and look, its emoji name (a quick reaction's).
struct Item {
    action: Action,
    text: String,
    style: Style,
    name: String,
}

/// The message of `pane` the strip goes on: the one under the pointer (`hits`: the rows drawn
/// in `area`), else the selected one (`selected`); `None` while there is to be no strip.
pub(super) fn message_for(app: &App, pane: &Pane, area: Rect, hits: &[Hit], selected: Option<usize>) -> Option<usize> {
    if !app.strip_allowed() || pane.visual.is_some() {
        return None;
    }
    let hovered = app.hover_at().filter(|a| area.contains(*a)).and_then(|a| hits.iter().find(|h| h.y == a.y));
    hovered.map(|h| h.message).or(selected)
}

/// Draw the strip of message `ts` of `pane` on row `row` (its first row, drawn already; `w` the
/// width the rows were laid out for), and leave a tip spot over each item. `true` when it is
/// drawn.
pub(super) fn draw(
    buf: &mut Buffer,
    app: &App,
    pane: &Pane,
    (ts, row, w): (Ts, Rect, usize),
    tips: &mut Vec<TipSpot>,
) -> bool {
    let Some(ctx) = app.action_ctx_in(pane, ts) else { return false };
    // A compact row ends with the time: the room is the blank before it.
    let before_time = app.settings.compact && w >= super::message::STACKED_BELOW;
    let Some((start, end)) = free(buf, row, before_time) else { return false };
    let quick = quick(app, pane, ts);
    let items: Vec<Item> =
        offered(ctx).filter(|a| a.strip).filter_map(|a| item(app, pane, ts, a.action, &quick)).collect();
    let room = usize::from(end.saturating_sub(start + GAP + MARGIN));
    let mut from = 0;
    let wide = |items: &[Item]| items.iter().map(|i| width(&i.text) + 1).sum::<usize>().saturating_sub(1);
    while from < items.len() && wide(&items[from..]) > room {
        from += 1;
    }
    let shown = &items[from..];
    if shown.is_empty() {
        return false;
    }
    let mut x = end - MARGIN - wide(shown) as u16;
    for it in shown {
        let x1 = x + width(&it.text) as u16;
        buf.set_string(x, row.y, &it.text, it.style);
        tips.push(TipSpot { y: row.y, x0: x, x1, ts, tip: Tip::Action(it.action), name: it.name.clone() });
        x = x1 + 1;
    }
    true
}

/// The quick reactions the strip shows on message `ts`: those it showed last while it stays on
/// it, else the workspace's now.
fn quick(app: &App, pane: &Pane, ts: Ts) -> Vec<String> {
    let mut kept = pane.strip.borrow_mut();
    match kept.as_ref() {
        Some((on, names)) if *on == ts => names.clone(),
        _ => {
            let names = app.quick_reactions(pane.target.workspace());
            *kept = Some((ts, names.clone()));
            names
        }
    }
}

/// The item of `action` on message `ts`; `None` for a quick reaction with none to show.
fn item(app: &App, pane: &Pane, ts: Ts, action: Action, quick: &[String]) -> Option<Item> {
    let muted = app.theme.muted();
    let Action::Pane(PaneAction::QuickReact(n)) = action else {
        let a = crate::app::actions::message_action(action)?;
        let text = if app.settings.icons { a.glyph } else { a.ascii };
        return Some(Item { action, text: text.to_string(), style: muted, name: String::new() });
    };
    let name = quick.get(usize::from(n).wrapping_sub(1))?;
    let m = app.work.timeline(pane).items.iter().find(|m| m.ts == ts)?;
    let mine = app.drawn_reactions(&pane.target, m).iter().any(|r| r.mine && r.name.as_str() == name);
    let style = if mine { app.theme.reaction_chip(true).body } else { muted };
    let ws = pane.target.workspace();
    // Looked up as held: the workspace's list and its pictures are never asked for here.
    let held = app.images.customs.lookup(ws, name);
    let face = emoji::get(name).or_else(|| match held {
        Some(Custom::Standard(s)) => emoji::get(s),
        _ => None,
    });
    let picture = match held {
        Some(Custom::Picture(address)) => app.images.peek_emoji(address),
        _ => None,
    };
    let (text, style) = match (face, picture) {
        (Some(face), _) => (face.to_string(), style),
        (None, Some(id)) => (graphics::row(0, 2), Style::default().fg(graphics::color(id))),
        (None, None) => (clip(&format!(":{name}:"), NAME_MAX), style),
    };
    Some(Item { action, text, style, name: name.clone() })
}

/// The blank cells `[start, end)` at the right end of `row` (before the time at its end when
/// `before_time`), with no more than blanks right of them; `None` when there are none.
fn free(buf: &Buffer, row: Rect, before_time: bool) -> Option<(u16, u16)> {
    // A wide glyph's second cell is blank in the buffer: it is the glyph's.
    let mut taken = vec![false; usize::from(row.width)];
    for x in row.left()..row.right() {
        let s = buf[(x, row.y)].symbol();
        if !s.trim().is_empty() {
            let k = usize::from(x - row.x);
            let end = (k + width(s).max(1)).min(taken.len());
            taken[k..end].fill(true);
        }
    }
    let blank = |x: u16| !taken[usize::from(x - row.x)];
    let mut end = row.right();
    if before_time {
        while end > row.left() && blank(end - 1) {
            end -= 1;
        }
        while end > row.left() && !blank(end - 1) {
            end -= 1;
        }
    }
    let mut start = end;
    while start > row.left() && blank(start - 1) {
        start -= 1;
    }
    (start < end && start > row.left()).then_some((start, end))
}
