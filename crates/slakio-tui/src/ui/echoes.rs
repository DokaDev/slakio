//! The messages sent from here and not settled yet, under their pane's messages
//! ([`App::echo_rows`]): each as the user's own message, after the newest one read, in send
//! order, with what is known of it beside or under its text. Each is laid out as it will be
//! once in place among the messages: on the group of the user's messages above it (the newest
//! one read, or the row before) as a message of the same sender right after another is (no
//! picture, no name; by the time it was sent, until Slack gives its own), else with its
//! picture and name after a blank (and the date of a new day), so it takes as many rows on its
//! way as it will in place, and nothing moves when it gets there.
//!
//! ```text
//!  ME   Me  10:02
//!       Deploying now
//!       Rolled back · Sending…
//!       Deploying again
//!       Not sent: you are not in this conversation
//! ```
//!
//! | Known | Its text | Then |
//! |---|---|---|
//! | on its way | muted | `· Sending…` |
//! | sent | as any message, its time beside the name | nothing |
//! | sent, its place not known | muted | `· Sent` |
//! | not known | muted | `· Not sure it was sent` (`· checking` while it is read) |
//! | not there | as any message | `Not sent, as far as Slack shows`, in the warning colour |
//! | refused | as any message | `Not sent:` and why, in the warning colour |
//!
//! A reply sent to its conversation too says so after those last two (`· also to #general`):
//! sent again, it goes there too.
//!
//! What is muted goes after the text on its last row, where it fits (else on a row of its own):
//! those are what may turn into a message in place. What says it is not sent takes a row of its
//! own under the text.
//!
//! They take at most half of the messages' rows; what does not fit is counted where it is left
//! out, above them or below (`2 more not shown`), the selected one kept in view. A text longer
//! than a few rows is cut (editing it brings it back whole). The selected row is painted as a
//! selected message is.

use super::{avatar_chip, highlight, set_line, timeline};
use crate::app::App;
use crate::app::drafts::AlsoTo;
use crate::app::pane::Pane;
use crate::app::sending::echo::{Check, Echo, EchoState};
use crate::avatar::{self, Art, Slot};
use crate::emoji;
use crate::images::graphics;
use crate::text::{clip, width, wrap_styled};
use crate::theme::Selection;
use crate::time;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::{ClientMsgId, Ts, UserId, WorkspaceId};
use slakio_core::outgoing::{Piece, code_parts};
use timeline::{custom, message};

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
    let me = me(app, pane);
    let mut above = newest(app, pane, &me);
    let mut blocks: Vec<Block> = Vec::new();
    for e in &echoes {
        let at = when(e);
        let block = block(app, pane, (e, place(app, above, at)), (&me, w));
        above = Some(Above { mine: true, ts: at, joins: true, reactions: false, root: false });
        blocks.push(block);
    }
    let rows = window(app, &blocks, selected, room);
    let how = if focused { Selection::Focused } else { Selection::Unfocused };
    let top = area.bottom() - rows.len() as u16;
    let mut hits = pane.echo_hits.borrow_mut();
    for (k, (on, line)) in rows.iter().enumerate() {
        let row = Rect { y: top + k as u16, height: 1, ..area };
        let text = Rect { x: row.x + 1, width: row.width.saturating_sub(2), ..row };
        set_line(f.buffer_mut(), text, line);
        if let Some(client) = *on {
            hits.push((row.y, client));
            if selected == Some(client) {
                highlight(f, app, row, how);
            }
        }
    }
    rows.len() as u16
}

/// The rows of a message sent from here: whose, how many of them come before its own (a blank,
/// a date rule), and the rows.
struct Block {
    client: ClientMsgId,
    lead: usize,
    lines: Vec<Line<'static>>,
}

/// The blocks of `blocks` shown in `room` rows: the selected one (else the newest) and as many
/// whole blocks around it as fit, the newer first; (first, last).
fn span(blocks: &[Block], at: usize, room: usize) -> (usize, usize) {
    let (mut start, mut end, mut used) = (at, at, blocks[at].lines.len());
    loop {
        let fits = |i: usize| used + blocks[i].lines.len() <= room;
        if end + 1 < blocks.len() && fits(end + 1) {
            end += 1;
            used += blocks[end].lines.len();
        } else if start > 0 && fits(start - 1) {
            start -= 1;
            used += blocks[start].lines.len();
        } else {
            return (start, end);
        }
    }
}

/// The rows shown of `blocks` in `room` rows ([`span`]), with whose they are (`None`: a blank or
/// a date rule, or how many are left out above, on the first row, or below, on the last).
fn window(
    app: &App,
    blocks: &[Block],
    selected: Option<ClientMsgId>,
    room: usize,
) -> Vec<(Option<ClientMsgId>, Line<'static>)> {
    let at = selected.and_then(|c| blocks.iter().position(|b| b.client == c)).unwrap_or(blocks.len() - 1);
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
    for b in &blocks[start..=end] {
        // A block may start with the blank (and the date) between it and what is above.
        for (k, line) in b.lines.iter().enumerate() {
            rows.push(((k >= b.lead).then_some(b.client), line.clone()));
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

/// How the words of what is known of a row are drawn: their style, and whether they are muted
/// (what may yet turn into a message in place: they go beside its text where they fit).
struct Mark {
    style: Style,
    muted: bool,
}

/// What row `e` says of its message: the style of its text, and the words of what is known of
/// it (with how they are drawn), if any. A reply sent to its conversation too, not sent, says so
/// after them (`m s` sends it there too), in the words of the row under its composer.
fn look(app: &App, e: &Echo) -> (Style, Option<(String, Mark)>) {
    let t = &app.theme;
    let muted = |l: Label| Some((app.i18n.label(l).to_string(), Mark { style: t.muted(), muted: true }));
    let also = e.also_channel.then(|| match app.also_to(&e.target) {
        AlsoTo::Channel(name) => app.i18n.msg(&Msg::EchoAlsoTo { name }).to_string(),
        AlsoTo::Dm => app.i18n.label(Label::EchoAlsoToDm).to_string(),
        AlsoTo::Conversation => app.i18n.label(Label::EchoAlsoToConversation).to_string(),
    });
    let warning = |words: String| {
        let words = match &also {
            Some(also) => format!("{words} \u{B7} {also}"),
            None => words,
        };
        Some((words, Mark { style: t.warning(), muted: false }))
    };
    match &e.state {
        EchoState::Sending => (t.muted(), muted(Label::EchoSending)),
        EchoState::Sent { .. } => (t.text(), None),
        EchoState::SentUnplaced { .. } => (t.muted(), muted(Label::EchoSent)),
        EchoState::Unknown { check: Check::Idle } => (t.muted(), muted(Label::EchoUnknown)),
        EchoState::Unknown { .. } => (t.muted(), muted(Label::EchoChecking)),
        EchoState::Absent => (t.text(), warning(app.i18n.label(Label::EchoAbsent).to_string())),
        EchoState::Failed { why } => {
            let reason = app.i18n.msg(&row_reason(why)).to_string();
            (t.text(), warning(app.i18n.msg(&Msg::EchoFailed { reason }).to_string()))
        }
    }
}

/// The reason an unsent row gives: the status line's words without what the row says already
/// ("not sent") or what goes stale on screen (a countdown).
fn row_reason(why: &Msg) -> Msg {
    Msg::Label(match why {
        Msg::SendSlowDown { .. } => Label::EchoSlowDown,
        Msg::Label(Label::SendNotIn) => Label::EchoNotIn,
        Msg::Label(Label::SendArchived) => Label::EchoArchived,
        Msg::Label(Label::SendThreadLocked) => Label::EchoThreadLocked,
        Msg::Label(Label::SendNetOff) => Label::EchoNetOff,
        Msg::Label(Label::SendUnreached) => Label::EchoUnreached,
        Msg::Label(Label::FailBusy) => Label::EchoBusy,
        other => return other.clone(),
    })
}

/// Who the rows are by: the user's id, name as drawn, and handle (for the initials of a name
/// without a letter).
struct Me {
    id: Option<UserId>,
    name: String,
    handle: String,
}

/// The user of `pane`'s workspace, as its rows draw them.
fn me(app: &App, pane: &Pane) -> Me {
    let ws = pane.target.workspace();
    let id = app.model.me(ws).cloned();
    let user = id.as_ref().and_then(|id| app.model.user(ws, id));
    let name = user.map(|u| u.display_name.line().into_string()).unwrap_or_default();
    let handle = user.map(|u| u.name.line().into_string()).unwrap_or_default();
    Me { id, name, handle }
}

/// What is above a row, as far as its group goes: the newest message `pane` holds (for its
/// first row), or the row before it.
#[derive(Clone, Copy)]
struct Above {
    /// By the user.
    mine: bool,
    ts: Ts,
    /// A message right after it may join its group: it has no replies and is no notice.
    joins: bool,
    /// Reactions show under it: a blank follows them.
    reactions: bool,
    /// It is the thread's own message in its pane: the divider under it parts what follows.
    root: bool,
}

/// The newest message `pane` holds, as what is above its first row.
fn newest(app: &App, pane: &Pane, me: &Me) -> Option<Above> {
    let tl = app.work.timeline(pane);
    let m = tl.items.last()?;
    let root = pane.root(tl) == Some(tl.items.len() - 1);
    Some(Above {
        mine: me.id.as_ref().map_or(m.own, |id| *id == m.user),
        ts: m.ts,
        joins: m.thread.is_none() && m.system.is_none() && !root,
        reactions: !app.drawn_reactions(&pane.target, m).is_empty(),
        root,
    })
}

/// The time row `e` stands by: Slack's once it gave one, else when it was sent.
fn when(e: &Echo) -> Ts {
    match e.state {
        EchoState::Sent { ts, .. } => ts,
        _ => e.at,
    }
}

/// Where a row of time `at` stands against what is `above` it, as a message in place would.
struct Place {
    /// On the user's group above: no picture, no name.
    grouped: bool,
    /// A blank before it.
    gap: bool,
    /// The date rule of a new day before it.
    day: Option<String>,
}

/// How a row of time `at` goes after `above` (none: it is the first message there), as the
/// messages' layout puts one message after another ([`message::grouped`]).
fn place(app: &App, above: Option<Above>, at: Ts) -> Place {
    let date = || Some(time::date(at, &app.zone));
    let Some(a) = above else { return Place { grouped: false, gap: false, day: date() } };
    let new_day = time::day(a.ts, &app.zone) != time::day(at, &app.zone);
    let close = at.0.saturating_sub(a.ts.0) <= message::GROUP_SECS * 1_000_000;
    let grouped = a.mine && a.joins && !new_day && close;
    Place { grouped, gap: !a.root && (new_day || a.reactions || !grouped), day: if new_day { date() } else { None } }
}

/// The rows of row `e` of `pane` standing at `place`, `w` cells wide, by `me`: the blank and the
/// date it needs, the user's name (with the time once it is placed) unless it goes on the group
/// above, the text, as the messages' layout has them, and what is known of it.
fn block(app: &App, pane: &Pane, (e, place): (&Echo, Place), (me, w): (&Me, usize)) -> Block {
    let ws = pane.target.workspace();
    let time = match e.state {
        EchoState::Sent { ts, .. } => Some(crate::time::hm(ts, &app.zone)),
        _ => None,
    };
    let indent = message::indent(app, w);
    // The text's width, as the messages' (the compact time column is apart from it).
    let time_column = app.settings.compact && w >= message::STACKED_BELOW;
    let text_w = w.saturating_sub(indent + if time_column { TIME_WIDTH } else { 0 }).max(4);
    let (style, under) = look(app, e);
    // Whoever is picked is drawn as the message in place will name them, and an emoji as there.
    let runs: Vec<(String, Style)> = (e.typed.pieces().into_iter())
        .flat_map(|p| match p {
            Piece::Text(s) => code_parts(s)
                .into_iter()
                .flat_map(|(code, s)| match code {
                    true => vec![(s.to_string(), style)],
                    false => custom::runs(app, ws, &emoji::replace(s), style, &[]),
                })
                .collect(),
            Piece::Mention { shown, .. } => vec![(shown.to_string(), app.theme.mention(false))],
        })
        .collect();
    let (mut text, cut) = wrap_styled(&runs, text_w, TEXT_ROWS, style);
    if cut && let Some(last) = text.last_mut() {
        more_after(last, text_w, style);
    }
    // What may yet turn into a message in place goes beside its last row, where it fits.
    let mut under = under;
    if let (Some((words, mark)), Some(last)) = (under.as_ref(), text.last_mut()) {
        let used: usize = last.iter().map(Span::width).sum();
        let beside = format!(" \u{B7} {words}");
        if mark.muted && used + width(&beside) <= text_w {
            last.push(Span::styled(beside, mark.style));
            under = None;
        }
    }
    let mut lines = Vec::new();
    if place.gap {
        lines.push(Line::raw(""));
    }
    if let Some(day) = &place.day {
        lines.push(message::rule(day, w, app.theme.faint()));
    }
    let lead = lines.len();
    if app.settings.compact {
        lines.extend(compact(app, ws, (me, place.grouped), time, text, (w, indent, text_w)));
    } else {
        lines.extend(comfortable(app, (me, place.grouped), time, text, w));
    }
    if let Some((words, mark)) = under {
        lines.push(Line::from(vec![Span::raw(" ".repeat(indent)), Span::styled(clip(&words, text_w), mark.style)]));
    }
    Block { client: e.client, lead, lines }
}

/// `\u{2026}` (in `style`) at the end of `row`, `w` cells wide at most: text gives way to it, a
/// picture whole, whose cells mean nothing apart.
fn more_after(row: &mut Vec<Span<'static>>, w: usize, style: Style) {
    while let Some(last) = row.pop() {
        let used: usize = row.iter().map(Span::width).sum();
        if !graphics::is_placeholder(&last.content) {
            row.push(Span::styled(clip(&format!("{}\u{2026}", last.content), w.saturating_sub(used)), last.style));
            return;
        }
        if used + last.width() < w {
            row.push(last);
            break;
        }
    }
    row.push(Span::styled("\u{2026}", style));
}

/// The comfortable rows: the picture slot, the name (and `time`) on the first row, the text under
/// the name; on the group above (`grouped`), the text alone in the text's column.
fn comfortable(
    app: &App,
    (me, grouped): (&Me, bool),
    time: Option<String>,
    text: Vec<Vec<Span<'static>>>,
    w: usize,
) -> Vec<Line<'static>> {
    let t = &app.theme;
    let slot: Option<Slot> = match w {
        _ if !app.settings.avatars => None,
        w if w < message::NO_PICTURE_BELOW => None,
        w if w < message::STACKED_BELOW => Some(avatar::CHIP),
        _ => Some(avatar::BLOCK),
    };
    let indent = slot.map_or(0, |s| s.cols + 2);
    if grouped {
        let lead = || Span::raw(" ".repeat(indent));
        return text.into_iter().map(|l| Line::from([vec![lead()], l].concat())).collect();
    }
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
        spans.extend(text.next().unwrap_or_default());
        out.push(Line::from(spans));
    }
    out
}

/// The compact rows: the chip and the name in a column beside the text (`time` at the right), or
/// over it in a narrow pane; on the group above (`grouped`), no chip and no name.
fn compact(
    app: &App,
    ws: &WorkspaceId,
    (me, grouped): (&Me, bool),
    time: Option<String>,
    text: Vec<Vec<Span<'static>>>,
    (w, indent, text_w): (usize, usize, usize),
) -> Vec<Line<'static>> {
    let t = &app.theme;
    let stacked = w < message::STACKED_BELOW;
    let chip = me.id.as_ref().and_then(|id| avatar_chip(app, ws, id, &me.name)).filter(|_| !grouped);
    let chip_w = if chip.is_some() { avatar::WIDTH + 1 } else { 0 };
    let mut out = Vec::new();
    let mut text = text.into_iter();
    if stacked {
        if !grouped {
            let mut spans: Vec<Span<'static>> = chip.into_iter().flat_map(|c| [c, Span::raw(" ")]).collect();
            spans.push(Span::styled(clip(&me.name, w.saturating_sub(chip_w + TIME_WIDTH + 3)), t.own_author()));
            if let Some(time) = time {
                spans.extend([Span::styled(" \u{B7} ", t.faint()), Span::styled(time, t.faint())]);
            }
            out.push(Line::from(spans));
        }
    } else {
        let mut spans: Vec<Span<'static>> = chip.into_iter().flat_map(|c| [c, Span::raw(" ")]).collect();
        let name_w = indent.saturating_sub(chip_w);
        let shown = if grouped { String::new() } else { clip(&me.name, name_w.saturating_sub(1).max(1)) };
        let pad = " ".repeat(name_w.saturating_sub(width(&shown)));
        spans.push(Span::styled(format!("{shown}{pad}"), t.own_author()));
        let first = text.next().unwrap_or_default();
        let used: usize = first.iter().map(Span::width).sum();
        spans.extend(first);
        if let Some(time) = time {
            spans.push(Span::raw(" ".repeat(text_w.saturating_sub(used) + 1)));
            spans.push(Span::styled(time, t.faint()));
        }
        out.push(Line::from(spans));
    }
    out.extend(text.map(|line| Line::from([vec![Span::raw(" ".repeat(indent))], line].concat())));
    out
}
