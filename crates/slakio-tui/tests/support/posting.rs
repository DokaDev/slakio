//! Sending over the scripted backend: one that posts (and reacts) as Slack's, the first send in
//! every workspace accepted already or not, what it was asked to post, and the answers.

#![allow(dead_code, reason = "each send test file uses a part of it")]

use crate::scripted::Scripted;
use ratatui::crossterm::event::{Event as Term, KeyCode, KeyEvent, KeyModifiers};
use slakio_core::backend::WriteOutcome;
use slakio_core::backend::{Command, Envelope, Event, FailKind, Generation, Live, Post, Posted, Rechecked, Request};
use slakio_core::model::{ClientMsgId, Message, Target, Ts, UserId};
use slakio_core::sanitize::Remote;
use std::time::Duration;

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

    /// The first send in every workspace accepted by the user signed in to it, as in an earlier
    /// run.
    pub fn accept_first_sends(&mut self) {
        let ids: Vec<_> = self.d.app.model.workspaces().iter().map(|w| (w.id.clone(), w.me.clone())).collect();
        for (ws, me) in ids {
            self.d.app.first_send.read(&ws, &me, true);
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

    /// Type `text` as key presses, each one a burst of its own, [`crate::demo::KEY`] apart
    /// (typed, not pasted).
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.d.now += crate::demo::KEY;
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

/// Time passes by `by`: the loop wakes, then one turn for the backend.
pub fn wait(s: &mut Scripted, by: Duration) {
    s.d.now += by;
    s.d.app.on_tick(s.d.now);
    s.pump();
}

pub fn is_recheck(r: &Request) -> bool {
    matches!(r.command, Command::Recheck { .. })
}

/// Every read back the backend got (held or carried out), oldest first: where, and from when.
pub fn rechecks(s: &Scripted) -> Vec<(Target, Option<Ts>)> {
    let mut all: Vec<&Request> = s.b.log.iter().chain(&s.b.held).filter(|r| is_recheck(r)).collect();
    all.sort_by_key(|r| r.id);
    (all.into_iter())
        .map(|r| match &r.command {
            Command::Recheck { target, oldest } => (target.clone(), *oldest),
            _ => unreachable!(),
        })
        .collect()
}

/// Answer the first read back held: Slack holds `messages` there, and the read `covers` the time
/// it was asked from.
pub fn answer_recheck(s: &mut Scripted, messages: Vec<Message>, covers: bool) {
    let i = s.b.held.iter().position(is_recheck).expect("a read back held");
    let r = s.b.held.remove(i);
    s.b.log.push(r.clone());
    let Command::Recheck { target, .. } = r.command else { unreachable!() };
    let event = Event::Rechecked(Box::new(Rechecked { target, messages, covers }));
    s.b.push(Envelope { generation: r.id, event });
    s.pump();
}

/// Fail the first read back held with `kind` (kept in the log: it was asked).
pub fn fail_recheck(s: &mut Scripted, kind: FailKind) {
    let i = s.b.held.iter().position(is_recheck).expect("a read back held");
    s.b.log.push(s.b.held[i].clone());
    s.b.fail(i, kind);
    s.pump();
}

/// A message as Slack holds it: at `ts`, by `user`, its text as stored, sent with `client`.
pub fn slack_message(ts: Ts, user: &UserId, text: &str, client: Option<ClientMsgId>) -> Message {
    Message {
        ts,
        user: user.clone(),
        text: Remote::new(text),
        thread: None,
        reactions: Vec::new(),
        edited: false,
        files: Vec::new(),
        emoji_pictures: Vec::new(),
        system: None,
        client_msg_id: client,
        parent: None,
    }
}

/// The user in `target`'s workspace.
pub fn me(s: &Scripted, target: &Target) -> UserId {
    s.d.app.model.me(target.workspace()).expect("signed in").clone()
}

/// Someone else than the user.
pub fn someone_else() -> UserId {
    UserId::new("UOTHERPERSON")
}

/// The newest message the focused pane holds.
pub fn newest_ts(s: &Scripted) -> Ts {
    s.d.app.focused_pane().expect("a pane").messages().last().expect("a message").ts
}

/// `m` comes live in `at`.
pub fn push_live(s: &mut Scripted, at: &Target, m: Message) {
    let (workspace, conversation) = (at.workspace().clone(), at.conversation().clone());
    let thread = match at {
        Target::Thread { thread, .. } => Some(*thread),
        Target::Conversation { .. } => None,
    };
    let (broadcast, changed, mention, users) = (false, false, false, Vec::new());
    let live = Live::Message { workspace, conversation, thread, broadcast, changed, mention, message: m, users };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
}

/// The id of the message sent last.
pub fn last_client(s: &Scripted) -> ClientMsgId {
    posts(s).last().expect("a post").client
}
