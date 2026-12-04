//! No write is offered while reactions may not be sent: the palette's `:react` and `:unreact`
//! rows, and the help's rows of `u`, `:react`, `:unreact` and `:undo`, show only while they may;
//! `:undo` typed whole then says why nothing is sent.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "the shared harness has more than these tests use")]
mod scripted;

use ratatui::crossterm::event::{Event as Term, KeyCode, KeyEvent, KeyModifiers};
use scripted::Scripted;
use slakio_tui::action::{Action, PaneAction};
use slakio_tui::app::help::Row;
use slakio_tui::app::palette::Item;

/// The ways reactions may not be sent: the backend read-only, the setting off, the run's switch
/// off, the network off. `None`: they may.
const OFFS: [Option<fn(&mut Scripted)>; 5] = [
    None,
    Some(|s| {
        s.d.app.backend = Some(slakio_core::backend::Capabilities { reactions: false, ..s.b.caps });
    }),
    Some(|s| s.d.app.prefs.config.reactions = "off".to_string()),
    Some(|s| s.d.app.prefs.writes_env = Some("off".to_string())),
    Some(|s| s.d.app.model.net.off = true),
];

/// Booted over a backend that may react, with `off` applied.
fn booted(off: Option<fn(&mut Scripted)>) -> Scripted {
    let mut s = Scripted::booted(true, None);
    s.b.caps.reactions = true;
    s.d.app.backend = Some(s.b.caps);
    if let Some(off) = off {
        off(&mut s);
    }
    s
}

/// The palette open with `text` typed after its `:`.
fn typed(s: &mut Scripted, text: &str) {
    s.keys(":");
    for c in text.chars() {
        s.d.app.handle_event(Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), s.d.now);
    }
}

#[test]
fn the_palette_offers_react_and_unreact_only_while_writes_are_allowed() {
    for (k, off) in OFFS.into_iter().enumerate() {
        for (line, add) in [("react tada", true), ("unreact tada", false)] {
            let mut s = booted(off);
            assert_eq!(s.d.app.reactions_allowed(), off.is_none(), "case {k}");
            typed(&mut s, line);
            let offered = s.d.app.palette_items().contains(&Item::React(add));
            assert_eq!(offered, off.is_none(), "case {k}: :{line}");
        }
    }
}

#[test]
fn undo_typed_while_writes_are_off_says_why_nothing_is_sent() {
    let whys = [
        "Not allowed here: only reactions can be changed",
        "Reactions are off: :set reactions=on",
        "Reactions are switched off for this run",
        "Network is off: nothing was sent",
    ];
    for (k, (off, why)) in OFFS.into_iter().skip(1).zip(whys).enumerate() {
        let mut s = booted(off);
        typed(&mut s, "undo");
        s.keys("enter");
        let line = s.d.status_line();
        assert!(line.contains(why), "case {k}: {line}");
        assert!(s.d.app.palette_box().is_none(), "case {k}: the palette closed");
    }
}

#[test]
fn the_help_lists_write_actions_only_while_writes_are_allowed() {
    let writes = [PaneAction::React, PaneAction::Unreact, PaneAction::UndoReaction].map(Action::Pane);
    for (k, off) in OFFS.into_iter().enumerate() {
        let mut s = booted(off);
        s.keys("?");
        // Every section open: the filter shows every row that matches it.
        let listed: Vec<Action> = ["react", "undo"]
            .into_iter()
            .flat_map(|word| {
                s.keys("/");
                for c in word.chars() {
                    s.d.app.handle_event(Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), s.d.now);
                }
                let rows = s.d.app.help_rows();
                s.keys("esc");
                rows.into_iter().filter_map(|r| match r {
                    Row::Entry { action, .. } => Some(action),
                    Row::Section { .. } | Row::Note { .. } => None,
                })
            })
            .collect();
        for a in writes {
            assert_eq!(listed.contains(&a), off.is_none(), "case {k}: {a:?} in {listed:?}");
        }
    }
}

/// The colour of the status line's cells where `mark` starts.
fn mark_colour(s: &Scripted, mark: &str) -> Option<ratatui::style::Color> {
    let buf = s.d.buffer();
    let y = buf.area.height - 1;
    let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect();
    let at = row.find(mark).unwrap_or_else(|| panic!("{mark:?} in {row}"));
    // The row's cells are one character each up to the mark (the status line's left part is ASCII
    // and box glyphs here): its cell is at its character index.
    let x = row[..at].chars().count() as u16;
    buf[(x, y)].style().fg
}

#[test]
fn the_status_mark_stands_out_while_writes_are_allowed() {
    let s = booted(None);
    let t = &s.d.app.theme;
    assert_ne!(t.accent().fg, t.muted().fg, "the theme tells them apart");
    assert_eq!(mark_colour(&s, "reactions on"), t.accent().fg, "the accent while a click writes");
    // A backend that may post too: `writes on`, in the accent as well.
    let mut s = booted(None);
    (s.b.caps.read_only, s.b.caps.messages) = (false, true);
    s.d.app.backend = Some(s.b.caps);
    let t = &s.d.app.theme;
    assert_eq!(mark_colour(&s, "writes on"), t.accent().fg, "the accent while Enter sends");
    // Read-only: as it was, never the accent.
    let s = Scripted::booted(true, None);
    let t = &s.d.app.theme;
    assert_eq!(mark_colour(&s, "read only"), t.warm().fg);
    assert_ne!(mark_colour(&s, "read only"), t.accent().fg);
}

#[test]
fn write_actions_are_offered_nowhere_while_writes_are_off() {
    use slakio_tui::action::REGISTRY;
    use slakio_tui::app::WHICH_KEY_DELAY;
    let quick = |a: Action| matches!(a, Action::Pane(PaneAction::QuickReact(_)));
    for (k, off) in OFFS.into_iter().enumerate() {
        // A message selected, then writes switched off.
        let mut s = booted(None);
        s.d.list_cursor_on("deploys");
        s.keys("enter");
        s.b.answer(0);
        s.pump();
        s.keys("k");
        if let Some(off) = off {
            off(&mut s);
        }
        let on = off.is_none();
        // The which-key popup of `m`.
        s.keys("m");
        s.d.now += WHICH_KEY_DELAY;
        let screen = s.d.screen();
        s.keys("esc");
        assert!(screen.contains("Copy the selected messages"), "case {k}:\n{screen}");
        assert_eq!(screen.contains("React to message"), on, "case {k}:\n{screen}");
        assert_eq!(screen.contains("1\u{2026}3"), on, "case {k}:\n{screen}");
        // The menu.
        s.keys("m m");
        let keys: Vec<String> = s.d.app.menu_rows().into_iter().map(|(key, _)| key).collect();
        s.keys("esc");
        assert!(keys.contains(&"y".to_string()), "case {k}: {keys:?}");
        for write in ["1", "2", "3", "e", "u"] {
            assert_eq!(keys.contains(&write.to_string()), on && write != "u", "case {k}: {write} in {keys:?}");
        }
        // The palette.
        typed(&mut s, "quick");
        let items = s.d.app.palette_items();
        s.keys("esc");
        let listed =
            items.iter().any(|i| matches!(i, Item::Action(i) | Item::Command(i) if quick(REGISTRY[*i].action)));
        assert_eq!(listed, on, "case {k}: {items:?}");
        // The help.
        s.keys("?");
        s.keys("/");
        for c in "quick".chars() {
            s.d.app.handle_event(Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), s.d.now);
        }
        let rows = s.d.app.help_rows();
        let listed = rows.iter().any(|r| matches!(r, Row::Entry { action, .. } if quick(*action)));
        assert_eq!(listed, on, "case {k}: {rows:?}");
    }
}
