use super::*;
use crate::model::{Reaction, ThreadSummary, UserId};

fn message(ts: u64, text: &str) -> Message {
    Message {
        ts: Ts(ts),
        user: UserId::new("U1"),
        text: Remote::new(text),
        thread: None,
        reactions: Vec::new(),
        edited: false,
        emoji_pictures: Vec::new(),
        client_msg_id: None,
        parent: None,
        system: None,
        files: Vec::new(),
    }
}

fn placeholder(ts: u64) -> Message {
    Message { system: Some(Box::new(System::Deleted)), ..message(ts, "This message was deleted.") }
}

fn copy(m: Message) -> Change<Message> {
    Change::Copy(Box::new(m))
}

fn texts(items: &[Message]) -> Vec<&str> {
    items.iter().map(|m| m.text.unsanitized()).collect()
}

#[test]
fn a_page_asked_before_a_change_gets_it_and_one_asked_after_does_not() {
    let mut kept = Changes::default();
    kept.keep(Generation(5), Change::Gone(Ts(1)));
    kept.keep(Generation(5), copy(message(2, "new")));
    let page = || vec![message(1, "a"), message(2, "old"), message(3, "c")];
    let read = |asked, cached| {
        let mut items = page();
        kept.apply(Generation(asked), cached, &mut items);
        texts(&items).join(" ")
    };
    assert_eq!(read(5, None), "new c");
    assert_eq!(read(6, None), "a old c", "asked after: Slack's own answer stands");
    assert_eq!(read(6, Some(Ts(2))), "old c", "what was served from an older copy counts as asked before");
}

#[test]
fn a_placeholder_and_the_word_that_the_message_is_gone_end_the_same_in_either_order() {
    for gone_first in [true, false] {
        let mut both = [Change::Gone(Ts(1)), copy(placeholder(1))];
        if !gone_first {
            both.reverse();
        }
        let mut kept = Changes::default();
        for c in both {
            kept.keep(Generation(1), c);
        }
        let mut items = vec![message(1, "secret"), message(2, "reply")];
        kept.apply(Generation(1), None, &mut items);
        assert_eq!(texts(&items), ["This message was deleted.", "reply"], "gone first: {gone_first}");
    }
}

#[test]
fn a_late_copy_never_brings_a_deleted_message_back() {
    let mut kept = Changes::default();
    kept.keep(Generation(1), Change::Gone(Ts(1)));
    kept.keep(Generation(2), copy(message(1, "secret, with a preview")));
    let mut items = vec![message(1, "secret")];
    kept.apply(Generation(1), None, &mut items);
    assert!(items.is_empty());
    let mut items = vec![placeholder(1)];
    assert!(!copy(message(1, "secret")).apply(&mut items));
    assert!(!Change::Gone(Ts(1)).apply(&mut items));
    assert!(items[0].placeholder());
}

#[test]
fn a_new_copy_keeps_what_it_does_not_say() {
    let thread = Some(ThreadSummary { replies: 2, last_reply: Ts(9) });
    let reactions = vec![Reaction { name: Remote::new("eyes"), count: 1, mine: true, users: Vec::new() }];
    let old = Message { thread, parent: Some(Ts(1)), reactions: reactions.clone(), ..message(5, "old") };
    let mut items = vec![old];
    assert!(copy(message(5, "new")).apply(&mut items));
    assert_eq!((items[0].thread, items[0].parent, &items[0].reactions), (thread, Some(Ts(1)), &reactions));
    assert!(copy(placeholder(5)).apply(&mut items));
    assert!(items[0].reactions.is_empty(), "nothing of a deleted message but its replies");
    assert_eq!(items[0].thread, thread);
}

#[test]
fn changes_are_bounded_and_a_deletion_outlasts_the_copies() {
    let mut kept = Changes::default();
    kept.keep(Generation(1), Change::Gone(Ts(0)));
    for ts in 1..=2 * KEPT_MAX as u64 {
        kept.keep(Generation(1), copy(message(ts, "x")));
    }
    assert_eq!(kept.kept.len(), KEPT_MAX);
    assert!(kept.missed(Generation(1), None).any(|c| *c == Change::Gone(Ts(0))));
    kept.forget(Some(Generation(1)));
    assert_eq!(kept.kept.len(), KEPT_MAX, "a page asked before them is on its way");
    kept.forget(Some(Generation(2)));
    assert!(kept.is_empty());
}

#[test]
fn a_change_never_prints_the_text() {
    let said = format!("{:?} {:?}", copy(message(7, "secret")), Change::<Message>::Gone(Ts(1_234_567)));
    assert_eq!(said, "Copy Gone");
}
