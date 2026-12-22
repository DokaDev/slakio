//! Writing in a composer with the list of people to mention, a frame drawn after every key as
//! the binary's loop draws one (the list picks only what was on screen).

#![allow(dead_code, reason = "each test file uses a part of it")]

use crate::scripted::Scripted;
use ratatui::crossterm::event::Event;
use slakio_core::backend::Snapshot;
use slakio_core::i18n::Label;
use slakio_core::model::{User, UserId};
use slakio_core::sanitize::Remote;
use slakio_world::World;
use std::time::Duration;

/// `name` open over a backend that posts, its composer written in, a frame drawn.
pub fn writing(name: &str) -> Scripted {
    let mut s = Scripted::posting();
    s.writing(name);
    s.d.screen();
    s
}

/// [`writing`], with more people in the first workspace: those `more` makes from its own.
pub fn with_people(more: impl Fn(&[User]) -> Vec<User>, name: &str) -> Scripted {
    with_snapshot(|s| s.users.extend(more(&s.users.clone())), name)
}

/// [`writing`], booted from the demo's snapshot as `edit` leaves it.
pub fn with_snapshot(edit: impl FnOnce(&mut Snapshot), name: &str) -> Scripted {
    let mut snapshot = World::demo().snapshot().clone();
    edit(&mut snapshot);
    let mut s = Scripted::booted(true, Some(snapshot));
    (s.b.caps.messages, s.b.caps.reactions) = (true, true);
    s.d.app.backend = Some(s.b.caps);
    s.accept_first_sends();
    s.writing(name);
    s.d.screen();
    s
}

/// Someone of the workspace of `people`: `id`, their handle and the name they go by.
pub fn person(people: &[User], id: &str, handle: &str, name: &str) -> User {
    let like = people.iter().find(|u| !u.bot && u.id.as_str().ends_with("001")).expect("a person").clone();
    User {
        id: UserId::new(id),
        name: Remote::new(handle),
        display_name: Remote::new(name),
        avatar: None,
        status: None,
        ..like
    }
}

/// Type `text`, a frame after each key.
pub fn typed(s: &mut Scripted, text: &str) {
    for c in text.chars() {
        match c {
            '\n' => s.keys("ctrl+j"),
            c => s.type_text(c.encode_utf8(&mut [0; 4])),
        }
        s.d.screen();
    }
}

/// Press `keys`, a frame after each.
pub fn press(s: &mut Scripted, keys: &str) {
    for k in keys.split(' ') {
        s.keys(k);
        s.d.screen();
    }
}

/// `events` read together `gap` ms after what came before, a frame after each, as the binary's
/// loop runs them.
pub fn read_after(s: &mut Scripted, gap: u64, events: Vec<Event>) {
    s.d.now += Duration::from_millis(gap);
    s.d.app.take_events(events, s.d.now);
    while s.d.app.next_event(s.d.now).is_some() {
        s.pump();
        s.d.screen();
    }
}

/// `ms` pass with nothing read: the loop wakes when the app asked it to, and draws.
pub fn idle(s: &mut Scripted, ms: u64) {
    let end = s.d.now + Duration::from_millis(ms);
    while let Some(at) = s.d.app.deadline().filter(|at| *at <= end) {
        s.d.now = at.max(s.d.now);
        assert!(s.d.app.on_tick(s.d.now), "it wakes for something");
        s.d.screen();
    }
    s.d.now = end;
}

pub fn enter(s: &mut Scripted) {
    press(s, "enter");
}

/// The names listed, top down.
pub fn names(s: &Scripted) -> Vec<String> {
    s.d.app.mention_names().expect("the list shows")
}

/// The words of the one highlighted.
pub fn on(s: &Scripted) -> Option<String> {
    s.d.app.mention_highlighted()
}

pub fn composer(s: &Scripted) -> String {
    s.d.app.focused_pane().expect("a pane").composer_text().to_string()
}

/// Whoever is picked in the composer, by the words it shows.
pub fn picked(s: &Scripted) -> Vec<String> {
    s.d.app.focused_pane().expect("a pane").composer_mentions()
}

/// The id of whoever goes by `name` in the first workspace.
pub fn id_of(s: &Scripted, name: &str) -> String {
    let ws = &s.d.app.model.workspaces()[0].id;
    let mut people = s.d.app.model.people(ws);
    people.find(|u| u.display_name.line().as_str() == name).expect("known").id.as_str().to_string()
}

/// The status line says all of `label`.
pub fn said(s: &Scripted, label: Label) -> bool {
    let squeeze = |t: &str| t.split_whitespace().collect::<String>();
    squeeze(&s.d.status_line()).contains(&squeeze(&s.d.app.i18n.label(label)))
}
