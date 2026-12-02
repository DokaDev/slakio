use super::table::{self, SETTINGS, find};
use super::*;
use crate::theme::{Background, Look};
use slakio_core::i18n::Lang;

const TRUECOLOR: Look = Look { truecolor: true, background: Background::Dark, no_color: false };

fn app() -> App {
    let mut a = App::new(Lang::En, Theme::terminal());
    a.load_at_start(TRUECOLOR, &Config::default(), true, Instant::now());
    a.prefs.download_env = None;
    a.prefs.network_env = None;
    a.prefs.writes_env = None;
    a.open_settings();
    a
}

use crate::theme::Theme;

fn key(a: &mut App, k: &str) {
    for k in crate::keymap::parse_keys(k).unwrap() {
        a.settings_key(k, Instant::now());
    }
}

fn saved(a: &mut App) -> Vec<(&'static str, String)> {
    a.take_effects()
        .into_iter()
        .filter_map(|e| match e {
            Effect::Save { key, value } => Some((key, value)),
            _ => None,
        })
        .collect()
}

fn select(a: &mut App, setting: &str) {
    a.prefs.screen.as_mut().unwrap().selected = find(setting).unwrap();
}

#[test]
fn j_and_k_go_round_the_rows() {
    let mut a = app();
    key(&mut a, "k");
    assert_eq!(a.prefs.screen.as_ref().unwrap().selected, SETTINGS.len() - 1, "up from the first: the last");
    key(&mut a, "j");
    assert_eq!(a.prefs.screen.as_ref().unwrap().selected, 0, "down from the last: the first");
    key(&mut a, "down down up");
    assert_eq!(a.prefs.screen.as_ref().unwrap().selected, 1);
}

#[test]
fn h_and_l_go_round_the_values_and_save_each() {
    let mut a = app();
    select(&mut a, "avatars");
    key(&mut a, "l");
    assert_eq!(a.setting_value(find("avatars").unwrap()), "image");
    key(&mut a, "l l");
    assert_eq!(a.setting_value(find("avatars").unwrap()), "initials", "round again");
    key(&mut a, "h");
    assert_eq!(a.setting_value(find("avatars").unwrap()), "off");
    assert!(!a.settings.avatars);
    assert_eq!(
        saved(&mut a),
        [("avatars", "image"), ("avatars", "off"), ("avatars", "initials"), ("avatars", "off")]
            .map(|(k, v)| (k, v.to_string()))
    );
    select(&mut a, "density");
    key(&mut a, "enter");
    assert!(a.settings.compact, "Enter is the next value too");
    key(&mut a, "space");
    assert!(!a.settings.compact);
    select(&mut a, "nav_rows");
    key(&mut a, "l");
    assert!(a.shell.nav_folded);
    assert_eq!(saved(&mut a).last(), Some(&("nav_rows", "collapsed".to_string())));
}

#[test]
fn the_screen_and_set_change_the_same_state() {
    // Every row is reachable from `:set`, and every key `:set` takes has a row.
    for (k, spec) in SETTINGS.iter().enumerate() {
        let value = match spec.values {
            table::Values::Themes => "dark".to_string(),
            table::Values::Fixed(v) => v[v.len() - 1].0.to_string(),
            table::Values::Folder => "~/x".to_string(),
            table::Values::Megabytes(p) => p[0].to_string(),
        };
        let line = format!("set {}={value}", spec.key);
        assert_eq!(table::parse_set(&line), Some(Ok((k, value.clone()))), "{line}");
        let mut a = app();
        a.apply_setting(k, &value, Instant::now()).unwrap();
        assert_eq!(a.setting_value(k), value, "{}", spec.key);
        assert_eq!(saved(&mut a), [(spec.key, value)]);
    }
    assert!(matches!(table::parse_set("set nope=1"), Some(Err(Msg::SetUnknownKey { .. }))));
}

#[test]
fn a_setting_for_the_next_launch_is_said_so_and_kept_in_prefs() {
    let mut a = app();
    select(&mut a, "language");
    key(&mut a, "l l");
    assert_eq!(a.prefs.config.language, "ko");
    assert_eq!(a.i18n.label(Label::SettingsTitle).to_string(), "Settings", "the language stays until the next launch");
    assert_eq!(a.setting_shown(find("language").unwrap()), ("ko".to_string(), "applies on next launch".to_string()));
    assert_eq!(saved(&mut a), [("language", "en".to_string()), ("language", "ko".to_string())]);
}

#[test]
fn a_custom_size_from_the_file_is_kept_until_changed() {
    let mut a = App::new(Lang::En, Theme::terminal());
    let cfg = Config { download_max_mb: 300, ..Config::default() };
    a.load_at_start(TRUECOLOR, &cfg, true, Instant::now());
    a.open_settings();
    let k = find("download_max_mb").unwrap();
    assert_eq!(a.setting_shown(k).0, "custom (300)");
    select(&mut a, "density");
    key(&mut a, "l");
    assert_eq!(a.setting_shown(k).0, "custom (300)", "another row changed: kept");
    select(&mut a, "download_max_mb");
    key(&mut a, "l");
    assert_eq!((a.prefs.config.download_max_mb, a.downloads.max), (1024, 1_024_000_000), "the next preset up");
    key(&mut a, "h h");
    assert_eq!(a.prefs.config.download_max_mb, 64);
    key(&mut a, "h");
    assert_eq!(a.prefs.config.download_max_mb, 4096, "round again");
}

#[test]
fn the_downloads_folder_is_typed_and_checked() {
    let mut a = app();
    a.downloads.home = Some(PathBuf::from("/home/me"));
    select(&mut a, "downloads");
    key(&mut a, "enter");
    for c in "saved".chars() {
        a.settings_key(KeyChord::char(c), Instant::now());
    }
    key(&mut a, "enter");
    let s = a.prefs.screen.as_ref().unwrap();
    assert_eq!(
        s.folder,
        Some(("saved".to_string(), Some(Msg::SettingsDownloadsRelative { path: "saved".to_string() }))),
        "a relative folder is refused and stays typed"
    );
    assert!(saved(&mut a).is_empty());
    key(&mut a, "ctrl+u");
    for c in "~/x".chars() {
        a.settings_key(KeyChord::char(c), Instant::now());
    }
    key(&mut a, "enter");
    assert_eq!(a.prefs.screen.as_ref().unwrap().folder, None);
    assert_eq!(a.prefs.config.downloads, "~/x");
    assert_eq!(a.downloads.dir, Some(PathBuf::from("/home/me").join("x")), "used from the next download");
    assert_eq!(saved(&mut a), [("downloads", "~/x".to_string())]);
    key(&mut a, "enter esc");
    assert_eq!(a.prefs.screen.as_ref().unwrap().folder, None, "Esc leaves the folder as it was");
    assert_eq!(a.prefs.config.downloads, "~/x");
}

#[test]
fn the_environment_s_network_off_is_shown_over_the_saved_value_and_not_changed() {
    let mut a = app();
    let k = find("network").unwrap();
    assert_eq!(a.setting_shown(k).0, "on", "the saved value, nothing over it");
    a.prefs.network_env = Some("off".to_string());
    let (value, what) = a.setting_shown(k);
    assert_eq!((value.as_str(), what.as_str()), ("off", "Fixed by SLAKIO_NETWORK=off"));
    select(&mut a, "network");
    key(&mut a, "l h");
    assert_eq!(a.prefs.config.network, "on", "the saved value stays");
    let e = a.apply_setting(k, "off", Instant::now()).unwrap_err();
    assert_eq!(e, Msg::SettingsNetworkEnv { env: "SLAKIO_NETWORK=off".to_string() }, ":set cannot change it either");
    assert!(saved(&mut a).is_empty());
}

#[test]
fn reactions_row_defaults_on_is_in_the_network_group_and_applies_at_once() {
    let mut a = app();
    let k = find("reactions").unwrap();
    let spec = SETTINGS[k];
    assert_eq!((spec.group, spec.restart), (table::Group::Network, false), "a network row, at once");
    assert_eq!(a.setting_value(k), "on", "on unless turned off");
    a.backend =
        Some(slakio_core::backend::Capabilities { demo: false, read_only: true, reactions: true, messages: false });
    a.resize(120, 40);
    assert!(a.reactions_allowed());
    // Off from the screen: the governor is told at once, the file keeps it.
    select(&mut a, "reactions");
    key(&mut a, "l");
    assert_eq!(a.prefs.config.reactions, "off");
    assert!(!a.reactions_allowed(), "no write is offered");
    let effects = a.take_effects();
    assert!(effects.contains(&Effect::Reactions(false)), "{effects:?}");
    assert!(effects.contains(&Effect::Save { key: "reactions", value: "off".to_string() }), "{effects:?}");
    assert_eq!(
        a.status.notice(Instant::now()).map(|n| a.i18n.msg(&n.msg).to_string()).as_deref(),
        Some("reactions: off")
    );
    // On again with `:set`.
    a.apply_setting(k, "on", Instant::now()).unwrap();
    assert!(a.take_effects().contains(&Effect::Reactions(true)));
    assert!(a.reactions_allowed());
}

#[test]
fn the_reaction_words_are_in_both_languages() {
    use slakio_core::i18n::{I18n, Lang};
    let (en, ko) = (I18n::new(Lang::En), I18n::new(Lang::Ko));
    for l in
        [Label::StatusReactionsOn, Label::SettingsLabelReactions, Label::SettingsAboutReactions, Label::FailReadOnly]
    {
        let (e, k) = (en.label(l).to_string(), ko.label(l).to_string());
        assert!(!e.is_empty() && !k.is_empty() && e != k, "{l:?}: {e} / {k}");
    }
    assert_eq!(en.label(Label::StatusReactionsOn), "reactions on");
    assert_eq!(en.label(Label::FailReadOnly), "Not allowed here: only reactions can be changed");
    assert_eq!(en.label(Label::ComposerReadOnly), "Read only: nothing can be sent", "messages still cannot be");
}

#[test]
fn slakio_writes_off_keeps_the_reactions_row_off() {
    let mut a = app();
    let k = find("reactions").unwrap();
    a.backend =
        Some(slakio_core::backend::Capabilities { demo: false, read_only: true, reactions: true, messages: false });
    a.resize(120, 40);
    a.prefs.writes_env = Some("off".to_string());
    assert!(!a.reactions_allowed(), "the environment wins over the setting on");
    let (value, what) = a.setting_shown(k);
    assert_eq!((value.as_str(), what.as_str()), ("off", "Fixed by SLAKIO_WRITES=off"));
    select(&mut a, "reactions");
    key(&mut a, "l h enter");
    assert_eq!(a.prefs.config.reactions, "on", "the saved value stays");
    let e = a.apply_setting(k, "on", Instant::now()).unwrap_err();
    assert_eq!(e, Msg::SettingsNetworkEnv { env: "SLAKIO_WRITES=off".to_string() }, ":set cannot change it either");
    assert!(a.take_effects().is_empty(), "nothing saved, the governor not told");
    assert!(!a.reactions_allowed());
}

/// A backend that may react and post.
const WRITES: slakio_core::backend::Capabilities =
    slakio_core::backend::Capabilities { demo: false, read_only: false, reactions: true, messages: true };

#[test]
fn messages_row_is_in_the_network_group_and_applies_at_once() {
    let mut a = app();
    let k = find("messages").unwrap();
    assert_eq!(k, find("reactions").unwrap() + 1, "right after the reactions row");
    let spec = SETTINGS[k];
    assert_eq!((spec.group, spec.restart), (table::Group::Network, false), "a network row, at once");
    assert_eq!(a.setting_value(k), "on", "on unless turned off");
    a.backend = Some(WRITES);
    a.resize(120, 40);
    assert!(a.messages_allowed() && a.reactions_allowed());
    // Off from the screen: the governor is told at once, the file keeps it.
    select(&mut a, "messages");
    key(&mut a, "l");
    assert_eq!(a.prefs.config.messages, "off");
    assert!(!a.messages_allowed(), "no message is sent");
    assert!(a.reactions_allowed(), "reactions have a switch of their own");
    let effects = a.take_effects();
    assert!(effects.contains(&Effect::Messages(false)), "{effects:?}");
    assert!(effects.contains(&Effect::Save { key: "messages", value: "off".to_string() }), "{effects:?}");
    assert!(!effects.iter().any(|e| matches!(e, Effect::Reactions(_))), "{effects:?}");
    assert_eq!(
        a.status.notice(Instant::now()).map(|n| a.i18n.msg(&n.msg).to_string()).as_deref(),
        Some("messages: off")
    );
    // On again with `:set`.
    assert_eq!(table::parse_set("set messages=ON"), Some(Ok((k, "on".to_string()))));
    a.apply_setting(k, "on", Instant::now()).unwrap();
    assert!(a.take_effects().contains(&Effect::Messages(true)));
    assert!(a.messages_allowed());
    // Reactions off leave messages on.
    a.apply_setting(find("reactions").unwrap(), "off", Instant::now()).unwrap();
    assert!(a.messages_allowed() && !a.reactions_allowed());
    assert!(!a.take_effects().iter().any(|e| matches!(e, Effect::Messages(_))));
}

#[test]
fn slakio_writes_off_keeps_the_messages_row_off_and_fixed() {
    let mut a = app();
    let k = find("messages").unwrap();
    a.backend = Some(WRITES);
    a.resize(120, 40);
    assert!(a.messages_allowed());
    a.prefs.writes_env = Some("off".to_string());
    assert!(!a.messages_allowed(), "the environment wins over the setting on");
    let (value, what) = a.setting_shown(k);
    assert_eq!((value.as_str(), what.as_str()), ("off", "Fixed by SLAKIO_WRITES=off"));
    select(&mut a, "messages");
    key(&mut a, "l h enter");
    assert_eq!(a.prefs.config.messages, "on", "the saved value stays");
    let e = a.apply_setting(k, "on", Instant::now()).unwrap_err();
    assert_eq!(e, Msg::SettingsNetworkEnv { env: "SLAKIO_WRITES=off".to_string() }, ":set cannot change it either");
    assert!(a.take_effects().is_empty(), "nothing saved, the governor not told");
    assert!(!a.messages_allowed());
}

#[test]
fn the_messages_switch_reaches_the_governor_at_start_and_at_once() {
    // At start the app takes the file's value (the binary gives the governor the same one).
    let mut a = App::new(Lang::En, Theme::terminal());
    let cfg = Config { messages: "off".to_string(), ..Config::default() };
    a.load_at_start(TRUECOLOR, &cfg, true, Instant::now());
    a.prefs.writes_env = None;
    a.backend = Some(WRITES);
    let k = find("messages").unwrap();
    assert_eq!(a.setting_value(k), "off");
    assert!(!a.messages_allowed(), "off in the file: off from the start");
    assert!(a.reactions_allowed());
    // Each change is told at once, in the order made.
    for value in ["on", "off", "on"] {
        a.apply_setting(k, value, Instant::now()).unwrap();
    }
    let told: Vec<bool> = a
        .take_effects()
        .into_iter()
        .filter_map(|e| if let Effect::Messages(on) = e { Some(on) } else { None })
        .collect();
    assert_eq!(told, [true, false, true]);
    assert!(a.messages_allowed());
}

#[test]
fn why_no_message_is_sent_names_the_switch_that_stops_it() {
    let mut a = app();
    let why = |a: &App| match a.send_off_why() {
        Msg::Label(l) => l,
        other => panic!("{other:?}"),
    };
    a.backend = Some(slakio_core::backend::Capabilities { messages: false, ..WRITES });
    assert!(!a.messages_allowed());
    assert_eq!(why(&a), Label::FailReadOnly, "a backend that cannot post");
    a.backend = Some(WRITES);
    a.prefs.writes_env = Some("off".to_string());
    a.prefs.config.messages = "off".to_string();
    assert_eq!(why(&a), Label::SendOffEnv, "the run's switch before the setting");
    a.prefs.writes_env = None;
    assert_eq!(why(&a), Label::SendOffSetting);
    a.prefs.config.messages = "on".to_string();
    a.model.net.off = true;
    assert!(!a.messages_allowed());
    assert_eq!(why(&a), Label::SendNetOff);
}

#[test]
fn the_environment_s_downloads_folder_is_shown_and_not_changed() {
    let mut a = app();
    a.prefs.download_env = Some("/tmp/dl".to_string());
    select(&mut a, "downloads");
    key(&mut a, "enter");
    assert_eq!(a.prefs.screen.as_ref().unwrap().folder, None, "nothing to type");
    let (value, what) = a.setting_shown(find("downloads").unwrap());
    assert_eq!((value.as_str(), what.as_str()), ("/tmp/dl", "Fixed by SLAKIO_DOWNLOAD_DIR"));
    let k = find("downloads").unwrap();
    assert!(a.apply_setting(k, "~/y", Instant::now()).is_err(), ":set cannot change it either");
    assert!(saved(&mut a).is_empty());
}

#[test]
fn a_theme_is_shown_then_kept_or_given_back() {
    let mut a = app();
    let before = a.theme.clone();
    key(&mut a, "l l");
    let shown = a.prefs.screen.as_ref().unwrap().themes[2].clone();
    assert_eq!(a.theme, a.theme_named(&shown).unwrap(), "drawn with the theme shown");
    assert!(saved(&mut a).is_empty(), "showing saves nothing");
    key(&mut a, "esc");
    assert_eq!(a.theme, before, "Esc gives the theme back");
    assert!(a.prefs.screen.is_none());
    a.open_settings();
    key(&mut a, "l enter");
    assert_eq!(a.theme_setting, "terminal");
    assert_eq!(saved(&mut a), [("theme", "terminal".to_string())]);
    key(&mut a, "esc");
    assert_eq!(a.theme_setting, "terminal", "kept");
}

/// Typed as the terminal delivers it: one key event per character.
fn typed(a: &mut App, text: &str) {
    use ratatui::crossterm::event::{Event, KeyEvent};
    for c in text.chars() {
        a.handle_event(Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), Instant::now());
    }
}

#[test]
fn hangul_typed_into_the_inputs_stays_hangul() {
    // "~/da-un-ro-deu" and "nae-te-ma" as precomposed syllables, "eo" (the `j` key) as a jamo.
    let mut a = app();
    a.downloads.home = Some(PathBuf::from("/home/me"));
    select(&mut a, "downloads");
    key(&mut a, "enter");
    typed(&mut a, "~/\u{B2E4}\u{C6B4}\u{B85C}\u{B4DC}");
    key(&mut a, "enter");
    assert_eq!(
        saved(&mut a),
        [("downloads", "~/\u{B2E4}\u{C6B4}\u{B85C}\u{B4DC}".to_string())],
        "saved as typed, not as QWERTY keys"
    );
    assert_eq!(a.prefs.config.downloads, "~/\u{B2E4}\u{C6B4}\u{B85C}\u{B4DC}");
    select(&mut a, "theme");
    typed(&mut a, "c");
    key(&mut a, "ctrl+u");
    typed(&mut a, "\u{B0B4}\u{D14C}\u{B9C8}");
    assert_eq!(a.prefs.screen.as_ref().unwrap().name.as_ref().map(|n| n.0.as_str()), Some("\u{B0B4}\u{D14C}\u{B9C8}"));
    key(&mut a, "esc");
    typed(&mut a, "\u{3153}");
    assert_eq!(a.prefs.screen.as_ref().unwrap().selected, find("theme").unwrap() + 1, "the list still moves on jamo");
}

#[test]
fn every_fixed_row_takes_the_config_file_s_values_and_the_palette_suggests_them() {
    use crate::app::palette::{AVATAR_VALUES, DENSITY_VALUES, ICON_VALUES, IMAGE_VALUES};
    let names = |key: &str| match SETTINGS[find(key).unwrap()].values {
        table::Values::Fixed(v) => v.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
        _ => unreachable!("{key} is not a fixed row"),
    };
    let sorted = |v: &[&'static str]| {
        let mut v = v.to_vec();
        v.sort_unstable();
        v
    };
    for (key, core) in [
        ("density", config::DENSITIES),
        ("nav_rows", config::NAV_ROWS),
        ("avatars", config::AVATARS),
        ("images", config::IMAGES),
        ("animate", config::ANIMATE),
        ("language", config::LANGUAGES),
        ("network", config::NETWORK),
        ("messages", config::MESSAGES),
        ("live", config::LIVE),
        ("restore", config::RESTORE),
        ("cache", config::CACHE),
    ] {
        assert_eq!(sorted(&names(key)), sorted(core), "{key}");
    }
    // `ask` is the first launch's question; once answered it is `on` or `off`, all a row shows.
    let icons: Vec<&str> = config::ICONS.iter().copied().filter(|v| *v != "ask").collect();
    assert_eq!(sorted(&names("icons")), sorted(&icons));
    for (key, palette) in
        [("density", DENSITY_VALUES), ("icons", ICON_VALUES), ("avatars", AVATAR_VALUES), ("images", IMAGE_VALUES)]
    {
        assert_eq!(names(key), palette, "{key}: the palette suggests the row's values");
    }
}

#[test]
fn a_paste_goes_into_the_input_open_and_nowhere_else() {
    use ratatui::crossterm::event::Event;
    let mut a = app();
    a.handle_event(Event::Paste("/tmp/x".to_string()), Instant::now());
    assert!(!a.cmdline.is_open() && a.cmdline.text().is_empty(), "no input open: the paste goes nowhere");
    select(&mut a, "downloads");
    key(&mut a, "enter ctrl+u");
    // A folder every system takes (an absolute path differs between them).
    a.handle_event(Event::Paste("~/pasted\n".to_string()), Instant::now());
    assert_eq!(a.prefs.screen.as_ref().unwrap().folder.as_ref().map(|f| f.0.as_str()), Some("~/pasted"));
    key(&mut a, "enter");
    assert_eq!(saved(&mut a), [("downloads", "~/pasted".to_string())]);
}

#[test]
fn every_row_reads_and_writes_its_own_setting_alone() {
    // A row the lookups do not name panics here (never another setting's value shown or set).
    for (k, spec) in SETTINGS.iter().enumerate() {
        let mut a = app();
        let before: Vec<String> = (0..SETTINGS.len()).map(|i| a.setting_value(i)).collect();
        let value = match spec.values {
            table::Values::Themes => "dark".to_string(),
            table::Values::Fixed(v) => v.iter().map(|(n, _)| (*n).to_string()).find(|n| *n != before[k]).unwrap(),
            table::Values::Folder => "~/x".to_string(),
            table::Values::Megabytes(p) => p[0].to_string(),
        };
        a.apply_setting(k, &value, Instant::now()).unwrap();
        for (i, was) in before.iter().enumerate().filter(|(i, _)| *i != k) {
            assert_eq!(&a.setting_value(i), was, "{} changed {}", spec.key, SETTINGS[i].key);
        }
        assert_eq!(a.setting_value(k), value, "{}", spec.key);
    }
}

#[test]
fn small_things_of_the_screen() {
    // `h`/`l` on the downloads row type a folder, as the keys line says.
    let mut a = app();
    select(&mut a, "downloads");
    key(&mut a, "l");
    assert!(a.prefs.screen.as_ref().unwrap().folder.is_some());
    // `Ctrl+U` clears what was typed and why it could not be used.
    for c in "rel".chars() {
        a.settings_key(KeyChord::char(c), Instant::now());
    }
    key(&mut a, "enter ctrl+u");
    assert_eq!(a.prefs.screen.as_ref().unwrap().folder, Some((String::new(), None)));
    key(&mut a, "esc esc");
    // The theme set, in another case than the list's: shown from where it is.
    a.theme_setting = "Terminal".to_string();
    a.open_settings();
    key(&mut a, "l");
    assert_eq!(a.prefs.screen.as_ref().unwrap().preview.as_ref().map(|p| p.index), Some(2));
    key(&mut a, "esc");
    // A drag going on when the screen opens stops (its button-up goes to the screen).
    a.tab_drag = Some(0);
    a.open_settings();
    assert_eq!(a.tab_drag, None);
}

#[test]
fn animate_is_a_pictures_row_and_set_turns_it_off_and_on() {
    let mut a = app();
    let k = find("animate").unwrap();
    assert_eq!(SETTINGS[k].group, table::Group::Pictures);
    assert_eq!(a.setting_value(k), "on", "on by default");
    let Some(Ok((row, value))) = table::parse_set("set animate=OFF") else { panic!(":set animate=OFF") };
    a.apply_setting(row, &value, Instant::now()).unwrap();
    assert!(!a.images.animates());
    assert_eq!(a.setting_value(k), "off");
    assert_eq!(a.prefs.config.animate, "off");
    assert_eq!(saved(&mut a), [("animate", "off".to_string())]);
    select(&mut a, "animate");
    key(&mut a, "l");
    assert!(a.images.animates(), "the screen turns it on again");
    assert_eq!(saved(&mut a), [("animate", "on".to_string())]);
    for (lang, word) in [(Lang::En, "Animate"), (Lang::Ko, "\u{c6c0}\u{c9c1}\u{c784}")] {
        let i18n = slakio_core::i18n::I18n::new(lang);
        assert_eq!(i18n.label(Label::SettingsLabelAnimate).to_string(), word, "{lang:?}");
        for l in [Label::SettingsAboutAnimate, Label::AnimateOn, Label::AnimateOff] {
            assert!(!i18n.label(l).to_string().is_empty(), "{lang:?} {l:?}");
        }
    }
}

#[test]
fn the_sidebar_orders_are_sidebar_rows_set_and_read_at_launch() {
    use slakio_core::model::Sort;
    let mut a = app();
    for (setting, default, other) in [("channel_sort", "alphabetical", "recent"), ("dm_sort", "recent", "alphabetical")]
    {
        let k = find(setting).unwrap();
        assert_eq!(SETTINGS[k].group, table::Group::Sidebar);
        assert_eq!(a.setting_value(k), default, "{setting}");
        let line = format!("set {setting}={}", other.to_uppercase());
        let Some(Ok((row, value))) = table::parse_set(&line) else { panic!("{line}") };
        a.apply_setting(row, &value, Instant::now()).unwrap();
        assert_eq!(a.setting_value(k), other);
        assert_eq!(saved(&mut a), [(setting, other.to_string())]);
    }
    assert_eq!((a.shell.sorting.channels, a.shell.sorting.dms), (Sort::Recent, Sort::Alphabetical));
    assert_eq!((a.prefs.config.channel_sort.as_str(), a.prefs.config.dm_sort.as_str()), ("recent", "alphabetical"));
    let mut b = App::new(Lang::En, Theme::terminal());
    let cfg = Config { channel_sort: "recent".into(), dm_sort: "alphabetical".into(), ..Config::default() };
    b.load_at_start(TRUECOLOR, &cfg, true, Instant::now());
    assert_eq!((b.shell.sorting.channels, b.shell.sorting.dms), (Sort::Recent, Sort::Alphabetical));
}
