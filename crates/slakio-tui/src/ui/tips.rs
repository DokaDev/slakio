//! A tip over what the pointer rests on ([`crate::app::tips`]): a small box of text in the
//! pane's messages, above the thing if it fits there, else below it, moved left to stay inside
//! (never over the composer or its divider; nothing where the pane is too small for it). Over a
//! DM row's status emoji, the person's status and until when it holds, in the list panel, below
//! the row if it fits there, else above it.
//!
//! ```text
//!  ╭─────────────────────────────────╮
//!  │ ee You and 2 others reacted     │   ee = the emoji's glyph (two cells)
//!  │ with :tada:                     │
//!  ╰─────────────────────────────────╯
//!  (ee 3) (ee 1)
//! ```
//!
//! A workspace's own emoji is drawn large above the words, as Slack's desktop tip does, once its
//! picture is in the terminal ([`crate::images::Images::look_big_emoji`]: [`BIG_EMOJI_COLS`] ×
//! [`BIG_EMOJI_ROWS`] cells, made from the bytes kept on disk, never fetched again). With
//! pictures off, the picture not there (yet) or no room for it, the tip is its text alone.
//!
//! ```text
//!  ╭──────────────────────────╮
//!  │ PPPPPP                   │   PPPPPP = the picture's cells (three rows)
//!  │ PPPPPP                   │
//!  │ PPPPPP                   │
//!  │ 3 people reacted with    │
//!  │ :party-blob:             │
//!  ╰──────────────────────────╯
//! ```
//!
//! The reactions popup (`K`, [`crate::app::tips::detail`]) in the middle of the pane's messages,
//! over the rest dimmed: the author's status first (muted), then each reaction (its emoji bold,
//! how many in body text) and who reacted with it, indented.
//!
//! ```text
//!  ╭ Reactions ─────────────────────────────╮
//!  │ Minsu Kim · ee On holiday · Until …    │
//!  │ ee :tada: 3                            │
//!  │   You, Ada Lee and 1 other             │
//!  ╰───────────────────────────── Esc close ╯
//! ```
//!
//! The box clears every cell it covers and writes its own, and leaves every other cell as it was
//! (a picture's cells outside it keep theirs, none inside it is kept restyled). Its own picture's
//! cells are written last, in the picture's id colour on the box's surface, and nothing is drawn
//! over them: a popup hides the tip.

use crate::action::{Action, PaneAction};
use crate::app::App;
use crate::app::pane::{Tip, TipSpot};
use crate::app::tips::detail::Row;
use crate::app::tips::{StatusSpot, Under, words};
use crate::images::decode::{BIG_EMOJI_COLS, BIG_EMOJI_ROWS};
use crate::images::{Look, graphics};
use crate::keymap::Ctx;
use crate::text::{clip, width, wrap_kept};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::symbols::border;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use slakio_core::i18n::{Label, Msg};
use slakio_core::layout::PaneId;
use slakio_core::model::WorkspaceId;

/// The widest a tip's text is: room for three names and how many more on one line, "reacted
/// with" on the next.
const TEXT_MAX: usize = 48;
/// The most lines a tip's text takes (the last one cut with `…`).
const LINES_MAX: usize = 4;
/// The most lines a tip's hint takes.
const HINT_LINES: usize = 2;
/// The narrowest room a tip is drawn in.
const ROOM_MIN: u16 = 8;

/// Draw the tip the pointer rests on, if one shows.
pub(super) fn draw_hover(f: &mut Frame, app: &App) {
    match app.tip_shown() {
        Some(Under::Message(id, spot)) => {
            let Some(bounds) = app.frame().pane(id).map(|p| p.parts.messages) else { return };
            let Some((head, body, keep)) = message_words(app, id, &spot) else { return };
            let picture = message_picture(app, id, &spot);
            let picture = picture.as_ref().map(|(ws, a)| (ws, a.as_str()));
            let hint = click_hint(app, id, &spot).unwrap_or_default();
            draw_box(f, app, bounds, (spot.x0, spot.y, false), (&head, &body, &hint), &keep, picture);
        }
        Some(Under::Status(spot)) => {
            let Some(bounds) = app.areas().list.map(crate::screen::inner) else { return };
            let Some((head, body)) = status_words(app, &spot) else { return };
            draw_box(f, app, bounds, (spot.x0, spot.y, true), (&head, &body, ""), &[], None);
        }
        None => {}
    }
}

/// What the tip over the status `spot` says: its emoji (bold), and its words and end.
fn status_words(app: &App, spot: &StatusSpot) -> Option<(String, String)> {
    let status = app.model.user(&spot.ws, &spot.user)?.status.as_ref()?;
    let line = words::status_line(&app.i18n, &app.zone, status, app.now_ts().0 / 1_000_000)?;
    let (head, body) = line.split_once(' ').unwrap_or((line.as_str(), ""));
    Some((head.to_string(), body.to_string()))
}

/// What the tip over `spot` of pane `id` says: its emoji (bold), the words after it, and the
/// phrases of them a line never breaks inside.
fn message_words(app: &App, id: PaneId, spot: &TipSpot) -> Option<(String, String, Vec<String>)> {
    let pane = app.work.pane(id)?;
    let m = app.work.timeline(pane).items.iter().find(|m| m.ts == spot.ts)?;
    match &spot.tip {
        Tip::Emoji(name) => Some((format!(":{name}:"), String::new(), Vec::new())),
        Tip::Action(action) => Some((String::new(), action_words(app, *action, &spot.name), Vec::new())),
        Tip::Reaction(i) => {
            let drawn = app.drawn_reactions(&pane.target, m);
            let r = drawn.get(*i)?;
            let name = r.name.as_str();
            let who = words::reactors(&app.model, pane.target.workspace(), r, words::NAMES_MAX);
            let text = words::tip(&app.i18n, &who, &format!(":{name}:"));
            let keep = words::kept(&app.i18n, &who);
            Some((crate::emoji::get(name).unwrap_or_default().to_string(), text, keep))
        }
    }
}

/// What the tip over an item of a strip of actions says: what it does, and its key
/// ("Add reaction · e"); a quick reaction's names its emoji (`name`).
fn action_words(app: &App, action: Action, name: &str) -> String {
    let what = match action {
        Action::Pane(PaneAction::QuickReact(_)) => {
            app.i18n.msg(&Msg::StripReactWith { emoji: format!(":{name}:") }).to_string()
        }
        Action::Pane(PaneAction::EmojiPick) => app.i18n.label(Label::StripAddReaction).to_string(),
        Action::Pane(PaneAction::OpenThread) => app.i18n.label(Label::StripOpenThread).to_string(),
        _ => app.i18n.label(Label::StripMore).to_string(),
    };
    match crate::keymap::hints::key_label(&app.keymap, action, Ctx::PaneNormal) {
        Some(keys) => format!("{what} · {keys}"),
        None => what,
    }
}

/// What a click on the reaction chip at `spot` of pane `id` does, while reactions may be sent:
/// adds the user's own, removes it, or nothing yet (the last one on its way or not settled).
fn click_hint(app: &App, id: PaneId, spot: &TipSpot) -> Option<String> {
    let Tip::Reaction(i) = spot.tip else { return None };
    if !app.reactions_allowed() {
        return None;
    }
    let pane = app.work.pane(id)?;
    let m = app.work.timeline(pane).items.iter().find(|m| m.ts == spot.ts)?;
    let drawn = app.drawn_reactions(&pane.target, m);
    let r = drawn.get(i)?;
    let label = if let Some(checking) = app.reaction_unsure(&pane.target, m.ts, r.name.as_str()) {
        if checking { Label::ReactTipUnsure } else { Label::ReactTipUnknown }
    } else if app.reaction_sending(&pane.target, m.ts, r.name.as_str()) {
        Label::ReactTipSending
    } else if r.mine {
        Label::ReactTipRemove
    } else {
        Label::ReactTipAdd
    };
    Some(app.i18n.label(label).to_string())
}

/// The workspace's own emoji the tip over `spot` of pane `id` is about, as its workspace and the
/// address of its picture: `None` for a standard emoji (its glyph is the tip's).
fn message_picture(app: &App, id: PaneId, spot: &TipSpot) -> Option<(WorkspaceId, String)> {
    let pane = app.work.pane(id)?;
    let m = app.work.timeline(pane).items.iter().find(|m| m.ts == spot.ts)?;
    let drawn = app.drawn_reactions(&pane.target, m);
    let name = match &spot.tip {
        Tip::Emoji(name) => name.as_str(),
        Tip::Reaction(i) => drawn.get(*i)?.name.as_str(),
        Tip::Action(_) => return None,
    };
    let ws = pane.target.workspace();
    let address = super::timeline::custom::address(app, ws, name, &m.emoji_pictures)?;
    Some((ws.clone(), address.to_string()))
}

/// A tip of `head` (bold) then `body` by the thing at `(x, y)`, inside `bounds`: above it if it
/// fits, else below it (`below`: the other way round), then `hint` (muted) on lines of its own.
/// Its lines never break inside one of `keep`.
/// The emoji `picture` (its workspace and address) is drawn large above the words when it is in
/// the terminal and the box fits with it; else the box is the words alone.
fn draw_box(
    f: &mut Frame,
    app: &App,
    bounds: Rect,
    (x0, y0, below): (u16, u16, bool),
    (head, body, hint): (&str, &str, &str),
    keep: &[String],
    picture: Option<(&WorkspaceId, &str)>,
) {
    if bounds.width < ROOM_MIN {
        return;
    }
    let text = [head, body].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    let room = TEXT_MAX.min(usize::from(bounds.width) - 4);
    let (mut lines, more) = wrap_kept(&text, keep, room, LINES_MAX);
    if more && let Some(last) = lines.last_mut() {
        let cut = format!("{last}…");
        *last = if width(&cut) <= room { cut } else { clip(&cut, room) };
    }
    let words = lines.len();
    if !hint.is_empty() {
        lines.extend(wrap_kept(hint, &[], room, HINT_LINES).0);
    }
    let text_w = lines.iter().map(|l| width(l)).max().unwrap_or(0) as u16;
    let place = |h: u16| {
        let above = (y0 >= bounds.y + h).then(|| y0 - h);
        let under = (y0 + 1 + h <= bounds.bottom()).then_some(y0 + 1);
        if below { under.or(above) } else { above.or(under) }
    };
    let text_h = lines.len() as u16 + 2;
    // Looked at only where it fits: a picture not drawn is not wanted.
    let big = picture
        .filter(|_| BIG_EMOJI_COLS + 4 <= bounds.width && place(text_h + BIG_EMOJI_ROWS).is_some())
        .and_then(|(ws, address)| match app.images.look_big_emoji(ws, address) {
            Look::Ready { id, cols, rows } if cols + 4 <= bounds.width && place(text_h + rows).is_some() => {
                Some((id, cols, rows))
            }
            _ => None,
        });
    let (pw, ph) = big.map_or((0, 0), |(_, cols, rows)| (cols, rows));
    let (w, h) = (text_w.max(pw) + 4, text_h + ph);
    let Some(y) = place(h) else { return };
    let x = x0.saturating_sub(1).clamp(bounds.x, bounds.right() - w);
    let rect = Rect { x, y, width: w, height: h };
    let t = &app.theme;
    super::clear_box(f, rect);
    f.buffer_mut().set_style(rect, t.surface());
    // The border of every other popup (the palette, the help, the reactions), so the tip reads
    // as a box above the timeline in every theme.
    f.render_widget(Block::bordered().border_set(border::ROUNDED).border_style(t.border(true)), rect);
    let rows: Vec<Line> = (lines.into_iter().enumerate())
        .map(|(k, l)| match l.strip_prefix(head).filter(|_| k == 0 && !head.is_empty()) {
            Some(rest) => {
                Line::from(vec![Span::styled(head.to_string(), t.bold()), Span::styled(rest.to_string(), t.text())])
            }
            None if k >= words => Line::styled(l, t.muted()),
            None => Line::styled(l, t.text()),
        })
        .collect();
    let inner = Rect { x: x + 2, y: y + 1 + ph, width: w - 4, height: h - 2 - ph };
    f.render_widget(Paragraph::new(rows), inner);
    if let Some((id, cols, rows)) = big {
        // The picture's cells: its id in their colour, on the box's surface.
        let mut cells = Style::default().fg(graphics::color(id));
        cells.bg = t.surface().bg;
        for r in 0..rows {
            f.buffer_mut().set_string(x + 2, y + 1 + r, graphics::row(r, cols), cells);
        }
    }
}

/// Draw the reactions popup over `body` dimmed, while it shows.
pub(super) fn draw_detail(f: &mut Frame, app: &App, body: Rect) {
    let Some(view) = app.reactions_popup() else { return };
    let (rect, rows) = (view.rect, view.rows);
    let t = &app.theme;
    t.dim_area(f.buffer_mut(), body);
    let label = |l: Label| app.i18n.label(l).to_string();
    let mut title = label(Label::ReactionsTitle);
    let mut footer = format!("Esc {}", label(Label::HintClose));
    if view.scrolls {
        // Which reactions show, and of how many: the counter alone where the title does not fit.
        let (first, last, total) = (view.first, view.last, view.total);
        let at = if first == last { format!("{first}/{total}") } else { format!("{first}\u{2013}{last}/{total}") };
        title = format!("{title} {at}");
        if width(&title) + 2 > usize::from(rect.width).saturating_sub(4) {
            title = at;
        }
        footer = format!("j/k {} \u{b7} {footer}", label(Label::HintMove));
    }
    let inner = super::modal(f, app, rect, &title, &footer);
    for (k, row) in rows.iter().enumerate() {
        let line = match row {
            Row::Status(text) => Line::from(vec![Span::raw(" "), Span::styled(text.clone(), t.muted())]),
            // A long name is cut with `…`, so how many reacted always shows.
            Row::Reaction(emoji, count) => {
                let count = count.to_string();
                let room = usize::from(inner.width).saturating_sub(2 + count.len());
                Line::from(vec![
                    Span::raw(" "),
                    Span::styled(clip(emoji, room), t.bold()),
                    Span::raw(" "),
                    Span::styled(count, t.text()),
                ])
            }
            Row::Names(text) => Line::from(vec![Span::raw("   "), Span::styled(text.clone(), t.text())]),
        };
        f.render_widget(Paragraph::new(line), Rect { y: inner.y + k as u16, height: 1, ..inner });
    }
}
