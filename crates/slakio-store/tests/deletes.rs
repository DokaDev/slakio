//! A message deleted or changed live, over the cache in front of a backend: the next run never
//! shows it as it was, whether its page was asked before the change came or long before; and its
//! text is in none of the cache's files once the jobs asked for are done. The backend is the test.

#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;

use slakio_core::backend::{
    BackendEnd, BackendHandle, Capabilities, Command, Envelope, Event, Generation, Live, Page, Request,
};
use slakio_core::model::{ConversationId, Message, Target, Ts, UserId, WorkspaceId};
use slakio_core::sanitize::Remote;
use slakio_store::cache::{Cache, system_clock};
use slakio_store::{Caps, Store, layer};
use std::path::{Path, PathBuf};
use std::time::Duration;

const CAPS: Capabilities = Capabilities { demo: false, read_only: true, reactions: false, messages: false };
const PATIENT: layer::Waits = layer::Waits { boot: Duration::MAX, page: Duration::MAX };
const SECRET: &str = "the-launch-code-is-0000";

struct Run {
    ui: BackendHandle,
    backend: BackendEnd,
    cache: Cache,
    last: u64,
}

impl Run {
    async fn new(dir: &Path) -> Self {
        let store = writer(dir).await;
        let cache = Cache::start(store, Caps::default(), system_clock(), Box::new(|f| panic!("{f}"))).unwrap();
        let (inner, backend) = BackendHandle::pair(CAPS, 64);
        let ui = layer::serve(inner, cache.clone(), WorkspaceId::new("T1"), PATIENT, Box::new(|_| {}));
        Self { ui, backend, cache, last: 0 }
    }

    /// `target`'s messages asked for, and that request handed on; what the cache gave first.
    async fn ask(&mut self, target: &Target, before: Option<Ts>) -> (Generation, Option<Page>) {
        self.last += 1;
        let command = Command::History { target: target.clone(), before, limit: 28 };
        self.ui.send(Request { id: Generation(self.last), workspace: None, command }).unwrap();
        let asked = tokio::time::timeout(Duration::from_secs(5), self.backend.rx.recv()).await.unwrap().unwrap();
        let cached = self.ui.rx.try_recv().ok().map(|e| match e.event {
            Event::CachedHistory(p) => *p,
            other => panic!("{other:?}"),
        });
        (asked.id, cached)
    }

    async fn tell(&mut self, id: Generation, event: Event) {
        self.backend.tx.send(Envelope { generation: id, event }).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), self.ui.rx.recv()).await.unwrap().unwrap();
    }

    async fn live(&mut self, live: Live) {
        self.tell(Generation::PUSHED, Event::Live(Box::new(live))).await;
    }

    /// Every job asked of the cache so far done.
    async fn settled(&self) {
        let c = self.cache.clone();
        assert!(tokio::task::spawn_blocking(move || c.flush(Duration::from_secs(5))).await.unwrap());
    }
}

/// The cache in `dir`, once an earlier run's thread let go of it.
async fn writer(dir: &Path) -> Store {
    for _ in 0..100 {
        match Store::open(dir) {
            Ok(opened) if !opened.store.read_only() => return opened.store,
            _ => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    panic!("the cache never opened as the writer");
}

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

fn conversation() -> Target {
    Target::Conversation { workspace: WorkspaceId::new("T1"), conversation: ConversationId::new("C1") }
}

fn thread() -> Target {
    Target::Thread { workspace: WorkspaceId::new("T1"), conversation: ConversationId::new("C1"), thread: Ts(1) }
}

/// Slack's page of `target` before the change: the secret at 2.
fn before(target: &Target) -> Event {
    let messages = vec![message(1, "first"), message(2, SECRET), message(3, "last")];
    let page =
        Page { target: target.clone(), messages, complete: true, users: Vec::new(), cut: false, cached_before: None };
    Event::History(Box::new(page))
}

fn deleted() -> Live {
    let (workspace, conversation) = (WorkspaceId::new("T1"), ConversationId::new("C1"));
    Live::Deleted { workspace, conversation, thread: None, ts: Ts(2) }
}

fn changed() -> Live {
    Live::Message {
        workspace: WorkspaceId::new("T1"),
        conversation: ConversationId::new("C1"),
        thread: None,
        broadcast: false,
        changed: true,
        mention: false,
        message: Message { edited: true, ..message(2, "corrected") },
        users: Vec::new(),
    }
}

fn texts(page: Option<Page>) -> Vec<String> {
    page.into_iter().flat_map(|p| p.messages).map(|m| m.text.unsanitized().to_string()).collect()
}

fn scratch(tag: &str) -> PathBuf {
    scratch::folder(&format!("deletes-{tag}")).join("cache")
}

/// The secret is in a file of the cache in `dir` (the lock and the shared index hold no text, and
/// Windows lets no one else read them).
fn on_disk(dir: &Path) -> bool {
    let files = std::fs::read_dir(dir.join(slakio_store::db::DIR)).unwrap().map(|f| f.unwrap().path());
    let text = files.filter(|p| !p.to_string_lossy().ends_with("-shm") && p.extension().is_none_or(|e| e != "lock"));
    text.map(|p| std::fs::read(p).unwrap()).any(|b| b.windows(SECRET.len()).any(|w| w == SECRET.as_bytes()))
}

/// In the conversation and in a thread; the change comes after the page is kept, or while it is on
/// its way.
#[tokio::test]
async fn the_next_run_never_shows_a_message_as_it_was_before_a_live_change() {
    for (tag, live, after) in
        [("gone", deleted(), vec!["first", "last"]), ("new", changed(), vec!["first", "corrected", "last"])]
    {
        for late in [false, true] {
            let dir = scratch(&format!("{tag}-{late}"));
            let mut r = Run::new(&dir).await;
            for target in [conversation(), thread()] {
                let (id, _) = r.ask(&target, None).await;
                if !late {
                    r.tell(id, before(&target)).await;
                }
            }
            if !late {
                r.settled().await;
                assert!(on_disk(&dir), "kept to begin with");
            }
            r.live(live.clone()).await;
            if late {
                r.tell(Generation(1), before(&conversation())).await;
                r.tell(Generation(2), before(&thread())).await;
            }
            r.settled().await;
            assert!(!on_disk(&dir), "{tag}, late {late}: its text is still on disk");
            drop(r);
            let mut r = Run::new(&dir).await;
            for target in [conversation(), thread()] {
                let (_, cached) = r.ask(&target, None).await;
                assert_eq!(texts(cached), after, "{tag}, late {late}, {target:?}");
            }
        }
    }
}

/// One deleted while slakio was not running goes when its page is read next.
#[tokio::test]
async fn a_message_deleted_meanwhile_leaves_the_disk_when_its_page_is_read() {
    let dir = scratch("meanwhile");
    let mut r = Run::new(&dir).await;
    let (id, _) = r.ask(&conversation(), None).await;
    r.tell(id, before(&conversation())).await;
    r.settled().await;
    assert!(on_disk(&dir));
    let (id, _) = r.ask(&conversation(), None).await;
    let Event::History(mut page) = before(&conversation()) else { unreachable!() };
    page.messages.remove(1);
    r.tell(id, Event::History(page)).await;
    r.settled().await;
    assert!(!on_disk(&dir));
}

/// A cache not written anew yet is, once the first prune of a run gave its pages back.
#[tokio::test]
async fn the_first_prune_writes_an_older_cache_anew() {
    let dir = scratch("anew");
    let mut r = Run::new(&dir).await;
    let (id, _) = r.ask(&conversation(), None).await;
    r.tell(id, before(&conversation())).await;
    r.cache.prune();
    r.settled().await;
    drop(r);
    let store = writer(&dir).await;
    assert_eq!(store.meta("scrubbed").unwrap().as_deref(), Some("1"));
    assert_eq!(store.newest_page(&conversation(), 9).unwrap().map(|p| p.messages.len()), Some(3));
}

/// A hundred messages deleted at once while the page is on its way.
#[tokio::test]
async fn a_hundred_deletions_while_a_page_is_on_its_way_all_hold() {
    let dir = scratch("hundred");
    let mut r = Run::new(&dir).await;
    let (id, _) = r.ask(&conversation(), None).await;
    let messages = (1..=101).map(|ts| message(ts, &format!("{SECRET} {ts}"))).collect();
    for ts in 1..=100 {
        let (workspace, conversation) = (WorkspaceId::new("T1"), ConversationId::new("C1"));
        r.live(Live::Deleted { workspace, conversation, thread: None, ts: Ts(ts) }).await;
    }
    let Event::History(page) = before(&conversation()) else { unreachable!() };
    r.tell(id, Event::History(Box::new(Page { messages, ..*page }))).await;
    r.settled().await;
    drop(r);
    let mut r = Run::new(&dir).await;
    let (_, cached) = r.ask(&conversation(), None).await;
    assert_eq!(texts(cached), [format!("{SECRET} 101")]);
}
