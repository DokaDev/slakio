use super::*;

fn ws(id: &str) -> WorkspaceId {
    WorkspaceId::new(id)
}

fn u(id: &str) -> UserId {
    UserId::new(id)
}

fn key(team: &str, user: &str) -> (WorkspaceId, UserId) {
    (ws(team), u(user))
}

#[test]
fn a_flag_not_read_yet_asks_and_one_read_or_a_yes_given_does_not() {
    let mut f = FirstSend::default();
    assert!(!f.accepted(&ws("T1")), "nothing known: ask");
    f.want(&ws("T1"), &u("U1"));
    f.want(&ws("T1"), &u("U1"));
    f.want(&ws("T2"), &u("U1"));
    assert_eq!(f.unread(), [key("T1", "U1"), key("T2", "U1")], "each wanted once");
    assert!(!f.accepted(&ws("T1")), "wanted, not read yet: ask");
    f.read(&ws("T1"), &u("U1"), true);
    f.read(&ws("T2"), &u("U1"), false);
    assert!(f.unread().is_empty());
    assert!(f.accepted(&ws("T1")) && !f.accepted(&ws("T2")));
    f.want(&ws("T1"), &u("U1"));
    assert!(f.unread().is_empty(), "known: not read again");
    assert!(f.take_accepted().is_empty(), "a flag read is not written again");
    f.accept(&ws("T2"));
    f.accept(&ws("T2"));
    assert!(f.accepted(&ws("T2")));
    assert_eq!(f.take_accepted(), [key("T2", "U1")], "written once");
    assert!(f.take_accepted().is_empty());
}

#[test]
fn a_flag_read_late_never_undoes_a_yes_and_another_user_is_asked_again() {
    let mut f = FirstSend::default();
    f.want(&ws("T1"), &u("U1"));
    f.accept(&ws("T1"));
    assert!(f.unread().is_empty(), "answered: nothing to read");
    f.read(&ws("T1"), &u("U1"), false);
    assert!(f.accepted(&ws("T1")), "a late read keeps the yes");
    // Signed in again as someone else: their own flag is read, and until it says yes they are
    // asked, the earlier user's yes being theirs alone.
    f.want(&ws("T1"), &u("U2"));
    assert!(!f.accepted(&ws("T1")));
    assert_eq!(f.take_accepted(), [key("T1", "U1")], "the earlier user's yes is written for them only");
    assert_eq!(f.unread(), [key("T1", "U2")], "the new user's flag is read");
    f.read(&ws("T1"), &u("U2"), false);
    assert!(!f.accepted(&ws("T1")), "their flag says no: asked");
    f.accept(&ws("T1"));
    assert_eq!(f.take_accepted(), [key("T1", "U2")]);
}

#[test]
fn another_user_on_the_same_team_is_asked_once_and_their_yes_is_kept() {
    let mut f = FirstSend::default();
    f.want(&ws("T1"), &u("U1"));
    f.read(&ws("T1"), &u("U1"), true);
    assert!(f.accepted(&ws("T1")));
    // Another user of the same team: asked, once.
    f.want(&ws("T1"), &u("U2"));
    f.read(&ws("T1"), &u("U2"), false);
    assert!(!f.accepted(&ws("T1")), "another user is asked");
    f.accept(&ws("T1"));
    assert!(f.accepted(&ws("T1")), "then no more");
    assert_eq!(f.take_accepted(), [key("T1", "U2")], "their flag, not the first user's");
    // Each keeps their own yes, whoever signs in after.
    f.want(&ws("T1"), &u("U1"));
    assert!(f.accepted(&ws("T1")) && f.unread().is_empty());
    f.want(&ws("T1"), &u("U2"));
    assert!(f.accepted(&ws("T1")) && f.unread().is_empty());
    // A yes in another workspace counts there alone.
    f.want(&ws("T2"), &u("U2"));
    assert!(!f.accepted(&ws("T2")));
}

#[test]
fn a_yes_before_the_user_is_known_is_held_in_memory_alone() {
    let mut f = FirstSend::default();
    f.accept(&ws("T1"));
    assert!(f.accepted(&ws("T1")), "not asked again meanwhile");
    assert_eq!(f.take_accepted(), [key("T1", "")], "an empty id: no flag can be named");
    // Once the boot says who is signed in, their own flag counts.
    f.want(&ws("T1"), &u("U1"));
    assert!(!f.accepted(&ws("T1")));
    assert_eq!(f.unread(), [key("T1", "U1")]);
}

/// The app booted from a backend (not the demo) with the demo world's workspaces.
fn booted(demo: bool, cached: bool) -> crate::app::App {
    use crate::app::App;
    use crate::theme::Theme;
    use slakio_core::backend::{Capabilities, Envelope, Event};
    use slakio_core::i18n::Lang;
    let now = std::time::Instant::now();
    let snapshot = slakio_world::World::demo().snapshot().clone();
    let mut app = App::new(Lang::En, Theme::terminal());
    app.connect(Capabilities { demo, read_only: true, reactions: true, messages: true });
    let boot = app.take_commands(now).remove(0).id;
    let snapshot = Box::new(snapshot);
    let event = if cached { Event::CachedBoot(snapshot) } else { Event::Booted(snapshot) };
    app.on_backend(Envelope { generation: boot, event }, now);
    app
}

#[test]
fn a_boot_wants_each_workspaces_flag_but_the_demo_and_a_cached_start_want_none() {
    let snapshot = slakio_world::World::demo().snapshot().clone();
    let pairs: Vec<(WorkspaceId, UserId)> = snapshot.workspaces.iter().map(|w| (w.id.clone(), w.me.clone())).collect();
    assert!(pairs.iter().all(|(_, me)| UserId::plausible(me.as_str())), "{pairs:?}");
    for (demo, cached, wants) in [(false, false, true), (true, false, false), (false, true, false)] {
        let app = booted(demo, cached);
        let want = if wants { pairs.clone() } else { Vec::new() };
        assert_eq!(app.first_send.unread(), want, "demo {demo}, cached {cached}");
    }
}

#[test]
fn a_sign_in_again_as_someone_else_reads_their_flag_and_as_the_same_user_keeps_the_yes() {
    use crate::app::model::SignedIn;
    let now = std::time::Instant::now();
    let mut app = booted(false, false);
    let w = app.model.workspaces()[0].clone();
    let signed = |user: &str| SignedIn {
        id: w.id.clone(),
        name: "A".into(),
        read_only: true,
        host: String::new(),
        user: user.into(),
    };
    for (id, me) in app.first_send.unread() {
        app.first_send.read(&id, &me, false);
    }
    app.first_send.accept(&w.id);
    assert_eq!(app.first_send.take_accepted(), [(w.id.clone(), w.me.clone())]);
    // The same user again: the yes stays, nothing to read.
    app.signed_in_again(&[signed(w.me.as_str())], &["A".to_string()], now);
    assert!(app.first_send.accepted(&w.id), "the same user keeps the yes");
    assert!(app.first_send.unread().is_empty());
    // Someone else: the earlier user's yes is not theirs; their own flag is read.
    app.signed_in_again(&[signed("UOTHER")], &["A".to_string()], now);
    assert!(!app.first_send.accepted(&w.id), "the other user's yes does not count");
    assert_eq!(app.first_send.unread(), [(w.id.clone(), u("UOTHER"))], "their flag is read");
    // Their flag says yes (an earlier run): not asked.
    app.first_send.read(&w.id, &u("UOTHER"), true);
    assert!(app.first_send.accepted(&w.id));
    assert!(app.first_send.take_accepted().is_empty(), "a flag read is not written again");
}

#[test]
fn a_first_send_debug_print_holds_no_team_or_user_id() {
    let mut f = FirstSend::default();
    f.want(&ws("T0SECRETTEAM"), &u("U0SECRETUSER"));
    f.accept(&ws("T0SECRETTEAM"));
    let printed = format!("{f:?}");
    assert!(!printed.contains("SECRETTEAM") && !printed.contains("SECRETUSER"), "{printed}");
}
