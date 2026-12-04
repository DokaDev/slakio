use super::*;
use crate::app::pane::ShownReaction;
use crate::app::pane::tests::msg;
use slakio_core::model::{ConversationId, WorkspaceId};
use slakio_core::sanitize::Remote;

fn target(ws: &str) -> Target {
    Target::Conversation { workspace: WorkspaceId::new(ws), conversation: ConversationId::new("C") }
}

fn page(ws: &str, complete: bool) -> Page {
    Page { target: target(ws), messages: Vec::new(), complete, users: Vec::new(), cut: false, cached_before: None }
}

#[test]
fn a_late_or_overlapping_page_never_doubles_messages() {
    let mut tl = Timeline::default();
    assert_eq!(tl.add_page(&page("T", false), (50..60).map(msg).collect()), 10);
    assert_eq!(tl.add_page(&page("T", false), (40..55).map(msg).collect()), 10, "only what is older");
    let ts: Vec<u64> = tl.items.iter().map(|m| m.ts.0).collect();
    assert_eq!(ts, (40..60).collect::<Vec<_>>());
    assert_eq!(tl.position(Ts(45)), Some(5));
}

#[test]
fn a_timeline_is_kept_per_workspace_and_answers_only_its_request() {
    let mut store = TimelineStore::default();
    store.entry(&target("T1")).pending = Some(Generation(1));
    store.entry(&target("T2")).pending = Some(Generation(2));
    assert!(store.awaiting(&target("T1"), Generation(2)).is_none(), "another workspace's request");
    assert!(store.awaiting(&target("T2"), Generation(2)).is_some());
    store.retain(|t| *t == target("T2"));
    assert!(store.get(&target("T1")).is_none() && store.get(&target("T2")).is_some());
}

#[test]
fn a_thread_read_only_in_part_stays_marked_and_the_cache_s_mark_goes_with_its_messages() {
    let mut tl = Timeline::default();
    tl.add_cached((50..60).map(msg).collect());
    tl.cut = true;
    let fresh = page("T", false);
    tl.add_page(&fresh, (50..60).map(msg).collect());
    assert!(!tl.cut, "the backend's page replaces the cache's, its mark too");
    let cut = Page { cut: true, ..page("T", false) };
    tl.add_page(&cut, (40..50).map(msg).collect());
    tl.add_page(&page("T", true), (30..40).map(msg).collect());
    assert!(tl.cut, "an older page does not unsay it");
}

fn ts(tl: &Timeline) -> Vec<u64> {
    tl.items.iter().map(|m| m.ts.0).collect()
}

#[test]
fn a_live_message_goes_in_its_place_among_what_is_loaded_only() {
    let mut tl = Timeline::default();
    assert!(!tl.put_live(msg(70), false), "nothing loaded: the page brings it");
    tl.add_page(&page("T", false), (50..60).map(msg).collect());
    assert!(tl.put_live(msg(70), false), "newest");
    assert!(tl.put_live(msg(55), false), "a copy at its ts replaces it");
    assert!(!tl.put_live(msg(40), false), "older than what is loaded: not read there");
    assert!(tl.put_live(msg(65), false), "late, but among what is loaded");
    assert_eq!(ts(&tl), [50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 65, 70]);
    assert!(!tl.put_live(msg(80), true), "an edit of a message not loaded adds nothing");
    let mut edited = msg(70);
    edited.edited = true;
    tl.items[11].thread = Some(ThreadSummary { replies: 2, last_reply: Ts(90) });
    assert!(tl.put_live(edited, true));
    assert!(tl.items[11].edited);
    assert_eq!(tl.items[11].thread.map(|t| t.replies), Some(2), "a copy without its replies keeps the count");
    // Once the start is loaded, an old one has its place too.
    let mut whole = Timeline::default();
    whole.add_page(&page("T", true), (50..52).map(msg).collect());
    assert!(whole.put_live(msg(10), false));
    assert_eq!(ts(&whole), [10, 50, 51]);
    assert!(whole.remove(Ts(50)) && !whole.remove(Ts(50)));
}

#[test]
fn a_new_copy_that_does_not_name_its_thread_keeps_the_one_a_reply_is_in() {
    let mut tl = Timeline::default();
    tl.add_page(&page("T", false), (50..60).map(msg).collect());
    tl.items[5].parent = Some(Ts(40));
    assert!(tl.put_live(msg(55), true));
    assert_eq!(tl.items[5].parent, Some(Ts(40)), "a reply stays in its thread");
    let mut moved = msg(55);
    moved.parent = Some(Ts(41));
    assert!(tl.put_live(moved, true));
    assert_eq!(tl.items[5].parent, Some(Ts(41)), "the copy's own word wins");
}

#[test]
fn a_reply_counts_once_and_a_deleted_one_comes_off() {
    let mut tl = Timeline::default();
    tl.add_page(&page("T", true), (1..3).map(msg).collect());
    assert!(tl.add_reply(Ts(1), Ts(10)));
    assert!(!tl.add_reply(Ts(1), Ts(10)), "the same reply again");
    assert!(!tl.add_reply(Ts(1), Ts(5)), "not newer than the last counted");
    assert!(tl.add_reply(Ts(1), Ts(11)));
    assert_eq!(tl.items[0].thread, Some(ThreadSummary { replies: 2, last_reply: Ts(11) }));
    assert!(!tl.add_reply(Ts(99), Ts(12)), "a parent not loaded");
    assert!(tl.drop_reply(Ts(1)) && tl.drop_reply(Ts(1)));
    assert_eq!(tl.items[0].thread, None);
    assert!(!tl.drop_reply(Ts(1)));
}

#[test]
fn catching_up_is_the_truth_for_its_span_and_never_hides_a_gap() {
    let joins = |items: std::ops::Range<u64>, page_ts: Vec<u64>, complete: bool| {
        let mut tl = Timeline::default();
        tl.add_page(&page("T", false), items.map(msg).collect());
        tl.catchup = Some(Generation(9));
        tl.catch_up(&page("T", complete), page_ts.into_iter().map(msg).collect());
        assert_eq!(tl.catchup, None);
        tl
    };
    // Overlapping: 57 was deleted meanwhile, 60 and 61 are new.
    let tl = joins(50..60, vec![55, 56, 58, 59, 60, 61], false);
    assert_eq!(ts(&tl), [50, 51, 52, 53, 54, 55, 56, 58, 59, 60, 61]);
    // A gap between the newest loaded and the page: the page alone.
    let tl = joins(50..60, vec![70, 71], false);
    assert_eq!(ts(&tl), [70, 71]);
    assert!(!tl.complete && !tl.paged);
    // The whole conversation in one page.
    let tl = joins(50..60, vec![52, 70], true);
    assert_eq!(ts(&tl), [52, 70]);
    assert!(tl.complete);
    // Nothing left at all.
    let tl = joins(50..60, Vec::new(), true);
    assert!(tl.items.is_empty() && tl.complete);
    // An empty page that says nothing of the start changes nothing.
    let tl = joins(50..60, Vec::new(), false);
    assert_eq!(tl.items.len(), 10);
}

#[test]
fn a_failed_catch_up_leaves_what_was_loaded() {
    let mut store = TimelineStore::default();
    let tl = store.entry(&target("T"));
    tl.add_page(&page("T", false), (50..60).map(msg).collect());
    tl.catchup = Some(Generation(4));
    assert_eq!(store.fail(Generation(4), FailKind::Network, Instant::now()), Some(target("T")));
    let tl = store.get(&target("T")).unwrap();
    assert!(tl.catchup.is_none() && tl.failed.is_none() && tl.items.len() == 10);
}

#[test]
fn catching_up_keeps_what_came_live_meanwhile_and_judges_the_gap_by_what_was_loaded_when_asked() {
    // Loaded 50..60, asked; meanwhile 90 and 91 came live (newer than the page Slack served).
    let asked = || {
        let mut tl = Timeline::default();
        tl.add_page(&page("T", false), (50..60).map(msg).collect());
        tl.ask_catch_up(Generation(9));
        assert!(tl.put_live(msg(90), false) && tl.put_live(msg(91), false));
        tl
    };
    // The page overlaps what was loaded: the live ones stay after it.
    let mut tl = asked();
    tl.catch_up(&page("T", false), vec![55, 56, 58, 59, 60, 61].into_iter().map(msg).collect());
    assert_eq!(ts(&tl), [50, 51, 52, 53, 54, 55, 56, 58, 59, 60, 61, 90, 91]);
    // The page does not reach back to 59 (more were missed than it holds): a gap, though 90 is
    // newer than its oldest. Never hidden: the page replaces what was loaded, the live ones stay.
    let mut tl = asked();
    tl.catch_up(&page("T", false), vec![70, 71].into_iter().map(msg).collect());
    assert_eq!(ts(&tl), [70, 71, 90, 91]);
    assert!(!tl.complete && !tl.paged);
    // The whole conversation: the live ones stay too.
    let mut tl = asked();
    tl.catch_up(&page("T", true), vec![52, 70].into_iter().map(msg).collect());
    assert_eq!(ts(&tl), [52, 70, 90, 91]);
    // One loaded before the ask and newer than the page was deleted meanwhile: it goes.
    let mut tl = Timeline::default();
    tl.add_page(&page("T", false), (50..60).map(msg).collect());
    tl.ask_catch_up(Generation(9));
    tl.catch_up(&page("T", false), (50..59).map(msg).collect());
    assert_eq!(ts(&tl), (50..59).collect::<Vec<_>>());
}

#[test]
fn the_page_that_replaces_the_cache_keeps_what_came_live_on_top_of_it() {
    let mut tl = Timeline::default();
    tl.add_cached((50..60).map(msg).collect());
    assert!(tl.put_live(msg(80), false));
    tl.add_page(&page("T", false), (52..62).map(msg).collect());
    assert_eq!(ts(&tl), [52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 80]);
    assert!(!tl.cached);
    // Without a live one, the page alone (a cached message newer than it was deleted).
    let mut tl = Timeline::default();
    tl.add_cached((50..60).map(msg).collect());
    tl.add_page(&page("T", false), (40..50).map(msg).collect());
    assert_eq!(ts(&tl), (40..50).collect::<Vec<_>>());
}

#[test]
fn a_failed_catch_up_is_asked_for_again_by_itself_after_a_pause_that_doubles() {
    let mut store = TimelineStore::default();
    let now = Instant::now();
    let tl = store.entry(&target("T"));
    tl.add_page(&page("T", false), (50..60).map(msg).collect());
    tl.ask_catch_up(Generation(4));
    store.fail(Generation(4), FailKind::Network, now);
    assert_eq!(store.get(&target("T")).unwrap().recatch, Some(now + RETRY_PAUSE));
    let tl = store.entry(&target("T"));
    tl.ask_catch_up(Generation(5));
    assert!(tl.recatch.is_none());
    // What it must reach back to is still what was loaded before the first ask.
    assert!(tl.put_live(msg(90), false));
    tl.ask_catch_up(Generation(5));
    store.fail(Generation(5), FailKind::RateLimited { retry_after: None }, now);
    assert_eq!(store.get(&target("T")).unwrap().recatch, Some(now + 2 * RETRY_PAUSE));
    for _ in 0..10 {
        let tl = store.entry(&target("T"));
        tl.ask_catch_up(Generation(6));
        store.fail(Generation(6), FailKind::Network, now);
    }
    assert_eq!(store.get(&target("T")).unwrap().recatch, Some(now + RECATCH_MAX), "at most this long");
    let tl = store.entry(&target("T"));
    tl.ask_catch_up(Generation(7));
    tl.catch_up(&page("T", false), (58..62).map(msg).collect());
    assert_eq!(ts(tl).last(), Some(&90), "judged from 59, the live one kept");
    assert_eq!((tl.recatch, tl.catchup_fails), (None, 0));
    // The sign-in failing is not asked again by itself.
    tl.ask_catch_up(Generation(8));
    store.fail(Generation(8), FailKind::Auth, now);
    assert_eq!(store.get(&target("T")).unwrap().recatch, None);
}

#[test]
fn a_catch_up_slack_refused_for_good_is_not_asked_for_again() {
    let mut store = TimelineStore::default();
    let now = Instant::now();
    let tl = store.entry(&target("T"));
    tl.add_page(&page("T", false), (50..60).map(msg).collect());
    for code in ["not_in_channel", "channel_not_found", "is_archived", "access_denied"] {
        store.entry(&target("T")).ask_catch_up(Generation(9));
        store.fail(Generation(9), FailKind::Api { code: code.into() }, now);
        assert_eq!(store.get(&target("T")).unwrap().recatch, None, "{code}");
    }
    // Slack's own trouble passes: asked again.
    store.entry(&target("T")).ask_catch_up(Generation(10));
    store.fail(Generation(10), FailKind::Api { code: "internal_error".into() }, now);
    assert!(store.get(&target("T")).unwrap().recatch.is_some());
}

#[test]
fn read_around_a_message_its_newest_unread_nothing_comes_live_after_the_last_read() {
    let mut tl = Timeline::default();
    tl.add_page(&page("T", false), (50..60).map(msg).collect());
    assert!(tl.holds(Ts(50)) && tl.holds(Ts(59)) && !tl.holds(Ts(49)) && !tl.holds(Ts(60)));
    tl.read_around(Generation(7));
    assert!(tl.items.is_empty() && tl.pending == Some(Generation(7)) && !tl.holds(Ts(55)));
    let around = Page { cut: true, ..page("T", false) };
    tl.add_page(&around, (10..20).map(msg).collect());
    assert!(tl.cut && tl.holds(Ts(15)));
    // A message newer than every one read: the span between is not read, so it stays out.
    assert!(!tl.put_live(msg(99), false));
    assert_eq!(tl.items.last().map(|m| m.ts), Some(Ts(19)));
    // One among what is read goes in, as ever.
    assert!(tl.put_live(msg(15), true) && tl.items.len() == 10);
    // The cache's messages are not held: they are read again.
    let mut cached = Timeline::default();
    cached.add_cached((50..60).map(msg).collect());
    assert!(!cached.holds(Ts(55)));
}

fn eyes() -> EmojiName {
    EmojiName::parse("eyes").unwrap()
}

/// The `eyes` reaction of the message at `at`: its count, `mine` and who reacted.
fn eyes_on(tl: &Timeline, at: u64) -> Option<(u32, bool, Vec<UserId>)> {
    let m = &tl.items[tl.position(Ts(at))?];
    m.reactions.iter().find(|r| r.name.as_str() == "eyes").map(|r| (r.count, r.mine, r.users.clone()))
}

#[test]
fn a_live_reaction_survives_a_page_issued_before_it() {
    let (other, me) = (UserId::new("UOTHER"), UserId::new("UME"));
    // The cache's page shows while the backend's page (asked as request 5) is on its way.
    let mut tl = Timeline { pending: Some(Generation(5)), ..Timeline::default() };
    tl.add_cached((50..60).map(msg).collect());
    assert!(tl.react(Ts(55), &eyes(), (&other, false), true));
    assert!(tl.react(Ts(56), &eyes(), (&me, true), true));
    // Not loaded yet, but in the page on its way.
    assert!(!tl.react(Ts(61), &eyes(), (&other, false), true));
    // Slack read the page before the reactions: the page lacks them, and they stay.
    tl.add_page(&page("T", false), (52..62).map(msg).collect());
    assert_eq!(eyes_on(&tl, 55), Some((1, false, vec![other.clone()])));
    assert_eq!(eyes_on(&tl, 56), Some((1, true, vec![me.clone()])));
    assert_eq!(eyes_on(&tl, 61), Some((1, false, vec![other.clone()])));
    assert!(tl.kept.is_empty(), "no read on its way any more: nothing kept");
    // Slack read it after them: the page has them already, and nothing counts twice.
    let mut tl = Timeline { pending: Some(Generation(7)), ..Timeline::default() };
    tl.add_cached((50..60).map(msg).collect());
    tl.react(Ts(55), &eyes(), (&other, false), true);
    tl.react(Ts(56), &eyes(), (&me, true), true);
    let mut shown: Vec<Shown> = (50..60).map(msg).collect();
    let chip = |mine, users: Vec<UserId>| ShownReaction { name: Remote::new("eyes").line(), count: 1, mine, users };
    shown[5].reactions.push(chip(false, vec![other.clone()]));
    shown[6].reactions.push(chip(true, vec![me.clone()]));
    tl.add_page(&page("T", false), shown);
    assert_eq!(eyes_on(&tl, 55), Some((1, false, vec![other.clone()])));
    assert_eq!(eyes_on(&tl, 56), Some((1, true, vec![me.clone()])));
    // Removed live while a catch-up was on its way, which still had it: taken off again.
    tl.ask_catch_up(Generation(8));
    assert!(tl.react(Ts(55), &eyes(), (&other, false), false));
    let mut shown: Vec<Shown> = (50..60).map(msg).collect();
    shown[5].reactions.push(chip(false, vec![other.clone()]));
    tl.catch_up(&page("T", false), shown);
    assert_eq!(eyes_on(&tl, 55), None);
}

#[test]
fn a_page_issued_after_a_live_reaction_replaces_it() {
    let other = UserId::new("UOTHER");
    // Nothing on its way: applied, and nothing kept.
    let mut tl = Timeline::default();
    tl.add_page(&page("T", false), (50..60).map(msg).collect());
    assert!(tl.react(Ts(55), &eyes(), (&other, false), true));
    assert!(tl.kept.is_empty());
    tl.ask_catch_up(Generation(3));
    tl.catch_up(&page("T", false), (50..60).map(msg).collect());
    assert_eq!(eyes_on(&tl, 55), None, "read after it, the page is the truth (removed meanwhile)");
    // Came while an older page (request 4) was on its way; the catch-up asked after it (request
    // 6) is the truth for it, though the older page lands later.
    tl.queued = true;
    tl.pending = Some(Generation(4));
    assert!(tl.react(Ts(55), &eyes(), (&other, false), true));
    tl.ask_catch_up(Generation(6));
    tl.catch_up(&page("T", false), (50..60).map(msg).collect());
    assert_eq!(eyes_on(&tl, 55), None, "ordered by when the reads were asked, not when they landed");
    tl.add_page(&page("T", false), (40..50).map(msg).collect());
    assert_eq!(eyes_on(&tl, 55), None, "the older page does not bring it back over the newer read");
    assert!(tl.kept.is_empty());
}

#[test]
fn live_reactions_kept_for_a_read_are_bounded_and_go_with_it() {
    let other = UserId::new("UOTHER");
    let mut tl = Timeline { pending: Some(Generation(2)), ..Timeline::default() };
    for i in 0..(kept::KEPT_MAX as u64 + 10) {
        tl.react(Ts(i), &eyes(), (&other, false), true);
    }
    assert_eq!(tl.kept.len(), kept::KEPT_MAX);
    let mut store = TimelineStore::default();
    *store.entry(&target("T")) = tl;
    store.fail(Generation(2), FailKind::Network, Instant::now());
    assert!(store.get(&target("T")).unwrap().kept.is_empty(), "the read failed: nothing to apply them to");
}
