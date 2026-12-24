//! A deletion while its workspace is signed out, signed in to again (as the same user or another),
//! or not the one shown: no row stays on "Deleting…", nothing is sent again, and nothing crosses to
//! another workspace or user. Over a scripted backend, whose requests are counted.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{here, is_post, me, push_live, slack_message, wait};
use scripted::Scripted;
use slakio_core::backend::{
    Changed, Command, Connection, Envelope, Event, FailKind, Generation, Live, Request, WriteOutcome,
};
use slakio_core::i18n::Lang;
use slakio_core::model::{Target, Ts};
use slakio_tui::app::App;
use slakio_tui::app::deleting::State;
use slakio_tui::app::dialog::Question;
use slakio_tui::app::model::SignedIn;
use slakio_tui::app::sending::echo::Check;
use slakio_tui::theme::Theme;
use slakio_world::World;
use std::time::Duration;

const HELD: Duration = Duration::from_millis(750);

fn accounts() -> Vec<SignedIn> {
    let world = World::demo();
    let account = |w: &slakio_core::model::Workspace| {
        let (id, user) = (w.id.clone(), w.me.as_str().into());
        SignedIn { id, name: "A".into(), read_only: false, host: String::new(), user }
    };
    world.snapshot().workspaces.iter().map(account).collect()
}

/// Every workspace signed in to, and a message of the user's in one selected.
fn signed_in() -> (Scripted, Target, Ts) {
    let mut s = Scripted::connected(true);
    (s.b.caps.messages, s.b.caps.reactions) = (true, true);
    let mut app = App::new(Lang::En, Theme::terminal());
    app.resize(120, 40);
    app.connect_workspaces(s.b.caps, &accounts());
    s.d.app = app;
    s.pump();
    s.answer_reads();
    s.accept_first_sends();
    let ts = select_own(&mut s);
    let at = here(&s);
    (s, at, ts)
}

/// A message of the user's posted to #deploys, in place and selected.
fn select_own(s: &mut Scripted) -> Ts {
    s.writing("deploys");
    s.type_text("mine");
    s.d.now += Duration::from_secs(1);
    s.keys("enter");
    let i = s.b.held.iter().position(is_post).expect("a post");
    let Event::Posted(posted) = s.b.answer(i).event else { panic!("not posted") };
    let (ts, at) = (posted.ts.expect("its time"), here(s));
    let mine = slack_message(ts, &me(s, &at), "mine", None);
    push_live(s, &at, mine);
    s.keys("esc G");
    let p = s.d.app.focused_pane().unwrap();
    assert_eq!(p.selected().map(|i| p.messages()[i].ts), Some(ts));
    ts
}

fn is_change(r: &Request) -> bool {
    matches!(r.command, Command::Change(_))
}

fn is_original(r: &Request) -> bool {
    matches!(r.command, Command::Original(_))
}

/// How many requests like `which` the backend got.
fn count(s: &Scripted, which: fn(&Request) -> bool) -> usize {
    s.b.log.iter().chain(&s.b.held).filter(|r| which(r)).count()
}

/// Asked, read and answered yes: the deletion is on its way, its request.
fn under_way(s: &mut Scripted) -> Request {
    s.keys("m d");
    s.answer_reads();
    s.d.now += HELD;
    s.keys("y");
    s.b.held.iter().find(|r| is_change(r)).expect("a deletion on its way").clone()
}

/// The deletion `r` ends so.
fn ends(s: &mut Scripted, r: &Request, outcome: WriteOutcome) {
    s.b.held.retain(|h| h.id != r.id);
    s.b.log.push(r.clone());
    let Command::Change(c) = &r.command else { unreachable!() };
    let changed = Changed { request: r.id, at: c.at.clone(), what: c.what, outcome, why: None };
    s.b.push(Envelope { generation: r.id, event: Event::Changed(Box::new(changed)) });
    s.pump();
}

fn unknown() -> WriteOutcome {
    WriteOutcome::Unknown { kind: FailKind::Network, detail: "signed in again".into() }
}

fn sign_out(s: &mut Scripted, at: &Target) {
    let live = Live::Connection { workspace: at.workspace().clone(), state: Connection::SignedOut };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
}

fn sign_in(s: &mut Scripted, at: &Target, user: Option<&str>) {
    let mut account = accounts().into_iter().find(|a| a.id == *at.workspace()).unwrap();
    account.user = user.map_or(account.user, str::to_string);
    s.d.app.signed_in_again(&[account], &["A".to_string()], s.d.now);
    s.pump();
}

#[test]
fn signing_in_again_during_a_deletion_leaves_it_unknown_and_one_read_tells() {
    let (mut s, at, ts) = signed_in();
    let r = under_way(&mut s);
    assert_eq!(s.d.app.deletion(&at, ts), Some(State::UnderWay));
    sign_in(&mut s, &at, None);
    // What the router answers for the backend replaced.
    ends(&mut s, &r, unknown());
    s.answer_reads();
    assert!(!s.d.screen().contains("Deleting\u{2026}"), "{}", s.d.screen());
    assert!(matches!(s.d.app.deletion(&at, ts), Some(State::Unsure(Check::Due(_)))));
    let reads = count(&s, is_original);
    wait(&mut s, Duration::from_secs(5));
    assert_eq!((count(&s, is_change), count(&s, is_original)), (1, reads + 1));
    s.answer_reads();
    assert_eq!(s.d.app.deletion(&at, ts), Some(State::Still), "the world still has it");
    wait(&mut s, Duration::from_secs(600));
    assert_eq!((count(&s, is_change), count(&s, is_original)), (1, reads + 1), "nothing more by itself");
}

#[test]
fn signed_out_no_row_stays_on_deleting_and_the_question_says_so() {
    let (mut s, at, ts) = signed_in();
    let r = under_way(&mut s);
    sign_out(&mut s, &at);
    assert_eq!(s.d.app.deletion(&at, ts), Some(State::Unsure(Check::Idle)));
    // Its answer still counts, late as it is.
    ends(&mut s, &r, WriteOutcome::Refused { kind: FailKind::Auth, detail: "invalid_auth".into() });
    assert_eq!((s.d.app.deletion(&at, ts), count(&s, is_change)), (None, 1));
    // Not asked while signed out.
    s.keys("m d");
    assert_eq!(s.d.app.question(), None);

    let (mut s, at, _) = signed_in();
    s.keys("m d");
    s.answer_reads();
    sign_out(&mut s, &at);
    assert!(s.d.screen().contains("Not deleted: signed out of Slack"), "{}", s.d.screen());
    s.d.now += HELD;
    s.keys("y");
    assert_eq!((s.d.app.question(), count(&s, is_change)), (Some(Question::Delete), 0));
    s.keys("esc");
    assert_eq!(s.d.app.question(), None);
}

#[test]
fn a_refused_sign_in_signs_the_workspace_out() {
    let (mut s, at, ts) = signed_in();
    let r = under_way(&mut s);
    ends(&mut s, &r, WriteOutcome::Refused { kind: FailKind::Auth, detail: "token_revoked".into() });
    assert!(s.d.app.signed_out_in(at.workspace()));
    assert_eq!(s.d.app.deletion(&at, ts), None);
}

#[test]
fn signed_in_as_someone_else_nothing_the_user_before_asked_for_stays() {
    let (mut s, at, ts) = signed_in();
    let r = under_way(&mut s);
    sign_in(&mut s, &at, Some("UOTHER"));
    assert_eq!(s.d.app.deletion(&at, ts), None);
    ends(&mut s, &r, unknown());
    s.answer_reads();
    let reads = count(&s, is_original);
    wait(&mut s, Duration::from_secs(60));
    assert_eq!((count(&s, is_original), s.d.app.deletion(&at, ts)), (reads, None), "not read for them");
}

#[test]
fn a_key_pressed_as_someone_else_signs_in_does_nothing_behind_the_question() {
    // Held since before, or pressed for the first time then; the pane in front is another workspace's.
    for (key, held) in [("y", true), ("y", false), ("enter", true), ("enter", false)] {
        let (mut s, at, _) = signed_in();
        s.keys("m d");
        s.answer_reads();
        if held {
            s.keys(key);
        }
        sign_in(&mut s, &at, Some("UOTHER"));
        s.answer_reads();
        let screen = s.d.screen();
        assert!(screen.contains("Not deleted: signed out of Slack") && !screen.contains("mine"), "{screen}");
        assert!(!screen.contains("#deploys \u{b7}"), "nothing of the user before: {screen}");
        s.d.app.take_effects();
        let panes = s.d.app.open_panes().len();
        for _ in 0..40 {
            s.keys(key);
        }
        let copied = s.d.app.take_effects().iter().any(|e| matches!(e, slakio_tui::app::Effect::Copy(_)));
        assert!(!copied && s.d.app.open_panes().len() == panes, "{key} {held}");
        assert_eq!((s.d.app.question(), count(&s, is_change)), (Some(Question::Delete), 0), "{key} {held}");
        // Closed by a press of its own, which does no more than that.
        s.d.now += HELD;
        s.keys("enter enter");
        assert_eq!((s.d.app.question(), s.d.app.open_panes().len()), (None, panes), "{key} {held}");
    }
}

#[test]
fn a_deletion_goes_to_its_own_workspace_and_ends_there_whichever_is_shown() {
    let (mut s, at, ts) = signed_in();
    let r = under_way(&mut s);
    assert_eq!(r.workspace.as_ref(), Some(at.workspace()));
    // Another workspace shown, and one of its messages of the same time told gone: no word of this.
    let other = accounts().into_iter().find(|a| a.id != *at.workspace()).unwrap().id;
    s.keys("space 2");
    let live = Live::Deleted { workspace: other, conversation: at.conversation().clone(), thread: None, ts };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
    assert_eq!(s.d.app.deletion(&at, ts), Some(State::UnderWay));
    let i = s.b.held.iter().position(is_change).unwrap();
    s.b.answer(i);
    s.pump();
    assert_eq!(s.d.app.deletion(&at, ts), None);
    let shown = s.d.app.open_panes().into_iter().find(|p| *p.target() == at);
    assert!(shown.is_none_or(|p| !p.messages().iter().any(|m| m.ts == ts)));
}
