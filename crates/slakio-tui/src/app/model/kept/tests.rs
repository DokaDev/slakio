use super::*;
use slakio_core::sanitize::Remote;
use slakio_world::World;

fn model() -> (Model, WorkspaceId, User) {
    let world = World::new(3);
    let ws = world.snapshot().workspaces[0].id.clone();
    let one = world.snapshot().users.iter().find(|u| u.workspace == ws).unwrap().clone();
    (Model::new(world.snapshot().clone()), ws, one)
}

fn someone(like: &User, id: &str, name: &str) -> User {
    User { id: UserId::new(id), display_name: Remote::new(name), ..like.clone() }
}

fn names<'a>(users: impl Iterator<Item = &'a User>) -> Vec<&'a str> {
    users.map(|u| u.display_name.unsanitized()).collect()
}

#[test]
fn people_kept_are_apart_from_this_run_s_and_a_boot_leaves_them() {
    let (mut m, ws, one) = model();
    let before = m.people(&ws).count();
    let elsewhere = User { workspace: WorkspaceId::new("T0OTHER"), ..someone(&one, "U0KEPT3", "Else") };
    let known = someone(&one, one.id.as_str(), "Old name");
    m.keep_people(&ws, vec![someone(&one, "U0KEPT2", "Second"), someone(&one, "U0KEPT1", "First"), known, elsewhere]);
    assert_eq!(m.people(&ws).count(), before);
    assert_eq!(names(m.kept_people(&ws)), ["Second", "First"], "in their order; not one this run knows");
    let snapshot = World::new(3).snapshot().clone();
    m.merge(&ws, &snapshot, false);
    assert_eq!(names(m.kept_people(&ws)), ["Second", "First"]);
    assert_eq!(m.person(&ws, &one.id).unwrap().display_name, one.display_name, "this run's name goes first");
    assert_eq!(m.person(&ws, &UserId::new("U0KEPT1")).unwrap().display_name.unsanitized(), "First");
    m.add_users(&ws, &[someone(&one, "U0KEPT1", "First now")]);
    assert_eq!(names(m.kept_people(&ws)), ["Second"], "met in this run");
    let mut signed_out = m.clone();
    signed_out.sign_ins(&[]);
    assert_eq!(signed_out.kept_people(&ws).count(), 0, "nothing of a workspace no longer signed in to");
    m.forget_workspace(&ws);
    assert_eq!(m.kept_people(&ws).count(), 0, "nothing of theirs for whoever signs in next");
}

#[test]
fn a_live_change_is_told_to_the_people_kept() {
    let (mut m, ws, one) = model();
    let kept = User { real_name: Some(Remote::new("Kim Minsu")), bot: true, ..someone(&one, "U0KEPT1", "Minsu") };
    m.keep_people(&ws, vec![kept]);
    let gone = User { deactivated: Some(true), real_name: None, bot: false, ..someone(&one, "U0KEPT1", "MS") };
    assert!(m.change_kept(&ws, &[gone, someone(&one, "U0NOBODY", "Nobody")]));
    let now = m.kept(&ws, &UserId::new("U0KEPT1")).unwrap();
    assert_eq!((now.display_name.unsanitized(), now.deactivated), ("MS", Some(true)));
    assert_eq!(now.real_name, Some(Remote::new("Kim Minsu")), "what the change does not say stays");
    assert!(now.bot, "nor does a change say who is a bot");
    assert_eq!(m.kept_people(&ws).count(), 1);
    assert!(!m.change_kept(&ws, &[someone(&one, "U0NOBODY", "Nobody")]));
    let back = User { deactivated: Some(false), ..someone(&one, "U0KEPT1", "MS") };
    assert!(!m.change_kept(&ws, &[back]), "the same name: nothing to draw");
    assert_eq!(m.kept(&ws, &UserId::new("U0KEPT1")).unwrap().deactivated, Some(false));
}
