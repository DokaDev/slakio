//! A page served from a copy the backend kept from an earlier read (a thread's older replies, a
//! thread read only in part, the local cache) is no word on what changed since: it never settles
//! a reaction whose end is unknown, nor drops one Slack confirmed lately. Only a read made for it
//! does.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/scripted.rs"]
mod scripted;

use scripted::Scripted;
use slakio_core::backend::{
    Command, Envelope, Event, FailKind, Generation, Live, Page, Reacted, Request, WriteOutcome,
};
use slakio_core::model::{Target, Ts, WorkspaceId};

/// Booted over a scripted backend that may react (as Slack's: read-only but for reactions),
/// `name` open, its newest page in, its newest message selected.
fn opened(name: &str) -> Scripted {
    let mut s = Scripted::booted(true, None);
    s.b.caps.reactions = true;
    s.d.app.backend = Some(s.b.caps);
    s.d.list_cursor_on(name);
    s.keys("enter");
    s.b.answer(0);
    s.pump();
    s.keys("k");
    s
}

/// Run `:text` as typed, the backend the scripted one.
fn command(s: &mut Scripted, text: &str) {
    use ratatui::crossterm::event::{Event as Term, KeyCode, KeyEvent, KeyModifiers};
    s.keys(":");
    for c in text.chars() {
        s.d.app.handle_event(Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), s.d.now);
    }
    s.keys("enter");
}

fn is_write(r: &Request) -> bool {
    matches!(r.command, Command::React { .. })
}

/// Every reaction request the backend got (held or carried out).
fn writes(s: &Scripted) -> usize {
    s.b.held.iter().chain(&s.b.log).filter(|r| is_write(r)).count()
}

/// The index in `held` of the first request `which` says.
fn held(s: &Scripted, which: impl Fn(&Request) -> bool) -> usize {
    s.b.held.iter().position(which).expect("such a request held")
}

/// The user's own reaction `name` on the selected message of the focused pane, as drawn (with
/// what is not settled) or as confirmed: its count, when it is theirs.
fn mine(s: &Scripted, name: &str, drawn: bool) -> Option<u32> {
    let p = s.d.app.focused_pane().unwrap();
    let m = &p.messages()[p.selected().unwrap()];
    let list: Vec<(String, u32, bool)> = if drawn {
        s.d.app.drawn_reactions(p.target(), m).iter().map(|r| (r.name.as_str().to_string(), r.count, r.mine)).collect()
    } else {
        m.reactions.iter().map(|r| (r.name.as_str().to_string(), r.count, r.mine)).collect()
    };
    list.iter().find(|(n, _, mine)| n == name && *mine).map(|(_, c, _)| *c)
}

/// The live updates of `ws` came back: its open conversations and threads are read again.
fn connected_again(s: &mut Scripted, ws: &WorkspaceId) {
    let state = slakio_core::backend::Connection::Connected { catch_up: true };
    let live = Live::Connection { workspace: ws.clone(), state };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
}

/// Answer the catch-up of `target` held as the world has it, served from a kept copy
/// (`cached_before`), with `name` taken off the message at `ts` (the copy is from before).
fn answer_kept(s: &mut Scripted, target: &Target, cached_before: Option<Ts>, (ts, name): (Ts, &str)) {
    let i = held(s, |r| matches!(&r.command, Command::Catchup { target: t, .. } if t == target));
    let mut e = s.b.reply(i);
    let Event::History(page) = &mut e.event else { panic!("{e:?}") };
    page.cached_before = cached_before;
    for m in page.messages.iter_mut().filter(|m| m.ts == ts) {
        m.reactions.retain(|r| r.name.unsanitized() != name);
    }
    s.b.push(e);
    s.pump();
}

/// A reply that is not the newest of a long thread is reacted to, and its end is unknown (its
/// reconcile read failed). Catch-ups of the thread served from what was kept, whole or for the
/// replies older than those read, leave it unknown; one read for it settles it.
#[test]
fn a_kept_thread_page_leaves_an_older_reply_unknown() {
    let mut s = opened("deploys");
    // The first message with replies: its thread opened, a reply before the newest selected.
    let p = s.d.app.focused_pane().unwrap();
    let parent = p.messages().iter().rposition(|m| m.thread.is_some()).expect("a thread");
    let up = p.selected().unwrap() - parent;
    s.keys(&vec!["k"; up].join(" "));
    s.keys("enter");
    let i = held(&s, |r| matches!(&r.command, Command::History { target: Target::Thread { .. }, .. }));
    s.b.answer(i);
    s.pump();
    s.keys("G k");
    let p = s.d.app.focused_pane().unwrap();
    let thread = p.target().clone();
    let ws = thread.workspace().clone();
    let reply = p.messages()[p.selected().unwrap()].ts;
    let newest = p.messages().last().unwrap().ts;
    assert!(matches!(thread, Target::Thread { thread, .. } if thread != reply) && reply < newest, "an older reply");
    command(&mut s, "react rocket");
    let i = held(&s, is_write);
    let r = s.b.held.remove(i);
    s.b.log.push(r.clone());
    let Command::React { conversation, ts, name, add } = r.command else { unreachable!() };
    let outcome = WriteOutcome::Unknown { kind: FailKind::Network, detail: "timed out".to_string() };
    let event = Event::Reacted(Box::new(Reacted { request: r.id, conversation, ts, name, add, outcome }));
    s.b.push(Envelope { generation: r.id, event });
    s.pump();
    let i = held(&s, |r| matches!(r.command, Command::Reread { .. }));
    s.b.log.push(s.b.held[i].clone());
    s.b.fail(i, FailKind::Network);
    s.pump();
    assert_eq!(mine(&s, "rocket", true), Some(1), "unknown, drawn as asked");
    for kept in [Page::ALL_KEPT, Some(newest)] {
        connected_again(&mut s, &ws);
        answer_kept(&mut s, &thread, kept, (reply, "rocket"));
        assert_eq!(mine(&s, "rocket", true), Some(1), "{kept:?}: still unknown");
        command(&mut s, "react rocket");
        assert_eq!(writes(&s), 1, "{kept:?}: a gesture on it still sends nothing");
    }
    // A catch-up that read it settles it as Slack has it.
    connected_again(&mut s, &ws);
    answer_kept(&mut s, &thread, None, (reply, "rocket"));
    assert_eq!(mine(&s, "rocket", true), None, "settled as read");
    command(&mut s, "react rocket");
    assert_eq!(writes(&s), 2, "settled: a gesture sends");
}

/// A reaction Slack confirmed stays over a page asked after it but served from a kept copy from
/// before; a page read after it is believed.
#[test]
fn a_kept_page_does_not_drop_a_reaction_confirmed_lately() {
    let mut s = opened("deploys");
    let p = s.d.app.focused_pane().unwrap();
    let target = p.target().clone();
    let at = p.messages()[p.selected().unwrap()].ts;
    assert_eq!(mine(&s, "rocket", false), None);
    command(&mut s, "react rocket");
    let i = held(&s, is_write);
    s.b.answer(i);
    s.pump();
    assert_eq!(mine(&s, "rocket", false), Some(1), "confirmed");
    connected_again(&mut s, target.workspace());
    answer_kept(&mut s, &target, Page::ALL_KEPT, (at, "rocket"));
    assert_eq!(mine(&s, "rocket", false), Some(1), "a kept copy from before does not undo it");
    // Still kept to apply again: a second kept copy does not undo it either.
    connected_again(&mut s, target.workspace());
    answer_kept(&mut s, &target, Page::ALL_KEPT, (at, "rocket"));
    assert_eq!(mine(&s, "rocket", false), Some(1), "still applied again");
    // A page read after it says what Slack has.
    connected_again(&mut s, target.workspace());
    answer_kept(&mut s, &target, None, (at, "rocket"));
    assert_eq!(mine(&s, "rocket", false), None, "a read after it is believed");
}
