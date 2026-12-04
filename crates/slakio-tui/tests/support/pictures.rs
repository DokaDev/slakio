//! The scripted app with pictures on (as the binary sets them in kitty) or off, `deploys` open
//! with messages the test writes, and the workspace's own emoji delivered as the binary's loop
//! delivers them: the list asked for and given, each picture asked for, given and decoded.
//! Shared by the flow test files (`#[path]`), each of which uses part of it.

#![allow(dead_code, reason = "each test file uses a part of it")]

use crate::scripted::Scripted;
use ratatui::buffer::Buffer;
use slakio_core::backend::{Command, Envelope, Event, Request};
use slakio_core::model::{Message, Reaction, Ts, WorkspaceId};
use slakio_core::sanitize::Remote;
use slakio_tui::app::Effect;
use slakio_tui::images::graphics::is_placeholder;
use slakio_tui::images::prepare;

/// Booted at `w`×`h`, pictures `on` or off.
pub fn booted(w: u16, h: u16, on: bool) -> Scripted {
    let mut s = Scripted::booted(true, None);
    if on {
        s.d.app.images.env = slakio_tui::images::detect::Env { term: "xterm-kitty".into(), ..Default::default() };
        (s.d.app.images.setting, s.d.app.images.tty) = ("auto".into(), true);
        s.d.app.images.resolve();
        assert!(s.d.app.images.on);
    }
    s.d.app.resize(w, h);
    s
}

/// Reactions `names`, each by 2 people the message does not name, none of them the user.
pub fn reactions(names: &[&str]) -> Vec<Reaction> {
    names.iter().map(|n| Reaction { name: Remote::new(*n), count: 2, mine: false, users: Vec::new() }).collect()
}

/// `deploys` opened with `messages` (text, reactions), oldest first, all by one person; its
/// workspace.
pub fn open(s: &mut Scripted, messages: Vec<(&str, Vec<Reaction>)>) -> WorkspaceId {
    s.d.list_cursor_on("deploys");
    s.keys("enter");
    let mut e = s.b.reply(0);
    let Event::History(page) = &mut e.event else { panic!("a page") };
    let ws = page.target.workspace().clone();
    let author = page.messages[0].user.clone();
    page.messages = (messages.into_iter().enumerate())
        .map(|(k, (text, reactions))| Message {
            ts: Ts(1_767_603_600_000_000 + k as u64 * 3_600_000_000),
            user: author.clone(),
            text: Remote::new(text),
            thread: None,
            reactions,
            edited: false,
            emoji_pictures: Vec::new(),
            client_msg_id: None,
            parent: None,
            system: None,
            files: Vec::new(),
        })
        .collect();
    page.complete = true;
    s.b.push(e);
    s.pump();
    ws
}

/// Draw a frame and ask for what it wanted, as the binary's loop does: the lists and pictures
/// asked for (taken from those the backend holds).
pub fn frame(s: &mut Scripted) -> Vec<Request> {
    s.d.screen();
    s.d.app.ask_images(s.d.now);
    s.pump();
    let (asked, kept) = s.b.held.drain(..).partition(|r| matches!(r.command, Command::Image { .. } | Command::Emoji));
    s.b.held = kept;
    asked
}

/// The list given, then each picture asked for given and decoded.
pub fn drawn(s: &mut Scripted) {
    let asked = frame(s);
    for r in asked.iter().filter(|r| r.command == Command::Emoji) {
        s.b.held.push(r.clone());
        let i = s.b.held.len() - 1;
        s.b.answer(i);
        s.pump();
    }
    for _ in 0..3 {
        let asked = frame(s);
        for r in asked.iter().filter(|r| matches!(r.command, Command::Image { .. })) {
            s.b.push(Envelope {
                generation: r.id,
                event: Event::Image { bytes: slakio_world::pictures::png("e", 64, 64) },
            });
            s.pump();
            for effect in s.d.app.take_effects() {
                if let Effect::Decode(job) = effect {
                    let result = prepare(&job, Some((9, 18)));
                    s.d.app.images.decoded((job.source, job.request), result);
                }
            }
        }
    }
}

/// Each row's placeholder cells: (row, their columns).
pub fn cells(buf: &Buffer) -> Vec<(u16, Vec<u16>)> {
    let area = buf.area;
    (0..area.height)
        .map(|y| (y, (0..area.width).filter(|&x| is_placeholder(buf[(x, y)].symbol())).collect::<Vec<_>>()))
        .filter(|(_, xs)| !xs.is_empty())
        .collect()
}

/// The text of row `y`'s cells `[x0, x1)`, a wide character once.
pub fn text_at(buf: &Buffer, y: u16, x0: u16, x1: u16) -> String {
    let mut out = String::new();
    let mut x = x0;
    while x < x1 {
        let symbol = buf[(x, y)].symbol();
        out.push_str(symbol);
        x += (slakio_tui::text::width(symbol) as u16).max(1);
    }
    out
}

/// A cache on disk, in a folder of its own (`tag`), holding the pictures of the emoji `names` of
/// `ws` as fetched, as the binary keeps them once fetched; the app's from now on. Its folder.
pub fn kept(s: &mut Scripted, ws: &WorkspaceId, names: &[&str], tag: &str) -> std::path::PathBuf {
    use slakio_core::picture_cache::PictureCache;
    let dir = std::env::temp_dir().join(format!("slakio-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cache = PictureCache::new(dir.clone());
    cache.open().expect("a folder");
    for name in names {
        let source = slakio_core::images::Source::Emoji(slakio_world::emoji::picture(ws.as_str(), name));
        let png = slakio_world::pictures::png("e", 64, 64);
        let _ = cache.store(&source, slakio_tui::images::cached::KEPT_AS, &png);
    }
    s.d.app.images.cache = Some(cache);
    dir
}

/// A frame drawn and the pictures it wanted read from the cache on disk, as the binary's loop
/// does; nothing is asked of the network. The next frame shows what was read.
pub fn read_kept(s: &mut Scripted) {
    let asked = frame(s);
    assert!(asked.iter().all(|r| !matches!(r.command, Command::Image { .. })), "nothing fetched: {asked:?}");
    let cache = s.d.app.images.cache.clone();
    let diag = s.d.app.images.diag().clone();
    let jobs =
        s.d.app.take_effects().into_iter().filter_map(|e| if let Effect::Decode(job) = e { Some(job) } else { None });
    for job in jobs.collect::<Vec<_>>() {
        let result = slakio_tui::images::cached::run(&job, Some((9, 18)), cache.as_ref(), &diag);
        s.d.app.images.decoded((job.source, job.request), result);
    }
}
