//! The cache in front of a backend, end to end over the protocol: a first run keeps what the
//! backend answers; the next run's boot and newest pages are answered from the cache before the
//! backend is even asked, then by the backend, whose answers are kept again. The backend is the
//! test (it holds the backend's end of the handle and answers by hand), the cache a real one in
//! a scratch directory.

use slakio_core::backend::{
    BackendEnd, BackendHandle, Capabilities, Command, Envelope, Event, FailKind, Generation, Live, Page, Request,
};
use slakio_core::model::{Target, Ts, WorkspaceId};
use slakio_core::sanitize::Remote;
use slakio_store::cache::{Cache, system_clock};
use slakio_store::{Caps, OpenError, Store, layer};
use slakio_world::World;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CAPS: Capabilities = Capabilities { demo: false, read_only: true, reactions: false, messages: false };

/// The layer waits for the cache as long as it takes: what these runs check is what the cache
/// answers and that it comes before the request is handed on, which the layer guarantees only
/// for an answer within its wait. With the usual waits a busy machine (a prune queued ahead of
/// the read) could take longer and the request go on without it, as it should
/// (`a_busy_cache_never_holds_a_request_back` checks that). A cache that never answers still
/// fails the test, by the bounded wait for the request that would then never come.
const PATIENT: layer::Waits = layer::Waits { boot: Duration::MAX, page: Duration::MAX };

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("slakio-layer-{}-{tag}", std::process::id())).join("cache");
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// One run: the UI's handle, the backend's end, the cache's faults.
struct Run {
    ui: BackendHandle,
    backend: BackendEnd,
    cache: Cache,
    faults: Arc<Mutex<Vec<String>>>,
}

/// Open the cache in `dir` (waiting for an earlier run's thread to let go of it, unless
/// `reader`) and put it in front of a backend of `workspace`.
async fn run(dir: &Path, workspace: &WorkspaceId, caps: Caps, reader: bool) -> Run {
    let store = open(dir, reader).await;
    let faults: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&faults);
    let cache =
        Cache::start(store, caps, system_clock(), Box::new(move |f| log.lock().unwrap().push(f.to_string()))).unwrap();
    let (inner, backend) = BackendHandle::pair(CAPS, 64);
    let ui = layer::serve(inner, cache.clone(), workspace.clone(), PATIENT, Box::new(|_| {}));
    Run { ui, backend, cache, faults }
}

/// While an earlier run's thread still holds the writer's lock, the cache opens read-only, or not
/// at all (`InUse`) when its file cannot be read at that moment (the closing writer checkpoints
/// the database and takes its `-wal` and `-shm` files away; Windows lets a reader see that). Both
/// mean "not yet": tried again.
async fn open(dir: &Path, reader: bool) -> Store {
    for _ in 0..100 {
        match Store::open(dir) {
            Ok(opened) if opened.store.read_only() == reader => return opened.store,
            Ok(_) | Err(OpenError::InUse) => {}
            Err(OpenError::Failed(fault)) => panic!("the cache could not be opened: {fault}"),
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the cache never opened as {}", if reader { "a reader" } else { "the writer" });
}

impl Run {
    fn ask(&self, id: u64, command: Command) {
        self.ui.send(Request { id: Generation(id), workspace: None, command }).unwrap();
    }

    async fn ui_next(&mut self) -> Envelope {
        tokio::time::timeout(Duration::from_secs(5), self.ui.rx.recv()).await.expect("an answer").expect("open")
    }

    async fn backend_next(&mut self) -> Request {
        tokio::time::timeout(Duration::from_secs(5), self.backend.rx.recv()).await.expect("a request").expect("open")
    }

    async fn answer(&self, id: Generation, event: Event) {
        self.backend.tx.send(Envelope { generation: id, event }).await.unwrap();
    }

    /// Every job asked of the cache so far done.
    async fn settled(&self) {
        let c = self.cache.clone();
        assert!(tokio::task::spawn_blocking(move || c.flush(Duration::from_secs(5))).await.unwrap());
    }

    fn no_faults(&self) {
        assert!(self.faults.lock().unwrap().is_empty(), "{:?}", self.faults.lock().unwrap());
    }
}

fn world() -> World {
    World::new(13)
}

/// The world's first workspace alone, as the Slack backend boots it, without people's statuses
/// (the cache never keeps them, so a cached boot compares equal).
fn snapshot(world: &World) -> slakio_core::backend::Snapshot {
    let mut s = world.snapshot().clone();
    for u in &mut s.users {
        u.status = None;
    }
    let ws = s.workspaces[0].id.clone();
    s.workspaces.truncate(1);
    s.users.retain(|u| u.workspace == ws);
    s.sections.retain(|x| x.workspace == ws);
    s.conversations.retain(|c| c.workspace == ws);
    s.saved = None;
    s
}

fn target(world: &World, name: &str) -> Target {
    let ws = &world.snapshot().workspaces[0].id;
    Target::Conversation { workspace: ws.clone(), conversation: world.find(ws.as_str(), name).unwrap().id.clone() }
}

fn page(world: &World, t: &Target, before: Option<Ts>) -> Page {
    let (messages, complete) = world.history(t.conversation(), before, 28);
    Page { target: t.clone(), messages, complete, users: Vec::new(), cut: false, cached_before: None }
}

fn history(t: &Target, before: Option<Ts>) -> Command {
    Command::History { target: t.clone(), before, limit: 28 }
}

/// A first run that boots and opens `general`: the cache keeps both.
async fn first_run(dir: &Path, w: &World) {
    let ws = snapshot(w).workspaces[0].id.clone();
    let mut r = run(dir, &ws, Caps::default(), false).await;
    r.ask(1, Command::Boot);
    let req = r.backend_next().await;
    assert_eq!(req.command, Command::Boot);
    r.answer(req.id, Event::Booted(Box::new(snapshot(w)))).await;
    assert!(matches!(r.ui_next().await.event, Event::Booted(_)), "a cold start has nothing cached");
    let t = target(w, "general");
    r.ask(2, history(&t, None));
    let req = r.backend_next().await;
    r.answer(req.id, Event::History(Box::new(page(w, &t, None)))).await;
    assert!(matches!(r.ui_next().await.event, Event::History(_)));
    r.settled().await;
    r.no_faults();
}

#[tokio::test]
async fn a_warm_start_is_answered_from_the_cache_before_the_backend_is_asked() {
    let (dir, w) = (scratch("warm"), world());
    first_run(&dir, &w).await;
    let ws = snapshot(&w).workspaces[0].id.clone();
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(10, Command::Boot);
    // By the time the backend is asked, the cache's answer is already the UI's.
    let req = r.backend_next().await;
    assert_eq!((req.id, &req.command), (Generation(10), &Command::Boot));
    let cached = r.ui.rx.try_recv().expect("the cached boot came before the backend was asked");
    assert_eq!(cached.generation, Generation(10));
    assert_eq!(cached.event, Event::CachedBoot(Box::new(snapshot(&w))));
    // The backend's own answer follows, and replaces the cache's.
    let mut fresh = snapshot(&w);
    fresh.taken = Ts(fresh.taken.0 + 1);
    r.answer(req.id, Event::Booted(Box::new(fresh.clone()))).await;
    assert_eq!(r.ui_next().await.event, Event::Booted(Box::new(fresh.clone())));
    let t = target(&w, "general");
    r.ask(11, history(&t, None));
    let req = r.backend_next().await;
    let cached = r.ui.rx.try_recv().expect("the cached page came before the backend was asked");
    let Event::CachedHistory(p) = cached.event else { panic!("{cached:?}") };
    assert_eq!((cached.generation, p.messages.clone()), (Generation(11), page(&w, &t, None).messages));
    assert!(!p.complete);
    assert_eq!(p.cached_before, Page::ALL_KEPT, "it says it was served from what was kept");
    r.answer(req.id, Event::History(Box::new(page(&w, &t, None)))).await;
    assert!(matches!(r.ui_next().await.event, Event::History(_)));
    r.settled().await;
    r.no_faults();
    drop(r);
    // The backend's newer boot is what the third run gets.
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, Command::Boot);
    assert_eq!(r.ui_next().await.event, Event::CachedBoot(Box::new(fresh)));
}

#[tokio::test]
async fn another_workspaces_cache_and_older_pages_are_never_given_first() {
    let (dir, w) = (scratch("other"), world());
    first_run(&dir, &w).await;
    let mut r = run(&dir, &WorkspaceId::new("TSOMEONEELSE"), Caps::default(), false).await;
    r.ask(1, Command::Boot);
    r.backend_next().await;
    let t = target(&w, "general");
    r.ask(2, history(&t, None));
    r.backend_next().await;
    assert!(r.ui.rx.try_recv().is_err(), "nothing cached of another sign-in");
    drop(r);
    let ws = snapshot(&w).workspaces[0].id.clone();
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    let first = page(&w, &t, None).messages[0].ts;
    r.ask(3, history(&t, Some(first)));
    let req = r.backend_next().await;
    assert!(r.ui.rx.try_recv().is_err(), "an older page is the backend's to give");
    // It is kept all the same.
    r.answer(req.id, Event::History(Box::new(page(&w, &t, Some(first))))).await;
    r.ui_next().await;
    r.settled().await;
    r.ask(4, history(&t, None));
    r.backend_next().await;
    let Event::CachedHistory(p) = r.ui_next().await.event else { panic!("cached") };
    assert_eq!(p.messages, page(&w, &t, None).messages, "still the newest 28");
}

#[tokio::test]
async fn a_failed_answer_goes_through_and_keeps_nothing() {
    let (dir, w) = (scratch("failed"), world());
    first_run(&dir, &w).await;
    let ws = snapshot(&w).workspaces[0].id.clone();
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, Command::Boot);
    let req = r.backend_next().await;
    assert!(matches!(r.ui_next().await.event, Event::CachedBoot(_)));
    r.backend.tx.send(Envelope::failed(req.id, FailKind::Offline, "off")).await.unwrap();
    assert!(matches!(r.ui_next().await.event, Event::Failed { kind: FailKind::Offline, .. }));
    r.settled().await;
    drop(r);
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, Command::Boot);
    assert_eq!(r.ui_next().await.event, Event::CachedBoot(Box::new(snapshot(&w))), "the cache is as it was");
}

#[tokio::test]
async fn a_backend_that_takes_no_more_fails_the_request_and_a_backend_gone_ends_the_layer() {
    let (dir, w) = (scratch("gone"), world());
    let ws = snapshot(&w).workspaces[0].id.clone();
    let Run { mut ui, backend, cache, .. } = run(&dir, &ws, Caps::default(), false).await;
    let BackendEnd { rx, tx } = backend;
    drop(rx);
    ui.send(Request { id: Generation(1), workspace: None, command: Command::Boot }).unwrap();
    let e = tokio::time::timeout(Duration::from_secs(5), ui.rx.recv()).await.unwrap().expect("an answer");
    assert_eq!(e.generation, Generation(1));
    assert!(matches!(e.event, Event::Failed { kind: FailKind::Offline, .. }), "{e:?}");
    drop(tx);
    let end = tokio::time::timeout(Duration::from_secs(5), ui.rx.recv()).await.unwrap();
    assert!(end.is_none(), "the layer ends with its backend: {end:?}");
    drop(cache);
}

#[tokio::test]
async fn a_second_slakio_reads_the_cache_and_writes_nothing() {
    let (dir, w) = (scratch("reader"), world());
    first_run(&dir, &w).await;
    let ws = snapshot(&w).workspaces[0].id.clone();
    let writer = run(&dir, &ws, Caps::default(), false).await;
    let mut r = run(&dir, &ws, Caps::default(), true).await;
    assert!(r.cache.read_only());
    r.ask(1, Command::Boot);
    let req = r.backend_next().await;
    assert!(matches!(r.ui_next().await.event, Event::CachedBoot(_)), "it reads");
    let mut other = snapshot(&w);
    other.taken = Ts(1);
    r.answer(req.id, Event::Booted(Box::new(other))).await;
    r.ui_next().await;
    r.settled().await;
    r.no_faults();
    drop(r);
    drop(writer);
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, Command::Boot);
    assert_eq!(r.ui_next().await.event, Event::CachedBoot(Box::new(snapshot(&w))), "the reader wrote nothing");
}

#[tokio::test]
async fn a_conversation_asked_for_during_the_run_is_never_pruned() {
    let (dir, w) = (scratch("protect"), world());
    first_run(&dir, &w).await;
    let ws = snapshot(&w).workspaces[0].id.clone();
    // A cap so small that everything not protected must go.
    let caps = Caps { max_bytes: 1, ..Caps::default() };
    let mut r = run(&dir, &ws, caps, false).await;
    let shown = target(&w, "general");
    r.ask(1, history(&shown, None));
    let req = r.backend_next().await;
    assert!(matches!(r.ui_next().await.event, Event::CachedHistory(_)));
    r.answer(req.id, Event::History(Box::new(page(&w, &shown, None)))).await;
    r.ui_next().await;
    let others = ["random", "announcements", "frontend"].map(|n| target(&w, n));
    for (i, t) in (0..layer::PRUNE_EVERY).zip(others.iter().cycle()) {
        r.ask(100 + u64::from(i), history(t, None));
        let req = r.backend_next().await;
        r.answer(req.id, Event::History(Box::new(page(&w, t, None)))).await;
        while !matches!(r.ui_next().await.event, Event::History(_)) {}
    }
    r.settled().await;
    // The prune ran after the 32nd page, with the cap at one byte: what was asked for in this
    // run is all still there.
    for (i, t) in std::iter::once(&shown).chain(&others).enumerate() {
        r.ask(500 + i as u64, history(t, None));
        r.backend_next().await;
        assert!(matches!(r.ui_next().await.event, Event::CachedHistory(_)), "{t:?} was pruned");
    }
    drop(r);
    // The next run has asked for nothing yet: its prune takes them.
    let r = run(&dir, &ws, caps, false).await;
    let pruned = r.cache.pruned().await.unwrap();
    assert!(pruned.conversations >= 4, "with nothing protected, the next prune takes them: {pruned:?}");
    drop(r);
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, history(&shown, None));
    r.backend_next().await;
    assert!(r.ui.rx.try_recv().is_err(), "pruned once nothing protected it");
}

#[tokio::test]
async fn pages_of_a_run_are_kept_from_the_size_prune_that_follows_them() {
    let (dir, w) = (scratch("protect-size"), world());
    first_run(&dir, &w).await;
    let ws = snapshot(&w).workspaces[0].id.clone();
    let mut r = run(&dir, &ws, Caps { max_bytes: 1, ..Caps::default() }, false).await;
    let shown = target(&w, "random");
    for i in 0..layer::PRUNE_EVERY {
        r.ask(10 + u64::from(i), history(&shown, None));
        let req = r.backend_next().await;
        r.answer(req.id, Event::History(Box::new(page(&w, &shown, None)))).await;
        while !matches!(r.ui_next().await.event, Event::History(_)) {}
    }
    r.settled().await;
    r.ask(99, history(&shown, None));
    r.backend_next().await;
    let Event::CachedHistory(p) = r.ui_next().await.event else { panic!("still cached") };
    assert_eq!(p.messages, page(&w, &shown, None).messages, "the prune after 32 pages left the shown one alone");
    // `general`, kept by the first run and not asked for in this one, went.
    let general = target(&w, "general");
    r.ask(100, history(&general, None));
    r.backend_next().await;
    assert!(r.ui.rx.try_recv().is_err(), "{:?}", r.ui.rx.try_recv());
}

#[tokio::test]
async fn a_busy_cache_never_holds_a_request_back() {
    let (dir, w) = (scratch("busy"), world());
    first_run(&dir, &w).await;
    let ws = snapshot(&w).workspaces[0].id.clone();
    let store = open(&dir, false).await;
    // The cache's thread is held in a write (its clock does not answer) until the test lets go.
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Mutex::new(held);
    let clock = Box::new(move || {
        let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(20));
        0
    });
    let cache = Cache::start(store, Caps::default(), clock, Box::new(|_| {})).unwrap();
    let (inner, mut backend) = BackendHandle::pair(CAPS, 64);
    let slow: Arc<Mutex<Vec<String>>> = Arc::default();
    let said = Arc::clone(&slow);
    let on_slow = Box::new(move |f: &slakio_core::fault::Fault| said.lock().unwrap().push(f.to_string()));
    let mut ui = layer::serve(inner, cache.clone(), ws.clone(), layer::Waits::default(), on_slow);
    let t = target(&w, "general");
    cache.put_page(page(&w, &t, None), None);
    let started = std::time::Instant::now();
    for (id, command) in [(1, Command::Boot), (2, history(&t, None))] {
        ui.send(Request { id: Generation(id), workspace: None, command: command.clone() }).unwrap();
        let req = tokio::time::timeout(Duration::from_secs(2), backend.rx.recv())
            .await
            .expect("handed on while the cache is busy")
            .unwrap();
        assert_eq!((req.id, req.command), (Generation(id), command));
    }
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    assert!(ui.rx.try_recv().is_err(), "nothing cached was given: the cache did not answer in time");
    let said = slow.lock().unwrap().clone();
    assert_eq!(said.len(), 2, "one line for each read not waited for: {said:?}");
    assert!(said[0].contains("boot snapshot") && said[0].contains("500 ms"), "{said:?}");
    assert!(said[1].contains("newest page") && said[1].contains("100 ms"), "{said:?}");
    // The backend's answers go through as ever.
    backend
        .tx
        .send(Envelope { generation: Generation(1), event: Event::Booted(Box::new(snapshot(&w))) })
        .await
        .unwrap();
    let got = tokio::time::timeout(Duration::from_secs(5), ui.rx.recv()).await.unwrap().unwrap();
    assert!(matches!(got.event, Event::Booted(_)), "{got:?}");
    drop(release);
}

/// A second front, for workspace `workspace`, on the same cache as `r`.
fn second_front(r: &Run, workspace: &WorkspaceId) -> (BackendHandle, BackendEnd) {
    let (inner, backend) = BackendHandle::pair(CAPS, 64);
    let ui = layer::serve(inner, r.cache.clone(), workspace.clone(), PATIENT, Box::new(|_| {}));
    (ui, backend)
}

#[tokio::test]
async fn two_workspaces_share_one_cache_and_each_keeps_its_own_part() {
    let (dir, w) = (scratch("two"), world());
    let (a, b) = (w.snapshot().workspaces[0].id.clone(), w.snapshot().workspaces[1].id.clone());
    let mut r = run(&dir, &a, Caps::default(), false).await;
    // Each workspace claimed through the cache's thread, for its own user.
    let wait = Duration::from_secs(5);
    let c = r.cache.clone();
    let claims =
        tokio::task::spawn_blocking(move || (c.claim(a.as_str(), "UA", wait), c.claim(b.as_str(), "UB", wait)));
    let (a_claim, b_claim) = claims.await.unwrap();
    assert!(matches!((a_claim, b_claim), (Some(Ok(true)), Some(Ok(true)))));
    let (a, b) = (w.snapshot().workspaces[0].id.clone(), w.snapshot().workspaces[1].id.clone());
    let (mut ui_b, mut end_b) = second_front(&r, &b);
    // Both boot; each answer is of its own workspace (B's backend even names A's data: not kept).
    r.ask(1, Command::Boot);
    ui_b.send(Request { id: Generation(2), workspace: Some(b.clone()), command: Command::Boot }).unwrap();
    let req_a = r.backend_next().await;
    let req_b = end_b.rx.recv().await.unwrap();
    r.answer(req_a.id, Event::Booted(Box::new(w.snapshot().only(&a)))).await;
    let whole = w.snapshot().clone();
    end_b.tx.send(Envelope { generation: req_b.id, event: Event::Booted(Box::new(whole)) }).await.unwrap();
    r.ui_next().await;
    ui_b.rx.recv().await.unwrap();
    // A boots again, smaller: B's part is not touched.
    r.ask(3, Command::Boot);
    let again = r.backend_next().await;
    let mut smaller = w.snapshot().only(&a);
    smaller.conversations.truncate(1);
    r.answer(again.id, Event::Booted(Box::new(smaller.clone()))).await;
    while !matches!(r.ui_next().await.event, Event::Booted(_)) {}
    r.settled().await;
    r.no_faults();
    drop((r, ui_b, end_b));
    let store = open(&dir, false).await;
    // As kept: without people's statuses.
    smaller.users.iter_mut().for_each(|u| u.status = None);
    let mut own_b = w.snapshot().only(&b);
    own_b.users.iter_mut().for_each(|u| u.status = None);
    assert_eq!(store.snapshot(std::slice::from_ref(&a)).unwrap(), Some(smaller));
    assert_eq!(store.snapshot(std::slice::from_ref(&b)).unwrap(), Some(own_b), "B's own part");
}

#[tokio::test]
async fn a_conversation_one_workspace_shows_is_kept_from_another_workspaces_prune() {
    let (dir, w) = (scratch("two-protect"), world());
    first_run(&dir, &w).await;
    let a = w.snapshot().workspaces[0].id.clone();
    let b = w.snapshot().workspaces[1].id.clone();
    let mut r = run(&dir, &a, Caps { max_bytes: 1, ..Caps::default() }, false).await;
    let shown = target(&w, "general");
    r.ask(1, history(&shown, None));
    r.backend_next().await;
    assert!(matches!(r.ui_next().await.event, Event::CachedHistory(_)));
    // B's front boots and prunes (after its first boot) with a one-byte cap.
    let (mut ui_b, mut end_b) = second_front(&r, &b);
    ui_b.send(Request { id: Generation(2), workspace: Some(b.clone()), command: Command::Boot }).unwrap();
    let req = end_b.rx.recv().await.unwrap();
    end_b
        .tx
        .send(Envelope { generation: req.id, event: Event::Booted(Box::new(w.snapshot().only(&b))) })
        .await
        .unwrap();
    while !matches!(ui_b.rx.recv().await.unwrap().event, Event::Booted(_)) {}
    r.settled().await;
    r.ask(3, history(&shown, None));
    r.backend_next().await;
    assert!(matches!(r.ui_next().await.event, Event::CachedHistory(_)), "A's open conversation outlived B's prune");
}

#[tokio::test]
async fn a_thread_s_newest_page_is_kept_and_given_first_on_a_later_open() {
    let (dir, w) = (scratch("thread"), world());
    first_run(&dir, &w).await;
    let ws = snapshot(&w).workspaces[0].id.clone();
    let conv = target(&w, "general");
    let parent = page(&w, &conv, None).messages[0].clone();
    let thread = Target::Thread { workspace: ws.clone(), conversation: conv.conversation().clone(), thread: parent.ts };
    let replies = Page {
        target: thread.clone(),
        messages: vec![parent.clone()],
        complete: true,
        users: Vec::new(),
        cut: false,
        cached_before: None,
    };
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, history(&thread, None));
    let req = r.backend_next().await;
    assert!(r.ui.rx.try_recv().is_err(), "nothing kept of it yet");
    r.answer(req.id, Event::History(Box::new(replies.clone()))).await;
    r.ui_next().await;
    r.settled().await;
    r.no_faults();
    drop(r);
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(2, history(&thread, None));
    r.backend_next().await;
    let Event::CachedHistory(p) = r.ui_next().await.event else { panic!("cached") };
    assert_eq!((p.target, p.messages), (thread, replies.messages), "the thread, not its conversation");
}

#[tokio::test]
async fn a_thread_read_only_in_part_is_not_kept() {
    let (dir, w) = (scratch("thread-cut"), world());
    first_run(&dir, &w).await;
    let ws = snapshot(&w).workspaces[0].id.clone();
    let conv = target(&w, "general");
    let parent = page(&w, &conv, None).messages[0].clone();
    let thread = Target::Thread { workspace: ws.clone(), conversation: conv.conversation().clone(), thread: parent.ts };
    let cut = Page {
        target: thread.clone(),
        messages: vec![parent],
        complete: true,
        users: Vec::new(),
        cut: true,
        cached_before: None,
    };
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, history(&thread, None));
    let req = r.backend_next().await;
    r.answer(req.id, Event::History(Box::new(cut))).await;
    assert!(matches!(r.ui_next().await.event, Event::History(_)), "passed on as it is");
    r.settled().await;
    r.no_faults();
    drop(r);
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(2, history(&thread, None));
    r.backend_next().await;
    assert!(r.ui.rx.try_recv().is_err(), "no word on what is newer: nothing of it kept");
}

#[tokio::test]
async fn a_run_waits_while_a_closing_writer_holds_the_lock_and_its_file_cannot_be_read() {
    let dir = scratch("closing");
    // A writer that is going away: it holds the lock, and there is no database to read meanwhile.
    std::fs::create_dir_all(dir.join("slakio-store")).unwrap();
    let lock = std::fs::File::create(dir.join("slakio-store").join("cache.lock")).unwrap();
    lock.try_lock().unwrap();
    assert!(matches!(Store::open(&dir), Err(OpenError::InUse)));
    let gone = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        drop(lock);
    });
    let store = open(&dir, false).await;
    assert!(!store.read_only(), "the writer, once the lock was let go");
    gone.await.unwrap();
}

#[tokio::test]
async fn a_sign_in_replaced_by_another_user_writes_nothing_into_that_users_part() {
    let (dir, w) = (scratch("replaced"), world());
    let ws = snapshot(&w).workspaces[0].id.clone();
    let r = run(&dir, &ws, Caps::default(), false).await;
    let claim = |user: &'static str| {
        let (c, team) = (r.cache.clone(), ws.as_str().to_string());
        tokio::task::spawn_blocking(move || c.claim(&team, user, Duration::from_secs(5)))
    };
    assert!(matches!(claim("UA").await.unwrap(), Some(Ok(true))));
    // The first user's front, with a page on its way when someone else signs in to the workspace.
    let (inner, mut old) = BackendHandle::pair(CAPS, 64);
    let mut ui = layer::serve(
        inner,
        r.cache.writing_as(ws.as_str(), "UA"),
        ws.clone(),
        layer::Waits::default(),
        Box::new(|_| {}),
    );
    let t = target(&w, "general");
    ui.send(Request { id: Generation(1), workspace: None, command: history(&t, None) }).unwrap();
    let asked = tokio::time::timeout(Duration::from_secs(5), old.rx.recv()).await.unwrap().unwrap();
    while !matches!(ui.rx.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Empty)) {}
    assert!(matches!(claim("UB").await.unwrap(), Some(Ok(true))), "emptied for the other user");
    // The first user's late answers still reach its UI, but none is kept in the part now UB's.
    old.tx.send(Envelope { generation: asked.id, event: Event::History(Box::new(page(&w, &t, None))) }).await.unwrap();
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(5), ui.rx.recv()).await.unwrap().unwrap().event,
        Event::History(_)
    ));
    r.cache.writing_as(ws.as_str(), "UA").put_snapshot(snapshot(&w));
    r.cache.writing_as(ws.as_str(), "UA").put_named(vec![someone(&ws, "U0ONE", "One")]);
    r.settled().await;
    assert!(r.cache.newest(t.clone(), 28).await.is_none(), "nothing of UA's in UB's part");
    assert!(r.cache.people(ws.clone()).await.is_empty(), "nor whom UA met");
    assert_eq!(r.cache.snapshot(vec![ws.clone()]).await, None);
    // UB's own writes are kept.
    r.cache.writing_as(ws.as_str(), "UB").put_page(page(&w, &t, None), None);
    r.cache.writing_as(ws.as_str(), "UB").put_named(vec![someone(&ws, "U0TWO", "Two")]);
    r.settled().await;
    assert!(r.cache.newest(t, 28).await.is_some(), "UB's page is kept");
    assert_eq!(r.cache.people(ws.clone()).await.len(), 1);
    assert!(r.cache.writing_as(ws.as_str(), "UA").people(ws.clone()).await.is_empty(), "nor are UB's told to UA");
    r.no_faults();
}

#[tokio::test]
async fn a_page_read_around_a_message_is_never_given_first_nor_kept_as_the_newest() {
    let (dir, w) = (scratch("around"), world());
    first_run(&dir, &w).await;
    let ws = snapshot(&w).workspaces[0].id.clone();
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    let t = target(&w, "general");
    let newest = page(&w, &t, None).messages;
    let at = newest[0].ts;
    r.ask(1, Command::Around { target: t.clone(), at, limit: 28 });
    let req = r.backend_next().await;
    assert!(matches!(req.command, Command::Around { .. }));
    assert!(r.ui.rx.try_recv().is_err(), "a read around a message is the backend's to give");
    // Its answer (older messages, cut) goes through, and is not kept.
    let mut cut = page(&w, &t, Some(at));
    cut.cut = true;
    r.answer(req.id, Event::History(Box::new(cut.clone()))).await;
    assert_eq!(r.ui_next().await.event, Event::History(Box::new(cut)));
    r.settled().await;
    r.ask(2, history(&t, None));
    r.backend_next().await;
    let Event::CachedHistory(p) = r.ui_next().await.event else { panic!("cached") };
    assert_eq!(p.messages, newest, "still the newest page the first run kept");
    r.no_faults();
}

#[tokio::test]
async fn sections_a_boot_does_not_know_stay_and_slack_s_that_follow_are_kept() {
    use slakio_core::model::{SectionId, SectionKind};
    let (dir, w) = (scratch("sections"), world());
    first_run(&dir, &w).await;
    let kept = snapshot(&w);
    let ws = kept.workspaces[0].id.clone();
    // A boot that could not read Slack's sections: its default ones only.
    let mut unknown = kept.clone();
    unknown.sections.retain(|x| matches!(x.kind, SectionKind::Channels | SectionKind::DirectMessages));
    let channels = unknown.sections.iter().find(|x| x.kind == SectionKind::Channels).unwrap().id.clone();
    let dms = unknown.sections.iter().find(|x| x.kind == SectionKind::DirectMessages).unwrap().id.clone();
    for c in &mut unknown.conversations {
        c.section = if c.is_dm() { dms.clone() } else { channels.clone() };
    }
    unknown.sections_unknown = true;
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, Command::Boot);
    let req = r.backend_next().await;
    assert!(matches!(r.ui_next().await.event, Event::CachedBoot(_)));
    r.answer(req.id, Event::Booted(Box::new(unknown.clone()))).await;
    assert!(matches!(r.ui_next().await.event, Event::Booted(_)));
    r.settled().await;
    let back = r.cache.snapshot(vec![ws.clone()]).await.unwrap();
    assert_eq!(back.sections, kept.sections, "the sections kept before stay");
    assert!(back.conversations.iter().zip(&kept.conversations).all(|(a, b)| a.section == b.section));
    // Slack's sections follow: kept in the boot's snapshot.
    let sections = unknown.sections.clone();
    let places: Vec<(slakio_core::model::ConversationId, SectionId)> =
        unknown.conversations.iter().map(|c| (c.id.clone(), c.section.clone())).collect();
    let live = Live::Sections { workspace: ws.clone(), sections: sections.clone(), places };
    r.answer(Generation::PUSHED, Event::Live(Box::new(live.clone()))).await;
    assert_eq!(r.ui_next().await.event, Event::Live(Box::new(live)), "it goes on to the UI");
    r.settled().await;
    r.no_faults();
    let back = r.cache.snapshot(vec![ws.clone()]).await.unwrap();
    assert_eq!(back.sections, sections);
    assert!(back.conversations.iter().zip(&unknown.conversations).all(|(a, b)| a.section == b.section));
    // Another workspace's sections are not kept in this one's.
    let other = Live::Sections { workspace: WorkspaceId::new("TOTHER"), sections: Vec::new(), places: Vec::new() };
    r.answer(Generation::PUSHED, Event::Live(Box::new(other))).await;
    r.ui_next().await;
    r.settled().await;
    assert_eq!(r.cache.snapshot(vec![ws]).await.unwrap().sections, sections);
}

/// A live profile change is kept as it says the person is now: its photo, only a guess, replaces
/// an older given one kept, and the next run still shows it (a sections update re-keeping the
/// boot's answer meanwhile carries it too).
#[tokio::test]
async fn a_live_photo_change_outlasts_a_restart_over_an_older_given_photo() {
    use slakio_core::model::User;
    let (dir, w) = (scratch("live-photo"), world());
    let mut s = snapshot(&w);
    let i = s.users.iter().position(|u| u.avatar.is_some()).expect("the world has photos");
    s.users[i].avatar_guessed = false;
    let ws = s.workspaces[0].id.clone();
    let given = s.users[i].avatar.clone().unwrap();
    // A new photo, its 72-pixel copy only guessed from the upload.
    let guess = given.replace("_72.png", "-new_72.png");
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, Command::Boot);
    let req = r.backend_next().await;
    r.answer(req.id, Event::Booted(Box::new(s.clone()))).await;
    assert!(matches!(r.ui_next().await.event, Event::Booted(_)));
    let changed = User { avatar: Some(guess.clone()), avatar_guessed: true, ..s.users[i].clone() };
    let live = Live::People { workspace: ws.clone(), users: vec![changed] };
    r.answer(Generation::PUSHED, Event::Live(Box::new(live))).await;
    r.ui_next().await;
    let sections = Live::Sections {
        workspace: ws.clone(),
        sections: s.sections.clone(),
        places: s.conversations.iter().map(|c| (c.id.clone(), c.section.clone())).collect(),
    };
    r.answer(Generation::PUSHED, Event::Live(Box::new(sections))).await;
    r.ui_next().await;
    r.settled().await;
    r.no_faults();
    drop(r);
    // The next run: the cache's boot.
    let r = run(&dir, &ws, Caps::default(), false).await;
    let back = r.cache.snapshot(vec![ws.clone()]).await.unwrap();
    let u = back.users.iter().find(|u| u.id == s.users[i].id).unwrap();
    assert_eq!((u.avatar.clone(), u.avatar_guessed), (Some(guess), true), "the change's photo, not the older one");
    r.no_faults();
}

/// A live profile change tells the names and the photo only: the presence, a bot and another
/// organization kept from the boot stay through a restart, and a person the cache does not keep
/// is not added.
#[tokio::test]
async fn a_live_profile_change_keeps_what_it_does_not_tell_and_adds_no_one() {
    use slakio_core::model::{Org, Presence, User, UserId};
    use slakio_core::sanitize::Remote;
    let (dir, w) = (scratch("live-keeps"), world());
    let mut s = snapshot(&w);
    let ws = s.workspaces[0].id.clone();
    assert!(s.users.len() >= 3, "the world has people enough");
    s.users[0].presence = Presence::Away;
    s.users[1].presence = Presence::Dnd;
    s.users[2].org = Org::External(Remote::new("TPEER"));
    s.users[2].bot = true;
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, Command::Boot);
    let req = r.backend_next().await;
    r.answer(req.id, Event::Booted(Box::new(s.clone()))).await;
    assert!(matches!(r.ui_next().await.event, Event::Booted(_)));
    // As the live updates make them: presence unknown, of the own organization, not a bot.
    let changed = |u: &User| User {
        display_name: Remote::new(format!("{} (new)", u.display_name.unsanitized())),
        org: Org::Own,
        bot: false,
        presence: Presence::Unknown,
        ..u.clone()
    };
    let stranger = User { id: UserId::new("UNOBODY"), ..changed(&s.users[0]) };
    let users = vec![changed(&s.users[0]), changed(&s.users[1]), changed(&s.users[2]), stranger];
    r.answer(Generation::PUSHED, Event::Live(Box::new(Live::People { workspace: ws.clone(), users }))).await;
    r.ui_next().await;
    r.settled().await;
    r.no_faults();
    drop(r);
    let r = run(&dir, &ws, Caps::default(), false).await;
    let back = r.cache.snapshot(vec![ws.clone()]).await.unwrap();
    let kept = |i: usize| back.users.iter().find(|u| u.id == s.users[i].id).unwrap().clone();
    assert_eq!(kept(0).presence, Presence::Away);
    assert_eq!(kept(1).presence, Presence::Dnd);
    assert_eq!((kept(2).org, kept(2).bot), (Org::External(Remote::new("TPEER")), true));
    for i in 0..3 {
        assert_eq!(kept(i).display_name, changed(&s.users[i]).display_name, "the change's name is kept");
    }
    assert_eq!(back.users.len(), s.users.len());
    r.no_faults();
    drop(r);
    let db = rusqlite::Connection::open(dir.join(slakio_store::db::DIR).join(slakio_store::db::FILE)).unwrap();
    let n: i64 = db.query_row("SELECT count(*) FROM users WHERE id = 'UNOBODY'", [], |row| row.get(0)).unwrap();
    assert_eq!(n, 0, "a person not kept is not added");
}

/// A live rename outlasts a sections update that keeps the boot's answer again, and a restart.
#[tokio::test]
async fn a_live_rename_outlasts_a_sections_update_and_a_restart() {
    use slakio_core::model::User;
    use slakio_core::sanitize::Remote;
    let (dir, w) = (scratch("live-rename"), world());
    let s = snapshot(&w);
    let ws = s.workspaces[0].id.clone();
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, Command::Boot);
    let req = r.backend_next().await;
    r.answer(req.id, Event::Booted(Box::new(s.clone()))).await;
    assert!(matches!(r.ui_next().await.event, Event::Booted(_)));
    let renamed =
        User { name: Remote::new("renamed.handle"), display_name: Remote::new("Renamed Person"), ..s.users[0].clone() };
    let live = Live::People { workspace: ws.clone(), users: vec![renamed.clone()] };
    r.answer(Generation::PUSHED, Event::Live(Box::new(live))).await;
    r.ui_next().await;
    let sections = Live::Sections {
        workspace: ws.clone(),
        sections: s.sections.clone(),
        places: s.conversations.iter().map(|c| (c.id.clone(), c.section.clone())).collect(),
    };
    r.answer(Generation::PUSHED, Event::Live(Box::new(sections))).await;
    r.ui_next().await;
    r.settled().await;
    r.no_faults();
    drop(r);
    let r = run(&dir, &ws, Caps::default(), false).await;
    let back = r.cache.snapshot(vec![ws.clone()]).await.unwrap();
    let u = back.users.iter().find(|u| u.id == renamed.id).unwrap();
    assert_eq!((&u.name, &u.display_name), (&renamed.name, &renamed.display_name), "the live rename, not the boot's");
    r.no_faults();
}

/// A reaction added and removed live (someone else's, the user's own, one on a reply) changes the
/// kept rows of its message, in the conversation and in its thread, as the screen's copy changes;
/// one of another workspace, or on a message not kept, changes nothing.
#[tokio::test]
async fn a_live_reaction_is_kept_in_the_cached_row() {
    use slakio_core::emoji_name::EmojiName;
    use slakio_core::model::UserId;
    let (dir, w) = (scratch("reaction"), world());
    first_run(&dir, &w).await;
    let s = snapshot(&w);
    let (ws, me) = (s.workspaces[0].id.clone(), s.workspaces[0].me.clone());
    let conv = target(&w, "general");
    let newest = page(&w, &conv, None).messages.last().unwrap().clone();
    assert!(newest.reactions.iter().all(|x| x.name.unsanitized() != "+1"), "no such reaction before");
    // The thread of the newest message, kept with it.
    let thread = Target::Thread { workspace: ws.clone(), conversation: conv.conversation().clone(), thread: newest.ts };
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, history(&thread, None));
    let req = r.backend_next().await;
    let replies = Page { messages: vec![newest.clone()], complete: true, ..page(&w, &thread, None) };
    r.answer(req.id, Event::History(Box::new(replies))).await;
    r.ui_next().await;
    r.ask(2, Command::Boot);
    let req = r.backend_next().await;
    r.answer(req.id, Event::Booted(Box::new(s.clone()))).await;
    while !matches!(r.ui_next().await.event, Event::Booted(_)) {}
    let name = EmojiName::parse("thumbsup").unwrap();
    let other = UserId::new("UOTHER0001");
    let live = |user: &UserId, added: bool, workspace: &WorkspaceId, ts: Ts| Live::Reaction {
        workspace: workspace.clone(),
        conversation: conv.conversation().clone(),
        ts,
        name: name.clone(),
        user: user.clone(),
        added,
    };
    let foreign = WorkspaceId::new("TFOREIGN01");
    for l in [
        live(&other, true, &ws, newest.ts),
        live(&me, true, &ws, newest.ts),
        live(&me, true, &ws, newest.ts),
        live(&other, true, &foreign, newest.ts),
        live(&other, true, &ws, Ts(newest.ts.0 + 7)),
    ] {
        r.answer(Generation::PUSHED, Event::Live(Box::new(l.clone()))).await;
        assert_eq!(r.ui_next().await.event, Event::Live(Box::new(l)), "handed on as it came");
    }
    r.settled().await;
    r.no_faults();
    drop(r);
    let kept = |p: &Page| {
        let m = p.messages.iter().find(|m| m.ts == newest.ts).unwrap();
        m.reactions.iter().find(|x| x.name.unsanitized() == "+1").map(|x| (x.count, x.mine, x.users.clone()))
    };
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    for (id, t) in [(3, &conv), (4, &thread)] {
        r.ask(id, history(t, None));
        r.backend_next().await;
        let Event::CachedHistory(p) = r.ui_next().await.event else { panic!("cached") };
        let (count, mine, users) = kept(&p).expect("the reaction kept");
        assert_eq!((count, mine), (2, true), "{t:?}: the other and the user, once");
        assert!(users.contains(&other) && users.contains(&me), "{users:?}");
    }
    drop(r);
    // Removed again: gone from the kept row.
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(5, Command::Boot);
    let req = r.backend_next().await;
    r.answer(req.id, Event::Booted(Box::new(s.clone()))).await;
    while !matches!(r.ui_next().await.event, Event::Booted(_)) {}
    for l in [live(&other, false, &ws, newest.ts), live(&me, false, &ws, newest.ts)] {
        r.answer(Generation::PUSHED, Event::Live(Box::new(l))).await;
        r.ui_next().await;
    }
    r.settled().await;
    r.ask(6, history(&conv, None));
    r.backend_next().await;
    let Event::CachedHistory(p) = r.ui_next().await.event else { panic!("cached") };
    assert_eq!(kept(&p), None, "the last one removed: the reaction is gone");
    r.no_faults();
}

/// A live reaction that came while a page of its conversation was on its way stays in the kept
/// rows when that page lands without it (Slack read the page before the reaction), and the user's
/// own counts once though the page has it already; a page asked after the reaction is the truth.
#[tokio::test]
async fn a_live_reaction_survives_a_page_issued_before_it() {
    use slakio_core::emoji_name::EmojiName;
    use slakio_core::model::UserId;
    let (dir, w) = (scratch("reaction-race"), world());
    first_run(&dir, &w).await;
    let s = snapshot(&w);
    let (ws, me) = (s.workspaces[0].id.clone(), s.workspaces[0].me.clone());
    let conv = target(&w, "general");
    let newest = page(&w, &conv, None).messages.last().unwrap().clone();
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, Command::Boot);
    let req = r.backend_next().await;
    r.answer(req.id, Event::Booted(Box::new(s.clone()))).await;
    while !matches!(r.ui_next().await.event, Event::Booted(_)) {}
    let name = EmojiName::parse("eyes").unwrap();
    let live = |user: &UserId, added: bool| Live::Reaction {
        workspace: ws.clone(),
        conversation: conv.conversation().clone(),
        ts: newest.ts,
        name: name.clone(),
        user: user.clone(),
        added,
    };
    let other = UserId::new("UOTHER0001");
    // The page is asked for, then the reactions come, then the page lands without the other's.
    r.ask(2, history(&conv, None));
    let req = r.backend_next().await;
    assert!(matches!(r.ui_next().await.event, Event::CachedHistory(_)));
    for l in [live(&other, true), live(&me, true)] {
        r.answer(Generation::PUSHED, Event::Live(Box::new(l))).await;
        r.ui_next().await;
    }
    let mut answer = page(&w, &conv, None);
    let mine = slakio_core::model::Reaction {
        name: slakio_core::sanitize::Remote::new("eyes"),
        count: 1,
        mine: true,
        users: vec![me.clone()],
    };
    answer.messages.last_mut().unwrap().reactions.push(mine);
    r.answer(req.id, Event::History(Box::new(answer.clone()))).await;
    assert_eq!(r.ui_next().await.event, Event::History(Box::new(answer.clone())), "handed on as it came");
    r.settled().await;
    let eyes = |p: &Page| {
        let m = p.messages.iter().find(|m| m.ts == newest.ts).unwrap();
        m.reactions.iter().find(|x| x.name.unsanitized() == "eyes").map(|x| (x.count, x.mine, x.users.clone()))
    };
    let kept = r.cache.newest(conv.clone(), 28).await.unwrap();
    let (count, mine, users) = eyes(&kept).expect("the live reaction kept over the page");
    assert_eq!((count, mine), (2, true), "the other and the user, once");
    assert!(users.contains(&other) && users.contains(&me), "{users:?}");
    // A page asked after them is the truth: the other's was taken back meanwhile.
    r.ask(3, history(&conv, None));
    let req = r.backend_next().await;
    r.ui_next().await;
    r.answer(req.id, Event::History(Box::new(answer.clone()))).await;
    r.ui_next().await;
    r.settled().await;
    let kept = r.cache.newest(conv.clone(), 28).await.unwrap();
    assert_eq!(eyes(&kept), Some((1, true, vec![me.clone()])), "the page asked after the reaction");
    r.no_faults();
}

/// With two pages of one conversation on their way, a live reaction that came between the two
/// asks is applied again only to the page asked before it, by the order they were asked: the
/// page asked after it lands first and is the truth, though the reaction came before it landed.
#[tokio::test]
async fn a_live_reaction_is_applied_again_only_to_the_page_asked_before_it() {
    use slakio_core::emoji_name::EmojiName;
    use slakio_core::model::UserId;
    let (dir, w) = (scratch("reaction-two-pages"), world());
    first_run(&dir, &w).await;
    let s = snapshot(&w);
    let ws = s.workspaces[0].id.clone();
    let conv = target(&w, "general");
    let newest = page(&w, &conv, None).messages.last().unwrap().clone();
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, Command::Boot);
    let req = r.backend_next().await;
    r.answer(req.id, Event::Booted(Box::new(s.clone()))).await;
    while !matches!(r.ui_next().await.event, Event::Booted(_)) {}
    let other = UserId::new("UOTHER0001");
    let live = Live::Reaction {
        workspace: ws.clone(),
        conversation: conv.conversation().clone(),
        ts: newest.ts,
        name: EmojiName::parse("eyes").unwrap(),
        user: other.clone(),
        added: true,
    };
    // The first page is asked, then the reaction comes, then the second page is asked.
    r.ask(2, history(&conv, None));
    let first = r.backend_next().await;
    r.ui_next().await;
    r.answer(Generation::PUSHED, Event::Live(Box::new(live))).await;
    r.ui_next().await;
    r.ask(3, history(&conv, None));
    let second = r.backend_next().await;
    r.ui_next().await;
    // The second lands first, without the reaction (taken back before Slack read it).
    let answer = page(&w, &conv, None);
    r.answer(second.id, Event::History(Box::new(answer.clone()))).await;
    r.ui_next().await;
    r.settled().await;
    let eyes = |p: &Page| {
        let m = p.messages.iter().find(|m| m.ts == newest.ts).unwrap();
        m.reactions.iter().find(|x| x.name.unsanitized() == "eyes").map(|x| (x.count, x.users.clone()))
    };
    let kept = r.cache.newest(conv.clone(), 28).await.unwrap();
    assert_eq!(eyes(&kept), None, "the page asked after the reaction is the truth");
    // The first lands last: it was asked before the reaction, so it gets it again.
    r.answer(first.id, Event::History(Box::new(answer))).await;
    r.ui_next().await;
    r.settled().await;
    let kept = r.cache.newest(conv.clone(), 28).await.unwrap();
    assert_eq!(eyes(&kept), Some((1, vec![other])), "the page asked before the reaction");
    r.no_faults();
}

/// The first prune of a run waits for the first page the backend answers: the newest page read
/// for the first conversation opened after the boot is answered at once, even while a prune
/// would hold the cache's thread (here its clock does not answer until the test lets go).
#[tokio::test]
async fn a_newest_page_read_is_not_held_behind_the_first_prune() {
    let (dir, w) = (scratch("first-prune"), world());
    first_run(&dir, &w).await;
    let ws = snapshot(&w).workspaces[0].id.clone();
    let store = open(&dir, false).await;
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Mutex::new(held);
    let clock = Box::new(move || {
        let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(20));
        0
    });
    let cache = Cache::start(store, Caps::default(), clock, Box::new(|_| {})).unwrap();
    let (inner, mut backend) = BackendHandle::pair(CAPS, 64);
    let waits = layer::Waits { boot: Duration::MAX, page: Duration::from_secs(5) };
    let mut ui = layer::serve(inner, cache.clone(), ws.clone(), waits, Box::new(|_| {}));
    ui.send(Request { id: Generation(1), workspace: None, command: Command::Boot }).unwrap();
    let req = tokio::time::timeout(Duration::from_secs(5), backend.rx.recv()).await.unwrap().unwrap();
    backend.tx.send(Envelope { generation: req.id, event: Event::Booted(Box::new(snapshot(&w))) }).await.unwrap();
    async fn next(ui: &mut BackendHandle) -> Event {
        tokio::time::timeout(Duration::from_secs(10), ui.rx.recv()).await.expect("an answer").unwrap().event
    }
    while !matches!(next(&mut ui).await, Event::Booted(_)) {}
    let t = target(&w, "general");
    ui.send(Request { id: Generation(2), workspace: None, command: history(&t, None) }).unwrap();
    let started = std::time::Instant::now();
    let first = next(&mut ui).await;
    assert!(matches!(first, Event::CachedHistory(_)), "the cached page, not behind a prune: {first:?}");
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    let _ = release.send(());
    drop(release);
}

/// A person of `ws` whom a page or a lookup names, not the boot.
fn someone(ws: &WorkspaceId, id: &str, name: &str) -> slakio_core::model::User {
    let mut u = world().snapshot().users[0].clone();
    (u.id, u.workspace) = (slakio_core::model::UserId::new(id), ws.clone());
    (u.name, u.display_name) = (Remote::new(name.to_lowercase()), Remote::new(name));
    (u.avatar, u.status) = (None, None);
    u
}

/// Boot `r` as request `id`, up to the backend's own answer.
async fn booted(r: &mut Run, id: u64, w: &World) {
    r.ask(id, Command::Boot);
    r.backend_next().await;
    r.answer(Generation(id), Event::Booted(Box::new(snapshot(w)))).await;
    while !matches!(r.ui_next().await.event, Event::Booted(_)) {}
}

/// The backend answers `r`'s request `id` for the newest messages of #backend, with `users`.
async fn read(r: &mut Run, id: u64, w: &World, users: Vec<slakio_core::model::User>) {
    let t = target(w, "backend");
    r.ask(id, history(&t, None));
    r.backend_next().await;
    r.answer(Generation(id), Event::History(Box::new(Page { users, ..page(w, &t, None) }))).await;
    while !matches!(r.ui_next().await.event, Event::History(_)) {}
}

/// The names the cache hands on next, as pushed for `ws`.
async fn handed_on(r: &mut Run, ws: &WorkspaceId) -> Vec<String> {
    let e = r.ui_next().await;
    assert_eq!(e.generation, Generation::PUSHED);
    let Event::Live(live) = e.event else { panic!("the people kept") };
    let Live::Kept { workspace, users } = *live else { panic!("the people kept") };
    assert_eq!(workspace, *ws);
    users.iter().map(|u| u.display_name.unsanitized().to_string()).collect()
}

/// Whom Slack named in one run, by a page, for a reaction, as a live message's author or asked by
/// id, are handed on after the first messages of the next one, and only then: nothing of the
/// cache's waits behind them.
#[tokio::test]
async fn people_named_in_one_run_follow_the_first_messages_of_the_next() {
    let (dir, w) = (scratch("kept-people"), world());
    let ws = w.snapshot().workspaces[0].id.clone();
    let other = WorkspaceId::new("T0OTHER");
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    booted(&mut r, 1, &w).await;
    read(&mut r, 2, &w, vec![someone(&ws, "U0PAGE", "Page")]).await;
    assert_eq!(handed_on(&mut r, &ws).await, ["Page"], "of the messages just answered");
    let t = target(&w, "backend");
    let named = Live::Named { workspace: ws.clone(), users: vec![someone(&ws, "U0REACT", "React")] };
    let message = Live::Message {
        workspace: ws.clone(),
        conversation: t.conversation().clone(),
        thread: None,
        broadcast: false,
        changed: false,
        mention: false,
        message: page(&w, &t, None).messages[0].clone(),
        users: vec![someone(&ws, "U0LIVE", "Live")],
    };
    for live in [named, message] {
        r.answer(Generation::PUSHED, Event::Live(Box::new(live))).await;
        r.ui_next().await;
    }
    let users = vec![someone(&ws, "U0ASKED", "Asked"), someone(&other, "U0ELSE", "Else")];
    r.answer(Generation(3), Event::Names { users }).await;
    r.ui_next().await;
    r.settled().await;
    assert!(r.cache.people(other).await.is_empty(), "a backend names its own workspace's people only");
    r.no_faults();
    drop(r);

    let mut r = run(&dir, &ws, Caps::default(), false).await;
    booted(&mut r, 1, &w).await;
    let nothing = tokio::time::timeout(Duration::from_millis(200), r.ui.rx.recv()).await;
    assert!(nothing.is_err(), "not before the first messages: {nothing:?}");
    read(&mut r, 2, &w, Vec::new()).await;
    let mut names = handed_on(&mut r, &ws).await;
    names.sort();
    assert_eq!(names, ["Asked", "Live", "Page", "React"], "none of another workspace's");
    // Neither another boot answer nor more messages bring them again.
    booted(&mut r, 3, &w).await;
    read(&mut r, 4, &w, Vec::new()).await;
    let nothing = tokio::time::timeout(Duration::from_millis(200), r.ui.rx.recv()).await;
    assert!(nothing.is_err(), "once a run: {nothing:?}");
    r.no_faults();
}

/// The tab the last run left open is often answered before the boot: the people follow then, once,
/// told by whom that boot lists, not the one before it.
#[tokio::test]
async fn people_kept_follow_a_boot_that_comes_after_the_first_messages() {
    let (dir, w) = (scratch("kept-people-late-boot"), world());
    let ws = w.snapshot().workspaces[0].id.clone();
    // The first run's boot lists someone the next one does not (a DM gone), and names another.
    let mut s = snapshot(&w);
    s.users.push(someone(&ws, "U0LISTED", "Listed"));
    s.taken = Ts(system_clock()() * 1_000_000);
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, Command::Boot);
    r.backend_next().await;
    r.answer(Generation(1), Event::Booted(Box::new(s))).await;
    r.ui_next().await;
    r.answer(Generation(2), Event::Names { users: vec![someone(&ws, "U0ASKED", "Asked")] }).await;
    r.ui_next().await;
    r.settled().await;
    drop(r);

    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, Command::Boot);
    r.backend_next().await;
    assert!(matches!(r.ui_next().await.event, Event::CachedBoot(_)));
    read(&mut r, 2, &w, Vec::new()).await;
    let nothing = tokio::time::timeout(Duration::from_millis(200), r.ui.rx.recv()).await;
    assert!(nothing.is_err(), "not before the boot: {nothing:?}");
    r.answer(Generation(1), Event::Booted(Box::new(snapshot(&w)))).await;
    assert!(matches!(r.ui_next().await.event, Event::Booted(_)));
    let mut names = handed_on(&mut r, &ws).await;
    names.sort();
    assert_eq!(names, ["Asked", "Listed"]);
    read(&mut r, 3, &w, Vec::new()).await;
    let nothing = tokio::time::timeout(Duration::from_millis(200), r.ui.rx.recv()).await;
    assert!(nothing.is_err(), "once a run: {nothing:?}");
    r.no_faults();
}

/// The sections that follow a boot answer are kept with its people as they are by then: an account
/// deactivated since stays so.
#[tokio::test]
async fn a_change_told_after_the_boot_outlives_the_sections_that_follow() {
    let (dir, w) = (scratch("changed-then-sections"), world());
    let mut s = snapshot(&w);
    let ws = s.workspaces[0].id.clone();
    let real = |name: &str| Some(Remote::new(name));
    let u = s.users.iter_mut().find(|u| u.workspace == ws).unwrap();
    (u.real_name, u.deactivated) = (real("Before"), Some(false));
    let who = u.clone();
    let mut r = run(&dir, &ws, Caps::default(), false).await;
    r.ask(1, Command::Boot);
    r.backend_next().await;
    r.answer(Generation(1), Event::Booted(Box::new(s.clone()))).await;
    let changed = slakio_core::model::User { real_name: real("After"), deactivated: Some(true), ..who.clone() };
    let people = Live::People { workspace: ws.clone(), users: vec![changed] };
    let sections = Live::Sections { workspace: ws.clone(), sections: s.only(&ws).sections, places: Vec::new() };
    for live in [people, sections] {
        r.answer(Generation::PUSHED, Event::Live(Box::new(live))).await;
    }
    for _ in 0..3 {
        r.ui_next().await;
    }
    r.settled().await;
    let kept = r.cache.snapshot(vec![ws.clone()]).await.unwrap();
    let kept = kept.users.iter().find(|u| u.id == who.id).unwrap();
    assert_eq!((kept.real_name.clone(), kept.deactivated), (real("After"), Some(true)));
    r.no_faults();
}

#[tokio::test]
async fn a_second_slakio_is_handed_the_people_and_keeps_none() {
    let (dir, w) = (scratch("kept-people-reader"), world());
    let ws = w.snapshot().workspaces[0].id.clone();
    let mut first = run(&dir, &ws, Caps::default(), false).await;
    booted(&mut first, 1, &w).await;
    first.answer(Generation(3), Event::Names { users: vec![someone(&ws, "U0ONE", "One")] }).await;
    first.ui_next().await;
    first.settled().await;
    let mut second = run(&dir, &ws, Caps::default(), true).await;
    booted(&mut second, 1, &w).await;
    read(&mut second, 2, &w, vec![someone(&ws, "U0TWO", "Two")]).await;
    assert_eq!(handed_on(&mut second, &ws).await, ["One"]);
    second.settled().await;
    assert_eq!(second.cache.people(ws.clone()).await.len(), 1, "it wrote nothing");
    second.no_faults();
}
