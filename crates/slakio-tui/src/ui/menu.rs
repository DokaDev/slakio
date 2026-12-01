//! The menu of a message's actions (`m m`, a right-click on a message): a small box hanging
//! from the message's first row, each row the action's key after `m` and its label; the cursor
//! row drawn as the selection.
//!
//! ```text
//! ╭ Message actions ─────────────╮
//! │ 1      ee  :+1:               │   ee = the emoji's glyph (two cells)
//! │ e      React to message…     │
//! │ Enter  Open the thread       │
//! ╰─ j/k move · Enter run · Esc close ╯
//! ```

use super::modal;
use crate::app::App;
use crate::text::{clip, width};
use crate::theme::Selection;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use slakio_core::i18n::Label;

pub(super) fn draw(f: &mut Frame, app: &App) {
    let t = &app.theme;
    let (Some(m), Some((rect, _))) = (app.message_menu(), app.menu_rects()) else { return };
    let label = |l: Label| app.i18n.label(l).to_string();
    let footer =
        format!("j/k {} · Enter {} · Esc {}", label(Label::HintMove), label(Label::HintRun), label(Label::HintClose));
    let inner = modal(f, app, rect, &label(Label::MenuTitle), &footer);
    let rows = app.menu_rows();
    let key_w = rows.iter().map(|(k, _)| width(k)).max().unwrap_or(1);
    let shown = usize::from(inner.height);
    let top = app.menu_top(shown);
    for (r, (i, (key, text))) in rows.iter().enumerate().skip(top).take(shown).enumerate() {
        let row = Rect { y: inner.y + r as u16, height: 1, ..inner };
        let room = usize::from(row.width).saturating_sub(key_w + 3);
        let line = Line::from(vec![
            Span::raw(" "),
            Span::styled(format!("{key:<key_w$}"), t.key()),
            Span::raw("  "),
            Span::styled(clip(text, room), t.text()),
        ]);
        // A quick reaction may be a heart or a keycap: placed by the cells it takes.
        super::set_line(f.buffer_mut(), row, &line);
        if i == m.cursor {
            t.paint_selection(f.buffer_mut(), row, Selection::Focused);
        }
    }
}
