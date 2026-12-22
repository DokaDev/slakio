use super::*;
use crate::testutil::{other, writer};
use slakio_core::backend::{Page, Snapshot};
use slakio_core::model::{Message, Org, Presence, Ts, UserId, Workspace, WorkspaceColor};
use slakio_core::sanitize::Remote;
use std::collections::HashSet;

const DAY: u64 = 86_400;
const NOW: u64 = 100 * DAY;

fn user(id: &str, name: &str) -> User {
    User {
        id: UserId::new(id),
        workspace: WorkspaceId::new("T1"),
        name: Remote::new(name.to_lowercase()),
        display_name: Remote::new(name),
        org: Org::Own,
        bot: false,
        presence: Presence::Unknown,
        avatar: None,
        no_photo: false,
        avatar_guessed: false,
        status: None,
        no_status: false,
        real_name: None,
        deactivated: None,
    }
}

fn boot(users: Vec<User>, at: u64) -> Snapshot {
    let (id, me) = (WorkspaceId::new("T1"), UserId::new("U0"));
    let workspaces = vec![Workspace { id, name: Remote::new("Acme"), color: WorkspaceColor(0), me }];
    Snapshot { workspaces, users, taken: Ts(at * 1_000_000), ..Snapshot::default() }
}

fn people(store: &Store, now: u64) -> Vec<User> {
    store.people(&WorkspaceId::new("T1"), Caps::default(), now).unwrap()
}

fn ids(store: &Store, now: u64) -> Vec<String> {
    people(store, now).iter().map(|u| u.id.to_string()).collect()
}

#[test]
fn those_the_boot_does_not_list_are_read_the_last_named_first() {
    let mut store = writer("people-order");
    store.put_named(&[user("U1", "Ann"), user("U2", "Bob")], NOW - 3 * DAY).unwrap();
    store.put_named(&[user("U3", "Cho"), user("BHOOK~01", "Deploys")], NOW - DAY).unwrap();
    store.put_named(&[user("U2", "Bobby")], NOW).unwrap();
    store.put_snapshot(&boot(vec![user("U4", "Dan")], NOW)).unwrap();
    assert_eq!(ids(&store, NOW), ["U2", "U3", "U1"], "not the boot's own, nor a bot's posting name");
    assert_eq!(people(&store, NOW)[0].display_name, Remote::new("Bobby"), "by their newest name");
    assert!(store.people(&WorkspaceId::new("T2"), Caps::default(), NOW).unwrap().is_empty());
}

/// The prune comes after the first page only, and a second slakio never prunes: whoever is too
/// old is not read either way, and goes for good with the prune.
#[test]
fn someone_not_named_for_as_long_as_the_cache_keeps_is_not_read_and_then_dropped() {
    let mut store = writer("people-old");
    store.put_named(&[user("U1", "Old")], NOW - 31 * DAY).unwrap();
    store.put_named(&[user("U2", "New")], NOW - 29 * DAY).unwrap();
    assert_eq!(ids(&store, NOW), ["U2"]);
    store.prune(Caps::default(), &HashSet::new(), NOW).unwrap();
    let rows = |store: &Store| -> i64 { store.conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0)).unwrap() };
    assert_eq!(rows(&store), 1, "the one too old is gone from the disk");
    store.prune(Caps { max_days: 7, ..Caps::default() }, &HashSet::new(), NOW).unwrap();
    assert_eq!(rows(&store), 0, "by the days the settings say");
}

#[test]
fn a_person_of_the_boot_or_of_a_kept_message_is_not_dropped_however_old() {
    let mut store = writer("people-needed");
    let t = other("T1", "C1");
    let message = Message {
        ts: Ts(1),
        user: UserId::new("U1"),
        text: Remote::new("hello"),
        thread: None,
        reactions: Vec::new(),
        edited: false,
        emoji_pictures: Vec::new(),
        client_msg_id: None,
        parent: None,
        system: None,
        files: Vec::new(),
    };
    let users = vec![user("U1", "Ann")];
    let page =
        Page { target: t.clone(), messages: vec![message], complete: true, users, cut: false, cached_before: None };
    store.put_page(&page, None, 1).unwrap();
    store.put_snapshot(&boot(vec![user("U2", "Bob")], 1)).unwrap();
    store.prune(Caps::default(), &HashSet::from([t]), NOW).unwrap();
    let left: i64 = store.conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 2, "the author of a message kept, and one the last boot lists");
}

/// Someone no longer listed (a DM gone) was last named by that boot, not on the day it kept them
/// first.
#[test]
fn whoever_leaves_the_boot_is_kept_from_that_boot_on() {
    let mut store = writer("people-left-boot");
    store.put_snapshot(&boot(vec![user("U1", "Ann"), user("U2", "Bob")], NOW - 40 * DAY)).unwrap();
    store.put_snapshot(&boot(vec![user("U1", "Ann"), user("U2", "Bob")], NOW - DAY)).unwrap();
    store.put_snapshot(&boot(vec![user("U2", "Bob")], NOW)).unwrap();
    assert_eq!(ids(&store, NOW), ["U1"]);
}

/// The sections that follow a start write its people again, as of when it was: whoever was named
/// since does not get older.
#[test]
fn an_older_boot_written_again_makes_no_one_older() {
    let mut store = writer("people-older-boot");
    store.put_named(&[user("U1", "Ann")], NOW).unwrap();
    store.put_snapshot(&boot(vec![user("U1", "Ann")], NOW - 20 * DAY)).unwrap();
    store.put_snapshot(&boot(Vec::new(), NOW)).unwrap();
    assert_eq!(ids(&store, NOW + 29 * DAY), ["U1"]);
}

/// A record that says nothing of a real name or of a deactivated account takes neither away; one
/// that says otherwise does, a live profile change too, which is no sign of them in a
/// conversation: it does not keep them longer.
#[test]
fn a_real_name_and_a_deactivated_account_are_kept_until_told_otherwise() {
    let mut store = writer("people-facts");
    let told = User { real_name: Some(Remote::new("Kim Minsu")), deactivated: Some(true), ..user("U1", "Minsu") };
    store.put_named(&[told], NOW - 29 * DAY).unwrap();
    store.put_named(&[user("U1", "Minsu")], NOW - 28 * DAY).unwrap();
    let one = people(&store, NOW).remove(0);
    assert_eq!((one.real_name, one.deactivated), (Some(Remote::new("Kim Minsu")), Some(true)));
    let back = User { real_name: Some(Remote::new("Kim M")), deactivated: Some(false), ..user("U1", "MS") };
    store.put_people(&[back]).unwrap();
    store.put_people(&[user("U1", "MSK")]).unwrap();
    let one = people(&store, NOW).remove(0);
    assert_eq!((one.real_name, one.deactivated), (Some(Remote::new("Kim M")), Some(false)));
    assert_eq!(one.display_name, Remote::new("MSK"));
    assert!(people(&store, NOW + 3 * DAY).is_empty(), "31 days after a message of theirs, whatever changed since");
}

/// A boot looks its people up again, but may not say that one's account is deactivated.
#[test]
fn someone_of_the_boot_known_to_be_deactivated_is_read_too() {
    let mut store = writer("people-boot-gone");
    store.put_named(&[User { deactivated: Some(true), ..user("U1", "Ann") }], NOW).unwrap();
    store.put_snapshot(&boot(vec![user("U1", "Ann"), user("U2", "Bob")], NOW)).unwrap();
    let read = people(&store, NOW);
    assert_eq!(read.len(), 1);
    assert_eq!((read[0].id.as_str(), read[0].deactivated), ("U1", Some(true)));
}

#[test]
fn signing_out_removes_them() {
    let mut store = writer("people-signed-out");
    assert!(store.claim("T1", "U0").is_ok());
    store.put_named(&[user("U1", "Ann")], NOW).unwrap();
    store.forget("T1").unwrap();
    let left: i64 = store.conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
}
