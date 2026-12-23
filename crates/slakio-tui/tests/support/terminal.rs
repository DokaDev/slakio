//! What a terminal shows once frames are written to it, byte by byte as the binary's own backend
//! writes them, with each emoji as wide as slakio counts it.

use super::scripted::Scripted;
use ratatui::backend::{Backend, CrosstermBackend};
use ratatui::buffer::Buffer;
use slakio_tui::text::width;
use slakio_tui::wide::Roomy;
use unicode_segmentation::UnicodeSegmentation;

/// What a terminal that draws each emoji as wide as slakio counts it (an emoji with a variation
/// selector, a keycap or a flag two cells, as every terminal tried does) shows once `frames`
/// are written in turn, as the binary writes them ([`Roomy`] over Ratatui's crossterm backend).
/// The cells where it differs from the last frame: (x, y, shown, meant).
pub fn terminal_differs(frames: &[Buffer]) -> Vec<(u16, u16, String, String)> {
    let area = frames[0].area;
    let mut shown = vec![vec![" ".to_string(); usize::from(area.width) + 4]; usize::from(area.height)];
    let mut prev = Buffer::empty(area);
    for next in frames {
        let mut bytes = Vec::new();
        Roomy(CrosstermBackend::new(&mut bytes)).draw(prev.diff(next).into_iter()).unwrap();
        write(&mut shown, std::str::from_utf8(&bytes).unwrap());
        prev = next.clone();
    }
    let mut out = Vec::new();
    for y in 0..area.height {
        let mut x = 0;
        while x < area.width {
            let meant = prev[(x, y)].symbol();
            let mut at = usize::from(x);
            for g in meant.graphemes(true) {
                let got = &shown[usize::from(y)][at];
                if got != g {
                    out.push((at as u16, y, got.clone(), g.to_string()));
                }
                at += width(g);
            }
            x += (width(meant) as u16).max(1);
        }
    }
    out
}

/// `bytes` written to the cells of `rows`: a wide character's cells after its first are empty, and
/// half of one written over leaves the other half blank.
fn write(rows: &mut [Vec<String>], bytes: &str) {
    let ((mut x, mut y), mut rest) = ((0, 0), bytes);
    while !rest.is_empty() {
        if let Some(sequence) = rest.strip_prefix("\u{1b}[") {
            let end = sequence.find(|c: char| c.is_ascii_alphabetic()).unwrap();
            if sequence[end..].starts_with('H') {
                let (row, column) = sequence[..end].split_once(';').unwrap();
                (x, y) = (column.parse::<usize>().unwrap() - 1, row.parse::<usize>().unwrap() - 1);
            }
            rest = &sequence[end + 1..];
            continue;
        }
        let (text, after) = rest.split_at(rest.find('\u{1b}').unwrap_or(rest.len()));
        for g in text.graphemes(true) {
            let (row, w) = (&mut rows[y], width(g).max(1));
            if row[x].is_empty() && x > 0 {
                row[x - 1] = " ".to_string();
            }
            if row[x + w].is_empty() {
                row[x + w] = " ".to_string();
            }
            row[x] = g.to_string();
            row[x + 1..x + w].fill(String::new());
            x += w;
        }
        rest = after;
    }
}

/// The frame drawn now, as Ratatui hands it to the terminal (with the cells it leaves alone).
pub fn drawn(s: &Scripted) -> Buffer {
    let (w, h) = (s.d.app.size.width, s.d.app.size.height);
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
    t.draw(|f| slakio_tui::ui::draw(f, &s.d.app, s.d.now)).unwrap().buffer.clone()
}
