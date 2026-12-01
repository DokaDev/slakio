use super::*;
use crate::images::{RETRY_AFTER, RETRY_SOON};
use slakio_world::World;
use std::sync::LazyLock;
use std::time::Duration;

/// One fixed instant the tests start at.
fn now() -> Instant {
    static AT: LazyLock<Instant> = LazyLock::new(Instant::now);
    *AT
}

/// Slack's refusal of the list (the scope is missing).
fn refused() -> FailKind {
    FailKind::Api { code: "missing_scope".into() }
}

fn model() -> Model {
    Model::new(World::demo().snapshot().clone())
}

fn group(id: &str) -> Piece {
    Piece::Group { id: id.to_string(), label: None }
}

/// The user-group lists `requests` holds, by workspace.
fn asked(requests: &mut Requests) -> Vec<(Generation, WorkspaceId)> {
    (requests.take().into_iter())
        .filter(|r| r.command == Command::Groups)
        .map(|r| (r.id, r.workspace.expect("a workspace")))
        .collect()
}

#[test]
fn a_group_shown_by_its_id_asks_for_its_workspace_s_list_once_and_is_named_by_it() {
    let (mut m, mut requests) = (model(), Requests::default());
    let ws = m.workspaces()[0].id.clone();
    assert_eq!(m.named(&ws, &group("S0FAKE1")), None, "not read yet");
    assert_eq!(m.named(&ws, &group("S0FAKE2")), None);
    assert!(m.ask_groups(&mut requests, now()));
    let ids = asked(&mut requests);
    assert_eq!(ids.len(), 1, "one list for the workspace: {ids:?}");
    assert_eq!(ids[0].1, ws);
    // Shown again while on its way, and after it came: never asked again.
    assert_eq!(m.named(&ws, &group("S0FAKE1")), None);
    assert!(!m.ask_groups(&mut requests, now()));
    let groups = vec![("S0FAKE1".to_string(), Remote::new("fake-handle"))];
    assert!(m.groups.answered(ids[0].0, groups));
    assert_eq!(m.named(&ws, &group("S0FAKE1")).as_deref(), Some("fake-handle"));
    assert_eq!(m.named(&ws, &group("S0FAKE9")), None, "a group the list lacks shows its id");
    assert!(!m.ask_groups(&mut requests, now()));
    assert!(asked(&mut requests).is_empty());
    assert!(!m.groups.answered(ids[0].0, Vec::new()), "answered once");
}

#[test]
fn a_failed_list_is_not_asked_again_until_the_workspace_comes_back() {
    let (mut m, mut requests) = (model(), Requests::default());
    let ws = m.workspaces()[0].id.clone();
    m.named(&ws, &group("S0FAKE1"));
    m.ask_groups(&mut requests, now());
    let id = asked(&mut requests)[0].0;
    assert!(m.groups.failed(id, &refused(), now()));
    for i in 0..5 {
        assert_eq!(m.named(&ws, &group("S0FAKE1")), None);
        let later = now() + BACKOFF_MAX * 10 * i;
        assert!(!m.ask_groups(&mut requests, later), "a refusal is not asked again in a loop");
    }
    assert_eq!(m.groups.retry_at(), None, "nothing to wake for");
    // Live updates back after a loss: once more, when a group shows.
    m.groups.again(&ws);
    assert!(!m.ask_groups(&mut requests, now()), "nothing shown yet");
    m.named(&ws, &group("S0FAKE1"));
    assert!(m.ask_groups(&mut requests, now()));
    assert_eq!(asked(&mut requests).len(), 1);
}

#[test]
fn the_handles_known_stay_drawn_while_read_again_and_a_new_sign_in_forgets_them() {
    let (mut m, mut requests) = (model(), Requests::default());
    let ws = m.workspaces()[0].id.clone();
    m.named(&ws, &group("S0FAKE1"));
    m.ask_groups(&mut requests, now());
    let id = asked(&mut requests)[0].0;
    m.groups.answered(id, vec![("S0FAKE1".to_string(), Remote::new("fake-handle"))]);
    m.groups.again(&ws);
    assert_eq!(m.named(&ws, &group("S0FAKE1")).as_deref(), Some("fake-handle"));
    assert!(m.ask_groups(&mut requests, now()), "read again");
    let again = asked(&mut requests)[0].0;
    m.groups.again(&ws);
    assert!(!m.ask_groups(&mut requests, now()), "one on its way is waited for");
    assert!(m.groups.answered(again, vec![("S0FAKE1".to_string(), Remote::new("renamed"))]));
    assert_eq!(m.named(&ws, &group("S0FAKE1")).as_deref(), Some("renamed"));
    m.forget_workspace(&ws);
    assert_eq!(m.named(&ws, &group("S0FAKE1")), None);
}

#[test]
fn a_workspace_not_booted_asks_nothing_until_it_is() {
    let mut requests = Requests::default();
    let mut m = Model::cached(World::demo().snapshot().clone());
    let ws = m.workspaces()[0].id.clone();
    m.named(&ws, &group("S0FAKE1"));
    assert!(!m.ask_groups(&mut requests, now()));
    assert!(asked(&mut requests).is_empty());
}

#[test]
fn a_handle_is_drawn_sanitised() {
    let (mut m, mut requests) = (model(), Requests::default());
    let ws = m.workspaces()[0].id.clone();
    m.named(&ws, &group("S0FAKE1"));
    m.ask_groups(&mut requests, now());
    let id = asked(&mut requests)[0].0;
    let hostile = Remote::new("fa\u{202e}ke\u{1b}[2J\u{7}-handle");
    m.groups.answered(id, vec![("S0FAKE1".to_string(), hostile), ("S0FAKE2".to_string(), Remote::new("\u{200b}"))]);
    let shown = m.named(&ws, &group("S0FAKE1")).unwrap();
    assert!(shown.chars().all(|c| !c.is_control() && c != '\u{202e}'), "{shown:?}");
    assert_eq!(m.named(&ws, &group("S0FAKE2")), None, "nothing left to show: the id");
}

#[test]
fn a_list_that_failed_for_a_while_is_asked_again_once_its_wait_is_over_and_named_by_it() {
    for (kind, wait) in [
        (FailKind::Offline, RETRY_SOON),
        (FailKind::Busy, RETRY_SOON),
        (FailKind::Network, RETRY_AFTER),
        (FailKind::CapReached, RETRY_AFTER),
        (FailKind::RateLimited { retry_after: Some(RETRY_AFTER * 3) }, RETRY_AFTER * 3),
    ] {
        let (mut m, mut requests) = (model(), Requests::default());
        let ws = m.workspaces()[0].id.clone();
        m.named(&ws, &group("S0FAKE1"));
        m.ask_groups(&mut requests, now());
        let id = asked(&mut requests)[0].0;
        assert!(m.groups.failed(id, &kind, now()), "{kind:?}");
        assert_eq!(m.groups.retry_at(), Some(now() + wait), "{kind:?}");
        // Shown while it waits: not asked yet.
        m.named(&ws, &group("S0FAKE1"));
        assert!(!m.ask_groups(&mut requests, now() + wait - Duration::from_millis(1)), "{kind:?}");
        // The loop wakes when the wait is over, and the frame drawn then asks.
        assert!(!m.groups.woke(now() + wait - Duration::from_millis(1)), "{kind:?}");
        assert!(m.groups.woke(now() + wait), "{kind:?}");
        assert_eq!(m.groups.retry_at(), None, "{kind:?}: woken once");
        m.named(&ws, &group("S0FAKE1"));
        assert!(m.ask_groups(&mut requests, now() + wait), "{kind:?}");
        let again = asked(&mut requests);
        assert_eq!(again.len(), 1, "{kind:?}");
        let groups = vec![("S0FAKE1".to_string(), Remote::new("fake-handle"))];
        assert!(m.groups.answered(again[0].0, groups), "{kind:?}");
        assert_eq!(m.named(&ws, &group("S0FAKE1")).as_deref(), Some("fake-handle"), "{kind:?}");
    }
}

#[test]
fn each_failure_of_the_network_in_a_row_waits_twice_as_long_at_most_the_cap() {
    let (mut m, mut requests) = (model(), Requests::default());
    let ws = m.workspaces()[0].id.clone();
    let mut at = now();
    let mut waits = Vec::new();
    for _ in 0..8 {
        m.named(&ws, &group("S0FAKE1"));
        assert!(m.ask_groups(&mut requests, at));
        let id = asked(&mut requests)[0].0;
        m.groups.failed(id, &FailKind::Network, at);
        let next = m.groups.retry_at().expect("asked again");
        waits.push(next - at);
        assert!(m.groups.woke(next));
        at = next;
    }
    assert_eq!(waits[0], RETRY_AFTER);
    assert_eq!(waits[1], RETRY_AFTER * 2, "twice as long");
    assert_eq!(*waits.last().unwrap(), BACKOFF_MAX, "at most the cap");
    // A busy backend asked nothing of Slack: soon, whatever came before.
    m.named(&ws, &group("S0FAKE1"));
    m.ask_groups(&mut requests, at);
    let id = asked(&mut requests)[0].0;
    m.groups.failed(id, &FailKind::Busy, at);
    assert_eq!(m.groups.retry_at(), Some(at + RETRY_SOON));
}
