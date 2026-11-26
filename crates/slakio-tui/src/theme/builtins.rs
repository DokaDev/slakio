//! The built-in themes and how the `theme` setting picks one.

use super::{Background, Dim, Kind, Styles, Theme, rgb};
use ratatui::style::Color;
use std::borrow::Cow;

/// Workspace colors of the dark truecolor themes: twelve that read on a dark background and stay
/// apart from each other. Workspaces take them in sign-in order, so the first is a blue, never a
/// red (red is an error's and the mention pills'); the red comes last. A theme leaves out those
/// near its accent ([`Theme::workspace`]): with a blue accent the first is the teal, with a teal
/// one the second is the violet.
pub const WORKSPACE_COLORS: [Color; 12] = [
    rgb(0x5B8DEF),
    rgb(0x4FB3A9),
    rgb(0xC792EA),
    rgb(0xE6C35C),
    rgb(0xE5935A),
    rgb(0x8FC77A),
    rgb(0x5CC6D9),
    rgb(0xF08CC0),
    rgb(0x8C8CF0),
    rgb(0xB8906A),
    rgb(0x9AA3B5),
    rgb(0xE06C75),
];

/// The same twelve hues, in the same order, deep enough for a light background (3:1 on each
/// light theme's surfaces): a workspace keeps its hue across themes.
pub const WORKSPACE_COLORS_LIGHT: [Color; 12] = [
    rgb(0x2F5FC4),
    rgb(0x0E7C72),
    rgb(0x8A4FC2),
    rgb(0x8A6A00),
    rgb(0xB35A12),
    rgb(0x3F7F2A),
    rgb(0x0B7A94),
    rgb(0xB83E86),
    rgb(0x5555C8),
    rgb(0x8A5F3A),
    rgb(0x5F6878),
    rgb(0xB8323C),
];

/// Workspace colors of the ANSI theme.
pub const ANSI_WORKSPACE_COLORS: [Color; 6] =
    [Color::Green, Color::Magenta, Color::Cyan, Color::Yellow, Color::Blue, Color::Red];

/// Avatar hues of the dark themes: soft light colors, each drawn as a tint of the hue on the
/// background with the hue as the initials ([`Theme::avatar_tint`]), so a chip stays quieter
/// than the selection bar and the accent. No red, pink or salmon: red is the mention pills'.
pub const AVATARS_BRIGHT: [Color; 8] = [
    rgb(0xCCC77E),
    rgb(0xB5CC7A),
    rgb(0x8FCB9B),
    rgb(0x7CC7C0),
    rgb(0x8EC5F0),
    rgb(0x9DA9F2),
    rgb(0xC3A6EE),
    rgb(0xA8B8C8),
];

/// Avatar hues of the light themes: deep colors, drawn as a light tint of the hue with the hue,
/// darker still, as the initials (4.5:1). None red.
pub const AVATARS_DEEP: [Color; 8] = [
    rgb(0x6B5E00),
    rgb(0x2F6A3A),
    rgb(0x0E6660),
    rgb(0x1F5F8B),
    rgb(0x4A4FB5),
    rgb(0x7542A0),
    rgb(0x4E5A6B),
    rgb(0x556B2F),
];

/// Avatar initials of the ANSI theme, bold without a background (a solid block is a pill's):
/// no red, no magenta (it reads pink), and none of the accent, the borders or the marks.
pub const ANSI_AVATARS: [Color; 5] =
    [Color::LightBlue, Color::LightCyan, Color::LightGreen, Color::LightYellow, Color::Blue];

/// The terminal's own 16 colors, so it follows the user's palette. Muted text is ANSI 7 on a
/// dark background; [`resolve`] makes it ANSI 8 on a light one.
pub const TERMINAL: Theme = Theme {
    name: Cow::Borrowed("terminal"),
    kind: Kind::Ansi,
    bg: Color::Reset,
    surface: Color::Reset,
    surface_alt: Color::Reset,
    border: Color::DarkGray,
    accent: Color::Cyan,
    accent_warm: Color::Magenta,
    fg: Color::Reset,
    fg_muted: Color::Gray,
    fg_read: None,
    fg_dim: Color::DarkGray,
    success: Color::Green,
    warning: Color::Yellow,
    error: Color::Red,
    selection: Color::DarkGray,
    cursor_line: Color::Reset,
    range: Color::DarkGray,
    reaction: Color::Reset,
    reaction_mine: Color::Reset,
    hover: Color::Reset,
    mode_normal: Color::Blue,
    mode_insert: Color::Green,
    mode_visual: Color::Magenta,
    mode_command: Color::Yellow,
    mode_fg: Color::Black,
    workspaces: Cow::Borrowed(&ANSI_WORKSPACE_COLORS),
    avatars: Cow::Borrowed(&ANSI_AVATARS),
    avatar_tint: 0,
    dim: Dim::Modifier,
    styles: Styles::NONE,
};

/// The dark truecolor theme.
pub const DARK: Theme = Theme {
    name: Cow::Borrowed("dark"),
    kind: Kind::Truecolor,
    bg: rgb(0x14161B),
    surface: rgb(0x1B1E25),
    surface_alt: rgb(0x20242C),
    border: rgb(0x2E3440),
    accent: rgb(0x4FB3A9),
    accent_warm: rgb(0xE0A96D),
    fg: rgb(0xD8DEE9),
    fg_muted: rgb(0x8A93A6),
    fg_read: None,
    fg_dim: rgb(0x5C6577),
    success: rgb(0x8FC77A),
    warning: rgb(0xE6C35C),
    error: rgb(0xE06C75),
    selection: rgb(0x2A3B4D),
    cursor_line: rgb(0x1F2530),
    range: rgb(0x1E3438),
    reaction: rgb(0x272A2F),
    reaction_mine: rgb(0x1C2D30),
    hover: rgb(0x192627),
    mode_normal: rgb(0x61AFEF),
    mode_insert: rgb(0x98C379),
    mode_visual: rgb(0xC678DD),
    mode_command: rgb(0xE5935A),
    mode_fg: rgb(0x14161B),
    workspaces: Cow::Borrowed(&WORKSPACE_COLORS),
    avatars: Cow::Borrowed(&AVATARS_BRIGHT),
    avatar_tint: 20,
    dim: Dim::Blend { toward: rgb(0x0B0C10), keep: 55 },
    styles: Styles::NONE,
};

// Tokyo Night (github.com/folke/tokyonight.nvim, Apache-2.0).
/// Tokyo Night, the night style.
pub const TOKYO_NIGHT_NIGHT: Theme = Theme {
    name: Cow::Borrowed("tokyo-night-night"),
    kind: Kind::Truecolor,
    bg: rgb(0x1A1B26),
    surface: rgb(0x1F2335),
    surface_alt: rgb(0x16161E),
    border: rgb(0x414868),
    accent: rgb(0x7AA2F7),
    accent_warm: rgb(0xFF9E64),
    fg: rgb(0xC0CAF5),
    fg_muted: rgb(0x737AA2),
    fg_read: None,
    fg_dim: rgb(0x565F89),
    success: rgb(0x9ECE6A),
    warning: rgb(0xE0AF68),
    error: rgb(0xF7768E),
    selection: rgb(0x394B70),
    cursor_line: rgb(0x292E42),
    range: rgb(0x283457),
    reaction: rgb(0x2C2E3C),
    reaction_mine: rgb(0x282F45),
    hover: rgb(0x21293D),
    mode_normal: rgb(0x7AA2F7),
    mode_insert: rgb(0x9ECE6A),
    mode_visual: rgb(0xBB9AF7),
    mode_command: rgb(0xFF9E64),
    mode_fg: rgb(0x15161E),
    workspaces: Cow::Borrowed(&WORKSPACE_COLORS),
    avatars: Cow::Borrowed(&AVATARS_BRIGHT),
    avatar_tint: 20,
    dim: Dim::Blend { toward: rgb(0x0E0F15), keep: 60 },
    styles: Styles::NONE,
};

/// Tokyo Night, the day style. Text and marks are moved from the palette so they keep their
/// contrast on the light background.
pub const TOKYO_NIGHT_DAY: Theme = Theme {
    name: Cow::Borrowed("tokyo-night-day"),
    kind: Kind::Truecolor,
    bg: rgb(0xE1E2E7),
    surface: rgb(0xECEEF3),
    surface_alt: rgb(0xD8DAE3),
    border: rgb(0xA8AECB),
    accent: rgb(0x2D7AE3),
    accent_warm: rgb(0xB15C00),
    fg: rgb(0x2E4B91),
    fg_muted: rgb(0x68709A),
    fg_read: None,
    fg_dim: rgb(0x848CB5),
    success: rgb(0x587539),
    warning: rgb(0x8C6C3E),
    error: rgb(0xB42F2F),
    selection: rgb(0xB7C1E3),
    cursor_line: rgb(0xD0D5E3),
    range: rgb(0xC4C8DA),
    reaction: rgb(0xCFD2DE),
    reaction_mine: rgb(0xC0D3E6),
    hover: rgb(0xC8D4E6),
    mode_normal: rgb(0x2759A1),
    mode_insert: rgb(0x4A6135),
    mode_visual: rgb(0xB1055A),
    mode_command: rgb(0x884A0A),
    mode_fg: rgb(0xE1E2E7),
    workspaces: Cow::Borrowed(&WORKSPACE_COLORS_LIGHT),
    avatars: Cow::Borrowed(&AVATARS_DEEP),
    avatar_tint: 15,
    dim: Dim::Blend { toward: rgb(0x808080), keep: 79 },
    styles: Styles::NONE,
};

/// Light: dark text on an off-white background.
pub const LIGHT: Theme = Theme {
    name: Cow::Borrowed("light"),
    kind: Kind::Truecolor,
    bg: rgb(0xFBFBFC),
    surface: rgb(0xF1F3F6),
    surface_alt: rgb(0xF4F5F7),
    border: rgb(0xC9CED6),
    accent: rgb(0x0A7E78),
    accent_warm: rgb(0xA45A00),
    fg: rgb(0x1F2328),
    fg_muted: rgb(0x59636E),
    fg_read: None,
    fg_dim: rgb(0x818B98),
    success: rgb(0x1A7F37),
    warning: rgb(0x8A6100),
    error: rgb(0xC0262D),
    selection: rgb(0xD5E3F0),
    cursor_line: rgb(0xEBEEF3),
    range: rgb(0xDDEDEA),
    reaction: rgb(0xE5E5E6),
    reaction_mine: rgb(0xB7D8D7),
    hover: rgb(0xE3EFF2),
    mode_normal: rgb(0x0550AE),
    mode_insert: rgb(0x1A7F37),
    mode_visual: rgb(0x8250DF),
    mode_command: rgb(0xBC4C00),
    mode_fg: rgb(0xFFFFFF),
    workspaces: Cow::Borrowed(&WORKSPACE_COLORS_LIGHT),
    avatars: Cow::Borrowed(&AVATARS_DEEP),
    avatar_tint: 15,
    dim: Dim::Blend { toward: rgb(0x808080), keep: 55 },
    styles: Styles::NONE,
};

/// White text on black, saturated marks, a strong selection.
pub const HIGH_CONTRAST: Theme = Theme {
    name: Cow::Borrowed("high-contrast"),
    kind: Kind::Truecolor,
    bg: rgb(0x0A0A0A),
    surface: rgb(0x1C1C1C),
    surface_alt: rgb(0x141414),
    border: rgb(0xFFFFFF),
    accent: rgb(0x00E5FF),
    accent_warm: rgb(0xFFB000),
    fg: rgb(0xFFFFFF),
    fg_muted: rgb(0xD0D0D0),
    fg_read: None,
    fg_dim: rgb(0xA8A8A8),
    success: rgb(0x00FF66),
    warning: rgb(0xFFFF00),
    error: rgb(0xFF4040),
    selection: rgb(0x0033CC),
    cursor_line: rgb(0x262626),
    range: rgb(0x004D40),
    reaction: rgb(0x222222),
    reaction_mine: rgb(0x08282C),
    hover: rgb(0x091B1D),
    mode_normal: rgb(0x66B3FF),
    mode_insert: rgb(0x00FF66),
    mode_visual: rgb(0xFF66FF),
    mode_command: rgb(0xFFB000),
    mode_fg: rgb(0x000000),
    workspaces: Cow::Borrowed(&WORKSPACE_COLORS),
    avatars: Cow::Borrowed(&AVATARS_BRIGHT),
    avatar_tint: 20,
    dim: Dim::Blend { toward: rgb(0x000000), keep: 55 },
    styles: Styles::NONE,
};

// Catppuccin (github.com/catppuccin/catppuccin, MIT): the palettes of Mocha and Latte.
/// Catppuccin Mocha, the dark flavor.
pub const CATPPUCCIN_MOCHA: Theme = Theme {
    name: Cow::Borrowed("catppuccin-mocha"),
    kind: Kind::Truecolor,
    bg: rgb(0x1E1E2E),
    surface: rgb(0x313244),
    surface_alt: rgb(0x181825),
    border: rgb(0x45475A),
    accent: rgb(0x89B4FA),
    accent_warm: rgb(0xFAB387),
    fg: rgb(0xCDD6F4),
    fg_muted: rgb(0x7F849C),
    fg_read: None,
    fg_dim: rgb(0x6C7086),
    success: rgb(0xA6E3A1),
    warning: rgb(0xF9E2AF),
    error: rgb(0xF38BA8),
    selection: rgb(0x45475A),
    cursor_line: rgb(0x2A2B3C),
    range: rgb(0x2B3A52),
    reaction: rgb(0x2F3041),
    reaction_mine: rgb(0x2C334A),
    hover: rgb(0x22273A),
    mode_normal: rgb(0x89B4FA),
    mode_insert: rgb(0xA6E3A1),
    mode_visual: rgb(0xCBA6F7),
    mode_command: rgb(0xFAB387),
    mode_fg: rgb(0x11111B),
    workspaces: Cow::Borrowed(&WORKSPACE_COLORS),
    avatars: Cow::Borrowed(&AVATARS_BRIGHT),
    avatar_tint: 20,
    dim: Dim::Blend { toward: rgb(0x101019), keep: 57 },
    styles: Styles::NONE,
};

/// Catppuccin Latte, the light flavor. Moved from the palette so text and marks keep their
/// contrast: `warning` (palette `#DF8E1D`), `success` (palette `#40A02B`), `accent_warm`
/// (palette `#FE640B`), `error` (palette `#D20F39`, lightened for the count pills).
pub const CATPPUCCIN_LATTE: Theme = Theme {
    name: Cow::Borrowed("catppuccin-latte"),
    kind: Kind::Truecolor,
    bg: rgb(0xEFF1F5),
    surface: rgb(0xE6E9EF),
    surface_alt: rgb(0xDCE0E8),
    border: rgb(0xBCC0CC),
    accent: rgb(0x1E66F5),
    accent_warm: rgb(0xD85509),
    fg: rgb(0x4C4F69),
    fg_muted: rgb(0x6C6F85),
    fg_read: None,
    fg_dim: rgb(0x8C8FA1),
    success: rgb(0x3A9027),
    warning: rgb(0xB07017),
    error: rgb(0xDC4465),
    selection: rgb(0xCCD0DA),
    cursor_line: rgb(0xE3E6ED),
    range: rgb(0xD4DCEE),
    reaction: rgb(0xDEE0E7),
    reaction_mine: rgb(0xD1E1F7),
    hover: rgb(0xDEE5F5),
    mode_normal: rgb(0x209FB5),
    mode_insert: rgb(0x40A02B),
    mode_visual: rgb(0xEA76CB),
    mode_command: rgb(0xFE640B),
    mode_fg: rgb(0x11111B),
    workspaces: Cow::Borrowed(&WORKSPACE_COLORS_LIGHT),
    avatars: Cow::Borrowed(&AVATARS_DEEP),
    avatar_tint: 15,
    dim: Dim::Blend { toward: rgb(0x808080), keep: 78 },
    styles: Styles::NONE,
};

// Gruvbox (github.com/morhetz/gruvbox, MIT).
/// Gruvbox dark (medium contrast). `error` is lightened from the palette's `#FB4934` for the
/// count pills.
pub const GRUVBOX_DARK: Theme = Theme {
    name: Cow::Borrowed("gruvbox-dark"),
    kind: Kind::Truecolor,
    bg: rgb(0x282828),
    surface: rgb(0x32302F),
    surface_alt: rgb(0x1D2021),
    border: rgb(0x504945),
    accent: rgb(0x83A598),
    accent_warm: rgb(0xFE8019),
    fg: rgb(0xEBDBB2),
    fg_muted: rgb(0xA89984),
    fg_read: None,
    fg_dim: rgb(0x7C6F64),
    success: rgb(0xB8BB26),
    warning: rgb(0xFABD2F),
    error: rgb(0xFB5440),
    selection: rgb(0x504945),
    cursor_line: rgb(0x3C3836),
    range: rgb(0x45403D),
    reaction: rgb(0x3B3935),
    reaction_mine: rgb(0x393F3D),
    hover: rgb(0x323835),
    mode_normal: rgb(0x83A598),
    mode_insert: rgb(0xB8BB26),
    mode_visual: rgb(0xD3869B),
    mode_command: rgb(0xFE8019),
    mode_fg: rgb(0x282828),
    workspaces: Cow::Borrowed(&WORKSPACE_COLORS),
    avatars: Cow::Borrowed(&AVATARS_BRIGHT),
    avatar_tint: 20,
    dim: Dim::Blend { toward: rgb(0x161616), keep: 57 },
    styles: Styles::NONE,
};

/// Gruvbox light (medium contrast). Moved from the palette so text and marks keep their
/// contrast: `warning` (palette `#B57614`), `mode_insert` (palette `#79740E`).
pub const GRUVBOX_LIGHT: Theme = Theme {
    name: Cow::Borrowed("gruvbox-light"),
    kind: Kind::Truecolor,
    bg: rgb(0xFBF1C7),
    surface: rgb(0xF2E5BC),
    surface_alt: rgb(0xEBDBB2),
    border: rgb(0xD5C4A1),
    accent: rgb(0x076678),
    accent_warm: rgb(0xAF3A03),
    fg: rgb(0x3C3836),
    fg_muted: rgb(0x7C6F64),
    fg_read: None,
    fg_dim: rgb(0x928374),
    success: rgb(0x79740E),
    warning: rgb(0xAA7016),
    error: rgb(0x9D0006),
    selection: rgb(0xD5C4A1),
    cursor_line: rgb(0xEBDBB2),
    range: rgb(0xE4D6AE),
    reaction: rgb(0xE7DEB8),
    reaction_mine: rgb(0xD8DDBB),
    hover: rgb(0xE9E7C1),
    mode_normal: rgb(0x076678),
    mode_insert: rgb(0x716C11),
    mode_visual: rgb(0x8F3F71),
    mode_command: rgb(0xAF3A03),
    mode_fg: rgb(0xFBF1C7),
    workspaces: Cow::Borrowed(&WORKSPACE_COLORS_LIGHT),
    avatars: Cow::Borrowed(&AVATARS_DEEP),
    avatar_tint: 15,
    dim: Dim::Blend { toward: rgb(0x606060), keep: 60 },
    styles: Styles::NONE,
};

// Nord (nordtheme.com, MIT).
/// Nord. Moved from the palette so text and marks keep their contrast: `error` (palette
/// `#BF616A`), `mode_fg` (palette `#2E3440`).
pub const NORD: Theme = Theme {
    name: Cow::Borrowed("nord"),
    kind: Kind::Truecolor,
    bg: rgb(0x2E3440),
    surface: rgb(0x3B4252),
    surface_alt: rgb(0x353B49),
    border: rgb(0x4C566A),
    accent: rgb(0x88C0D0),
    accent_warm: rgb(0xD08770),
    fg: rgb(0xD8DEE9),
    fg_muted: rgb(0x9AA3B5),
    fg_read: None,
    fg_dim: rgb(0x616E88),
    success: rgb(0xA3BE8C),
    warning: rgb(0xEBCB8B),
    error: rgb(0xC7767D),
    selection: rgb(0x434C5E),
    cursor_line: rgb(0x3B4252),
    range: rgb(0x3B4A5A),
    reaction: rgb(0x3F4550),
    reaction_mine: rgb(0x455865),
    hover: rgb(0x323B47),
    mode_normal: rgb(0x88C0D0),
    mode_insert: rgb(0xA3BE8C),
    mode_visual: rgb(0xB48EAD),
    mode_command: rgb(0xD08770),
    mode_fg: rgb(0x22262F),
    workspaces: Cow::Borrowed(&WORKSPACE_COLORS),
    avatars: Cow::Borrowed(&AVATARS_BRIGHT),
    avatar_tint: 14,
    dim: Dim::Blend { toward: rgb(0x191D23), keep: 61 },
    styles: Styles::NONE,
};

// Dracula (draculatheme.com, github.com/dracula/dracula-theme, MIT).
/// Dracula.
pub const DRACULA: Theme = Theme {
    name: Cow::Borrowed("dracula"),
    kind: Kind::Truecolor,
    bg: rgb(0x282A36),
    surface: rgb(0x343746),
    surface_alt: rgb(0x21222C),
    border: rgb(0x44475A),
    accent: rgb(0xBD93F9),
    accent_warm: rgb(0xFFB86C),
    fg: rgb(0xF8F8F2),
    fg_muted: rgb(0x8C96BF),
    fg_read: None,
    fg_dim: rgb(0x6272A4),
    success: rgb(0x50FA7B),
    warning: rgb(0xF1FA8C),
    error: rgb(0xFF5555),
    selection: rgb(0x44475A),
    cursor_line: rgb(0x343746),
    range: rgb(0x3B3F55),
    reaction: rgb(0x3A3C46),
    reaction_mine: rgb(0x3C3851),
    hover: rgb(0x30313E),
    mode_normal: rgb(0xBD93F9),
    mode_insert: rgb(0x50FA7B),
    mode_visual: rgb(0xFF79C6),
    mode_command: rgb(0xFFB86C),
    mode_fg: rgb(0x282A36),
    workspaces: Cow::Borrowed(&WORKSPACE_COLORS),
    avatars: Cow::Borrowed(&AVATARS_BRIGHT),
    avatar_tint: 18,
    dim: Dim::Blend { toward: rgb(0x16171E), keep: 55 },
    styles: Styles::NONE,
};

/// The built-in themes by name.
pub const BUILTINS: &[&Theme] = &[
    &TERMINAL,
    &DARK,
    &LIGHT,
    &HIGH_CONTRAST,
    &CATPPUCCIN_LATTE,
    &CATPPUCCIN_MOCHA,
    &TOKYO_NIGHT_DAY,
    &TOKYO_NIGHT_NIGHT,
    &GRUVBOX_LIGHT,
    &GRUVBOX_DARK,
    &NORD,
    &DRACULA,
];

/// A name that picks the light or the dark variant by the terminal's background (the dark one
/// when that is not known).
pub const FAMILIES: &[(&str, &Theme, &Theme)] = &[
    ("catppuccin", &CATPPUCCIN_LATTE, &CATPPUCCIN_MOCHA),
    ("tokyo-night", &TOKYO_NIGHT_DAY, &TOKYO_NIGHT_NIGHT),
    ("gruvbox", &GRUVBOX_LIGHT, &GRUVBOX_DARK),
];

/// Every value the `theme` setting takes, in the order lists show them.
pub const NAMES: &[&str] = &[
    "auto",
    "terminal",
    "dark",
    "light",
    "high-contrast",
    "catppuccin",
    "catppuccin-latte",
    "catppuccin-mocha",
    "tokyo-night",
    "tokyo-night-day",
    "tokyo-night-night",
    "gruvbox",
    "gruvbox-light",
    "gruvbox-dark",
    "nord",
    "dracula",
];

/// The truecolor theme `auto` picks.
pub const AUTO_TRUECOLOR: &str = "tokyo-night";

/// The theme of setting `name` on a terminal that shows 24-bit color (`truecolor`) or not, with
/// a `background`. `auto` is [`AUTO_TRUECOLOR`] with 24-bit color, else `terminal`.
pub fn resolve(name: &str, truecolor: bool, background: Background) -> Theme {
    let name = match name {
        "auto" if truecolor => AUTO_TRUECOLOR,
        "auto" => "terminal",
        n => n,
    };
    let picked = FAMILIES
        .iter()
        .find(|(n, ..)| *n == name)
        .map(|(_, light, dark)| if background == Background::Light { *light } else { *dark })
        .or_else(|| BUILTINS.iter().copied().find(|t| t.name == name))
        .unwrap_or(&TERMINAL);
    let mut theme = picked.clone();
    if theme.kind == Kind::Ansi && background == Background::Light {
        theme.fg_muted = Color::DarkGray;
    }
    theme
}
