use super::*;
use crate::db::{DIR, FILE};
use crate::testutil::{other, scratch, writer};
use slakio_core::backend::Page;
use slakio_core::model::{
    ConversationId, SavedId, SavedItem, SavedState, Target, ThreadSummary, Ts, UserId, WorkspaceId,
};
use slakio_core::sanitize::Remote;
use std::collections::HashMap;
use std::path::Path;

const AT: (&str, &str) = ("T1", "C1");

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

fn page(target: Target, messages: Vec<Message>) -> Page {
    Page { target, messages, complete: false, users: Vec::new(), cut: false, cached_before: None }
}

fn thread(conv: &str, thread: u64) -> Target {
    Target::Thread { workspace: WorkspaceId::new("T1"), conversation: ConversationId::new(conv), thread: Ts(thread) }
}

fn texts(store: &Store, t: &Target) -> Vec<String> {
    let page = store.newest_page(t, 999).unwrap();
    page.into_iter().flat_map(|p| p.messages).map(|m| m.text.unsanitized().to_string()).collect()
}

/// How often `needle` stands in the bytes of the cache's files.
fn on_disk(dir: &Path, needle: &str) -> usize {
    let mut n = 0;
    for f in std::fs::read_dir(dir).unwrap() {
        let path = f.unwrap().path();
        // Windows lets no one read a file another handle has locked a part of: the lock file and
        // the shared index hold no text.
        if path.extension().is_some_and(|e| e == "lock") || path.to_string_lossy().ends_with("-shm") {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        n += bytes.windows(needle.len()).filter(|w| *w == needle.as_bytes()).count();
    }
    n
}

fn copy(m: Message) -> Change<Message> {
    Change::Copy(Box::new(m))
}

/// A broadcast reply is kept in its conversation and in its thread; a deletion does not always
/// say which thread. Another conversation's message at the same time stays.
#[test]
fn a_deleted_message_loses_every_row_of_it_and_a_changed_one_changes_in_each() {
    let mut store = writer("changed-rows");
    let (conv, replies, near) = (other("T1", "C1"), thread("C1", 1), other("T1", "C12"));
    for t in [&conv, &replies, &near, &thread("C12", 1)] {
        store
            .put_page(&page(t.clone(), vec![message(1, "root"), message(2, "secret"), message(3, "typo")]), None, 1)
            .unwrap();
    }
    assert!(store.put_change(AT, &Change::Gone(Ts(2))).unwrap());
    assert!(!store.put_change(AT, &Change::Gone(Ts(2))).unwrap(), "nothing kept of it any more");
    let new = Message { edited: true, ..message(3, "fixed") };
    assert!(store.put_change(AT, &copy(new.clone())).unwrap());
    assert!(!store.put_change(AT, &copy(new)).unwrap(), "the same copy again changes nothing");
    assert!(!store.put_change(AT, &copy(message(9, "never read"))).unwrap());
    for t in [&conv, &replies] {
        assert_eq!(texts(&store, t), ["root", "fixed"]);
    }
    for t in [&near, &thread("C12", 1)] {
        assert_eq!(texts(&store, t), ["root", "secret", "typo"]);
    }
    assert!(store.newest_page(&conv, 1).unwrap().unwrap().messages[0].edited);
}

#[test]
fn a_placeholder_stays_with_its_replies_and_nothing_of_the_message() {
    let mut store = writer("changed-placeholder");
    let conv = other("T1", "C1");
    let thread = Some(ThreadSummary { replies: 2, last_reply: Ts(9) });
    let reactions =
        vec![slakio_core::model::Reaction { name: Remote::new("eyes"), count: 1, mine: true, users: Vec::new() }];
    let root = Message { thread, reactions, ..message(1, "secret") };
    store.put_page(&page(conv.clone(), vec![root]), None, 1).unwrap();
    let left = Message { system: Some(Box::new(System::Deleted)), ..message(1, "This message was deleted.") };
    assert!(store.put_change(AT, &copy(left.clone())).unwrap());
    // Neither the word that it is gone nor a late copy takes it away.
    store.put_change(AT, &Change::Gone(Ts(1))).unwrap();
    store.put_change(AT, &copy(message(1, "secret"))).unwrap();
    let kept = store.newest_page(&conv, 9).unwrap().unwrap().messages;
    assert_eq!(kept, [Message { thread, ..left }]);
}

#[test]
fn the_items_saved_of_a_message_lose_its_text_with_it() {
    let mut store = writer("changed-saved");
    let world = slakio_world::World::new(13);
    let mut s = world.snapshot().clone();
    let ws = s.workspaces[0].id.clone();
    s = s.only(&ws);
    let item = |ts: u64, text: &str| SavedItem {
        id: SavedId::new(format!("S{ts}")),
        workspace: ws.clone(),
        conversation: ConversationId::new("C1"),
        ts: Ts(ts),
        thread: false,
        author: UserId::new("U1"),
        text: Remote::new(text),
        created: Ts(1),
        due: None,
        state: SavedState::Saved,
    };
    s.saved = Some(vec![item(1, "secret"), item(2, "typo"), item(3, "other")]);
    store.put_snapshot(&s).unwrap();
    let at = (ws.as_str(), "C1");
    for change in [Change::Gone(Ts(1)), copy(message(2, "fixed"))] {
        assert!(store.put_change(at, &change).unwrap());
        // The boot answer kept in memory for the sections, written again, does not bring it back.
        assert!(s.changed(&ws, &ConversationId::new("C1"), &change));
    }
    let saved = |store: &Store| -> Vec<String> {
        let kept = store.snapshot(std::slice::from_ref(&ws)).unwrap().unwrap().saved.unwrap();
        kept.iter().map(|i| i.text.unsanitized().to_string()).collect()
    };
    assert_eq!(saved(&store), ["", "fixed", "other"]);
    store.put_snapshot(&s).unwrap();
    assert_eq!(saved(&store), ["", "fixed", "other"]);
}

/// The files' bytes, the write-ahead log's included: a deleted text, one a change replaced, and
/// one a page read later lacks are in none of them.
#[test]
fn a_text_that_went_is_in_no_file_of_the_cache() {
    let dir = scratch("changed-bytes").join("cache");
    let mut store = Store::open(&dir).unwrap().store;
    let own = dir.join(DIR);
    let conv = other("T1", "C1");
    let text = |i: u64| format!("needle-{i:04}-{}", "x".repeat(i as usize * 37 % 900));
    // Kept in several goes, so rows move between pages and the log holds pages in many states.
    for to in [50, 120, 200] {
        let all = (1..=to).map(|i| message(i, &text(i))).collect();
        store.put_page(&page(conv.clone(), all), None, 1).unwrap();
    }
    assert!(store.settle().unwrap());
    assert!(on_disk(&own, "needle-0007") > 0, "it is there to begin with");
    for i in (7..200).step_by(10) {
        assert!(store.put_change(AT, &Change::Gone(Ts(i))).unwrap());
    }
    assert!(store.put_change(AT, &copy(message(8, "corrected"))).unwrap());
    let left: Vec<Message> = (150..=200).filter(|i| i % 10 != 7 && *i != 160).map(|i| message(i, &text(i))).collect();
    assert!(store.put_page(&page(conv.clone(), left.clone()), None, 2).unwrap(), "it lacks one that was kept");
    assert!(!store.put_page(&page(conv.clone(), left), None, 2).unwrap(), "nothing went");
    assert!(store.settle().unwrap());
    let gone = (7..200).step_by(10).chain([8, 160]);
    for i in gone {
        assert_eq!(on_disk(&own, &format!("needle-{i:04}")), 0, "message {i} is still on disk");
    }
    assert!(on_disk(&own, "needle-0009") > 0 && on_disk(&own, "corrected") > 0, "the others are kept");
}

/// What a version without `secure_delete` deleted is still in the file: written anew once, it is
/// not, and the rest is as it was. Not again in the next run.
#[test]
fn an_older_cache_is_written_anew_once() {
    let dir = scratch("changed-scrub").join("cache");
    let conv = other("T1", "C1");
    let own = dir.join(DIR);
    {
        let mut store = Store::open(&dir).unwrap().store;
        store.conn.pragma_update(None, "secure_delete", "OFF").unwrap();
        let all = (1..=60).map(|i| message(i, &format!("needle-{i:04}"))).collect();
        store.put_page(&page(conv.clone(), all), None, 1).unwrap();
        store.put_change(AT, &Change::Gone(Ts(30))).unwrap();
    }
    assert!(on_disk(&own, "needle-0030") > 0, "an earlier version leaves it there");
    let mut store = Store::open(&dir).unwrap().store;
    assert!(store.scrub().unwrap());
    assert!(store.settle().unwrap());
    assert_eq!(on_disk(&own, "needle-0030"), 0);
    assert_eq!(texts(&store, &conv).len(), 59);
    assert!(!store.scrub().unwrap(), "once");
    drop(store);
    let mut store = Store::open(&dir).unwrap().store;
    assert!(!store.scrub().unwrap(), "nor in the next run");
}

/// Another slakio reading just then is not waited for: the log is emptied the next time.
#[test]
fn a_reader_in_the_way_is_not_waited_for() {
    let dir = scratch("changed-busy").join("cache");
    let mut store = Store::open(&dir).unwrap().store;
    let conv = other("T1", "C1");
    store.put_page(&page(conv, vec![message(1, "secret")]), None, 1).unwrap();
    let reader = rusqlite::Connection::open(dir.join(DIR).join(FILE)).unwrap();
    reader.execute_batch("BEGIN; SELECT COUNT(*) FROM messages;").unwrap();
    store.put_change(AT, &Change::Gone(Ts(1))).unwrap();
    let start = std::time::Instant::now();
    assert!(!store.settle().unwrap());
    assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
    reader.execute_batch("COMMIT").unwrap();
    assert!(store.settle().unwrap());
    assert_eq!(on_disk(&dir.join(DIR), "secret"), 0);
}

/// SQLite leaves copies of rows it moved in the unallocated space of the pages they left, which
/// `secure_delete` does not reach: found, the cache is written anew.
#[test]
fn a_copy_a_page_left_behind_is_found_and_goes() {
    let dir = scratch("changed-copy").join("cache");
    let mut store = Store::open(&dir).unwrap().store;
    let own = dir.join(DIR);
    let text = |c: u64, i: u64| format!("needle-{c:02}-{i:05}-{}", "x".repeat(((i * 7919 + c) % 400) as usize));
    // Conversations read again and again, a few new messages each time, until a row has a copy.
    let mut found = None;
    for round in 1..=200 {
        let c = round * 7 % 20;
        let newest = 40 + round / 20 * (c % 4);
        let all = (newest - 28..newest).map(|i| message(i, &text(c, i))).collect();
        store.put_page(&page(other("T1", &format!("C{c:02}")), all), None, round).unwrap();
        if round % 20 == 0 {
            store.settle().unwrap();
            let bytes = std::fs::read(own.join(FILE)).unwrap();
            let mut times: HashMap<&[u8], usize> = HashMap::new();
            for w in bytes.windows(15).filter(|w| w.starts_with(b"needle-")) {
                *times.entry(w).or_default() += 1;
            }
            found = (0..20).find_map(|c| {
                let kept = store.newest_page(&other("T1", &format!("C{c:02}")), 999).unwrap()?.messages;
                let copied = |m: &&Message| times[&m.text.unsanitized().as_bytes()[..15]] > 1;
                kept.iter().find(copied).map(|m| (c, m.ts.0))
            });
        }
        if found.is_some() {
            break;
        }
    }
    let (c, i) = found.expect("a row with a copy left behind");
    let needle = format!("needle-{c:02}-{i:05}");
    assert!(store.put_change(("T1", &format!("C{c:02}")), &Change::Gone(Ts(i))).unwrap());
    // It cannot be written anew just then: the next time it is.
    store.conn.pragma_update(None, "query_only", "ON").unwrap();
    assert!(store.settle().is_err());
    assert!(on_disk(&own, &needle) > 0);
    store.conn.pragma_update(None, "query_only", "OFF").unwrap();
    assert!(store.settle().unwrap());
    assert_eq!(on_disk(&own, &needle), 0);
}

/// The word that the message is gone may come before its placeholder: the cache ends the same.
#[test]
fn a_placeholder_told_after_the_deletion_stands_where_the_message_was() {
    let mut store = writer("changed-late-placeholder");
    let (conv, replies, near) = (other("T1", "C1"), thread("C1", 2), other("T1", "C12"));
    let summary = Some(ThreadSummary { replies: 2, last_reply: Ts(6) });
    let root = Message { thread: summary, ..message(2, "secret") };
    let reply = |ts| Message { parent: Some(Ts(2)), ..message(ts, "reply") };
    let left = Message { text: Remote::new("gone"), system: Some(Box::new(System::Deleted)), ..root.clone() };
    let own = vec![root.clone(), reply(5), reply(6)];
    store.put_page(&page(replies.clone(), own), None, 1).unwrap();
    store.put_page(&page(conv.clone(), vec![message(1, "a"), root, message(3, "b")]), None, 1).unwrap();
    store.put_page(&page(near.clone(), vec![message(1, "near")]), None, 1).unwrap();
    assert!(store.put_change(AT, &Change::Gone(Ts(2))).unwrap());
    store.put_change(AT, &copy(left.clone())).unwrap();
    assert_eq!(texts(&store, &conv), ["a", "gone", "b"]);
    assert_eq!(texts(&store, &replies), ["gone", "reply", "reply"]);
    assert_eq!(store.newest_page(&replies, 9).unwrap().unwrap().messages[0], left);
    assert_eq!(texts(&store, &near), ["near"]);
    // Not over a part of the conversation or thread that was never kept, nor in a place of its own.
    let older = |ts, replies| Message {
        ts: Ts(ts),
        thread: Some(ThreadSummary { replies, last_reply: Ts(9) }),
        ..left.clone()
    };
    store.put_page(&page(thread("C2", 5), vec![reply(8), reply(9)]), None, 1).unwrap();
    store.put_page(&page(other("T1", "C2"), vec![message(7, "c")]), None, 1).unwrap();
    store.put_change(("T1", "C2"), &copy(older(5, 40))).unwrap();
    store.put_change(("T1", "C3"), &copy(older(5, 2))).unwrap();
    assert_eq!(texts(&store, &thread("C2", 5)), ["reply", "reply"]);
    assert_eq!(texts(&store, &other("T1", "C2")), ["c"]);
    assert!(store.newest_page(&other("T1", "C3"), 9).unwrap().is_none());
}
