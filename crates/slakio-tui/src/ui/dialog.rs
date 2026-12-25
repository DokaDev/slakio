//! A question over the dimmed screen, two answers below it; the safe one has the focus.
//!
//! ```text
//! ╭ Quit slakio? ─────────────────────────────╮
//! │ A message you wrote has not been sent.     │
//! │                                            │
//! │            [ Stay ]   [ Quit ]             │
//! ╰────────────────────── Enter Stay · y Quit ─╯
//! ```

mod delete;
mod send;

use super::modal;
use crate::app::App;
use crate::app::dialog::Question;
use crate::text::{clip_name, wrap};
use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use slakio_core::i18n::{Label, Msg};
use std::time::Instant;

/// The glyphs the icons question shows (the view switcher's and the list's).
const PREVIEW: &str = "\u{F02DC}  \u{F0361}  \u{F009A}  \u{F0219}  \u{F05E1}  \u{F033E}  \u{F0339}";

/// Between the two answers.
const GAP: &str = "   ";

pub(super) fn draw(f: &mut Frame, app: &App, area: Rect, now: Instant) {
    let t = &app.theme;
    let Some(d) = app.dialog else { return };
    if d.question == Question::Delete {
        return delete::draw(f, app, area, now);
    }
    let (title, text, no, yes) = match d.question {
        Question::Quit | Question::QuitConfirm => {
            (Label::DialogQuitTitle, quit_text(app, d.question), Label::DialogQuitNo, Label::DialogQuitYes)
        }
        Question::Icons => {
            (Label::DialogIconsTitle, Label::DialogIconsText, Label::DialogIconsNo, Label::DialogIconsYes)
        }
        Question::Clear => {
            (Label::DialogClearTitle, Label::DialogClearText, Label::DialogClearNo, Label::DialogClearYes)
        }
        Question::Open => (Label::DialogOpenTitle, Label::DialogOpenTitle, Label::DialogOpenNo, Label::DialogOpenYes),
        Question::Browser => {
            (Label::DialogBrowserTitle, Label::DialogBrowserTitle, Label::DialogBrowserNo, Label::DialogBrowserYes)
        }
        Question::File => (Label::DialogFileTitle, Label::DialogFileTitle, Label::DialogFileNo, Label::DialogFileYes),
        // A question whose yes sends: its text says where the message goes (below).
        q => {
            let Some((title, no, yes)) = send::labels(q) else { return };
            (title, title, no, yes)
        }
    };
    let (no, yes) = (app.i18n.label(no).to_string(), app.i18n.label(yes).to_string());
    let w = area.width.saturating_sub(4).min(60);
    let inner_w = usize::from(w.saturating_sub(4)).max(8);
    let text = match send::text(app, d.question) {
        Some(text) => text,
        None => asked(app, d.question, text, inner_w),
    };
    let mut lines: Vec<Line> = wrap(&text, inner_w, 6).0.into_iter().map(|l| Line::styled(l, t.text())).collect();
    // The first send, without the kitty keyboard protocol: `Shift+Enter` sends too.
    if d.question == Question::FirstSend
        && let Some(said) = super::work::shift_enter_sends(app)
    {
        lines.extend(wrap(&said, inner_w, 2).0.into_iter().map(|l| Line::styled(l, t.warning())));
    }
    if d.question == Question::Icons {
        lines.push(Line::default());
        lines.push(Line::styled(PREVIEW, t.bold()).alignment(Alignment::Center));
        lines.push(Line::default());
        let later = app.i18n.label(Label::DialogIconsLater);
        lines.extend(wrap(&later, inner_w, 3).0.into_iter().map(|l| Line::styled(l, t.muted())));
    }
    // An `Enter` that came too soon to be a new press: what to do, where the blank line is.
    lines.push(match d.dropped {
        true => {
            Line::styled(app.i18n.label(Label::DialogSendHeld).to_string(), t.warning()).alignment(Alignment::Center)
        }
        false => Line::default(),
    });
    // Short of room the blank lines go, never the answers.
    if lines.len() + 3 > usize::from(area.height) {
        lines.retain(|l| !l.spans.is_empty());
    }
    let hovered = app.hovered_answer();
    let button = |label: &str, answer: bool| {
        let style = t.answer(d.yes == answer, hovered == Some(answer));
        Span::styled(format!("[ {label} ]"), style)
    };
    let (no_button, yes_button) = (button(&no, false), button(&yes, true));
    let widths = [no_button.width() as u16, yes_button.width() as u16];
    let buttons_at = lines.len() as u16;
    lines.push(Line::from(vec![no_button, Span::raw(GAP), yes_button]).alignment(Alignment::Center));
    let h = (lines.len() as u16 + 2).min(area.height);
    let rect = Rect::new(area.x + (area.width - w) / 2, area.y + area.height.saturating_sub(h) / 2, w, h);
    let footer = match d.question.sends() {
        // Only `Enter` sends, and `Esc` goes back; the focus keys answer nothing, and typing
        // (`y`, `n` too) goes back to the text.
        true => Msg::DialogSendKeys { no: no.clone(), yes: yes.clone() },
        false => Msg::DialogKeys { no: no.clone(), yes: yes.clone() },
    };
    let footer = app.i18n.msg(&footer).to_string();
    let inner = modal(f, app, rect, &app.i18n.label(title), &footer);
    let inner = Rect { x: inner.x + 1, width: inner.width.saturating_sub(2), ..inner };
    f.render_widget(Paragraph::new(lines), inner);
    let (no, yes) = spots(inner, buttons_at, widths);
    app.note_answers(no, yes, now);
}

/// Why the question whether to quit (`q`) is asked.
fn quit_text(app: &App, q: Question) -> Label {
    match q {
        Question::QuitConfirm => Label::DialogQuitConfirmText,
        // Nothing is waiting to be sent, but a deletion is on its way.
        _ if !app.unsent() => Label::DialogQuitDeleting,
        _ => Label::DialogQuitText,
    }
}

/// The question whether to quit in words alone, its keys before why it is asked (a small terminal cuts
/// the end); `None` for any other `q`.
pub(super) fn quit_in_words(app: &App, q: Question) -> Option<String> {
    if !matches!(q, Question::Quit | Question::QuitConfirm) {
        return None;
    }
    let label = |l| app.i18n.label(l).to_string();
    let keys = Msg::DialogKeys { no: label(Label::DialogQuitNo), yes: label(Label::DialogQuitYes) };
    Some(format!("{} {}\n{}", label(Label::DialogQuitTitle), app.i18n.msg(&keys), label(quit_text(app, q))))
}

/// Where the two answers, `widths` cells wide, are drawn on row `y` of `inner`: centred as
/// [`Paragraph`] centres them, and cut where it cuts them.
fn spots(inner: Rect, y: u16, [no, yes]: [u16; 2]) -> (Rect, Rect) {
    let x = inner.x + (inner.width / 2).saturating_sub((no + GAP.len() as u16 + yes) / 2);
    let at = |x, w| Rect::new(x, inner.y + y, w, 1).intersection(inner);
    (at(x, no), at(x + no + GAP.len() as u16, yes))
}

/// What question `q` says (`text` when it says nothing more of its own): a link asked about, what
/// its text says and the host it really goes to; a Slack link that does not open here, why not;
/// a file just saved, its name and its folder.
fn asked(app: &App, q: Question, text: Label, inner_w: usize) -> String {
    match app.opening().filter(|_| q == Question::Open) {
        // The real host first, cut from its start so its end (whose it is) always shows.
        Some(o) => {
            let host = crate::opener::host_tail(&o.host, inner_w.saturating_sub(2));
            app.i18n.msg(&Msg::DialogOpenText { said: o.said.clone(), host }).to_string()
        }
        // A Slack link that does not open here: why not.
        None => match app.offered().filter(|_| q == Question::Browser) {
            Some(o) => app.i18n.msg(&o.why).to_string(),
            // A file just saved: its name and its folder (the folder's end kept).
            None => match app.saved_file().filter(|_| q == Question::File) {
                Some(path) => {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let folder = path.parent().map(|d| d.display().to_string()).unwrap_or_default();
                    let folder = crate::opener::host_tail(&folder, inner_w.saturating_sub(4));
                    app.i18n.msg(&Msg::DialogFileText { name: clip_name(&name, inner_w), folder }).to_string()
                }
                None => app.i18n.label(text).to_string(),
            },
        },
    }
}
