//! The app over the Slack backend itself, signed in to the tests' fake Slack, all in one process:
//! what the user does goes the whole way to the requests the fake received, which the tests count.
//! The app's clock is the test's (`d.now`), so a pause of seconds takes none.

#![allow(dead_code, reason = "each test file uses a part of the harness")]

use crate::demo::Demo;
use ratatui::crossterm::event::{Event as Term, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
use slakio_core::backend::{BackendHandle, Command, Envelope, Event, Generation, Post, Request};
use slakio_core::i18n::Lang;
use slakio_core::model::{ClientMsgId, Target, Ts, WorkspaceId};
use slakio_core::outgoing::{Broadcast, OutgoingText, Typed};
use slakio_core::secret::Credentials;
use slakio_fake::{FakeSlack, Logged};
use slakio_slack::governor::{FakeClock, Governor, Limits};
use slakio_slack::request::Endpoints;
use slakio_slack::{Client, Realtime};
use slakio_tui::app::App;
use slakio_tui::demo::DemoBackend;
use slakio_tui::keymap::parse_keys;
use slakio_tui::theme::Theme;
use slakio_world::World;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Past the hold of a question.
pub const HELD: Duration = Duration::from_millis(750);
/// How long the keys that do something rest after an answer and after the last one dropped.
pub const RESTED: Duration = Duration::from_millis(1500);
/// The longest a test waits for what it expects.
const LIMIT: Duration = Duration::from_secs(30);
/// How long a test watches that nothing more is asked, once all it expects is there.
const QUIET: Duration = Duration::from_millis(120);

pub struct SlackApp {
    rt: tokio::runtime::Runtime,
    pub d: Demo,
    pub fake: FakeSlack,
    pub handle: BackendHandle,
    pub governor: Arc<Governor>,
    pub clock: FakeClock,
    pub ws: WorkspaceId,
    /// The deletions and the reads of one message asked for and not answered yet.
    open: HashSet<Generation>,
}

impl SlackApp {
    pub fn new() -> Self {
        Self::with(120, 40, Lang::En)
    }

    /// Booted, live updates arriving, the first send accepted, and #general open.
    pub fn with(w: u16, h: u16, lang: Lang) -> Self {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let world = World::new(7);
        let ws = world.snapshot().workspaces[0].id.clone();
        let fake = rt.block_on(FakeSlack::start(world)).unwrap();
        let clock = FakeClock::default();
        let limits =
            Limits { write_spacing: Duration::ZERO, post_conversation_spacing: Duration::ZERO, ..Limits::default() };
        let governor = Governor::new(limits, Box::new(clock.clone()), true);
        let handle = rt.block_on(async { serve(&fake, &governor) });
        let mut app = App::new(lang, Theme::terminal());
        app.resize(w, h);
        app.connect(handle.capabilities);
        let d = Demo { app, backend: DemoBackend::new(World::demo()), now: Instant::now() };
        let mut s = Self { rt, d, fake, handle, governor, clock, ws, open: HashSet::new() };
        s.until("booted", |a| !a.model.workspaces().is_empty() && !a.showing_cached());
        let ids: Vec<_> = s.d.app.model.workspaces().iter().map(|w| (w.id.clone(), w.me.clone())).collect();
        for (ws, me) in ids {
            s.d.app.first_send.read(&ws, &me, true);
        }
        s.open("general");
        s
    }

    /// Conversation `name` open, its newest page in.
    pub fn open(&mut self, name: &str) {
        self.d.list_cursor_on(name);
        self.keys("enter");
        self.until("its messages", |a| a.focused_pane().is_some_and(|p| !p.messages().is_empty()));
        self.quiet();
    }

    /// Hand over what the app asked for, and take what the backend has by now.
    fn turn(&mut self) -> bool {
        let requests = self.d.app.take_commands(self.d.now);
        let mut busy = !requests.is_empty();
        for r in requests {
            if matches!(r.command, Command::Change(_) | Command::Original(_)) {
                self.open.insert(r.id);
            }
            if let Err(failed) = self.handle.send(r) {
                self.d.app.on_backend(failed, self.d.now);
            }
        }
        while let Ok(e) = self.handle.rx.try_recv() {
            busy = true;
            self.take(e);
        }
        busy
    }

    fn take(&mut self, e: Envelope) {
        self.open.remove(&e.generation);
        self.d.app.on_backend(e, self.d.now);
    }

    /// Let the backend and the fake run for a moment.
    fn work(&self) {
        self.rt.block_on(async { tokio::time::sleep(Duration::from_millis(2)).await });
    }

    /// Let the backend work until the fake got one more `method` than `before`.
    pub fn until_asked(&mut self, method: &str, before: usize) {
        let end = Instant::now() + LIMIT;
        while self.logged(method).len() <= before {
            assert!(Instant::now() < end, "{method} was not asked");
            self.turn();
            self.work();
        }
    }

    /// Let the backend work until `done`.
    pub fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let end = Instant::now() + LIMIT;
        loop {
            self.turn();
            if done(&self.d.app) {
                return;
            }
            assert!(Instant::now() < end, "timed out waiting for {what}:\n{}", self.d.screen());
            self.work();
        }
    }

    /// Let the backend work until every deletion and every read of one message asked for is
    /// answered, those an answer asked for too, then a frame.
    pub fn settle(&mut self) {
        let end = Instant::now() + LIMIT;
        while self.turn() || !self.open.is_empty() {
            assert!(Instant::now() < end, "not answered:\n{}", self.d.screen());
            self.work();
        }
        self.d.screen();
    }

    /// [`SlackApp::settle`], then watch for a moment that nothing more is asked.
    pub fn quiet(&mut self) {
        self.settle();
        let mut last = Instant::now();
        while last.elapsed() < QUIET {
            if self.turn() {
                last = Instant::now();
            }
            self.work();
        }
        self.d.screen();
    }

    /// Let the backend work until the screen has `words`.
    pub fn until_shows(&mut self, words: &str) {
        let end = Instant::now() + LIMIT;
        while !self.d.screen().contains(words) {
            assert!(Instant::now() < end, "no {words:?}:\n{}", self.d.screen());
            self.turn();
            self.work();
        }
    }

    /// The thread of `root` open from the selected message, its messages in.
    pub fn open_thread(&mut self, root: Ts) {
        self.select(root);
        let thread = self.thread(root);
        self.keys("enter");
        let there = |p: slakio_tui::app::PaneRef<'_>| *p.target() == thread && !p.messages().is_empty();
        self.until("the thread", |a| a.focused_pane().is_some_and(there));
    }

    /// Time passes for the app.
    pub fn wait(&mut self, by: Duration) {
        self.d.now += by;
        self.d.app.on_tick(self.d.now);
        self.turn();
    }

    /// Press keys (config notation), a hand's pause apart.
    pub fn keys(&mut self, notation: &str) {
        for k in parse_keys(notation).unwrap() {
            self.d.now += crate::demo::KEY;
            self.d.app.handle_event(Term::Key(k.to_event()), self.d.now);
        }
        self.turn();
    }

    pub fn press(&mut self, c: char) {
        self.d.now += crate::demo::KEY;
        self.d.app.handle_event(Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), self.d.now);
        self.turn();
    }

    /// `events` read together.
    pub fn burst(&mut self, events: Vec<Term>) {
        self.d.app.handle_events(events, self.d.now);
        self.turn();
    }

    /// A hand's click on `words`, as drawn.
    pub fn click(&mut self, words: &str) {
        let (x, y) = self.find(words);
        self.d.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        self.d.now += Duration::from_millis(80);
        self.d.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
        self.turn();
    }

    /// Where `words` start on the screen, one cell in.
    pub fn find(&self, words: &str) -> (u16, u16) {
        let screen = self.d.screen();
        let hit = screen.lines().enumerate().find_map(|(y, l)| l.find(words).map(|i| (&l[..i], y)));
        let (before, y) = hit.unwrap_or_else(|| panic!("no {words:?} on screen:\n{screen}"));
        (slakio_tui::text::width(before) as u16 + 1, y as u16)
    }

    pub fn here(&self) -> Target {
        self.d.app.focused_pane().expect("a pane").target().clone()
    }

    pub fn thread(&self, root: Ts) -> Target {
        let at = self.here();
        Target::Thread { workspace: at.workspace().clone(), conversation: at.conversation().clone(), thread: root }
    }

    /// The user posts `text` to `target` from another client; the message's time.
    pub fn post(&mut self, target: &Target, text: &str) -> Ts {
        self.post_as(target, text, false)
    }

    pub fn post_as(&mut self, target: &Target, text: &str, also_channel: bool) -> Ts {
        self.clock.advance(Duration::from_secs(60));
        // The backend posts only where it read.
        self.ask_apart(Command::Catchup { target: target.clone(), limit: 5 });
        let text = OutgoingText::from_typed(&Typed::new(text), Broadcast::Plain).unwrap();
        let post = Post { target: target.clone(), text, client: ClientMsgId::random(), also_channel };
        let Event::Posted(p) = self.ask_apart(Command::Post(Box::new(post))) else { panic!("not posted") };
        let ts = p.ts.unwrap_or_else(|| panic!("{p:?}"));
        // Its own frame: the message, or its place in its thread's count.
        let here = |p: slakio_tui::app::PaneRef<'_>| {
            p.messages().iter().any(|m| m.ts == ts || m.thread.is_some_and(|t| t.last_reply == ts))
        };
        self.until("the message in place", |a| a.open_panes().into_iter().any(here));
        ts
    }

    /// The backend's answer to `command`, asked apart from the app, which gets the rest.
    fn ask_apart(&mut self, command: Command) -> Event {
        let id = Generation(u64::MAX - self.fake.log().len() as u64);
        self.handle.send(Request { id, workspace: Some(self.ws.clone()), command }).unwrap();
        let end = Instant::now() + LIMIT;
        loop {
            assert!(Instant::now() < end, "no answer");
            while let Ok(e) = self.handle.rx.try_recv() {
                if e.generation == id {
                    return e.event;
                }
                self.take(e);
            }
            self.work();
        }
    }

    /// Message `ts` selected in the focused pane.
    pub fn select(&mut self, ts: Ts) {
        // The keys after an answer do nothing until a rest.
        self.d.now += RESTED;
        self.keys("G");
        for _ in 0..300 {
            let p = self.d.app.focused_pane().expect("a pane");
            if p.selected().map(|i| p.messages()[i].ts) == Some(ts) {
                return;
            }
            self.keys("k");
        }
        panic!("not in the pane");
    }

    /// The question about message `ts`, its message read.
    pub fn ask(&mut self, ts: Ts) {
        self.select(ts);
        self.keys("m d");
        self.read();
        self.quiet();
    }

    /// Let the backend work until the question's message was read, or could not be.
    pub fn read(&mut self) {
        let reading = self.d.app.i18n.label(slakio_core::i18n::Label::DialogDeleteReading).to_string();
        let end = Instant::now() + LIMIT;
        self.until("the question", |a| a.question().is_some());
        while self.d.screen().contains(&reading) {
            assert!(Instant::now() < end, "not read");
            self.turn();
            self.work();
        }
    }

    /// The question about `ts` answered yes, past its hold.
    pub fn delete(&mut self, ts: Ts) {
        self.ask(ts);
        self.d.now += HELD;
        self.press('y');
        self.quiet();
    }

    pub fn has(&self, ts: Ts) -> bool {
        self.d.app.focused_pane().expect("a pane").messages().iter().any(|m| m.ts == ts)
    }

    pub fn logged(&self, method: &str) -> Vec<Logged> {
        self.fake.log().into_iter().filter(|l| l.method() == method).collect()
    }

    /// The deletions the fake was asked for.
    pub fn deletions(&self) -> usize {
        self.logged("chat.delete").len()
    }

    /// Every request the fake got.
    pub fn requests(&self) -> usize {
        self.fake.log().len()
    }
}

fn serve(fake: &FakeSlack, governor: &Arc<Governor>) -> BackendHandle {
    let credentials = Credentials::new(concat!("xo", "xc-TEST"), "cookie-TEST");
    let client = Client::new(credentials, Endpoints::local(fake.addr()).unwrap(), governor.clone());
    slakio_slack::serve_live(client, Realtime::default())
}
