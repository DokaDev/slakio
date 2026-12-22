//! What a terminal shows once frames are written to it, cell by cell as Ratatui's crossterm
//! backend writes them, with each emoji as wide as slakio counts it.

use super::scripted::Scripted;

/// What a terminal that draws each emoji as wide as slakio counts it (an emoji with a variation
/// selector, a keycap or a flag two cells, as every terminal tried does) shows once `frames`
/// are written in turn, as Ratatui's crossterm backend writes them: a cursor move only where a
/// cell does not follow the one written just before. The cells where it differs from the last
/// frame: (x, y, shown, meant).
pub fn terminal_differs(frames: &[ratatui::buffer::Buffer]) -> Vec<(u16, u16, String, String)> {
    use slakio_tui::text::width;
    let area = frames[0].area;
    let mut shown = vec![vec![" ".to_string(); usize::from(area.width) + 4]; usize::from(area.height)];
    let mut prev = ratatui::buffer::Buffer::empty(area);
    for next in frames {
        let (mut cursor, mut last): ((u16, u16), Option<(u16, u16)>) = ((0, 0), None);
        for (x, y, cell) in prev.diff(next) {
            if last != Some((x.wrapping_sub(1), y)) {
                cursor = (x, y);
            }
            let w = width(cell.symbol()).max(1) as u16;
            let row = &mut shown[usize::from(cursor.1)];
            // Half of a wide character written over leaves the other half blank.
            let (from, past) = (usize::from(cursor.0), usize::from(cursor.0 + w));
            if row[from].is_empty() && from > 0 {
                row[from - 1] = " ".to_string();
            }
            if row[past].is_empty() {
                row[past] = " ".to_string();
            }
            row[from] = cell.symbol().to_string();
            for k in 1..w {
                row[usize::from(cursor.0 + k)] = String::new();
            }
            cursor.0 += w;
            last = Some((x, y));
        }
        prev = next.clone();
    }
    let mut out = Vec::new();
    for y in 0..area.height {
        let mut x = 0;
        while x < area.width {
            let meant = prev[(x, y)].symbol();
            let got = &shown[usize::from(y)][usize::from(x)];
            if got != meant {
                out.push((x, y, got.clone(), meant.to_string()));
            }
            x += (width(meant) as u16).max(1);
        }
    }
    out
}

/// The frame drawn now, as Ratatui hands it to the terminal (with the cells it leaves alone).
pub fn drawn(s: &Scripted) -> ratatui::buffer::Buffer {
    let (w, h) = (s.d.app.size.width, s.d.app.size.height);
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
    t.draw(|f| slakio_tui::ui::draw(f, &s.d.app, s.d.now)).unwrap().buffer.clone()
}
