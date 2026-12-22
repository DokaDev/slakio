//! Drawing a frame of [`App`]. Without a backend: the sign-in screen ([`signin`]) and the status
//! line. With
//! one: the shell — the list panel (navigation: the workspace, the views, the list) and the work
//! area — over the status line (see [`crate::screen`] for the geometry), or, on a terminal too small for it, only how much room it needs. Popups
//! go on top: the which-key popup above the status line, the keyboard help, the command palette
//! and a question over the dimmed screen.
//!
//! * [`list`], [`work`] — the two regions; [`navbar`] — the list panel's workspace chip and
//!   view switcher (and [`switcher`], the workspace switcher); [`tabbar`] — the work area's
//!   tabs, when there are two or more; [`timeline`] — a pane's messages;
//!   [`statusline`] — the bottom line with its hints; [`empty`] — empty states that list keys;
//!   [`guide`], [`help`], [`palette`], [`dialog`], [`settings`], [`emoji_pick`], [`mention`] —
//!   the popups; [`tips`] — the
//!   tip over what the pointer rests on, under them.
//!
//! Names and messages drawn here are remote text ([`slakio_core::sanitize::Remote`]): it can
//! only be drawn through the sanitiser (`line()`, `block()`), never as it came. A test keeps
//! `Remote::unsanitized` out of this module.

pub mod activity;
mod dialog;
mod echoes;
mod emoji_pick;
mod empty;
mod files;
mod guide;
mod help;
mod hover;
mod list;
mod mention;
mod menu;
mod navbar;
mod palette;
mod picker;
mod search;
mod settings;
mod signin;
mod statusline;
mod switcher;
mod tabbar;
pub mod timeline;
mod tips;
mod todos;
mod work;

use crate::app::Layer;
use crate::app::shell::{Region, View};
use crate::app::{App, Focus};
use crate::avatar;
use crate::screen;
use crate::text::clip;
use crate::theme::Selection;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::symbols::border;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};
use slakio_core::i18n::{Label, Localized, Msg};
use slakio_core::model::{Presence, UserId, WorkspaceId};
use std::time::Instant;

/// Draw the whole screen at `now` (notices that ran out are not drawn). Where the work area is
/// not drawn, or a popup is over it, its panes' things are forgotten as drawn ([`forget_drawn`]).
pub fn draw(f: &mut Frame, app: &App, now: Instant) {
    let area = f.area();
    f.buffer_mut().set_style(area, app.theme.base());
    app.tips.list.borrow_mut().clear();
    let [body, status] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area);
    // Before the first sign-in, or over the app (`:login`).
    if let Some(state) = app.sign_in() {
        forget_drawn(app);
        signin::draw(f, app, body, state);
    } else if app.backend.is_none() {
        forget_drawn(app);
        draw_welcome(f, app, body);
    } else if screen::too_small(area) {
        forget_drawn(app);
        draw_too_small(f, app, area);
        return;
    } else {
        let (layout, views) = app.frame_with_views();
        let a = layout.areas;
        if let Some(l) = a.list {
            list::draw(f, app, l);
            navbar::draw(f, app, l);
        }
        work::draw(f, app, &layout, &views, now);
        if let Some(bar) = app.tab_bar() {
            tabbar::draw(f, app, &bar);
        }
        tips::draw_hover(f, app);
    }
    statusline::draw(f, app, status, now);
    // The popups bottom up, in the order the keys and the mouse follow; the palette and the
    // which-key popup only on top.
    let layers = app.layers(Some(now));
    // What a popup is over is not seen as it is: once drawn without one, it counts as just come.
    // The list of emoji never covers a Send button, which a press beside the list presses.
    if layers == [Layer::Mention] && app.emoji_offered().is_some() {
        app.work.ids().into_iter().filter_map(|id| app.work.pane(id)).for_each(crate::app::pane::Pane::forget_tips);
    } else if !layers.is_empty() {
        forget_drawn(app);
    }
    for (i, layer) in layers.iter().enumerate().rev() {
        let top = i == 0;
        match layer {
            Layer::WhichKey if top => {
                app.theme.dim_area(f.buffer_mut(), body);
                guide::draw(f, app, body);
            }
            Layer::Palette if top && !screen::too_small(area) => {
                // The whole screen dims, the mode badge stays; the palette goes on top.
                app.theme.dim_area(f.buffer_mut(), area);
                statusline::badge(f, app, status);
                palette::draw(f, app);
            }
            Layer::Settings => {
                app.theme.dim_area(f.buffer_mut(), body);
                settings::draw(f, app, body);
            }
            Layer::Help => {
                app.theme.dim_area(f.buffer_mut(), body);
                help::draw(f, app, body);
            }
            Layer::Dialog => {
                app.theme.dim_area(f.buffer_mut(), area);
                dialog::draw(f, app, body);
            }
            Layer::EmojiPick if !screen::too_small(area) => {
                app.theme.dim_area(f.buffer_mut(), area);
                statusline::badge(f, app, status);
                emoji_pick::draw(f, app, now);
            }
            Layer::Search if !screen::too_small(area) => {
                app.theme.dim_area(f.buffer_mut(), area);
                statusline::badge(f, app, status);
                search::draw(f, app);
            }
            Layer::Switcher if !screen::too_small(area) => switcher::draw(f, app),
            // Nothing dims: what is written under it goes on.
            Layer::Mention => mention::draw(f, app, now),
            Layer::Links | Layer::Files => {
                app.theme.dim_area(f.buffer_mut(), body);
                if *layer == Layer::Links { picker::draw(f, app, body) } else { files::draw(f, app) }
            }
            Layer::Menu => menu::draw(f, app),
            Layer::Reactions => tips::draw_detail(f, app, body),
            Layer::WhichKey | Layer::Palette | Layer::EmojiPick | Layer::Search | Layer::Switcher => {}
        }
    }
}

/// Nothing of the work area is on screen, or a popup is over it: where its panes' Send buttons,
/// chips and strips were is forgotten, so the frame that shows them again counts them as just
/// come or moved (a click on one just after does nothing).
fn forget_drawn(app: &App) {
    for pane in app.work.ids().into_iter().filter_map(|id| app.work.pane(id)) {
        pane.forget_drawn();
    }
}

fn draw_welcome(f: &mut Frame, app: &App, area: Rect) {
    use crate::action::{Action, AppAction, HelpAction};
    use crate::keymap::Ctx;
    let t = &app.theme;
    let content = empty::Content {
        headline: Some((Localized::verbatim("slakio").to_string(), t.current())),
        sentence: Some(app.i18n.label(Label::WelcomeStatus).to_string()),
        keys: empty::Content::keys(
            app,
            Ctx::Root,
            &[(Action::App(AppAction::Quit), Label::EmptyQuit), (Action::Help(HelpAction::Open), Label::EmptyHelp)],
        ),
        tip: Some(app.i18n.label(Label::EmptyDemo).to_string()),
    };
    content.draw_centered(f, app, area);
}

/// A popup box: cleared, on the surface color, with a title and, at the bottom right, a footer
/// (its keys). Hands back the inside.
fn modal(f: &mut Frame, app: &App, rect: Rect, title: &str, footer: &str) -> Rect {
    let t = &app.theme;
    clear_box(f, rect);
    f.buffer_mut().set_style(rect, t.surface());
    let w = usize::from(rect.width);
    let title = clip(&format!(" {title} "), w.saturating_sub(4));
    // Cut once, to what fits between the corners and a dash on each side.
    let footer = if footer.is_empty() { String::new() } else { clip(&format!(" {footer} "), w.saturating_sub(4)) };
    let mut block = Block::bordered()
        .border_set(border::ROUNDED)
        .border_style(t.border(true))
        .title(Line::from(Span::styled(title, t.bold())));
    if !footer.is_empty() {
        block = block.title_bottom(Line::from(Span::styled(footer, t.muted())).right_aligned());
    }
    f.render_widget(block, rect);
    screen::inner(rect)
}

/// Clear `rect` for a box over what is drawn. A wide character the box's left edge cuts is
/// blanked first: a terminal draws a wide character whole, over the border's cell. One the right
/// edge cuts starts inside the box, so the clear takes it, and the cells it covers past the edge
/// are already blank (a buffer resets them when it writes the character). A picture's cell stays
/// as it is (it is one column wide, so never cut).
fn clear_box(f: &mut Frame, rect: Rect) {
    let buf = f.buffer_mut();
    let rect = rect.intersection(buf.area);
    let edge = rect.left();
    for y in rect.top()..rect.bottom() {
        // A character starts at most three columns before the edge it goes past.
        for x in edge.saturating_sub(3).max(buf.area.left())..edge {
            let sym = buf[(x, y)].symbol();
            let end = x + crate::text::width(sym) as u16;
            if end > edge && !crate::images::graphics::is_placeholder(sym) {
                for c in x..end.min(buf.area.right()) {
                    buf[(c, y)].set_symbol(" ");
                }
            }
        }
    }
    f.render_widget(Clear, rect);
}

fn draw_too_small(f: &mut Frame, app: &App, area: Rect) {
    let msg = Msg::ScreenTooSmall {
        width: area.width.to_string(),
        height: area.height.to_string(),
        min_width: screen::MIN_WIDTH.to_string(),
        min_height: screen::MIN_HEIGHT.to_string(),
    };
    let text = app.i18n.msg(&msg).to_string();
    f.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }).style(app.theme.muted()), area);
}

/// A region's frame: rounded, its border marking the focus.
fn frame<'a>(app: &App, region: Region, title: &str) -> Block<'a> {
    let focused = matches!(
        (region, app.focus()),
        (Region::List, Focus::List | Focus::ViewSwitcher) | (Region::Work, Focus::Pane(_) | Focus::Work)
    );
    panel(app, focused, Line::from(title_span(app, title, focused)))
}

/// A panel: rounded, the focus shown by its border (accent) and its title (bold) and nothing
/// else. The title has a style of its own, never the border's.
fn panel<'a>(app: &App, focused: bool, title: Line<'a>) -> Block<'a> {
    Block::bordered().border_set(border::ROUNDED).border_style(app.theme.border(focused)).title(title)
}

/// A title ` text ` in the style of a focused (or not) panel; empty text gives no title.
fn title_span(app: &App, text: &str, focused: bool) -> Span<'static> {
    if text.is_empty() {
        return Span::raw("");
    }
    Span::styled(format!(" {text} "), app.theme.title(focused))
}

/// The name of a view (the view switcher, the breadcrumb).
pub(crate) fn view_label(view: View) -> Label {
    view.label()
}

/// A person's presence mark: `●` active, `○` away, `◐` in do not disturb; none while
/// unknown. One set of one weight, icons or not; told apart by shape, so it reads without
/// color.
fn presence_mark(p: Presence) -> Option<(&'static str, Presence)> {
    let mark = match p {
        Presence::Active => "●",
        Presence::Away => "○",
        Presence::Dnd => "◐",
        Presence::Unknown => return None,
    };
    Some((mark, p))
}

/// A person's avatar chip: their initials on their color ([`crate::avatar`]); `None` with
/// avatars off. `name` is the sanitised name drawn beside it; `ws` is the workspace it is seen
/// from.
fn avatar_chip(app: &App, ws: &WorkspaceId, id: &UserId, name: &str) -> Option<Span<'static>> {
    if !app.settings.avatars {
        return None;
    }
    let handle = || app.model.user(ws, id).map(|u| u.name.line().as_str().to_string()).unwrap_or_default();
    Some(Span::styled(avatar::initials(name, handle), app.theme.avatar(avatar::slot(id))))
}

/// The cells after the wide character drawn at `(x, y)`, `w` cells wide, left to the terminal:
/// never written on their own. Ratatui writes the second cell of an emoji with a variation
/// selector (U+2764 U+FE0F, a keycap) right after it, for terminals that draw it one cell
/// wide; every terminal tried draws it two (as [`crate::text::width`] counts it), so that write lands a cell
/// too far right and shifts the rest of the row. The cursor moves past the skipped cells instead.
pub(crate) fn wide_tail(buf: &mut ratatui::buffer::Buffer, x: u16, y: u16, w: u16) {
    for k in 1..w {
        if let Some(cell) = buf.cell_mut((x + k, y)) {
            cell.diff_option = ratatui::buffer::CellDiffOption::Skip;
        }
    }
}

/// `line` on the first row of `area`, cut at its right edge: each grapheme at the cells
/// [`crate::text::width`] counts, a wide one's cells after its first left to the terminal
/// ([`wide_tail`]), so an emoji with a variation selector (a heart, a keycap) moves nothing after
/// it. For a row that may hold such an emoji, where a [`Paragraph`] would place it one cell.
pub(crate) fn set_line(buf: &mut ratatui::buffer::Buffer, area: Rect, line: &Line) {
    use unicode_segmentation::UnicodeSegmentation;
    if area.height == 0 {
        return;
    }
    let mut x = area.x;
    for span in &line.spans {
        let style = line.style.patch(span.style);
        for g in span.content.graphemes(true) {
            let w = crate::text::width(g) as u16;
            if x + w > area.right() {
                return;
            }
            buf.set_stringn(x, area.y, g, usize::from(w), style);
            wide_tail(buf, x, area.y, w);
            x += w;
        }
    }
}

/// Nerd Font glyph `g` at `(x, y)` in its two-cell slot: one cell whose symbol is the glyph and a
/// blank, the cell after it blank and never written on its own. A terminal that draws the glyph
/// two cells wide covers just its slot (the text after it is placed by a cursor move); one that
/// draws it narrow clears the slot's second cell.
pub(crate) fn glyph_cell(buf: &mut ratatui::buffer::Buffer, x: u16, y: u16, g: &str, style: ratatui::style::Style) {
    let area = buf.area;
    if x + 1 >= area.right() || y >= area.bottom() {
        return;
    }
    buf[(x, y)].set_symbol(&format!("{g} ")).set_style(style);
    buf[(x + 1, y)].set_symbol(" ").set_style(style);
}

/// The pill of count `n` (` 3 `, ` 99+ `).
fn count_pill(n: u32) -> String {
    if n > 99 { " 99+ ".to_string() } else { format!(" {n} ") }
}

/// Paint the selection over a whole row; its first cell is the gutter.
fn highlight(f: &mut Frame, app: &App, row: Rect, how: Selection) {
    app.theme.paint_selection(f.buffer_mut(), row, how);
}

/// What could not be loaded (`label`, muted), and below it the key that asks again when asking
/// again may help now (`retry`), drawn as every other key hint.
fn failed_text(app: &App, label: Label, retry: bool) -> ratatui::text::Text<'static> {
    let t = &app.theme;
    let mut lines = vec![ratatui::text::Line::styled(app.i18n.label(label).to_string(), t.muted())];
    if let Some(keys) = retry_key(app).filter(|_| retry) {
        let hint = app.i18n.msg(&Msg::RetryHint { keys: keys.clone() }).to_string();
        let (before, after) = hint.split_once(keys.as_str()).unwrap_or(("", hint.as_str()));
        lines.push(ratatui::text::Line::from(vec![
            ratatui::text::Span::styled(before.to_string(), t.muted()),
            ratatui::text::Span::styled(keys.clone(), t.key()),
            ratatui::text::Span::styled(after.to_string(), t.muted()),
        ]));
    }
    ratatui::text::Text::from(lines)
}

/// The keys of `:retry` where the shell's keys work.
pub(crate) fn retry_key(app: &App) -> Option<String> {
    empty::key_of(app, crate::action::Action::App(crate::action::AppAction::Retry), crate::keymap::Ctx::Shell)
}
