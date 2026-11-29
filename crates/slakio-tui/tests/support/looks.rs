//! The colours of the screen as a person sees them: the WCAG contrast of two colours, and the
//! themes that draw with 24-bit colours (every built-in one, and a theme file of the user's own).
//! Shared by the flow test files (`#[path]`), each of which uses part of it.

#![allow(dead_code, reason = "each test file uses a part of it")]

/// WCAG 2 relative luminance of an RGB colour.
pub fn luminance(c: ratatui::style::Color) -> f64 {
    let ratatui::style::Color::Rgb(r, g, b) = c else { panic!("{c:?} is not RGB") };
    let lin = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// The WCAG 2 contrast of two RGB colours.
pub fn contrast(a: ratatui::style::Color, b: ratatui::style::Color) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// Every built-in theme that draws with 24-bit colours, and a theme file of the user's own
/// (`dark` with a background of its own).
pub fn truecolor_themes() -> Vec<slakio_tui::theme::Theme> {
    use slakio_tui::theme::{BUILTINS, Background, Kind, Look};
    let mut themes: Vec<_> = BUILTINS.iter().filter(|t| t.kind == Kind::Truecolor).map(|t| (*t).clone()).collect();
    let dir = std::env::temp_dir().join(format!("slakio-look-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("own.toml"), "extends = \"dark\"\n\n[colors]\nbg = \"#3A3F4B\"\n").unwrap();
    let look = Look { truecolor: true, background: Background::Dark, no_color: false };
    let own = slakio_tui::theme::load("own", look, Some(&dir));
    std::fs::remove_dir_all(&dir).unwrap();
    themes.push(own.expect("the theme file"));
    themes
}
