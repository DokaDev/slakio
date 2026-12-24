//! The question before a message is deleted ([`crate::app::deleting::ask`]): which message (where and
//! when, always, then its words as Slack has them now, or the name of its file), what stays, and
//! that it cannot be undone. While the message is read, and once it is not one to delete, it has
//! one answer.
//!
//! ```text
//! ╭ Delete this message? ────────────────────╮
//! │ #general · 10:42                          │
//! │ The meeting is at three tomorrow          │
//! │                                           │
//! │ Its 3 replies stay. This cannot be undone.│
//! │                                           │
//! │          [ Keep it ]   [ Delete ]         │
//! ╰────────── y Delete · n Keep it · Enter … ─╯
//! ```

use super::{GAP, modal, spots};
use crate::app::App;
use crate::app::deleting::ask::{Asked, Asking};
use crate::mrkdwn::{Block, parse, plain};
use crate::text::{clip, clip_name, width, wrap};
use crate::{emoji, time};
use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use slakio_core::backend::{Current, Kind};
use slakio_core::i18n::{Label, Msg};
use std::time::Instant;

/// Rows of the message's words shown at most.
const TEXT_ROWS: usize = 2;
/// The height below which the question leaves out its blank rows and all but one row of words.
const ROOMY: u16 = 16;

pub(super) fn draw(f: &mut Frame, app: &App, area: Rect, now: Instant) {
    let (Some(d), Some(asking)) = (app.dialog, app.asked_delete()) else { return };
    let t = &app.theme;
    let roomy = area.height >= ROOMY;
    let w = area.width.saturating_sub(4).min(60);
    let inner_w = usize::from(w.saturating_sub(4)).max(8);
    let mut lines: Vec<Line> = place(app, asking, inner_w).into_iter().map(|l| Line::styled(l, t.muted())).collect();
    let blank = |lines: &mut Vec<Line>| lines.extend(roomy.then(Line::default));
    let (no, yes) = match &asking.is {
        Asked::Reading(_) => {
            lines.push(Line::styled(app.i18n.label(Label::DialogDeleteReading).to_string(), t.muted()));
            (Label::DialogDeleteNo, None)
        }
        Asked::Closed(why) => {
            let why = wrap(&app.i18n.msg(why), inner_w, 3).0;
            lines.extend(why.into_iter().map(|l| Line::styled(l, t.warning())));
            (Label::DialogDeleteClose, None)
        }
        Asked::Found(current) => {
            let rows = if roomy { TEXT_ROWS } else { 1 };
            lines.extend(words(app, asking, current, inner_w, rows).into_iter().map(|l| Line::styled(l, t.text())));
            blank(&mut lines);
            let said = wrap(&consequences(app, asking, current), inner_w, 3).0;
            let file = file(app, current, inner_w, roomy);
            lines.extend(file.into_iter().chain(said).map(|l| Line::styled(l, t.muted())));
            (Label::DialogDeleteNo, Some(app.i18n.label(Label::DialogDeleteYes).to_string()))
        }
    };
    let no = app.i18n.label(no).to_string();
    // An answer that came too soon: what to do, where the blank line is.
    lines.push(match d.dropped && !matches!(asking.is, Asked::Reading(_)) {
        true => {
            let held = app.i18n.label(Label::DialogDeleteHeld).to_string();
            Line::styled(clip(&held, inner_w), t.warning()).alignment(Alignment::Center)
        }
        false => Line::default(),
    });
    let hovered = app.hovered_answer();
    let button = |label: &str, answer: bool| {
        Span::styled(format!("[ {label} ]"), t.answer(d.yes == answer, hovered == Some(answer)))
    };
    let no_button = button(&no, false);
    let yes_button = yes.as_ref().map(|yes| button(yes, true));
    let widths = [no_button.width() as u16, yes_button.as_ref().map_or(0, |b| b.width() as u16)];
    let buttons_at = lines.len() as u16;
    let mut buttons = vec![no_button];
    if let Some(yes) = yes_button {
        buttons.extend([Span::raw(GAP), yes]);
    }
    let alone = buttons.len() == 1;
    lines.push(Line::from(buttons).alignment(Alignment::Center));
    let h = (lines.len() as u16 + 2).min(area.height);
    let rect = Rect::new(area.x + (area.width - w) / 2, area.y + area.height.saturating_sub(h) / 2, w, h);
    let footer = match yes {
        Some(yes) => Msg::DialogKeys { no, yes },
        None => Msg::DialogOneKey { no },
    };
    let footer = app.i18n.msg(&footer).to_string();
    let inner = modal(f, app, rect, &app.i18n.label(Label::DialogDeleteTitle), &footer);
    let inner = Rect { x: inner.x + 1, width: inner.width.saturating_sub(2), ..inner };
    f.render_widget(Paragraph::new(lines), inner);
    let (no, yes) = if alone {
        let x = inner.x + (inner.width / 2).saturating_sub(widths[0] / 2);
        (Rect::new(x, inner.y + buttons_at, widths[0], 1).intersection(inner), Rect::ZERO)
    } else {
        spots(inner, buttons_at, widths)
    };
    app.note_answers(no, yes, now);
}

/// Where the message is and when it was written, with the day when that is not today; the name
/// gives way, never the time.
fn place(app: &App, asking: &Asking, w: usize) -> Option<String> {
    let name = asking.place.as_ref()?;
    let ts = asking.at.ts();
    let hm = time::hm(ts, &app.zone);
    let when = match time::day(ts, &app.zone) == app.today() {
        true => format!(" \u{B7} {hm}"),
        false => format!(" \u{B7} {} {hm}", time::date(ts, &app.zone)),
    };
    Some(format!("{}{when}", clip(name, w.saturating_sub(width(&when)))))
}

/// The message's words, read as the timeline reads them, on `rows` rows at most.
fn words(app: &App, asking: &Asking, current: &Current, w: usize, rows: usize) -> Vec<String> {
    let name = |p: &crate::mrkdwn::Piece| app.model.named(asking.at.seen().workspace(), p);
    let text = current.message.text.block();
    let said: Vec<String> = (parse(text.as_str()).iter())
        .map(|b| match b {
            Block::Line { pieces, .. } => pieces.iter().map(|p| plain(p, &name)).collect(),
            Block::Code(code) => code.clone(),
        })
        .flat_map(|l: String| l.lines().map(str::to_string).collect::<Vec<_>>())
        .filter(|l| !l.trim().is_empty())
        .collect();
    if said.is_empty() {
        return Vec::new();
    }
    let (mut lines, cut) = wrap(&emoji::replace(&said.join("\n")), w, rows);
    if let Some(last) = lines.last_mut().filter(|_| cut) {
        *last = clip(&format!("{last}\u{2026}"), w);
        if !last.ends_with('\u{2026}') {
            last.push('\u{2026}');
        }
    }
    lines
}

/// The first of the message's files and how many more there are, in `w` cells a row: two rows at
/// most, one where there is little room (`roomy` not), so that the answers always show.
fn file(app: &App, current: &Current, w: usize, roomy: bool) -> Vec<String> {
    let files = &current.message.files;
    let Some(first) = files.first() else { return Vec::new() };
    // The words around the name take a row of their own at most.
    let around = if roomy { 16 } else { 33 };
    let name = clip_name(first.name.line().as_str(), w.saturating_sub(around).max(8));
    let msg = match files.len() - 1 {
        0 => Msg::DialogDeleteFile { file: name },
        more => Msg::DialogDeleteFiles { file: name, count: more as u64 },
    };
    let said = app.i18n.msg(&msg).to_string();
    if roomy { wrap(&said, w, 2).0 } else { vec![clip(&said, w)] }
}

/// What stays, where else it shows, and that it cannot be undone.
fn consequences(app: &App, asking: &Asking, current: &Current) -> String {
    let mut said = Vec::new();
    if let Some(t) = current.message.thread {
        said.push(app.i18n.msg(&Msg::DialogDeleteReplies { count: u64::from(t.replies) }).to_string());
    }
    if current.kind == Kind::Broadcast {
        said.push(app.i18n.msg(&Msg::DialogDeleteAlso { name: asking.place.clone().unwrap_or_default() }).to_string());
    }
    said.push(app.i18n.label(Label::DialogDeleteAlways).to_string());
    said.join(" ")
}
