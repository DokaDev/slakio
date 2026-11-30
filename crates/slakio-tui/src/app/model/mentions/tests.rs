use super::*;
use slakio_world::World;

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
    assert!(m.ask_groups(&mut requests));
    let ids = asked(&mut requests);
    assert_eq!(ids.len(), 1, "one list for the workspace: {ids:?}");
    assert_eq!(ids[0].1, ws);
    // Shown again while on its way, and after it came: never asked again.
    assert_eq!(m.named(&ws, &group("S0FAKE1")), None);
    assert!(!m.ask_groups(&mut requests));
    let groups = vec![("S0FAKE1".to_string(), Remote::new("fake-handle"))];
    assert!(m.groups.answered(ids[0].0, groups));
    assert_eq!(m.named(&ws, &group("S0FAKE1")).as_deref(), Some("fake-handle"));
    assert_eq!(m.named(&ws, &group("S0FAKE9")), None, "a group the list lacks shows its id");
    assert!(!m.ask_groups(&mut requests));
    assert!(asked(&mut requests).is_empty());
    assert!(!m.groups.answered(ids[0].0, Vec::new()), "answered once");
}

#[test]
fn a_failed_list_is_not_asked_again_until_the_workspace_comes_back() {
    let (mut m, mut requests) = (model(), Requests::default());
    let ws = m.workspaces()[0].id.clone();
    m.named(&ws, &group("S0FAKE1"));
    m.ask_groups(&mut requests);
    let id = asked(&mut requests)[0].0;
    assert!(m.groups.failed(id));
    for _ in 0..5 {
        assert_eq!(m.named(&ws, &group("S0FAKE1")), None);
        assert!(!m.ask_groups(&mut requests), "a refusal is not asked again in a loop");
    }
    // Live updates back after a loss: once more, when a group shows.
    m.groups.again(&ws);
    assert!(!m.ask_groups(&mut requests), "nothing shown yet");
    m.named(&ws, &group("S0FAKE1"));
    assert!(m.ask_groups(&mut requests));
    assert_eq!(asked(&mut requests).len(), 1);
}

#[test]
fn the_handles_known_stay_drawn_while_read_again_and_a_new_sign_in_forgets_them() {
    let (mut m, mut requests) = (model(), Requests::default());
    let ws = m.workspaces()[0].id.clone();
    m.named(&ws, &group("S0FAKE1"));
    m.ask_groups(&mut requests);
    let id = asked(&mut requests)[0].0;
    m.groups.answered(id, vec![("S0FAKE1".to_string(), Remote::new("fake-handle"))]);
    m.groups.again(&ws);
    assert_eq!(m.named(&ws, &group("S0FAKE1")).as_deref(), Some("fake-handle"));
    assert!(m.ask_groups(&mut requests), "read again");
    let again = asked(&mut requests)[0].0;
    m.groups.again(&ws);
    assert!(!m.ask_groups(&mut requests), "one on its way is waited for");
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
    assert!(!m.ask_groups(&mut requests));
    assert!(asked(&mut requests).is_empty());
}

#[test]
fn a_handle_is_drawn_sanitised() {
    let (mut m, mut requests) = (model(), Requests::default());
    let ws = m.workspaces()[0].id.clone();
    m.named(&ws, &group("S0FAKE1"));
    m.ask_groups(&mut requests);
    let id = asked(&mut requests)[0].0;
    let hostile = Remote::new("fa\u{202e}ke\u{1b}[2J\u{7}-handle");
    m.groups.answered(id, vec![("S0FAKE1".to_string(), hostile), ("S0FAKE2".to_string(), Remote::new("\u{200b}"))]);
    let shown = m.named(&ws, &group("S0FAKE1")).unwrap();
    assert!(shown.chars().all(|c| !c.is_control() && c != '\u{202e}'), "{shown:?}");
    assert_eq!(m.named(&ws, &group("S0FAKE2")), None, "nothing left to show: the id");
}
