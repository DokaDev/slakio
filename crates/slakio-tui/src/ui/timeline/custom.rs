//! A workspace's own emoji in a message's text and its reaction chips ([`crate::images::custom`]):
//! a `:name:` the standard emoji do not know is drawn as the workspace's picture for it, two
//! cells of placeholders ([`graphics::row`], in the picture's id colour) once the terminal holds
//! it; an alias of a standard emoji is drawn as that emoji. Until its picture is there (on its
//! way, or past the frame's share of emoji pictures, [`crate::images::Images::emoji_share`]) it
//! is a small box of two cells ([`STAND_IN`]), its name in its tip, so the text never moves when
//! the picture comes. Everywhere else — pictures off (a terminal that draws none, one inside a
//! multiplexer), the list not there yet, a picture that failed or is on another host — the
//! `:name:` stays text, as before. Only what a frame draws asks for
//! a picture ([`crate::images::Images::look_as`]): a message scrolled away, a pane closed,
//! `:images off`, and its cells are gone with it.

use crate::app::App;
use crate::emoji;
use crate::images::{Look, graphics};
use ratatui::style::Style;
use slakio_core::images::emoji::{Custom, compose_hangul, shortcode};
use slakio_core::model::WorkspaceId;

/// What stands in for an emoji whose picture is not drawn yet (on its way, or past the frame's
/// share of pictures): a small square and a blank, two cells like the picture ([`crate::theme::Theme::emoji_stand_in`]).
pub const STAND_IN: &str = "\u{25AB} ";

/// The runs `text` (in `style`) is drawn as in workspace `ws`: the text as it is, but for each
/// `:name:` of the workspace's own emoji that can be drawn (as its picture, or the standard
/// emoji it is an alias of), or, for a name the workspace's list lacks, of the picture its
/// message gives an address for (`given`: name and address, as another workspace's emoji).
pub fn runs(app: &App, ws: &WorkspaceId, text: &str, style: Style, given: &[(String, String)]) -> Vec<(String, Style)> {
    runs_named(app, ws, text, style, given).into_iter().map(|(run, _)| run).collect()
}

/// [`runs`], each run drawn as a picture with the name of its emoji.
pub fn runs_named(
    app: &App,
    ws: &WorkspaceId,
    text: &str,
    style: Style,
    given: &[(String, String)],
) -> Vec<((String, Style), Option<String>)> {
    let mut out: Vec<((String, Style), Option<String>)> = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(':') {
        plain.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        // A name written in decomposed Hangul jamo is looked up as its syllables.
        let written = after.find(':').map(|e| &after[..e]);
        let name = written.map(compose_hangul).filter(|n| shortcode(n));
        match name.as_deref().and_then(|n| drawn(app, ws, n, style, given)) {
            Some((mut run, picture)) => {
                if !plain.is_empty() {
                    out.push(((std::mem::take(&mut plain), style), None));
                }
                rest = &after[written.unwrap_or_default().len() + 1..];
                if picture {
                    rest = after_picture(rest);
                } else if let Some((toned, past)) = toned(app, ws, name.as_deref().unwrap_or_default(), rest) {
                    (run.0, rest) = (toned.to_string(), past);
                }
                out.push((run, name.filter(|_| picture).map(String::from)));
            }
            None => {
                plain.push(':');
                rest = after;
            }
        }
    }
    plain.push_str(rest);
    if !plain.is_empty() || out.is_empty() {
        out.push(((plain, style), None));
    }
    out
}

/// `rest`, the text right after a picture, without what would only spoil it: a skin tone
/// (`:skin-tone-2:` to `-6:`, which a picture has no way to take) and the marks that join the
/// character before them (a combining accent, a variation selector), which would join the
/// picture's last cell and blank it.
fn after_picture(rest: &str) -> &str {
    let rest = (rest.strip_prefix(":skin-tone-"))
        .and_then(|r| r.strip_prefix(['2', '3', '4', '5', '6']))
        .and_then(|r| r.strip_prefix(':'))
        .unwrap_or(rest);
    rest.trim_start_matches(|c: char| c != '\n' && unicode_width::UnicodeWidthChar::width(c) == Some(0))
}

/// The standard emoji the alias `name` of workspace `ws` stands for, in the skin tone `rest` (the
/// text right after it) starts with (`:skin-tone-2:` to `-6:`), and the text past the tone.
fn toned<'a>(app: &App, ws: &WorkspaceId, name: &str, rest: &'a str) -> Option<(&'static str, &'a str)> {
    let tone = rest.strip_prefix(":skin-tone-")?;
    let digit = tone.chars().next().filter(|d| ('2'..='6').contains(d))?;
    let past = tone[1..].strip_prefix(':')?;
    let Some(Custom::Standard(standard)) = app.images.customs.get(ws, name) else { return None };
    emoji::get(&format!("{standard}::skin-tone-{digit}")).map(|e| (e, past))
}

/// The address of the picture `:name:` of workspace `ws` is drawn as: one of the workspace's
/// own, or, only once the list says the name is none of them, the one its message gives
/// (`given`). `None` for a standard emoji, an alias of one, or a name with no picture.
pub fn address<'a>(app: &'a App, ws: &WorkspaceId, name: &str, given: &'a [(String, String)]) -> Option<&'a str> {
    if emoji::get(name).is_some() {
        return None;
    }
    match app.images.customs.get(ws, name) {
        Some(Custom::Picture(address)) => Some(address.as_str()),
        Some(Custom::Standard(_)) => None,
        None if app.images.customs.listed(ws) => given.iter().find(|(n, _)| n == name).map(|g| g.1.as_str()),
        None => None,
    }
}

/// What `:name:` is drawn as in workspace `ws`, when it is one of the workspace's own emoji that
/// can be drawn now (`true`: as its picture, or until it is there the box standing in for it, on
/// the run's background where it has one), or one the list lacks whose message gives its
/// address (`given`).
fn drawn(
    app: &App,
    ws: &WorkspaceId,
    name: &str,
    style: Style,
    given: &[(String, String)],
) -> Option<((String, Style), bool)> {
    if emoji::get(name).is_some() {
        return None;
    }
    if let Some(Custom::Standard(standard)) = app.images.customs.get(ws, name) {
        return emoji::get(standard).map(|e| ((e.to_string(), style), false));
    }
    match app.images.look_emoji_in_share(ws, address(app, ws, name, given)?) {
        Some(Look::Ready { id, cols: 2, rows: 1 }) => {
            let mut cells = Style::default().fg(graphics::color(id));
            cells.bg = style.bg;
            Some(((graphics::row(0, 2), cells), true))
        }
        // On its way or past the share: the box, as wide as the picture.
        None | Some(Look::Pending) if app.images.on => {
            let mut stand_in = app.theme.emoji_stand_in();
            stand_in.bg = style.bg.or(stand_in.bg);
            Some(((STAND_IN.to_string(), stand_in), true))
        }
        _ => None,
    }
}
