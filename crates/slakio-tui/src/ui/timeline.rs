//! A pane's messages, laid out only as far as the screen reaches: from the message at the bottom
//! upwards until the area is full. Each message's rows come from [`message`] (the comfortable
//! layout, or the compact one): the blank and the date separator above it, its header and text,
//! the "N replies" link, its reactions as chips.
//!
//! A conversation sits at the bottom, by the composer, as in any chat; a thread starts at the
//! top: its message, a `── N replies ──` divider, then the replies (the newest stay in view once
//! they fill the pane). The selection paints every row of its message's block (never the blank
//! between blocks or a date separator).
//!
//! Every row laid out is counted ([`rows_laid_out`]): the performance budget holds a frame to
//! at most twice the rows the area shows, however long the history.

pub mod body;
pub mod chips;
pub mod custom;
mod deleting;
pub mod files;
pub mod message;
pub mod strip;
pub mod system;
pub mod wheel;

use super::highlight;
use crate::action::{Action, PaneAction};
use crate::app::App;
use crate::app::pane::{Hit, LinkSpot, Pane, Tip, TipSpot};
use crate::images::Mark;
use crate::keymap::Ctx;
use crate::theme::Selection;
use chips::Tag;
use message::{Kind, Laid};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::Paragraph;
use slakio_core::i18n::{Label, Msg};
use std::cell::Cell;
use std::collections::HashMap;

thread_local! {
    static LAID_OUT: Cell<u64> = const { Cell::new(0) };
}

/// Rows laid out on this thread since the last [`reset_rows_laid_out`] (for the budget tests).
pub fn rows_laid_out() -> u64 {
    LAID_OUT.with(Cell::get)
}

pub fn reset_rows_laid_out() {
    LAID_OUT.with(|c| c.set(0));
}

/// An empty pane's words: `full` where it fits in `w` cells, else `short` (its words without
/// the key, cut with `…` where they do not fit either), so no word is cut in two.
fn whole_or(full: String, short: &str, w: usize) -> String {
    if crate::text::width(&full) <= w { full } else { crate::text::clip(short, w) }
}

/// Draw `pane`'s messages into `area`; `focused`: the pane has the keyboard (the selection is
/// drawn as the bar of the focused panel, else as the faint one).
#[expect(clippy::too_many_lines, reason = "anchoring and painting in one pass; to be split")]
pub(super) fn draw(f: &mut Frame, app: &App, pane: &Pane, area: Rect, focused: bool) {
    let tl = app.work.timeline(pane);
    let t = &app.theme;
    pane.hits.borrow_mut().clear();
    pane.folds.borrow_mut().clear();
    pane.links.borrow_mut().clear();
    pane.tips.borrow_mut().clear();
    if area.height == 0 || area.width < 3 {
        return;
    }
    // One cell of padding on each side; the left one is the selection's gutter.
    let text_area = |row: Rect| Rect { x: row.x + 1, width: row.width.saturating_sub(2), ..row };
    if tl.items.is_empty() {
        let text = if tl.gone {
            ratatui::text::Text::styled(app.i18n.label(Label::SystemDeleted).to_string(), t.faint())
        } else if tl.complete && app.can_compose(&pane.target).is_err() {
            ratatui::text::Text::styled(app.i18n.label(Label::PaneNoMessagesReadOnly).to_string(), t.faint())
        } else if tl.complete {
            let keys = super::empty::key_of(app, Action::Pane(PaneAction::Insert), Ctx::PaneNormal).unwrap_or_default();
            let full = app.i18n.msg(&Msg::PaneNoMessages { keys }).to_string();
            let short = app.i18n.label(Label::PaneNoMessagesReadOnly).to_string();
            ratatui::text::Text::styled(whole_or(full, &short, usize::from(text_area(area).width)), t.faint())
        } else if tl.failed.is_some() {
            super::failed_text(app, Label::PaneFailed, tl.retryable())
        } else {
            ratatui::text::Text::styled(app.i18n.label(Label::PaneLoading).to_string(), t.faint())
        };
        f.render_widget(Paragraph::new(text), text_area(area));
        return;
    }
    let (h, w) = (usize::from(area.height), usize::from(area.width.saturating_sub(2)).max(1));
    let n = tl.items.len();
    let mut laid: HashMap<usize, Vec<Laid>> = HashMap::new();
    let selected = pane.selected_index(tl);
    let range = pane.range(tl);
    let selected_one = selected;
    // What pictures each message laid out notes, so those of a message only measured (never
    // shown) are not asked for.
    let noted: std::cell::RefCell<HashMap<usize, (Mark, Mark)>> = std::cell::RefCell::default();
    let rows = |i: usize| {
        let from = app.images.mark();
        let out = message::rows(app, pane, tl, i, w, selected == Some(i) && range.is_none_or(|(a, b)| a == b));
        noted.borrow_mut().insert(i, (from, app.images.mark()));
        LAID_OUT.with(|c| c.set(c.get() + out.len() as u64));
        out
    };
    let height = |i: usize, laid: &mut HashMap<usize, Vec<Laid>>| laid.entry(i).or_insert_with(|| rows(i)).len();
    // A message measured to place the view gives back the frame's share of emoji pictures it
    // took, and is laid out again if it is shown after all: the share goes to what is shown.
    let give_back = |i: usize, laid: &mut HashMap<usize, Vec<Laid>>| {
        let took = noted.borrow().get(&i).copied().filter(|(from, to)| to.3 > from.3);
        if let Some((from, to)) = took {
            app.images.not_shown(from, to);
            noted.borrow_mut().remove(&i);
            laid.remove(&i);
        }
    };
    // A selection held on its row (messages came in between it and the bottom) stays there:
    // the bottom is the message that many rows below it, its last rows cut off when it does
    // not end there.
    // A view the wheel moved stays where it was moved to, wherever the selection is.
    let free = pane.free.get();
    let held = pane.held.get().filter(|(ts, below)| pane.selected == Some(*ts) && *below < h && free.is_none());
    pane.held.set(held);
    let mut cut = 0;
    // Keep the selection on screen: below the view, it becomes the bottom; above it, the top.
    let mut bottom = pane.bottom.get().and_then(|ts| tl.index_near(ts)).unwrap_or(n - 1).min(n - 1);
    if let Some(was) = free {
        let by = pane.wheel.replace(0);
        let moved = wheel::place((bottom, was), by, n, h, &mut |i| height(i, &mut laid));
        (bottom, cut) = moved.unwrap_or((n - 1, 0));
        // At the newest it follows the newest, the selection still off screen until a key.
        pane.free.set(moved.map(|(_, c)| c).or(pane.selected.map(|_| 0)));
    } else if let (Some((_, below)), Some(sel)) = (held, selected.map(|s| s.min(n - 1))) {
        let (mut total, mut j) = (0, sel);
        while total < below && j + 1 < n {
            j += 1;
            total += height(j, &mut laid);
        }
        (bottom, cut) = (j, total.saturating_sub(below));
    } else if let Some(sel) = selected.map(|s| s.min(n - 1)) {
        if sel > bottom {
            bottom = sel;
        } else {
            // Every message takes a row at least: more messages than rows never fit, and a
            // jump (`gg`) lays out only the rows it shows.
            let fits = bottom - sel < h && {
                let mut total = 0;
                let mut i = bottom;
                loop {
                    total += height(i, &mut laid);
                    if i == sel {
                        break total <= h;
                    }
                    if total > h {
                        break false;
                    }
                    i -= 1;
                }
            };
            if !fits {
                // What the check laid out may not be shown: laid out again where it is.
                for i in laid.keys().copied().collect::<Vec<_>>() {
                    give_back(i, &mut laid);
                }
                let mut total = 0;
                bottom = sel;
                for j in sel..n {
                    let hj = height(j, &mut laid);
                    if j > sel && total + hj > h {
                        // Measured, not shown (unless the view fills from the top: laid out
                        // again then, after what is shown).
                        give_back(j, &mut laid);
                        break;
                    }
                    total += hj;
                    bottom = j;
                }
            }
        }
    }
    // At the newest, new messages stay in view (none is new below it any more); elsewhere the
    // view stays put.
    pane.bottom.set((bottom != n - 1 || cut > 0 && pane.free.get().is_some()).then(|| tl.items[bottom].ts));
    if bottom == n - 1 && cut == 0 {
        pane.fresh.set(None);
        pane.seen.borrow_mut().clear();
    }
    // From the bottom message upwards until the area is full (and the rows cut off below).
    let reach = h + cut;
    let mut shown: Vec<(usize, Vec<Laid>)> = Vec::new();
    let mut total = 0;
    let mut i = bottom;
    loop {
        let rows = laid.remove(&i).unwrap_or_else(|| rows(i));
        total += rows.len();
        shown.push((i, rows));
        if total >= reach || i == 0 {
            break;
        }
        i -= 1;
    }
    shown.reverse();
    pane.top.set(shown.first().map(|(i, _)| tl.items[*i].ts));
    // The oldest is on screen with rows to spare and newer messages below the bottom one (after
    // `gg`): those fill the rest, so the history starts on the first row with no gap above it.
    // A conversation that fits whole stays at the bottom, as in any chat; a thread starts at
    // the top.
    let from_top = cut == 0 && total < h && (bottom + 1 < n || pane.is_thread());
    let mut i = bottom + 1;
    while cut == 0 && total < h && i < n {
        let rows = laid.remove(&i).unwrap_or_else(|| rows(i));
        total += rows.len();
        shown.push((i, rows));
        i += 1;
    }
    for (i, (from, to)) in noted.take() {
        if !shown.iter().any(|(j, _)| *j == i) {
            app.images.not_shown(from, to);
        }
    }
    let how = |i: usize| match (focused, pane.visual.is_some()) {
        (_, true) if selected != Some(i) => Selection::Visual,
        (true, _) => Selection::Focused,
        (false, _) => Selection::Unfocused,
    };
    // Rows cut off at the top when the area is full (at the bottom when filled from the top);
    // rows start at the bottom otherwise.
    let mut skip = if from_top { 0 } else { total.saturating_sub(reach) };
    let mut y = if from_top { area.y } else { area.y + h.saturating_sub(total) as u16 };
    let mut hits = pane.hits.borrow_mut();
    let mut links = pane.links.borrow_mut();
    let mut tips = pane.tips.borrow_mut();
    let mut sel_last = None;
    // The message whose links are being picked shows its letters, not the selection.
    let picking = app.picking_in(pane);
    // The rows a selection paints, with their message: the one under the mouse is drawn apart.
    let mut paint_rows = Vec::new();
    // Each message's first row, when it is drawn (the strip of actions goes there).
    let mut first_rows = HashMap::new();
    for (i, rows) in shown {
        let selected = range.is_some_and(|(a, b)| (a..=b).contains(&i)) && picking != Some(tl.items[i].ts);
        let mut seen = std::collections::HashSet::new();
        let mut urls = None;
        let mut to_come = true;
        for (line, kind, spots) in rows {
            let first_row = kind == Kind::Content && std::mem::take(&mut to_come);
            if kind == Kind::More {
                pane.folds.borrow_mut().push(tl.items[i].ts);
            }
            // Where a link starts, counted on the rows cut off too.
            let firsts: Vec<bool> = spots.iter().map(|s| matches!(s.2, Tag::Link(l) if seen.insert(l))).collect();
            if skip > 0 {
                skip -= 1;
                continue;
            }
            if y >= area.bottom() {
                break;
            }
            if Some(i) == selected_one {
                sel_last = Some(y);
            }
            let row = Rect { y, height: 1, ..area };
            f.render_widget(Paragraph::new(line), text_area(row));
            if first_row {
                first_rows.insert(i, row);
            }
            if matches!(kind, Kind::Content | Kind::Link | Kind::More) {
                paint_rows.push((i, row));
            }
            if selected && matches!(kind, Kind::Content | Kind::Link | Kind::More) {
                highlight(f, app, row, how(i));
            }
            // The message a link opened is marked in the gutter for a moment.
            if pane.flash.is_some_and(|(ts, _)| ts == tl.items[i].ts)
                && matches!(kind, Kind::Content | Kind::Link | Kind::More)
            {
                f.buffer_mut().set_string(row.x, y, "▌", t.hint());
            }
            if kind != Kind::Gap {
                hits.push(Hit { y, message: i, link: kind == Kind::Link, more: kind == Kind::More });
            }
            let x = text_area(row).x;
            for ((a, b, tag), first) in spots.into_iter().zip(firsts) {
                let (x0, x1) = (x.saturating_add(a as u16), x.saturating_add(b as u16).min(row.right()));
                let ts = tl.items[i].ts;
                let (tip, name) = match tag {
                    Tag::Link(link) => {
                        let urls = urls.get_or_insert_with(|| crate::app::links::links_of(&tl.items[i].body));
                        let url = urls.get(link).map(|u| u.0.clone()).unwrap_or_default();
                        links.push(LinkSpot { y, x0, x1, ts, link, first, url });
                        continue;
                    }
                    Tag::Reaction(r, name) => (Tip::Reaction(r), name),
                    Tag::Emoji(name) => (Tip::Emoji(name), String::new()),
                };
                tips.push(TipSpot { y, x0, x1, ts, tip, name });
            }
            y += 1;
        }
    }
    let on = strip::message_for(app, pane, area, &hits, selected_one).and_then(|i| Some((i, *first_rows.get(&i)?)));
    let on =
        on.filter(|&(i, row)| strip::draw(f.buffer_mut(), app, pane, (tl.items[i].ts, text_area(row), w), &mut tips));
    pane.strip_on.set(on.map(|(i, _)| tl.items[i].ts));
    // On a selected message the strip reads on the selection as the rest of the row does.
    if let Some((i, row)) =
        on.filter(|(i, _)| range.is_some_and(|(a, b)| (a..=b).contains(i)) && picking != Some(tl.items[*i].ts))
    {
        let ts = tl.items[i].ts;
        let items: Vec<&TipSpot> = tips.iter().filter(|t| t.ts == ts && matches!(t.tip, Tip::Action(_))).collect();
        if let (Some(a), Some(b)) = (items.first(), items.last()) {
            app.theme.paint_selection_cells(f.buffer_mut(), Rect { x: a.x0, width: b.x1 - a.x0, ..row }, how(i));
        }
    }
    if pane.visual.is_none() {
        let in_range = |i: usize| range.is_some_and(|(a, b)| (a..=b).contains(&i));
        super::hover::message(f, app, area, (&hits, &tips), &paint_rows, in_range);
    }
    // Where the selection is, for a change that must not move it ([`Pane::held`]).
    let below = sel_last.map(|y| usize::from(area.bottom() - 1 - y));
    pane.below.set(pane.selected.zip(below));
}
