use super::*;
use slakio_core::sanitize::Remote;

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

fn walked(n: u64, text: &str) -> Walked {
    Walked { messages: (0..n).map(|i| message(i, text)).collect(), bots: Bots::new(), cut: false }
}

fn key(n: u64) -> Key {
    ("C1".to_string(), Ts(n))
}

#[test]
fn the_threads_used_longest_ago_are_dropped_past_the_count() {
    let threads = Threads::with_limits(2, usize::MAX);
    threads.keep(key(1), walked(1, "a"), None);
    threads.keep(key(2), walked(1, "a"), None);
    // Using thread 1 (an older page of it) makes 2 the one used longest ago.
    threads.slice(&key(1), Some(Ts(9)), 28);
    threads.keep(key(3), walked(1, "a"), None);
    assert_eq!(threads.kept().0, [key(1), key(3)]);
}

#[test]
fn the_threads_kept_hold_at_most_their_bytes() {
    let one = walked(10, &"x".repeat(1000)).bytes();
    let threads = Threads::with_limits(64, one * 2);
    for n in 1..=3 {
        threads.keep(key(n), walked(10, &"x".repeat(1000)), None);
    }
    let (order, bytes) = threads.kept();
    assert_eq!(order, [key(2), key(3)]);
    assert_eq!(bytes, one * 2);
    // One thread bigger than all the room is kept all the same (it is the one on screen), alone.
    threads.keep(key(4), walked(30, &"x".repeat(1000)), None);
    let (order, bytes) = threads.kept();
    assert_eq!(order, [key(4)]);
    assert_eq!(bytes, walked(30, &"x".repeat(1000)).bytes());
    // Kept again: counted once.
    threads.keep(key(4), walked(1, "y"), None);
    assert_eq!(threads.kept().1, walked(1, "y").bytes());
}

#[test]
fn what_is_read_from_the_last_reply_on_goes_onto_what_was_kept() {
    let old = Walked { messages: vec![message(1, "parent"), message(2, "a"), message(3, "b")], ..Walked::default() };
    let new = Walked {
        messages: vec![message(1, "parent"), message(3, "b, edited"), message(4, "c")],
        cut: true,
        ..Walked::default()
    };
    let all = merged(old, new, Ts(3));
    let texts: Vec<&str> = all.messages.iter().map(|m| m.text.unsanitized()).collect();
    assert_eq!(texts, ["parent", "a", "b, edited", "c"]);
    assert!(all.cut);
}

fn deleted_root(ts: u64) -> Message {
    let system = Some(Box::new(slakio_core::model::System::Deleted));
    Message { system, ..message(ts, "This message was deleted.") }
}

fn copy(m: Message) -> Change<Message> {
    Change::Copy(Box::new(m))
}

fn texts(threads: &Threads, key: &Key) -> Vec<String> {
    threads.slice(key, None, 999).0.iter().map(|m| m.text.unsanitized().to_string()).collect()
}

#[test]
fn a_change_reaches_every_kept_thread_of_its_conversation_and_no_other() {
    let threads = Threads::default();
    let elsewhere = ("C2".to_string(), Ts(0));
    for k in [key(0), key(7), elsewhere.clone()] {
        threads.keep(k, walked(3, "text"), None);
    }
    threads.changed("C1", Change::Gone(Ts(1)));
    threads.changed("C1", copy(message(2, "longer text")));
    assert_eq!(texts(&threads, &key(0)), ["text", "longer text"]);
    assert_eq!(texts(&threads, &key(7)), ["text", "longer text"]);
    assert_eq!(texts(&threads, &elsewhere), ["text"; 3]);
    let bytes = 2 * (4 + 11 + 2 * OVERHEAD) + 3 * (4 + OVERHEAD);
    assert_eq!(threads.kept().1, bytes, "the bytes follow");
}

#[test]
fn a_thread_whose_own_message_is_deleted_is_dropped_but_not_its_placeholder() {
    let threads = Threads::default();
    threads.keep(key(0), walked(3, "text"), None);
    threads.changed("C1", copy(deleted_root(0)));
    threads.changed("C1", Change::Gone(Ts(0)));
    assert_eq!(texts(&threads, &key(0)), ["This message was deleted.", "text", "text"]);
    threads.keep(key(5), Walked { messages: vec![message(5, "root"), message(6, "a")], ..Walked::default() }, None);
    threads.changed("C1", Change::Gone(Ts(5)));
    assert_eq!(threads.kept().0, [key(0)]);
}

#[test]
fn what_changes_while_a_thread_is_read_is_so_once_it_is() {
    let threads = Threads::default();
    let first = threads.begin(&mut threads.lock(), "C1");
    threads.changed("C1", Change::Gone(Ts(1)));
    threads.changed("C2", Change::Gone(Ts(2)));
    // One that begins after the change reads it from Slack.
    let second = threads.begin(&mut threads.lock(), "C1");
    threads.keep(key(0), walked(3, "a"), Some(first.id));
    assert_eq!(texts(&threads, &key(0)).len(), 2);
    threads.keep(key(9), walked(3, "a"), Some(second.id));
    assert_eq!(texts(&threads, &key(9)).len(), 3);
    drop(first);
    assert!(threads.lock().readings.changes.is_empty(), "no reading was asked before it any more");
    drop(second);
    assert!(threads.lock().readings.open.is_empty());
}

#[test]
fn once_live_updates_are_back_no_thread_is_kept_nor_one_being_read() {
    let threads = Threads::default();
    threads.keep(key(0), walked(3, "a"), None);
    let during = threads.begin(&mut threads.lock(), "C1");
    threads.forget();
    assert_eq!(threads.kept(), (Vec::new(), 0));
    threads.keep(key(1), walked(3, "a"), Some(during.id));
    threads.drop_stale(&key(1), during.id);
    let after = threads.begin(&mut threads.lock(), "C1");
    threads.keep(key(2), walked(3, "a"), Some(after.id));
    threads.drop_stale(&key(2), after.id);
    assert_eq!(threads.kept().0, [key(2)]);
}
