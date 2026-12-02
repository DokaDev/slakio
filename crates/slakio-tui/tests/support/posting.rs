//! Sending over the scripted backend: one that posts (and reacts) as Slack's, the first send in
//! every workspace accepted already or not, what it was asked to post, and the answers.

#![allow(dead_code, reason = "each send test file uses a part of it")]

use crate::scripted::Scripted;
use ratatui::crossterm::event::{Event as Term, KeyCode, KeyEvent, KeyModifiers};
use slakio_core::backend::{Command, Envelope, Event, FailKind, Post, Posted, Request, WriteOutcome};
use slakio_core::model::{Target, Ts};

impl Scripted {
    /// Booted over a backend that posts and reacts, as Slack's (it saves nothing), the first
    /// send in every workspace accepted already.
    pub fn posting() -> Self {
        let mut s = Self::asking();
        s.accept_first_sends();
        s
    }

    /// [`Scripted::posting`], the first send in each workspace not accepted yet: it asks.
    pub fn asking() -> Self {
        let mut s = Self::booted(true, None);
        s.b.caps.messages = true;
        s.b.caps.reactions = true;
        s.d.app.backend = Some(s.b.caps);
        s
    }

    /// The first send in every workspace accepted, as in an earlier run.
    pub fn accept_first_sends(&mut self) {
        let ids: Vec<_> = self.d.app.model.workspaces().iter().map(|w| w.id.clone()).collect();
        for ws in ids {
            self.d.app.first_send.read(&ws, true);
        }
    }

    /// `name` open from the list, its newest page in, its composer written in.
    pub fn writing(&mut self, name: &str) {
        self.d.list_cursor_on(name);
        self.keys("enter");
        self.answer_reads();
        self.keys("i");
    }

    /// Answer every read held, as the world would (never a post), until none is left.
    pub fn answer_reads(&mut self) {
        for _ in 0..50 {
            let Some(i) = self.b.held.iter().position(|r| !is_post(r)) else { return };
            self.b.answer(i);
            self.pump();
        }
        panic!("reads keep coming");
    }

    /// Type `text` as key presses, each one a burst of its own (typed, not pasted).
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.d.app.handle_event(Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), self.d.now);
        }
        self.pump();
    }

    /// Handle `events` as one burst, then one turn of the loop.
    pub fn burst(&mut self, events: Vec<Term>) {
        self.d.app.handle_events(events, self.d.now);
        self.pump();
    }
}

/// A key press.
pub fn key(code: KeyCode) -> Term {
    Term::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

/// A character typed.
pub fn ch(c: char) -> Term {
    key(KeyCode::Char(c))
}

pub fn is_post(r: &Request) -> bool {
    matches!(r.command, Command::Post(_))
}

/// The post `r` asks for.
pub fn post_of(r: &Request) -> &Post {
    let Command::Post(p) = &r.command else { panic!("not a post") };
    p
}

/// Every post the backend got (held or carried out), oldest first.
pub fn posts(s: &Scripted) -> Vec<Post> {
    let mut all: Vec<&Request> = s.b.log.iter().chain(&s.b.held).filter(|r| is_post(r)).collect();
    all.sort_by_key(|r| r.id);
    all.into_iter().map(|r| post_of(r).clone()).collect()
}

/// The wire texts of every post the backend got.
pub fn sent_texts(s: &Scripted) -> Vec<String> {
    posts(s).iter().map(|p| p.text.wire().to_string()).collect()
}

/// Answer the first post held with `outcome` (and `ts`), as carried out.
pub fn answer_post(s: &mut Scripted, outcome: WriteOutcome, ts: Option<Ts>) {
    let i = s.b.held.iter().position(is_post).expect("a post held");
    let r = s.b.held.remove(i);
    s.b.log.push(r.clone());
    let p = post_of(&r);
    let event =
        Event::Posted(Box::new(Posted { request: r.id, target: p.target.clone(), client: p.client, outcome, ts }));
    s.b.push(Envelope { generation: r.id, event });
    s.pump();
}

pub fn refused(kind: FailKind) -> WriteOutcome {
    WriteOutcome::Refused { kind, detail: String::new() }
}

pub fn unknown() -> WriteOutcome {
    WriteOutcome::Unknown { kind: FailKind::Network, detail: "timed out".to_string() }
}

/// The focused pane's target.
pub fn here(s: &Scripted) -> Target {
    s.d.app.focused_pane().expect("a pane").target().clone()
}
