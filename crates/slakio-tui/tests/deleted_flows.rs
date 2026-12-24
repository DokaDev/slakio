//! A message deleted or changed live stays so on screen: a page asked before the change came (the
//! newest of a conversation or a thread, an older one, one read again after a loss, one the cache
//! or a kept copy gives) never brings it back as it was, nor does a page of Activity or of a
//! search; the lists that show its text drop it. A thread's own message deleted with replies
//! under it leaves a placeholder, whichever of its two frames came first.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{answer_post, here, last_client, me, newest_ts, push_live, slack_message};
use scripted::Scripted;
use slakio_core::backend::{
    Command, Connection, Envelope, Event, Found, Generation, Hit, Live, Page, Request, WriteOutcome,
};
use slakio_core::i18n::{I18n, Label, Lang};
use slakio_core::model::{Message, System, Target, Ts};
use slakio_core::sanitize::Remote;

const SECRET: &str = "the launch code is 0000";
const FIXED: &str = "the launch code is a secret";

fn push(s: &mut Scripted, live: Live) {
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
}

/// The message at `ts` of `at`'s conversation is deleted live.
fn delete(s: &mut Scripted, at: &Target, ts: Ts) {
    let (workspace, conversation) = (at.workspace().clone(), at.conversation().clone());
    push(s, Live::Deleted { workspace, conversation, thread: None, ts });
}

/// A new copy of a message of `at`'s conversation comes live.
fn change(s: &mut Scripted, at: &Target, message: Message) {
    let (workspace, conversation) = (at.workspace().clone(), at.conversation().clone());
    let (thread, broadcast, changed, mention, users) = (message.parent, false, true, false, Vec::new());
    push(s, Live::Message { workspace, conversation, thread, broadcast, changed, mention, message, users });
}

/// The answer the world gives to the first request held that `which` says yes to, the message at
/// `ts` of it with the secret in it.
fn told(s: &mut Scripted, ts: Ts, which: impl Fn(&Command) -> bool) -> Envelope {
    let i = s.b.held.iter().position(|r: &Request| which(&r.command)).expect("such a request held");
    let mut e = s.b.reply(i);
    let Event::History(page) = &mut e.event else { panic!("{e:?}") };
    let m = page.messages.iter_mut().find(|m| m.ts == ts).expect("the message in the page");
    m.text = Remote::new(SECRET);
    e
}

fn text_at(s: &Scripted, ts: Ts) -> Option<String> {
    s.d.app.focused_pane().unwrap().messages().iter().find(|m| m.ts == ts).map(|m| m.text.as_str().to_string())
}

fn is_history(c: &Command) -> bool {
    matches!(c, Command::History { .. })
}

/// `name` open, its newest page asked for and held; the answer the world would give now, its
/// newest message but one the secret, and that message.
fn opening(name: &str) -> (Scripted, Target, Envelope, Message) {
    let mut s = Scripted::posting();
    s.d.list_cursor_on(name);
    s.keys("enter");
    let at = here(&s);
    let i = s.b.held.iter().position(|r| is_history(&r.command)).expect("the page asked for");
    let mut e = s.b.reply(i);
    let Event::History(page) = &mut e.event else { panic!("{e:?}") };
    let n = page.messages.len();
    let m = &mut page.messages[n - 2];
    m.text = Remote::new(SECRET);
    let m = m.clone();
    (s, at, e, m)
}

#[test]
fn an_older_page_never_brings_back_a_deleted_message() {
    let (mut s, at, answer, m) = opening("backend");
    delete(&mut s, &at, m.ts);
    s.b.push(answer);
    s.pump();
    assert!(!s.d.app.focused_pane().unwrap().messages().is_empty());
    assert_eq!(text_at(&s, m.ts), None);
}

#[test]
fn a_hundred_deletions_while_a_page_is_on_its_way_all_hold() {
    let (mut s, at, mut answer, m) = opening("backend");
    let Event::History(page) = &mut answer.event else { panic!() };
    page.messages = (1..=101).map(|i| Message { ts: Ts(m.ts.0 + i), thread: None, ..m.clone() }).collect();
    for i in 1..=100 {
        delete(&mut s, &at, Ts(m.ts.0 + i));
    }
    s.b.push(answer);
    s.pump();
    let left: Vec<Ts> = s.d.app.focused_pane().unwrap().messages().iter().map(|m| m.ts).collect();
    assert_eq!(left, [Ts(m.ts.0 + 101)]);
}

#[test]
fn an_older_page_never_brings_back_the_text_before_a_change() {
    let (mut s, at, answer, m) = opening("backend");
    let new = Message { text: Remote::new(FIXED), edited: true, ..m.clone() };
    change(&mut s, &at, new);
    s.b.push(answer);
    s.pump();
    assert_eq!(text_at(&s, m.ts).as_deref(), Some(FIXED));
}

/// The cache's copy comes first and holds the message still: the deletion reaches it, and the
/// page that follows it.
#[test]
fn the_caches_copy_never_shows_a_message_deleted_since() {
    let (mut s, at, answer, m) = opening("backend");
    delete(&mut s, &at, m.ts);
    let Event::History(page) = answer.event.clone() else { unreachable!() };
    let cached = Page { cached_before: Page::ALL_KEPT, ..*page };
    s.b.push(Envelope { generation: answer.generation, event: Event::CachedHistory(Box::new(cached)) });
    s.pump();
    assert!(!s.d.app.focused_pane().unwrap().messages().is_empty());
    assert_eq!(text_at(&s, m.ts), None);
    s.b.push(answer);
    s.pump();
    assert_eq!(text_at(&s, m.ts), None);
}

#[test]
fn a_page_read_again_after_a_loss_never_brings_it_back() {
    let (mut s, at, answer, m) = opening("backend");
    s.b.push(answer);
    s.pump();
    assert_eq!(text_at(&s, m.ts).as_deref(), Some(SECRET));
    let state = Connection::Connected { catch_up: true };
    push(&mut s, Live::Connection { workspace: at.workspace().clone(), state });
    let answer = told(&mut s, m.ts, |c| matches!(c, Command::Catchup { target, .. } if *target == at));
    delete(&mut s, &at, m.ts);
    assert_eq!(text_at(&s, m.ts), None);
    s.b.push(answer);
    s.pump();
    assert_eq!(text_at(&s, m.ts), None);
}

/// A thread's pane, whether its page was asked before the deletion or serves a part of it from
/// what was kept.
#[test]
fn a_deleted_reply_never_returns_to_its_thread() {
    let mut s = Scripted::posting();
    s.d.list_cursor_on("backend");
    s.keys("enter");
    s.answer_reads();
    let root = s.d.app.focused_pane().unwrap().messages().iter().find(|m| m.thread.is_some()).expect("a thread").ts;
    let i = s.d.app.focused_pane().unwrap().messages().iter().position(|m| m.ts == root).unwrap();
    s.d.app.select_message(i);
    s.keys("enter");
    let thread = here(&s);
    assert!(matches!(thread, Target::Thread { .. }));
    let i = s.b.held.iter().position(|r| is_history(&r.command)).expect("the thread asked for");
    let answer = s.b.reply(i);
    let Event::History(page) = &answer.event else { panic!() };
    let reply = page.messages.last().unwrap().ts;
    delete(&mut s, &thread, reply);
    s.b.push(answer);
    s.pump();
    assert_eq!(text_at(&s, reply), None);
    assert!(text_at(&s, root).is_some());
}

fn placeholder(m: &Message) -> Message {
    let system = Some(Box::new(System::Deleted));
    Message { system, text: Remote::new("This message was deleted."), reactions: Vec::new(), ..m.clone() }
}

#[test]
fn a_deleted_threads_own_message_leaves_a_placeholder_in_either_order() {
    for (gone_first, lang) in [(true, Lang::En), (false, Lang::Ko)] {
        for loaded in [true, false] {
            let (mut s, at, answer, m) = opening("backend");
            s.d.app.i18n = I18n::new(lang);
            let said = format!("gone first: {gone_first}, loaded: {loaded}");
            if loaded {
                s.b.push(answer.clone());
                s.pump();
            }
            if gone_first {
                delete(&mut s, &at, m.ts);
                change(&mut s, &at, placeholder(&m));
            } else {
                change(&mut s, &at, placeholder(&m));
                delete(&mut s, &at, m.ts);
            }
            if !loaded {
                s.b.push(answer);
                s.pump();
            }
            assert_eq!(text_at(&s, m.ts).as_deref(), Some("This message was deleted."), "{said}");
            let words = s.d.app.i18n.label(Label::SystemDeleted).to_string();
            let screen = s.d.screen();
            assert!(demo::mask_hangul(&screen).contains(&demo::mask_hangul(&words)), "{said}\n{screen}");
            assert!(!screen.contains(SECRET), "{said}\n{screen}");
        }
    }
}

/// Every notice about the message at `ts` of `at`'s conversation, by its text.
fn notices(s: &Scripted, at: &Target, ts: Ts) -> Vec<Option<String>> {
    let all = &s.d.app.model.notices;
    (0..all.len())
        .filter_map(|i| all.get(i))
        .filter(|(_, n)| n.conversation == *at.conversation() && n.ts == ts)
        .map(|(_, n)| n.text.as_ref().map(|t| t.unsanitized().to_string()))
        .collect()
}

#[test]
fn activity_drops_the_text_of_a_deleted_message_a_late_page_too() {
    let mut s = Scripted::posting();
    s.keys("space a");
    let i = s.b.held.iter().position(|r| matches!(r.command, Command::Activity { .. })).expect("asked");
    let answer = s.b.reply(i);
    let Event::Activity(feed) = &answer.event else { panic!() };
    let mut told = feed.notices.iter().filter(|n| n.text.is_some());
    let (gone, new) = (told.next().unwrap().clone(), told.next().unwrap().clone());
    let at = |c: &slakio_core::model::ConversationId| Target::Conversation {
        workspace: feed.workspace.clone(),
        conversation: c.clone(),
    };
    let (gone_at, new_at) = (at(&gone.conversation), at(&new.conversation));
    let who = me(&s, &gone_at);
    // Before the page comes, then once it is listed.
    delete(&mut s, &gone_at, gone.ts);
    s.b.push(answer);
    s.pump();
    let listed = notices(&s, &gone_at, gone.ts);
    assert!(!listed.is_empty() && listed.iter().all(Option::is_none), "{listed:?}");
    change(&mut s, &new_at, slack_message(new.ts, &who, FIXED, None));
    assert!(notices(&s, &new_at, new.ts).iter().all(|t| t.as_deref() == Some(FIXED)));
    delete(&mut s, &new_at, new.ts);
    assert!(notices(&s, &new_at, new.ts).iter().all(Option::is_none));
    // Both say so, and neither that it was not loaded.
    let i18n = I18n::new(Lang::En);
    let said = |l: Label| s.d.screen().matches(i18n.label(l).split('.').next().unwrap()).count();
    assert!(said(Label::SystemDeleted) >= 2, "{}", s.d.screen());
    assert_eq!(said(Label::ActivityNoText), 0, "{}", s.d.screen());
}

#[test]
fn a_search_never_shows_a_deleted_message_a_late_answer_too() {
    for before in [true, false] {
        let mut s = Scripted::posting();
        s.writing("backend");
        s.keys("esc");
        let at = here(&s);
        s.keys("space s");
        s.type_text("code");
        s.keys("enter");
        let i = s.b.held.iter().position(|r| matches!(r.command, Command::Search { .. })).expect("asked");
        let r = s.b.held.remove(i);
        let hit = |ts: u64, text: &str| Hit {
            conversation: at.conversation().clone(),
            name: Remote::new("backend"),
            ts: Ts(ts),
            thread: None,
            user: posting::someone_else(),
            author: Remote::new("Someone"),
            text: Remote::new(text),
            permalink: String::new(),
        };
        let found = Found {
            workspace: at.workspace().clone(),
            query: "code".to_string(),
            page: 1,
            pages: 1,
            total: 3,
            hits: vec![hit(3_000_000, SECRET), hit(2_000_000, "old code"), hit(1_000_000, "more code")],
            users: Vec::new(),
        };
        let answer = Envelope { generation: r.id, event: Event::Found(Box::new(found)) };
        if !before {
            s.b.push(answer.clone());
            s.pump();
        }
        delete(&mut s, &at, Ts(3_000_000));
        change(&mut s, &at, slack_message(Ts(2_000_000), &posting::someone_else(), FIXED, None));
        if before {
            s.b.push(answer);
            s.pump();
        }
        let screen = s.d.screen();
        assert!(!screen.contains(SECRET) && !screen.contains("old code"), "before: {before}\n{screen}");
        assert!(screen.contains(FIXED) && screen.contains("more code"), "before: {before}\n{screen}");
        assert_eq!(s.d.app.search_found().unwrap().hits.len(), 2);
    }
}

/// Slack took a message sent from here, and it was deleted before its own copy came: its row goes.
#[test]
fn the_row_of_a_message_sent_from_here_goes_with_it() {
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text("sent by mistake");
    s.keys("enter");
    let (at, ts) = (here(&s), Ts(newest_ts(&s).0 + 5_000_000));
    let _ = last_client(&s);
    answer_post(&mut s, WriteOutcome::Applied, Some(ts));
    assert!(s.d.screen().contains("sent by mistake"));
    delete(&mut s, &at, ts);
    assert!(!s.d.screen().contains("sent by mistake"), "{}", s.d.screen());
    // One that comes live is not affected by an earlier deletion.
    let other = slack_message(Ts(ts.0 + 1), &me(&s, &at), "another", None);
    push_live(&mut s, &at, other);
    assert!(s.d.screen().contains("another"));
}
