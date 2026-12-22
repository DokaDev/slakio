//! The work area: the panes of the tab shown — the conversation the list opened, the auto
//! thread panel beside it, the panes split off. Each pane is titled with the workspace stripe
//! and the conversation's name (a zoomed tab's one pane says `[zoomed]`), shows its messages
//! ([`super::timeline`]) and, below a divider joined to its border, its own composer: a prompt
//! and the text, no box of its own. A pane that holds its view while messages come live below
//! it says how many at its bottom edge (`↓ 3 new`), until the view reaches the newest. A thread
//! pane has a close button on its top border, before the corner ([`crate::screen::close_button`]),
//! and where its composer may be written in, a row under it: whether the reply goes to the
//! conversation too (`[ ] Also send to #backend`, `[x]` when it does; [`draw_also`]).
//!
//! ```text
//! ╭ ▌#backend ─────────────────────╮╭ ▌⤷ Thread · #backe…─ × ╮   a DM: ▌MK @Minsu Kim ● active
//! │ MK Minsu Kim  Deploying  10:02 ││ MK Minsu Kim · 10:02   │
//! ├─ Message #backend ─────────────┤├─ Reply ────────────────┤
//! │ › Press i to write             ││ ›                      │
//! ╰────────────────────────────────╯╰────────────────────────╯
//! ```

use super::{avatar_chip, frame, list, panel, presence_mark, set_line, timeline};
use crate::action::{Action, ComposerAction, PaneAction};
use crate::app::composer::View;
use crate::app::drafts::AlsoTo;
use crate::app::pane::{Pane, Tip, TipSpot};
use crate::app::shell::Region;
use crate::app::{App, Focus, PaneHandle};
use crate::keymap::Ctx;
use crate::screen::{self, FrameLayout, PaneLayout};
use crate::tabbar;
use crate::text::{clip, width};
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use slakio_core::i18n::{Label, Msg, fmt_count};
use slakio_core::layout::PaneId;
use slakio_core::model::{Conversation, ConversationKind, Presence, Target, Ts, User};
use slakio_core::outgoing::{MESSAGE_MAX, escaped_chars};
use std::time::Instant;

pub(super) fn draw(f: &mut Frame, app: &App, layout: &FrameLayout, views: &[(PaneId, View)], now: Instant) {
    if app.work.ids().is_empty() {
        let area = layout.areas.work;
        f.render_widget(frame(app, Region::Work, ""), area);
        super::empty::work(f, app, screen::inner(area));
        return;
    }
    // The pane with the keyboard last: the borders it shares are drawn in its colour. The
    // titles of the others stay: a pane's title is on the border it shares with the pane
    // above, kept as drawn and put back once every border is.
    let mut ids = app.work.ids();
    if let Some(at) = ids.iter().position(|id| Some(*id) == app.work.active()) {
        let active = ids.remove(at);
        ids.push(active);
    }
    let (mut titles, mut spans) = (Vec::new(), Vec::new());
    for id in ids {
        let Some(pane) = app.work.pane(id) else { continue };
        let view = views.iter().find(|(v, _)| *v == id).map(|(_, v)| v);
        match (layout.pane(id), view) {
            (Some(l), Some(view)) => {
                let w = draw_pane(f, app, pane, (l, view), now);
                let (x, y) = (l.rect.x + 1, l.rect.y);
                spans.push((y, x, x + w));
                if Some(id) != app.work.active() {
                    let cells: Vec<_> = (x..x + w).filter_map(|x| f.buffer_mut().cell((x, y)).cloned()).collect();
                    titles.push(((x, y), cells));
                }
            }
            _ => {
                pane.hits.borrow_mut().clear();
                pane.echo_hits.borrow_mut().clear();
                pane.send_spot.set(None);
            }
        }
    }
    for ((x, y), cells) in titles {
        for (k, cell) in cells.into_iter().enumerate() {
            if let Some(c) = f.buffer_mut().cell_mut((x + k as u16, y)) {
                *c = cell;
            }
        }
    }
    if layout.panes.len() > 1 {
        join(f, layout, &spans);
    }
    // Last, over the borders and joins of the panes beside it: the close buttons.
    let hovered = app.hovered_close();
    for l in &layout.panes {
        if let Some(at) = l.close {
            let focused = app.focus() == Focus::Pane(PaneHandle::of(l.id));
            let border = app.theme.border(focused);
            let style = app.theme.pane_close(focused, hovered == Some(l.id));
            let buf = f.buffer_mut();
            buf.set_string(at.x, at.y, " ", border);
            buf.set_string(at.x + 1, at.y, tabbar::CLOSE, style);
            buf.set_string(at.x + 2, at.y, " ", border);
        }
    }
}

/// Where the borders of panes side by side meet, the cells that join them: a corner, a tee or a
/// cross, as the lines through each corner of a pane and each end of its composer's divider run.
/// A cell of a title (`titles`: row, first column, column past the end) keeps its text: where a
/// border meets one from across the seam, the title wins.
fn join(f: &mut Frame, layout: &FrameLayout, titles: &[(u16, u16, u16)]) {
    let (mut cols, mut rows) = (Vec::new(), Vec::new());
    let mut points = Vec::new();
    for p in layout.panes.iter().filter(|p| p.rect.width > 1 && p.rect.height > 1) {
        let r = p.rect;
        let (l, t, rt, b) = (r.x, r.y, r.right() - 1, r.bottom() - 1);
        cols.extend([(l, t, b), (rt, t, b)]);
        rows.extend([(t, l, rt), (b, l, rt)]);
        points.extend([(l, t), (rt, t), (l, b), (rt, b)]);
        if let Some(y) = p.parts.divider {
            rows.push((y, l, rt));
            points.extend([(l, y), (rt, y)]);
        }
    }
    for (x, y) in points {
        if titles.iter().any(|&(r, a, b)| r == y && a <= x && x < b) {
            continue;
        }
        let up = cols.iter().any(|&(c, t, b)| c == x && t < y && y <= b);
        let down = cols.iter().any(|&(c, t, b)| c == x && t <= y && y < b);
        let left = rows.iter().any(|&(r, l, rt)| r == y && l < x && x <= rt);
        let right = rows.iter().any(|&(r, l, rt)| r == y && l <= x && x < rt);
        let glyph = match (up, down, left, right) {
            (true, true, true, true) => "┼",
            (true, true, false, true) => "├",
            (true, true, true, false) => "┤",
            (false, true, true, true) => "┬",
            (true, false, true, true) => "┴",
            (false, true, false, true) => "╭",
            (false, true, true, false) => "╮",
            (true, false, false, true) => "╰",
            (true, false, true, false) => "╯",
            (true, true, false, false) => "│",
            _ => "─",
        };
        if let Some(cell) = f.buffer_mut().cell_mut((x, y)) {
            cell.set_symbol(glyph);
        }
    }
}

/// Draw `pane`'s messages in `area`, and note `now` when its links, its chips or the items of its
/// strip of actions are drawn where they were not before, and when the strip comes onto a
/// message (a click there just after only selects).
fn draw_messages(f: &mut Frame, app: &App, pane: &Pane, (area, focused): (Rect, bool), now: Instant) {
    let strip = |t: &TipSpot| matches!(t.tip, Tip::Action(_));
    let split = |pane: &Pane| -> (Vec<TipSpot>, Vec<TipSpot>) { pane.tips.borrow().iter().cloned().partition(strip) };
    let (links, (items, chips), on) = (pane.links.borrow().clone(), split(pane), pane.strip_on.get());
    timeline::draw(f, app, pane, area, focused);
    if *pane.links.borrow() != links {
        pane.links_moved.set(Some(now));
    }
    let (items_now, chips_now) = split(pane);
    if chips_now != chips {
        pane.chips_moved.set(Some(now));
    }
    if items_now != items {
        pane.strip_moved.set(Some(now));
    }
    if pane.strip_on.get() != on && pane.strip_on.get().is_some() {
        pane.strip_came.set(Some(now));
    }
}

/// Draw `pane`; the width of its title (on its top border, after the corner).
fn draw_pane(f: &mut Frame, app: &App, pane: &Pane, (layout, view): (&PaneLayout, &View), now: Instant) -> u16 {
    let area = layout.rect;
    let t = &app.theme;
    let focused = app.focus() == Focus::Pane(PaneHandle::of(layout.id));
    let thread = pane.is_thread();
    let conversation = app.model.target(&pane.target);
    let name = conversation.map(|c| breadcrumb(&app.model, &app.i18n, c)).unwrap_or_default();
    let stripe = app
        .model
        .workspace(pane.target.workspace())
        .map(|w| Span::styled("▌", t.workspace(w.color)))
        .unwrap_or_default();
    // A channel shared with another organization is titled `⌗partner-shared` (with icons, its
    // glyph and the blank of its slot); the tabs and the status line keep `#`. The text holds the
    // slot blank: the glyph is drawn into it only when the cut title keeps the slot and the name
    // after it (a cut drops the blanks before its `…`), never left over the `…`.
    let shared = conversation.filter(|c| c.external && c.kind == ConversationKind::Channel { private: false });
    let titled = match shared {
        Some(c) if app.settings.icons => format!("  {}", c.name.line()),
        Some(c) => format!("{}{}", list::SHARED_MARK, c.name.line()),
        None => name.clone(),
    };
    let lead = if thread { format!("⤷ {} · ", thread_name(app, pane)) } else { String::new() };
    let text = format!("{lead}{titled} ");
    let peer = match conversation.map(|c| &c.kind) {
        Some(ConversationKind::Dm { user }) if !thread => app.model.user(pane.target.workspace(), user),
        _ => None,
    };
    let mut spans = vec![Span::raw(" "), stripe];
    let glyph_x = (shared.is_some() && app.settings.icons)
        .then(|| area.x + 1 + spans.iter().map(|s| s.width() as u16).sum::<u16>() + width(&lead) as u16);
    // A DM's title starts with its peer's avatar chip (`MK @Minsu Kim`), a group DM's with how
    // many people are in it, as its list row does (`8  @Ann, …`).
    let chip = peer.and_then(|u| dm_chip(app, u, area.width));
    if let Some(chip) = chip.or_else(|| conversation.filter(|_| !thread).and_then(|c| group_badge(app, c))) {
        spans.extend([chip, Span::raw(" ")]);
    }
    spans.push(Span::styled(text, t.title(focused)));
    // A zoomed tab shows its active pane alone, and says so.
    if app.work.zoomed() {
        spans.push(Span::styled(format!("[{}] ", app.i18n.label(Label::PaneZoomed)), t.accent()));
    }
    // A DM's title says whether its peer is around: `@Minsu Kim ● active`.
    if let Some((mark, p)) = peer.and_then(|u| presence_mark(u.presence)) {
        let label = match p {
            Presence::Active => Label::PresenceActive,
            Presence::Away => Label::PresenceAway,
            _ => Label::PresenceDnd,
        };
        spans.push(Span::styled(mark, t.presence(p)));
        spans.push(Span::styled(format!(" {} ", app.i18n.label(label)), t.muted()));
    }
    // Cut as the composer's title is, with `…`, short of the corner or the close button.
    let title = Line::from(fit(spans, layout.title_room()));
    let title_w = title.width() as u16;
    f.render_widget(panel(app, focused, title), area);
    // The glyph in its two-cell slot, when the title holds it and something after it.
    if let Some(x) = glyph_x.filter(|x| x + 2 < area.x + 1 + title_w) {
        super::glyph_cell(f.buffer_mut(), x, area.y, list::ICON_SHARED, t.title(focused));
    }
    let insert = focused && pane.insert;
    // The messages sent from here not settled yet under the messages, after the newest.
    let messages = layout.parts.messages;
    let sent = super::echoes::draw(f, app, pane, messages, focused);
    draw_messages(f, app, pane, (Rect { height: messages.height - sent, ..messages }, focused), now);
    note_send(pane, layout.parts.send, now);
    if !draw_divider(f, app, pane, (area, layout.parts.divider), focused) {
        return title_w;
    }
    draw_composer(f, app, pane, (layout.parts.input, view), insert, layout.parts.send);
    if let Some(button) = layout.parts.send {
        let style = app.theme.send_button(app.hovered_send() == Some(layout.id));
        f.render_widget(Paragraph::new(app.i18n.label(Label::ComposerSendButton).to_string()).style(style), button);
    }
    if let Some(row) = layout.parts.also {
        draw_also(f, app, pane, row);
    }
    title_w
}

/// The row under a thread's composer, under its text: `[ ] Also send to #general`, the channel
/// named as the divider names it, or in a DM's or a group DM's thread `[ ] Also send to the DM`
/// (`the conversation` where its kind is not known); `[x]` in the accent colour while the reply
/// goes there too. Cut with `…` where it does not fit.
fn draw_also(f: &mut Frame, app: &App, pane: &Pane, row: Rect) {
    let on = app.work.drafts.also_channel(&pane.target);
    let words = match app.also_to(&pane.target) {
        AlsoTo::Channel(name) => app.i18n.msg(&Msg::ComposerAlsoChannel { name }).to_string(),
        AlsoTo::Dm => app.i18n.label(Label::ComposerAlsoDm).to_string(),
        AlsoTo::Conversation => app.i18n.label(Label::ComposerAlsoConversation).to_string(),
    };
    let text = format!("[{}] {words}", if on { 'x' } else { ' ' });
    let style = if on { app.theme.accent() } else { app.theme.muted() };
    let area = Rect { x: row.x + 3, width: row.width.saturating_sub(4), ..row };
    f.render_widget(Paragraph::new(clip(&text, usize::from(area.width))).style(style), area);
}

/// Note `now` when `pane`'s Send button comes, or is drawn where it was not before (or goes): a
/// release on it just after sends nothing.
fn note_send(pane: &Pane, spot: Option<Rect>, now: Instant) {
    let was = pane.send_spot.replace(spot);
    if was != spot {
        pane.send_moved.set(Some(now));
    }
    if was.is_none() && spot.is_some() {
        pane.send_came.set(Some(now));
    }
}

/// `pane`'s composer in `input`: the prompt, then what is written (the cursor in it while it is
/// written in), or what the empty composer says; short of its Send button `send`, where it has
/// one (drawn after it, at the end of its last row).
fn draw_composer(
    f: &mut Frame,
    app: &App,
    pane: &Pane,
    (input, view): (Rect, &View),
    insert: bool,
    send: Option<Rect>,
) {
    let t = &app.theme;
    let prompt = Rect { x: input.x + 1, width: 2.min(input.width), ..input };
    f.render_widget(Paragraph::new("›").style(if insert { t.accent() } else { t.faint() }), prompt);
    let text_area = Rect { x: input.x + 3, width: input.width.saturating_sub(4), ..input };
    // Beside the Send button the text keeps a blank before it.
    let text_area = send.map_or(text_area, |b| Rect { width: b.x.saturating_sub(text_area.x + 1), ..text_area });
    if app.work.draft(pane).is_empty() && !insert {
        let hint = composer_hint(app, pane);
        f.render_widget(Paragraph::new(clip(&hint, usize::from(text_area.width))).style(t.faint()), text_area);
        return;
    }
    let h = usize::from(text_area.height);
    let top = (view.cursor.0 + 1).saturating_sub(h);
    for (k, l) in view.lines.iter().skip(top).take(h).enumerate() {
        let row = Rect { y: text_area.y + k as u16, height: 1, ..text_area };
        f.buffer_mut().set_style(row, t.text());
        set_line(f.buffer_mut(), row, &Line::styled(l.as_str(), t.text()));
        // Whoever is picked as a message names them, apart from an `@name` only typed.
        for (_, from, to) in view.mentions.iter().filter(|(line, ..)| *line == top + k) {
            let cells = Rect { x: row.x + *from as u16, width: (to - from) as u16, ..row };
            f.buffer_mut().set_style(cells.intersection(row), t.mention(false));
        }
    }
    // Empty while written in: what Enter does, and the key for a new line here.
    if insert && app.work.draft(pane).is_empty() {
        let row = Rect { height: 1, ..text_area };
        f.render_widget(Paragraph::new(clip(&insert_hint(app), usize::from(row.width))).style(t.faint()), row);
    }
    if insert {
        let x = text_area.x + (view.cursor.1 as u16).min(text_area.width.saturating_sub(1));
        let y = text_area.y + (view.cursor.0 - top) as u16;
        f.set_cursor_position(Position { x, y });
    }
    // Width of what is drawn never exceeds the area: the composer wraps at its width.
    debug_assert!(view.lines.iter().all(|l| width(l) <= usize::from(text_area.width.max(2))));
}

pub(super) use crate::app::model::breadcrumb;

/// The narrowest pane whose title holds a DM peer's photo whole: [`fit`] never reaches its two
/// cells after the border's corner, the blank and the workspace's stripe.
const PHOTO_MIN_WIDTH: u16 = 12;

/// A DM title's chip for its peer `u` in a pane `width` cells wide: with photos, the photo the
/// list's row holds (the same picture, nothing more fetched), else the initials chip.
fn dm_chip(app: &App, u: &User, width: u16) -> Option<Span<'static>> {
    let photo = || app.settings.avatars.then(|| list::photo::chip(app, &u.workspace, &u.id)).flatten();
    peer_chip(width, photo, || avatar_chip(app, &u.workspace, &u.id, u.display_name.line().as_str()))
}

/// A DM title's chip in a pane `width` cells wide: the peer's `photo` where the title holds it
/// whole (it is not asked for otherwise), else the `initials`.
fn peer_chip<'a>(
    width: u16,
    photo: impl FnOnce() -> Option<Span<'a>>,
    initials: impl FnOnce() -> Option<Span<'a>>,
) -> Option<Span<'a>> {
    (width >= PHOTO_MIN_WIDTH).then(photo).flatten().or_else(initials)
}

/// A group DM's count of people, two cells: the list's group chip with avatars, else muted.
fn group_badge(app: &App, c: &Conversation) -> Option<Span<'static>> {
    let ConversationKind::GroupDm { users } = &c.kind else { return None };
    let style = if app.settings.avatars { app.theme.avatar_group() } else { app.theme.muted() };
    Some(Span::styled(format!("{:<2}", crate::group_name::count(users.len())), style))
}

/// What a thread pane is called: `Thread`; beside another pane of the tab on a thread of the same
/// conversation, its first message's author (`⤷ Ivy Moon · #long-threads`), or where that is the
/// other's too, the start of its text.
fn thread_name(app: &App, pane: &Pane) -> String {
    let first = |p: &Pane| {
        let Target::Thread { thread, .. } = p.target else { return None };
        app.work.timeline(p).items.first().filter(|m| m.ts == thread).cloned()
    };
    let others: Vec<_> = app
        .work
        .ids()
        .into_iter()
        .filter_map(|id| app.work.pane(id))
        .filter(|p| !std::ptr::eq(*p, pane) && p.is_thread() && p.target.conversation() == pane.target.conversation())
        .filter(|p| p.target.workspace() == pane.target.workspace())
        .collect();
    let (true, Some(m)) = (!others.is_empty(), first(pane)) else {
        return app.i18n.label(Label::PaneThread).to_string();
    };
    let same = others.iter().any(|p| first(p).is_some_and(|o| o.author == m.author));
    if same {
        let text = m.text.as_str().split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            return clip(&text, 20);
        }
    }
    m.author.as_str().to_string()
}

/// `spans` in `w` cells: the first that does not fit whole is cut with `…` (a blank at its end
/// goes first), and those after it are left out.
fn fit(spans: Vec<Span<'_>>, w: usize) -> Vec<Span<'_>> {
    let mut out = Vec::new();
    let mut used = 0;
    for s in spans {
        let room = w.saturating_sub(used);
        if width(&s.content) <= room {
            used += width(&s.content);
            out.push(s);
            continue;
        }
        // Words that would just fill the room touch the border's dashes: cut, they end in `…`.
        let trimmed = s.content.trim_end();
        let cut = clip(trimmed, if width(trimmed) == room { room.saturating_sub(1) } else { room });
        if !cut.is_empty() {
            out.push(Span::styled(cut, s.style));
        }
        break;
    }
    out
}

/// The divider over `pane`'s composer, joined to its border (`├─ Message #backend ───┤`): where
/// what is written there goes ([`destination`]), and near the most one message sends how many
/// characters it holds ([`counter`]); and the count of messages that came live below a view the
/// user holds, said faintly at the pane's bottom edge: on the divider, or on the border where
/// there is none (then `false`).
fn draw_divider(f: &mut Frame, app: &App, pane: &Pane, (area, divider): (Rect, Option<u16>), focused: bool) -> bool {
    let t = &app.theme;
    let new = new_below(app, pane);
    let new = (new > 0).then(|| format!(" {} ", app.i18n.msg(&Msg::PaneNewBelow { count: new as u64 })));
    let Some(divider) = divider else {
        if let Some(n) = new.filter(|n| width(n) + 4 <= usize::from(area.width)) {
            let nw = width(&n) as u16;
            let at = Rect::new(area.right() - 2 - nw, area.bottom() - 1, nw, 1);
            f.render_widget(Paragraph::new(Span::styled(n, t.faint())), at);
        }
        return false;
    };
    let label = destination(app, pane);
    let w = usize::from(area.width);
    // The count near the limit has room before the words.
    let count = counter(app, pane);
    let count_w = count.as_ref().map_or(0, |(c, _)| width(c) + 1);
    let label = clip(&format!(" {label} "), w.saturating_sub(5 + count_w));
    let new = new.filter(|n| 3 + width(&label) + width(n) + 2 + count_w <= w);
    let new_w = new.as_deref().map_or(0, |n| width(n) + 1);
    let rule = "─".repeat(w.saturating_sub(3 + width(&label) + new_w + count_w));
    // One color, the pane's border's, so the tees join it.
    let style = t.border(focused);
    let mut spans = vec![Span::styled("├─", style), Span::styled(label, style), Span::styled(rule, style)];
    if let Some(n) = new {
        spans.extend([Span::styled(n, t.faint()), Span::styled("─", style)]);
    }
    if let Some((c, look)) = count {
        spans.extend([Span::styled(c, look), Span::styled("─", style)]);
    }
    spans.push(Span::styled("┤", style));
    f.render_widget(Paragraph::new(Line::from(spans)), Rect { y: divider, height: 1, ..area });
    true
}

/// What an empty composer says while it is written in: `Enter sends · Ctrl+J newline`, naming
/// the newline key that works in this terminal (one that needs a keyboard protocol it may not
/// speak is never named), or without the kitty keyboard protocol that `Shift+Enter` sends
/// ([`shift_enter_sends`]); while sending is off, that `Enter` keeps the text.
fn insert_hint(app: &App) -> String {
    if !app.messages_allowed() {
        return app.i18n.label(Label::ComposerSendingOff).to_string();
    }
    shift_enter_sends(app)
        .unwrap_or_else(|| app.i18n.msg(&Msg::ComposerInsertHint { newline: newline_key(app) }).to_string())
}

/// The newline key that works in this terminal (`Ctrl+J`).
fn newline_key(app: &App) -> String {
    let newline = Action::Composer(ComposerAction::Newline);
    super::empty::key_of(app, newline, Ctx::ComposerInsert).unwrap_or_default()
}

/// Without the kitty keyboard protocol a terminal sends `Shift+Enter` as `Enter`, which sends,
/// and slakio cannot tell the two apart: what the composer and the first send's question say of
/// it (`Shift+Enter sends here · Ctrl+J newline`, with the newline key that works). `None` with
/// the protocol on, where `Shift+Enter` is a new line.
pub(super) fn shift_enter_sends(app: &App) -> Option<String> {
    let said = || app.i18n.msg(&Msg::ComposerShiftEnterSends { newline: newline_key(app) }).to_string();
    (!app.keymap.kitty()).then(said)
}

/// From this many characters (90 % of the most one message sends) the composer counts them.
const COUNT_FROM: usize = MESSAGE_MAX / 10 * 9;

/// How many characters `pane`'s composer holds as they are sent (escaped), against the most one
/// message sends (`3,650 / 4,000`): muted from [`COUNT_FROM`], in the warning colour past the
/// most; `None` below. The numbers are grouped as everywhere, in every language.
fn counter(app: &App, pane: &Pane) -> Option<(String, ratatui::style::Style)> {
    let chars = escaped_chars(&app.work.draft(pane).typed());
    if chars < COUNT_FROM {
        return None;
    }
    let look = if chars > MESSAGE_MAX { app.theme.warning() } else { app.theme.muted() };
    Some((format!(" {} / {} ", fmt_count(chars as u64), fmt_count(MESSAGE_MAX as u64)), look))
}

/// Where what `pane`'s composer holds goes, in words: `Message #general`, `Message Minsu Kim`, a
/// thread's `Reply in thread · #general`; with more than one workspace signed in, the workspace's
/// name too (`Message #general · Acme`); a DM's handle where another person of the workspace has
/// the name (`Minsu Kim (@minsu.k)`); `· shared with another organisation` for a conversation
/// shared so. Every name as the list draws it.
fn destination(app: &App, pane: &Pane) -> String {
    let d = app.model.destination(&app.i18n, &pane.target);
    let name = d.named();
    let mut words = match (&d.workspace, pane.is_thread()) {
        (_, true) => app.i18n.msg(&Msg::ComposerReplyTo { name }).to_string(),
        (Some(workspace), false) => {
            app.i18n.msg(&Msg::ComposerMessageIn { name, workspace: workspace.clone() }).to_string()
        }
        (None, false) => app.i18n.msg(&Msg::ComposerMessage { name }).to_string(),
    };
    if let Some(workspace) = d.workspace.filter(|_| pane.is_thread()) {
        words = format!("{words} \u{B7} {workspace}");
    }
    if d.shared {
        words = format!("{words} \u{B7} {}", app.i18n.label(Label::ComposerShared));
    }
    words
}

/// How many messages came below the view `pane` holds since it held it: live, or spliced in by a
/// catch-up.
fn new_below(app: &App, pane: &Pane) -> usize {
    let (Some(since), Some(bottom)) = (pane.fresh.get(), pane.bottom.get()) else { return 0 };
    let (items, seen) = (&app.work.timeline(pane).items, pane.seen.borrow());
    let new = |ts: Ts| ts > since || seen.binary_search(&ts).is_err();
    items.iter().rev().take_while(|m| m.ts > bottom).filter(|m| new(m.ts)).count()
}

/// What `pane`'s empty composer says: how to write (or reply); where it may not be written in,
/// why not; while sending is off, that `Enter` keeps the text.
fn composer_hint(app: &App, pane: &Pane) -> String {
    if let Err(why) = app.can_compose(&pane.target) {
        return app.i18n.msg(&why).to_string();
    }
    if !app.messages_allowed() {
        return app.i18n.label(Label::ComposerSendingOff).to_string();
    }
    let insert_key = super::empty::key_of(app, Action::Pane(PaneAction::Insert), Ctx::PaneNormal);
    insert_key
        .map(|keys| {
            let hint = if pane.is_thread() { Msg::ComposerReplyHint { keys } } else { Msg::ComposerHint { keys } };
            app.i18n.msg(&hint).to_string()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
