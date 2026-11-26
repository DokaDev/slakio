use super::*;
use crate::images::graphics;
use crate::theme::{Background, Selection, TOKYO_NIGHT_NIGHT};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use slakio_core::theme_file::{COLOR_TOKENS, STYLE_TOKENS};

const DARK_TRUECOLOR: Look = Look { truecolor: true, background: Background::Dark, no_color: false };

fn rgb(n: u32) -> Color {
    Color::Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

/// A file extending `tokyo-night` that sets every token: colour `i` is `#0a00<i>`, style `i` is
/// `#c000<i>` on `#d000<i>`, bold and italic.
fn every_token() -> String {
    let mut s = String::from("extends = \"tokyo-night\"\n[colors]\n");
    for (i, t) in COLOR_TOKENS.iter().enumerate() {
        s.push_str(&format!("{t} = \"#0a00{i:02x}\"\n"));
    }
    s.push_str("workspaces = [\"#e00001\", \"#e00002\"]\navatars = [\"#f00001\"]\navatar_tint = 0\n");
    s.push_str("dim = { toward = \"#000000\", keep = 30 }\n[styles]\n");
    for (i, t) in STYLE_TOKENS.iter().enumerate() {
        s.push_str(&format!(
            "{t} = {{ fg = \"#c000{i:02x}\", bg = \"#d000{i:02x}\", modifiers = [\"bold\", \"italic\"] }}\n"
        ));
    }
    s
}

fn theme(text: &str, look: Look) -> Theme {
    from_spec("mine", &theme_file::parse(text).unwrap(), look)
}

fn style_of(i: usize) -> Style {
    Style::new()
        .fg(rgb(0xc00000 + i as u32))
        .bg(rgb(0xd00000 + i as u32))
        .add_modifier(Modifier::BOLD | Modifier::ITALIC)
}

#[test]
fn every_token_of_a_file_lands_where_it_is_drawn() {
    let t = theme(&every_token(), DARK_TRUECOLOR);
    assert_eq!((t.name.as_ref(), t.kind), ("mine", Kind::Truecolor));
    let colors = [
        t.bg,
        t.surface,
        t.surface_alt,
        t.border,
        t.accent,
        t.accent_warm,
        t.fg,
        t.fg_muted,
        t.fg_dim,
        t.success,
        t.warning,
        t.error,
        t.selection,
        t.cursor_line,
        t.range,
        t.reaction,
        t.reaction_mine,
        t.hover,
        t.mode_normal,
        t.mode_insert,
        t.mode_visual,
        t.mode_command,
        t.mode_fg,
    ];
    assert_eq!(colors.len(), COLOR_TOKENS.len());
    for (i, c) in colors.iter().enumerate() {
        assert_eq!(*c, rgb(0x0a0000 + i as u32), "{}", COLOR_TOKENS[i]);
    }
    assert_eq!(t.workspaces.as_ref(), [rgb(0xe00001), rgb(0xe00002)]);
    assert_eq!(t.avatars.as_ref(), [rgb(0xf00001)]);
    assert_eq!(t.avatar_tint, 0);
    assert_eq!(t.dim, Dim::Blend { toward: rgb(0), keep: 30 });
    let at = |token: &str| style_of(STYLE_TOKENS.iter().position(|t| *t == token).unwrap());
    assert_eq!(t.link(), at("link"));
    assert_eq!(t.mention(true), at("mention"));
    assert_eq!(t.mention(false), at("mention"));
    assert_eq!(t.badge(), at("badge"));
    assert_eq!(t.current(), at("current"));
    assert_eq!(t.code(), at("code"));
    assert_eq!(t.reaction(), at("reaction"));
    assert_eq!(t.reaction_mine(), at("reaction_mine"));
    assert_eq!(t.tab(true), at("tab_active"));
    assert_eq!(t.tab(false), t.muted().bg(t.bg), "only the tab shown");
    assert_eq!(t.tab_badge(true, true), at("tab_badge"));
    assert_eq!(t.status_line(), at("status_line"));
    assert_eq!(t.hint(), at("hint"));
    assert_eq!(t.search_match(), at("search_match"));
    assert_eq!(t.selection_style(Selection::Focused), Some(at("selection")));
    assert_eq!(t.selection_style(Selection::Unfocused), Some(at("cursor_line")));
    // An avatar chip of the file's own colour, solid (no tint) under `mode_fg`.
    assert_eq!(t.avatar(3), Style::new().add_modifier(Modifier::BOLD).fg(t.mode_fg).bg(rgb(0xf00001)));
}

#[test]
fn a_file_of_one_token_is_its_base_but_for_that_token() {
    let t = theme("extends = \"tokyo-night\"\n[colors]\naccent = \"red\"\n", DARK_TRUECOLOR);
    let base = TOKYO_NIGHT_NIGHT;
    assert_eq!(t.accent, Color::Red);
    assert_eq!(Theme { name: base.name.clone(), accent: base.accent, ..t.clone() }, base, "the rest is the base's");
    assert_eq!(t.kind, Kind::Truecolor, "the base draws with 24-bit colour");
    // Without `extends`: the terminal's colours, kind and all.
    let t = theme("[colors]\naccent = \"bright-blue\"\n", DARK_TRUECOLOR);
    assert_eq!((t.kind, t.accent, t.bg), (Kind::Ansi, Color::LightBlue, Color::Reset));
    assert_eq!(theme("[colors]\nfg = \"#102030\"\n", DARK_TRUECOLOR).kind, Kind::Truecolor, "an #rrggbb colour");
    // A family by the terminal's background.
    let light = Look { background: Background::Light, ..DARK_TRUECOLOR };
    let day = theme("extends = \"tokyo-night\"\n", light);
    assert_eq!(day.bg, crate::theme::TOKYO_NIGHT_DAY.bg);
}

#[test]
fn a_custom_selection_and_dim_leave_every_picture_cell_as_it_is() {
    let t = theme(
        "extends = \"tokyo-night\"\n[colors]\ndim = { toward = \"#000000\", keep = 30 }\n\
         [styles]\nselection = { fg = \"#ff0000\", bg = \"#00ff00\", modifiers = [\"reversed\"] }\n\
         cursor_line = { fg = \"#ff0000\", bg = \"#00ff00\", modifiers = [\"reversed\"] }\n",
        DARK_TRUECOLOR,
    );
    for how in [Selection::Focused, Selection::Unfocused] {
        let area = Rect::new(0, 0, 10, 1);
        let mut buf = Buffer::empty(area);
        buf.set_string(0, 0, "text", t.text());
        let picture = graphics::color(0x0012_3456);
        buf.set_string(4, 0, graphics::row(0, 4), Style::new().fg(picture));
        let before: Vec<_> = (4..8).map(|x| buf[(x, 0)].clone()).collect();
        t.paint_selection(&mut buf, Rect::new(0, 0, 10, 1), how);
        for x in 0..4 {
            let c = &buf[(x, 0)];
            assert_eq!((c.fg, c.bg), (rgb(0xff0000), rgb(0x00ff00)), "{how:?}: text takes the style");
            assert!(c.modifier.contains(Modifier::REVERSED), "{how:?}");
        }
        t.dim_area(&mut buf, area);
        let after: Vec<_> = (4..8).map(|x| buf[(x, 0)].clone()).collect();
        assert_eq!(before, after, "{how:?}: a picture's cells keep symbol, colour (its id) and modifiers");
        assert!(after.iter().all(|c| graphics::is_placeholder(c.symbol()) && c.fg == picture));
        assert_ne!(buf[(0, 0)].fg, rgb(0xff0000), "{how:?}: the text is dimmed");
    }
}

#[test]
fn no_color_wins_over_a_theme_file() {
    let dir = std::env::temp_dir().join(format!("slakio-custom-theme-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("mine.toml"), every_token()).unwrap();
    let no_color = Look { no_color: true, ..DARK_TRUECOLOR };
    let t = load("mine", no_color, Some(&dir)).unwrap();
    assert_eq!((t.kind, t.name.as_ref()), (Kind::NoColor, "no-color"));
    assert_eq!(t, Theme::no_color());
    assert_eq!(load("mine", DARK_TRUECOLOR, Some(&dir)).unwrap().name, "mine");
    // A file that cannot be used is still said under NO_COLOR.
    std::fs::write(dir.join("bad.toml"), "[colors]\naccent = \"nope\"\n").unwrap();
    assert!(matches!(load("bad", no_color, Some(&dir)), Err(ThemeError::File { line: Some(2), .. })));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn built_in_names_never_read_a_file_and_unknown_names_say_so() {
    assert_eq!(load("Nord", DARK_TRUECOLOR, None).unwrap().name, "nord");
    assert!(matches!(load("mine", DARK_TRUECOLOR, None), Err(ThemeError::Unknown { dir: None, .. })));
    assert!(matches!(load("../x", DARK_TRUECOLOR, None), Err(ThemeError::BadName(_))));
}

#[test]
fn the_selected_row_of_a_panel_without_focus_shows_on_a_terminal_file_that_names_a_hex_colour() {
    // No `extends`: the base is `terminal`, whose bar colour is the terminal's own.
    for text in ["[colors]\naccent = \"#ff8800\"\n", "[colors]\ndim = { toward = \"#000000\", keep = 50 }\n"] {
        let t = theme(text, DARK_TRUECOLOR);
        assert_eq!(t.kind, Kind::Truecolor, "{text}");
        let area = Rect::new(0, 0, 10, 1);
        let mut buf = Buffer::empty(area);
        buf.set_string(0, 0, "general", Style::new().fg(t.fg));
        t.paint_selection(&mut buf, area, Selection::Unfocused);
        let bar = (0..10).any(|x| buf[(x, 0)].bg != Color::Reset);
        assert!(bar || buf[(0, 0)].symbol() == crate::theme::GUTTER, "{text}: the row is marked");
    }
    // A bar of its own: no gutter on top of it.
    let t = theme("extends = \"tokyo-night\"\n", DARK_TRUECOLOR);
    let area = Rect::new(0, 0, 10, 1);
    let mut buf = Buffer::empty(area);
    t.paint_selection(&mut buf, area, Selection::Unfocused);
    assert_eq!((buf[(0, 0)].bg, buf[(0, 0)].symbol()), (t.cursor_line, " "));
}

#[test]
fn a_style_left_out_keeps_exactly_the_look_it_had() {
    // 16 colours: setting `reaction` leaves `reaction_mine` as the base draws it.
    let ansi = Look { truecolor: false, ..DARK_TRUECOLOR };
    let base = ansi.theme("terminal");
    let t = theme("extends = \"terminal\"\n[styles]\nreaction = { bg = \"blue\" }\n", ansi);
    assert_eq!(t.reaction_mine(), base.reaction_mine());
    assert_ne!(t.reaction(), base.reaction());
    // A `link` set is the message link's whole look: no underline added.
    let t = theme("extends = \"dark\"\n[styles]\nlink = { fg = \"red\" }\n", DARK_TRUECOLOR);
    assert_eq!(t.markup_link(), Style::new().fg(Color::Red));
    assert!(DARK_TRUECOLOR.theme("dark").markup_link().add_modifier.contains(Modifier::UNDERLINED));
    // A `tab_active` set is the whole tab shown: its number and close button too.
    let t = theme("extends = \"dark\"\n[styles]\ntab_active = { fg = \"red\" }\n", DARK_TRUECOLOR);
    assert_eq!((t.tab_number(true), t.tab_close(true)), (t.tab(true), t.tab(true)));
}

#[test]
fn avatar_initials_stay_readable_at_every_tint() {
    for tint in [0, 1, 50, 99, 100] {
        let t = theme(&format!("extends = \"dark\"\n[colors]\navatar_tint = {tint}\n"), DARK_TRUECOLOR);
        let chip = t.avatar(0);
        assert_ne!(chip.fg, chip.bg, "tint {tint}: initials on a chip of their own colour");
        let muted = t.avatar_muted();
        assert_ne!(muted.fg, muted.bg, "tint {tint}: a muted chip");
    }
}

#[test]
fn a_file_that_changes_the_colours_gets_reaction_chips_of_its_own() {
    let t = theme(
        "extends = \"dark\"\n[colors]\nbg = \"#101820\"\nfg = \"#e0e8f0\"\naccent = \"#f0a030\"\n",
        DARK_TRUECOLOR,
    );
    // Body text 10% into the background, and a wash of the accent apart from it.
    assert_eq!(t.reaction, rgb(0x242C34));
    assert_ne!(t.reaction_mine, crate::theme::DARK.reaction_mine, "follows the accent");
    assert_ne!(t.reaction_mine, t.accent, "a wash, not the accent");
    for chip in [t.reaction, t.reaction_mine] {
        assert!(super::super::code::contrast(chip, t.bg).unwrap() >= 1.15, "{chip:?} apart from the background");
        assert!(super::super::code::contrast(t.fg, chip).unwrap() >= 4.5, "{chip:?} under body text");
        assert_ne!(chip, t.code_bg(), "never code's tint");
    }
    assert_eq!(t.reaction_chip(true).cap, Some(Style::new().fg(t.reaction_mine)));
    // What the file sets stays; a colour that is not RGB keeps the base's chip.
    let t = theme(
        "extends = \"dark\"\n[colors]\nbg = \"#101820\"\nreaction = \"#202020\"\nreaction_mine = \"#203020\"\n",
        DARK_TRUECOLOR,
    );
    assert_eq!((t.reaction, t.reaction_mine), (rgb(0x202020), rgb(0x203020)));
    let t = theme("extends = \"dark\"\n[colors]\naccent = \"red\"\n", DARK_TRUECOLOR);
    assert_eq!((t.reaction, t.reaction_mine), (crate::theme::DARK.reaction, crate::theme::DARK.reaction_mine));
    // A `[styles]` override is the whole chip, its background the caps' colour.
    let t = theme("extends = \"dark\"\n[styles]\nreaction = { fg = \"#ffffff\", bg = \"#334455\" }\n", DARK_TRUECOLOR);
    let look = t.reaction_chip(false);
    assert_eq!((look.body, look.count), (t.reaction(), t.reaction()));
    assert_eq!(look.cap, Some(Style::new().fg(rgb(0x334455))));
}

#[test]
fn a_file_that_changes_the_colours_gets_a_hover_of_its_own() {
    use super::super::code::{contrast, mix};
    let base = crate::theme::DARK;
    // The least share of the accent from 9% into the background that is quiet, readable and
    // apart from the rest.
    let t = theme("extends = \"dark\"\n[colors]\nbg = \"#101820\"\naccent = \"#f0a030\"\n", DARK_TRUECOLOR);
    assert_ne!(t.hover, base.hover, "follows the background and the accent");
    assert!((9..=30).any(|p| mix(t.accent, t.bg, p) == Some(t.hover)), "{:?}", t.hover);
    let k = contrast(t.hover, t.bg).unwrap();
    assert!(k >= 1.10 && k < contrast(t.selection, t.bg).unwrap(), "{k:.2}");
    assert!(contrast(t.fg, t.hover).unwrap() >= 4.5);
    for c in [t.selection, t.cursor_line, t.range, t.surface, t.reaction, t.reaction_mine, t.code_bg()] {
        assert!(super::super::reactions::channel_gap(t.hover, c).unwrap() >= 8, "{:?} {c:?}", t.hover);
    }
    // Only the accent set: the hover follows it too.
    let t = theme("extends = \"dark\"\n[colors]\naccent = \"#f0a030\"\n", DARK_TRUECOLOR);
    assert_ne!(t.hover, base.hover);
    // What the file sets stays; a file that changes neither keeps the base's; a colour that is
    // not RGB keeps the base's.
    let t = theme("extends = \"dark\"\n[colors]\nbg = \"#101820\"\nhover = \"#203040\"\n", DARK_TRUECOLOR);
    assert_eq!(t.hover, rgb(0x203040));
    let t = theme("extends = \"dark\"\n[colors]\nfg = \"#e0e8f0\"\n", DARK_TRUECOLOR);
    assert_eq!(t.hover, base.hover);
    let t = theme("extends = \"dark\"\n[colors]\naccent = \"red\"\n", DARK_TRUECOLOR);
    assert_eq!(t.hover, base.hover);
    // The 16-colour theme has none: its rows under the mouse are marked in the gutter.
    let ansi = Look { truecolor: false, ..DARK_TRUECOLOR };
    assert_eq!(theme("extends = \"terminal\"\n", ansi).hover, Color::Reset);
}

#[test]
fn a_derived_own_chip_stands_off_the_selection_and_the_background() {
    use super::super::code::contrast;
    let light = Look { background: Background::Light, ..DARK_TRUECOLOR };
    let seen = |t: &Theme, what: &str| {
        for on in [t.bg, t.selection] {
            let k = contrast(t.reaction_mine, on).unwrap();
            assert!(k >= 1.15, "{what}: own chip {:?} on {on:?} {k:.2}", t.reaction_mine);
        }
        assert!(contrast(t.fg, t.reaction_mine).unwrap() >= 4.5, "{what}: text on the own chip");
    };
    // A background or an accent of the file's own, against the base's selection.
    for file in
        ["extends = \"light\"\n[colors]\nbg = \"#fcfcfd\"\n", "extends = \"light\"\n[colors]\naccent = \"#1060c0\"\n"]
    {
        seen(&theme(file, light), file);
    }
    // The file's selection: a base chip too near it is worked out again, one far enough stays.
    let t = theme("extends = \"light\"\n[colors]\nselection = \"#b0d0d0\"\n", light);
    assert_ne!(t.reaction_mine, crate::theme::LIGHT.reaction_mine);
    seen(&t, "near selection");
    let t = theme("extends = \"light\"\n[colors]\nselection = \"#d5e3f0\"\n", light);
    assert_eq!(t.reaction_mine, crate::theme::LIGHT.reaction_mine);
    // What the file sets stays.
    let t = theme("extends = \"light\"\n[colors]\nselection = \"#b0d0d0\"\nreaction_mine = \"#b0d0d1\"\n", light);
    assert_eq!(t.reaction_mine, rgb(0xB0D0D1));
}

#[test]
fn a_file_that_changes_the_body_text_keeps_read_rows_apart_from_unread_ones() {
    use super::super::code::contrast;
    use super::super::rows::{READ_APART, READ_ON_BG, READ_ON_HOVER};
    let light = Look { background: Background::Light, ..DARK_TRUECOLOR };
    let reads = |t: &Theme, what: &str| {
        let (u, r) = (t.row_name(true).fg.unwrap(), t.row_name(false).fg.unwrap());
        let k = contrast(u, r).unwrap();
        assert!(k >= READ_APART, "{what}: unread from read {k:.2}");
        let k = contrast(r, t.bg).unwrap();
        assert!(k >= READ_ON_BG, "{what}: read on the background {k:.2}");
        let k = contrast(r, t.hover).unwrap();
        assert!(k >= READ_ON_HOVER, "{what}: read on the hover colour {k:.2}");
    };
    // Body text near the base's muted colour, and a dark background under a light base: the
    // muted colour is worked out again.
    for (text, look) in [
        ("extends = \"dark\"\n[colors]\nfg = \"#9aa3b5\"\n", DARK_TRUECOLOR),
        ("extends = \"light\"\n[colors]\nbg = \"#202020\"\nfg = \"#e8e8e8\"\n", light),
    ] {
        let t = theme(text, look);
        reads(&t, text);
    }
    // A base muted colour that still reads stays; what the file sets stays; a colour that is not
    // RGB keeps the base's.
    let base = crate::theme::DARK;
    assert_eq!(theme("extends = \"dark\"\n[colors]\nfg = \"#ffffff\"\n", DARK_TRUECOLOR).fg_muted, base.fg_muted);
    let t = theme("extends = \"dark\"\n[colors]\nfg = \"#9aa3b5\"\nfg_muted = \"#9aa3b6\"\n", DARK_TRUECOLOR);
    assert_eq!(t.fg_muted, rgb(0x9aa3b6));
    assert_eq!(theme("extends = \"dark\"\n[colors]\nfg = \"white\"\n", DARK_TRUECOLOR).fg_muted, base.fg_muted);
    // Whatever the colours, unread is bold and read is not.
    let t = theme("extends = \"terminal\"\n[colors]\nfg_muted = \"default\"\n", Look { truecolor: false, ..light });
    assert!(t.row_name(true).add_modifier.contains(Modifier::BOLD));
    assert!(!t.row_name(false).add_modifier.contains(Modifier::BOLD));
}

#[test]
fn a_worked_out_read_colour_goes_on_read_rows_only_and_a_hover_only_file_is_checked_too() {
    use super::super::code::contrast;
    use super::super::rows::{READ_APART, READ_ON_BG, READ_ON_HOVER};
    let base = crate::theme::DARK;
    // Body text near the base's muted colour; and a hover colour the base's muted colour does
    // not read on.
    for text in
        ["extends = \"dark\"\n[colors]\nfg = \"#9aa3b5\"\n", "extends = \"dark\"\n[colors]\nhover = \"#4a5466\"\n"]
    {
        let t = theme(text, DARK_TRUECOLOR);
        let (u, r) = (t.row_name(true).fg.unwrap(), t.row_name(false).fg.unwrap());
        assert!(contrast(u, r).unwrap() >= READ_APART, "{text}: unread from read");
        assert!(contrast(r, t.bg).unwrap() >= READ_ON_BG, "{text}: read on the background");
        assert!(contrast(r, t.hover).unwrap() >= READ_ON_HOVER, "{text}: read on the hover colour");
        assert_ne!(r, base.fg_muted, "{text}: read rows take the worked-out colour");
        // Headers, titles without the focus and hints keep the muted colour the file extends.
        assert_eq!(t.fg_muted, base.fg_muted, "{text}");
        assert_eq!(t.muted().fg, Some(base.fg_muted), "{text}");
        assert_eq!(t.hint().fg, theme("extends = \"dark\"\n", DARK_TRUECOLOR).hint().fg, "{text}");
        // The selection lifts a read row's name to body text, as it does a muted one.
        let mut buf = Buffer::empty(Rect::new(0, 0, 4, 1));
        buf[(1, 0)].set_symbol("a").set_style(t.row_name(false));
        t.paint_selection(&mut buf, Rect::new(0, 0, 4, 1), Selection::Focused);
        assert_eq!(buf[(1, 0)].fg, t.fg, "{text}: lifted under the selection");
    }
}
