//! The messages sent from here and not settled yet, under their pane's messages
//! ([`App::echo_rows`]): each as the user's own message, after the newest one read, in send
//! order, with what is known of it under its text.
//!
//! ```text
//!  ME   Me
//!       Deploying now
//!       Not sent: You are not in this conversation: nothing was sent
//! ```
//!
//! | Known | Its text | Under it |
//! |---|---|---|
//! | on its way | muted | `Sending…` |
//! | sent | as any message, its time beside the name | nothing |
//! | sent, its place not known | muted | `Sent` |
//! | not known | muted | `Not sure it was sent` (`· checking` while it is read) |
//! | not there | as any message | `Not sent, as far as Slack shows`, in the warning colour |
//! | refused | as any message | `Not sent:` and why, in the warning colour |
//!
//! They take at most half of the messages' rows; what does not fit is counted where it is left
//! out, above them or below (`2 more not shown`), the selected one kept in view. A text longer
//! than a few rows is cut (editing it brings it back whole). The selected row is painted as a
//! selected message is.

use super::{avatar_chip, highlight, timeline::message};
use crate::app::App;
use crate::app::pane::Pane;
use crate::app::sending::echo::{Check, Echo, EchoState};
use crate::avatar::{self, Art, Slot};
use crate::text::{clip, width, wrap};
use crate::theme::Selection;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::{ClientMsgId, UserId, WorkspaceId};

/// Rows of text a message sent from here shows at most.
const TEXT_ROWS: usize = 5;

/// The time column of the compact layout (`10:02` and a space before it).
const TIME_WIDTH: usize = 6;

/// Draw `pane`'s rows of messages sent from here at the bottom of `area` (its messages' area);
/// `focused`: the pane has the keyboard. The rows they took.
pub(super) fn draw(f: &mut Frame, app: &App, pane: &Pane, area: Rect, focused: bool) -> u16 {
    pane.echo_hits.borrow_mut().clear();
    let echoes: Vec<&Echo> = app.echo_rows(pane).collect();
    if echoes.is_empty() || area.height < 2 || area.width < 3 {
        return 0;
    }
    let w = usize::from(area.width.saturating_sub(2)).max(1);
    let room = usize::from(area.height / 2).max(1);
    let selected = pane.echo.filter(|_| pane.selected.is_none());
    let blocks: Vec<(ClientMsgId, Vec<Line<'static>>)> =
        echoes.iter().map(|e| (e.client, block(app, pane, e, w))).collect();
    let rows = window(app, &blocks, selected, room);
    let how = if focused { Selection::Focused } else { Selection::Unfocused };
    let top = area.bottom() - rows.len() as u16;
    let mut hits = pane.echo_hits.borrow_mut();
    for (k, (on, line)) in rows.iter().enumerate() {
        let row = Rect { y: top + k as u16, height: 1, ..area };
        let text = Rect { x: row.x + 1, width: row.width.saturating_sub(2), ..row };
        f.render_widget(Paragraph::new(line.clone()), text);
        if let Some(client) = *on {
            hits.push((row.y, client));
            if selected == Some(client) {
                highlight(f, app, row, how);
            }
        }
    }
    rows.len() as u16
}

/// The blocks of `blocks` shown in `room` rows: the selected one (else the newest) and as many
/// whole blocks around it as fit, the newer first; (first, last).
fn span(blocks: &[(ClientMsgId, Vec<Line<'static>>)], at: usize, room: usize) -> (usize, usize) {
    let (mut start, mut end, mut used) = (at, at, blocks[at].1.len());
    loop {
        let fits = |i: usize| used + blocks[i].1.len() <= room;
        if end + 1 < blocks.len() && fits(end + 1) {
            end += 1;
            used += blocks[end].1.len();
        } else if start > 0 && fits(start - 1) {
            start -= 1;
            used += blocks[start].1.len();
        } else {
            return (start, end);
        }
    }
}

/// The rows shown of `blocks` in `room` rows ([`span`]), with whose they are (`None`: a blank,
/// or how many are left out above, on the first row, or below, on the last).
fn window(
    app: &App,
    blocks: &[(ClientMsgId, Vec<Line<'static>>)],
    selected: Option<ClientMsgId>,
    room: usize,
) -> Vec<(Option<ClientMsgId>, Line<'static>)> {
    let at = selected.and_then(|c| blocks.iter().position(|(b, _)| *b == c)).unwrap_or(blocks.len() - 1);
    let (mut start, mut end) = span(blocks, at, room);
    // Some left out below: a row for saying so.
    if end + 1 < blocks.len() {
        (start, end) = span(blocks, at, room.saturating_sub(1).max(1));
    }
    let more = |count: usize| {
        let words = app.i18n.msg(&Msg::EchoMore { count: count as u64 }).to_string();
        (None, Line::from(Span::styled(words, app.theme.faint())))
    };
    let mut rows: Vec<(Option<ClientMsgId>, Line<'static>)> = Vec::new();
    for (client, lines) in &blocks[start..=end] {
        // Each block starts with the blank between it and what is above.
        for (k, line) in lines.iter().enumerate() {
            rows.push(((k > 0).then_some(*client), line.clone()));
        }
    }
    let below = blocks.len() - 1 - end;
    // Taller than the room: its last rows.
    let over = rows.len().saturating_sub(room - usize::from(below > 0));
    rows.drain(..over);
    if start > 0 {
        // On the first row when it is a blank (or there is room above it), else over it.
        if rows.len() + usize::from(below > 0) < room && rows.first().is_some_and(|r| r.0.is_some()) {
            rows.insert(0, more(start));
        } else if let Some(first) = rows.first_mut() {
            *first = more(start);
        }
    }
    if below > 0 {
        rows.push(more(below));
    }
    rows
}

/// What row `e` says of its message: the style of its text, and the words under it (with their
/// style), if any.
fn look(app: &App, e: &Echo) -> (Style, Option<(String, Style)>) {
    let t = &app.theme;
    let label = |l: Label| app.i18n.label(l).to_string();
    match &e.state {
        EchoState::Sending => (t.muted(), Some((label(Label::EchoSending), t.muted()))),
        EchoState::Sent { .. } => (t.text(), None),
        EchoState::SentUnplaced { .. } => (t.muted(), Some((label(Label::EchoSent), t.muted()))),
        EchoState::Unknown { check: Check::Idle } => (t.muted(), Some((label(Label::EchoUnknown), t.muted()))),
        EchoState::Unknown { .. } => (t.muted(), Some((label(Label::EchoChecking), t.muted()))),
        EchoState::Absent => (t.text(), Some((label(Label::EchoAbsent), t.warning()))),
        EchoState::Failed { why } => {
            let reason = app.i18n.msg(why).to_string();
            (t.text(), Some((app.i18n.msg(&Msg::EchoFailed { reason }).to_string(), t.warning())))
        }
    }
}

/// Who the rows are by: the user's id, name as drawn, and handle (for the initials of a name
/// without a letter).
struct Me {
    id: Option<UserId>,
    name: String,
    handle: String,
}

/// The rows of row `e` of `pane`, `w` cells wide: a blank, then the user's name (with the time
/// once it is placed) and the text, as the messages' layout has them, then what is known of it.
fn block(app: &App, pane: &Pane, e: &Echo, w: usize) -> Vec<Line<'static>> {
    let ws = pane.target.workspace();
    let id = app.model.me(ws).cloned();
    let user = id.as_ref().and_then(|id| app.model.user(ws, id));
    let name = user.map(|u| u.display_name.line().into_string()).unwrap_or_default();
    let handle = user.map(|u| u.name.line().into_string()).unwrap_or_default();
    let me = Me { id, name, handle };
    let time = match e.state {
        EchoState::Sent { ts, .. } => Some(crate::time::hm(ts, &app.zone)),
        _ => None,
    };
    let indent = message::indent(app, w);
    let text_w = w.saturating_sub(indent).max(4);
    let (style, under) = look(app, e);
    let (mut lines, cut) = wrap(e.typed.text(), text_w, TEXT_ROWS);
    if cut && let Some(last) = lines.last_mut() {
        *last = clip(&format!("{last}\u{2026}"), text_w);
    }
    let text: Vec<Span<'static>> = lines.into_iter().map(|l| Span::styled(l, style)).collect();
    let mut out = vec![Line::raw("")];
    if app.settings.compact {
        out.extend(compact(app, ws, &me, time, text, (w, indent)));
    } else {
        out.extend(comfortable(app, &me, time, text, w));
    }
    if let Some((words, style)) = under {
        out.push(Line::from(vec![Span::raw(" ".repeat(indent)), Span::styled(clip(&words, text_w), style)]));
    }
    out
}

/// The comfortable rows: the picture slot, the name (and `time`) on the first row, the text under
/// the name.
fn comfortable(app: &App, me: &Me, time: Option<String>, text: Vec<Span<'static>>, w: usize) -> Vec<Line<'static>> {
    let t = &app.theme;
    let slot: Option<Slot> = match w {
        _ if !app.settings.avatars => None,
        w if w < message::NO_PICTURE_BELOW => None,
        w if w < message::STACKED_BELOW => Some(avatar::CHIP),
        _ => Some(avatar::BLOCK),
    };
    let indent = slot.map_or(0, |s| s.cols + 2);
    let art = Art::Initials(avatar::initials(&me.name, || me.handle.clone()));
    let art_style = me.id.as_ref().map_or_else(|| t.muted(), |id| t.avatar(avatar::slot(id)));
    let picture = |k: usize| -> Vec<Span<'static>> {
        match slot {
            Some(s) if k < s.rows => vec![Span::styled(art.row(s, k), art_style), Span::raw("  ")],
            _ => vec![Span::raw(" ".repeat(indent))],
        }
    };
    let room = w.saturating_sub(indent + time.as_ref().map_or(0, |t| width(t) + 2)).max(1);
    let mut header = picture(0);
    header.push(Span::styled(clip(&me.name, room), t.own_author()));
    if let Some(time) = time {
        header.extend([Span::raw("  "), Span::styled(time, t.faint())]);
    }
    let mut out = vec![Line::from(header)];
    let rows = text.len().max(slot.map_or(1, |s| s.rows) - 1);
    let mut text = text.into_iter();
    for k in 0..rows {
        let mut spans = picture(k + 1);
        spans.extend(text.next());
        out.push(Line::from(spans));
    }
    out
}

/// The compact rows: the chip and the name in a column beside the text (`time` at the right), or
/// over it in a narrow pane.
fn compact(
    app: &App,
    ws: &WorkspaceId,
    me: &Me,
    time: Option<String>,
    text: Vec<Span<'static>>,
    (w, indent): (usize, usize),
) -> Vec<Line<'static>> {
    let t = &app.theme;
    let stacked = w < message::STACKED_BELOW;
    let chip = me.id.as_ref().and_then(|id| avatar_chip(app, ws, id, &me.name));
    let chip_w = if chip.is_some() { avatar::WIDTH + 1 } else { 0 };
    let mut spans: Vec<Span<'static>> = chip.into_iter().flat_map(|c| [c, Span::raw(" ")]).collect();
    let mut text = text.into_iter();
    if stacked {
        spans.push(Span::styled(clip(&me.name, w.saturating_sub(chip_w + TIME_WIDTH + 3)), t.own_author()));
        if let Some(time) = time {
            spans.extend([Span::styled(" \u{B7} ", t.faint()), Span::styled(time, t.faint())]);
        }
    } else {
        let name_w = indent.saturating_sub(chip_w);
        let shown = clip(&me.name, name_w.saturating_sub(1).max(1));
        let pad = " ".repeat(name_w.saturating_sub(width(&shown)));
        spans.push(Span::styled(format!("{shown}{pad}"), t.own_author()));
        let first = text.next();
        let used = first.as_ref().map_or(0, Span::width);
        spans.extend(first);
        if let Some(time) = time {
            let text_w = w.saturating_sub(indent + TIME_WIDTH);
            spans.push(Span::raw(" ".repeat(text_w.saturating_sub(used) + 1)));
            spans.push(Span::styled(time, t.faint()));
        }
    }
    let mut out = vec![Line::from(spans)];
    out.extend(text.map(|line| Line::from(vec![Span::raw(" ".repeat(indent)), line])));
    out
}
