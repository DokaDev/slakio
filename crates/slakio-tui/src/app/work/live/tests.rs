use super::*;
use crate::app::pane::ShownReaction;
use crate::app::pane::tests::msg;
use slakio_core::model::REACTION_USERS_MAX;
use slakio_core::sanitize::Remote;

const PARENT: Ts = Ts(10);
const REPLY: Ts = Ts(11);

fn ws() -> WorkspaceId {
    WorkspaceId::new("T")
}

fn conv() -> ConversationId {
    ConversationId::new("C")
}

fn conversation() -> Target {
    Target::Conversation { workspace: ws(), conversation: conv() }
}

fn thread() -> Target {
    Target::Thread { workspace: ws(), conversation: conv(), thread: PARENT }
}

fn u(id: &str) -> UserId {
    UserId::new(id)
}

fn chip(name: &str, count: u32, mine: bool, users: &[&str]) -> ShownReaction {
    ShownReaction { name: Remote::new(name).line(), count, mine, users: users.iter().map(|x| u(x)).collect() }
}

/// The conversation loaded with its message at [`PARENT`] (reactions `chips`), and nothing else.
fn work(chips: Vec<ShownReaction>) -> Work {
    let mut w = Work::default();
    let mut m = msg(PARENT.0);
    m.reactions = chips;
    w.timelines.entry(&conversation()).items = vec![m];
    w
}

fn react(w: &mut Work, ts: Ts, name: &str, who: (&str, bool), added: bool) -> bool {
    let (ws, conv) = (ws(), conv());
    let at = Place { workspace: &ws, conversation: &conv, thread: None, broadcast: false };
    w.on_live_reaction(at, ts, &EmojiName::parse(name).unwrap(), (&u(who.0), who.1), added)
}

fn chips(w: &Work, target: &Target, ts: Ts) -> Vec<(String, u32, bool, Vec<String>)> {
    let tl = w.timelines.get(target).unwrap();
    let m = &tl.items[tl.position(ts).unwrap()];
    let users = |r: &ShownReaction| r.users.iter().map(|x| x.as_str().to_string()).collect();
    m.reactions.iter().map(|r| (r.name.as_str().to_string(), r.count, r.mine, users(r))).collect()
}

fn one(name: &str, count: u32, mine: bool, users: &[&str]) -> Vec<(String, u32, bool, Vec<String>)> {
    vec![(name.to_string(), count, mine, users.iter().map(|x| x.to_string()).collect())]
}

#[test]
fn another_users_reaction_counts_once_even_when_named_already() {
    let mut w = work(vec![chip("eyes", 1, false, &["U2"])]);
    assert!(!react(&mut w, PARENT, "eyes", ("U2", false), true), "named already: counted by the read");
    assert_eq!(chips(&w, &conversation(), PARENT), one("eyes", 1, false, &["U2"]));
    // Someone new, all who reacted named: applied and named, once.
    assert!(react(&mut w, PARENT, "eyes", ("U3", false), true));
    assert!(!react(&mut w, PARENT, "eyes", ("U3", false), true), "a duplicate counts nothing");
    assert_eq!(chips(&w, &conversation(), PARENT), one("eyes", 2, false, &["U2", "U3"]));
    // A removal of someone named takes them out; one of someone not named (all named) is stale.
    assert!(react(&mut w, PARENT, "eyes", ("U2", false), false));
    assert!(!react(&mut w, PARENT, "eyes", ("U9", false), false));
    assert_eq!(chips(&w, &conversation(), PARENT), one("eyes", 1, false, &["U3"]));
    // A new emoji is a new chip, after the others.
    assert!(react(&mut w, PARENT, "tada", ("U4", false), true));
    assert_eq!(chips(&w, &conversation(), PARENT)[1], ("tada".to_string(), 1, false, vec!["U4".to_string()]));
}

#[test]
fn an_incomplete_reactor_list_changes_the_count_and_keeps_unknown_unknown() {
    // Seven reacted, the user among them, two named.
    let mut w = work(vec![chip("eyes", 7, true, &["U2", "U3"])]);
    assert!(react(&mut w, PARENT, "eyes", ("U4", false), true));
    assert_eq!(chips(&w, &conversation(), PARENT), one("eyes", 8, true, &["U2", "U3", "U4"]));
    // Someone not named removes theirs: one fewer, the named stay as they are.
    assert!(react(&mut w, PARENT, "eyes", ("U9", false), false));
    assert_eq!(chips(&w, &conversation(), PARENT), one("eyes", 7, true, &["U2", "U3", "U4"]));
    // Removals of people not named never take the count below the user's own.
    for i in 0..10 {
        react(&mut w, PARENT, "eyes", (&format!("UX{i}"), false), false);
    }
    assert_eq!(chips(&w, &conversation(), PARENT), one("eyes", 3, true, &["U2", "U3", "U4"]), "all left are named now");
    // None named: never below the user's own.
    let mut w = work(vec![chip("eyes", 2, true, &[])]);
    assert!(react(&mut w, PARENT, "eyes", ("U5", false), false));
    assert!(!react(&mut w, PARENT, "eyes", ("U6", false), false), "only the user's own is left");
    assert_eq!(chips(&w, &conversation(), PARENT), one("eyes", 1, true, &[]));
    // Past the cap of names, the count still grows and no more are named.
    let full: Vec<String> = (0..REACTION_USERS_MAX).map(|i| format!("UF{i}")).collect();
    let names: Vec<&str> = full.iter().map(String::as_str).collect();
    let mut w = work(vec![chip("eyes", 60, false, &names)]);
    assert!(react(&mut w, PARENT, "eyes", ("UNEW", false), true));
    let after = chips(&w, &conversation(), PARENT);
    assert_eq!((after[0].1, after[0].3.len()), (61, REACTION_USERS_MAX));
    assert!(!after[0].3.contains(&"UNEW".to_string()));
}

#[test]
fn own_reaction_echo_is_idempotent_by_mine() {
    let mut w = work(vec![chip("+1", 2, true, &["U1", "U2"])]);
    assert!(!react(&mut w, PARENT, "+1", ("U1", true), true), "the user reacted already");
    assert!(!react(&mut w, PARENT, "thumbsup", ("U1", true), true), "an alias is the same reaction");
    assert_eq!(chips(&w, &conversation(), PARENT), one("+1", 2, true, &["U1", "U2"]));
    assert!(react(&mut w, PARENT, "+1", ("U1", true), false));
    assert!(!react(&mut w, PARENT, "+1", ("U1", true), false), "removed already");
    assert_eq!(chips(&w, &conversation(), PARENT), one("+1", 1, false, &["U2"]));
    // A row kept before who reacted was (no names, `mine` set): the toggle still holds.
    let mut w = work(vec![chip("+1", 3, true, &[])]);
    assert!(react(&mut w, PARENT, "+1", ("U1", true), false));
    assert_eq!(chips(&w, &conversation(), PARENT), one("+1", 2, false, &[]));
    assert!(react(&mut w, PARENT, "+1", ("U1", true), true));
    assert!(!react(&mut w, PARENT, "+1", ("U1", true), true));
    assert_eq!(chips(&w, &conversation(), PARENT), one("+1", 3, true, &["U1"]));
    // A skin tone is a reaction of its own.
    assert!(react(&mut w, PARENT, "+1::skin-tone-3", ("U1", true), true));
    assert_eq!(chips(&w, &conversation(), PARENT).len(), 2);
}

#[test]
fn last_reaction_removed_drops_the_chip() {
    let mut w = work(vec![chip("eyes", 1, false, &["U2"]), chip("tada", 1, true, &["U1"])]);
    assert!(react(&mut w, PARENT, "eyes", ("U2", false), false));
    assert_eq!(chips(&w, &conversation(), PARENT), one("tada", 1, true, &["U1"]));
    assert!(react(&mut w, PARENT, "tada", ("U1", true), false));
    assert!(chips(&w, &conversation(), PARENT).is_empty());
    // Not named, the count only: gone at 0 too.
    let mut w = work(vec![chip("eyes", 1, false, &[])]);
    assert!(react(&mut w, PARENT, "eyes", ("U7", false), false));
    assert!(chips(&w, &conversation(), PARENT).is_empty());
    assert!(!react(&mut w, PARENT, "eyes", ("U7", false), false), "nothing left to remove");
}

#[test]
fn a_reaction_to_a_reply_updates_the_thread_pane_copy() {
    let mut w = work(Vec::new());
    w.timelines.entry(&thread()).items = vec![msg(PARENT.0), msg(REPLY.0)];
    assert!(react(&mut w, REPLY, "eyes", ("U2", false), true));
    assert_eq!(chips(&w, &thread(), REPLY), one("eyes", 1, false, &["U2"]));
    // The thread's own message is in both the conversation and the thread pane.
    assert!(react(&mut w, PARENT, "tada", ("U2", false), true));
    assert_eq!(chips(&w, &thread(), PARENT), one("tada", 1, false, &["U2"]));
    assert_eq!(chips(&w, &conversation(), PARENT), one("tada", 1, false, &["U2"]));
}

#[test]
fn a_frame_for_a_message_not_loaded_is_ignored() {
    let mut w = work(vec![chip("eyes", 1, false, &["U2"])]);
    assert!(!react(&mut w, Ts(99), "eyes", ("U3", false), true));
    assert!(!react(&mut w, REPLY, "eyes", ("U2", false), false));
    // Another conversation's, or another workspace's, message at the same time is not this one.
    let (other_ws, other_conv) = (WorkspaceId::new("T2"), ConversationId::new("C2"));
    let name = EmojiName::parse("eyes").unwrap();
    for (ws, conv) in [(&other_ws, &conv()), (&ws(), &other_conv)] {
        let at = Place { workspace: ws, conversation: conv, thread: None, broadcast: false };
        assert!(!w.on_live_reaction(at, PARENT, &name, (&u("U3"), false), true));
    }
    assert_eq!(chips(&w, &conversation(), PARENT), one("eyes", 1, false, &["U2"]));
}
