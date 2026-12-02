use super::*;

fn ws(id: &str) -> WorkspaceId {
    WorkspaceId::new(id)
}

#[test]
fn a_flag_not_read_yet_asks_and_one_read_or_a_yes_given_does_not() {
    let mut f = FirstSend::default();
    assert!(!f.accepted(&ws("T1")), "nothing known: ask");
    f.want(&ws("T1"));
    f.want(&ws("T1"));
    f.want(&ws("T2"));
    assert_eq!(f.unread(), [ws("T1"), ws("T2")], "each wanted once");
    assert!(!f.accepted(&ws("T1")), "wanted, not read yet: ask");
    f.read(&ws("T1"), true);
    f.read(&ws("T2"), false);
    assert!(f.unread().is_empty());
    assert!(f.accepted(&ws("T1")) && !f.accepted(&ws("T2")));
    f.want(&ws("T1"));
    assert!(f.unread().is_empty(), "known: not read again");
    assert!(f.take_accepted().is_empty(), "a flag read is not written again");
    f.accept(&ws("T2"));
    f.accept(&ws("T2"));
    assert!(f.accepted(&ws("T2")));
    assert_eq!(f.take_accepted(), [ws("T2")], "written once");
    assert!(f.take_accepted().is_empty());
}

#[test]
fn a_flag_read_late_never_undoes_a_yes_and_another_user_is_asked_again() {
    let mut f = FirstSend::default();
    f.want(&ws("T1"));
    f.accept(&ws("T1"));
    assert!(f.unread().is_empty(), "answered: nothing to read");
    f.read(&ws("T1"), false);
    assert!(f.accepted(&ws("T1")), "a late read keeps the yes");
    // Signed in again as someone else: asked again, even with an earlier user's flag there.
    f.forget(&ws("T1"));
    assert!(!f.accepted(&ws("T1")));
    assert!(f.take_accepted().is_empty(), "the earlier user's yes is not written for them");
    f.want(&ws("T1"));
    assert!(f.unread().is_empty(), "the flag is not read for the new user");
    f.accept(&ws("T1"));
    assert_eq!(f.take_accepted(), [ws("T1")]);
}

#[test]
fn a_boot_wants_each_workspaces_flag_but_the_demo_and_a_cached_start_want_none() {
    use crate::app::App;
    use crate::theme::Theme;
    use slakio_core::backend::{Capabilities, Envelope, Event};
    use slakio_core::i18n::Lang;
    let now = std::time::Instant::now();
    let snapshot = slakio_world::World::demo().snapshot().clone();
    let ids: Vec<WorkspaceId> = snapshot.workspaces.iter().map(|w| w.id.clone()).collect();
    for (demo, cached, wants) in [(false, false, true), (true, false, false), (false, true, false)] {
        let mut app = App::new(Lang::En, Theme::terminal());
        app.connect(Capabilities { demo, read_only: true, reactions: true, messages: true });
        let boot = app.take_commands(now).remove(0).id;
        let snapshot = Box::new(snapshot.clone());
        let event = if cached { Event::CachedBoot(snapshot) } else { Event::Booted(snapshot) };
        app.on_backend(Envelope { generation: boot, event }, now);
        let want = if wants { ids.clone() } else { Vec::new() };
        assert_eq!(app.first_send.unread(), want, "demo {demo}, cached {cached}");
    }
}
