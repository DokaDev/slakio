use super::*;

fn ws(id: &str) -> WorkspaceId {
    WorkspaceId::new(id)
}

fn asked(r: &mut Requests) -> Vec<(Generation, Option<WorkspaceId>)> {
    r.take().into_iter().filter(|q| q.command == Command::Emoji).map(|q| (q.id, q.workspace)).collect()
}

#[test]
fn each_workspace_s_list_is_asked_once_and_only_for_a_name_with_a_letter() {
    let (mut c, mut r, now) = (Customs::default(), Requests::default(), Instant::now());
    assert_eq!(c.get(&ws("T1"), "30"), None);
    assert!(!c.ask(&mut r, now), "digits only: no emoji's");
    for _ in 0..3 {
        c.get(&ws("T1"), "party");
    }
    c.get(&ws("T2"), "logo");
    assert!(c.ask(&mut r, now));
    let first = asked(&mut r);
    assert_eq!(first.iter().map(|(_, w)| w.clone()).collect::<Vec<_>>(), [Some(ws("T1")), Some(ws("T2"))]);
    c.get(&ws("T1"), "party");
    assert!(!c.ask(&mut r, now), "on its way: not again");
    let blob = Custom::Picture("x".into());
    assert!(c.answered(first[0].0, vec![("party".into(), blob.clone())], false));
    assert!(!c.answered(first[0].0, Vec::new(), false), "answered once");
    assert_eq!(c.get(&ws("T1"), "party"), Some(&blob));
    assert_eq!(c.get(&ws("T1"), "other"), None);
    assert!(!c.ask(&mut r, now), "the list is here: a name it lacks asks nothing");
}

#[test]
fn signed_in_again_the_list_is_read_again_when_next_wanted() {
    let (mut c, mut r, now) = (Customs::default(), Requests::default(), Instant::now());
    c.get(&ws("T1"), "party");
    c.ask(&mut r, now);
    let id = asked(&mut r)[0].0;
    c.answered(id, vec![("party".into(), Custom::Standard("tada".into()))], false);
    c.forget(&ws("T1"));
    assert_eq!(c.get(&ws("T1"), "party"), None);
    assert!(c.ask(&mut r, now));
    assert_eq!(asked(&mut r).len(), 1);
}

#[test]
fn a_failed_list_waits_by_its_kind() {
    let (mut c, mut r, now) = (Customs::default(), Requests::default(), Instant::now());
    for (kind, wait) in [
        (FailKind::Busy, Some(super::super::RETRY_SOON)),
        (FailKind::Network, Some(super::super::RETRY_AFTER)),
        (FailKind::CapReached, Some(super::super::RETRY_AFTER)),
        (FailKind::Api { code: "missing_scope".into() }, None),
    ] {
        c.forget(&ws("T1"));
        c.get(&ws("T1"), "party");
        c.ask(&mut r, now);
        let id = asked(&mut r)[0].0;
        assert!(c.failed(id, &kind, now));
        assert!(!c.failed(id, &kind, now), "once");
        c.get(&ws("T1"), "party");
        assert!(!c.ask(&mut r, now), "{kind:?}: not at once");
        c.get(&ws("T1"), "party");
        let later = now + wait.unwrap_or(super::super::RETRY_AFTER * 100) + std::time::Duration::from_millis(1);
        assert_eq!(c.ask(&mut r, later), wait.is_some(), "{kind:?}");
        if let Some((id, _)) = asked(&mut r).first() {
            c.answered(*id, Vec::new(), false);
        }
    }
}

#[test]
fn a_shortcode_only_laid_out_asks_for_no_list() {
    let (mut c, mut r, now) = (Customs::default(), Requests::default(), Instant::now());
    let from = c.mark();
    c.get(&ws("T1"), "party");
    c.not_shown(from, c.mark());
    assert!(!c.ask(&mut r, now), "measured off screen: nothing asked");
    let from = c.mark();
    c.get(&ws("T1"), "party");
    c.not_shown(from, c.mark());
    c.get(&ws("T1"), "party");
    assert!(c.ask(&mut r, now), "shown once: asked");
    assert_eq!(asked(&mut r).len(), 1);
}

#[test]
fn a_name_of_korean_letters_only_asks_for_the_list() {
    let (mut c, mut r, now) = (Customs::default(), Requests::default(), Instant::now());
    assert_eq!(c.get(&ws("T1"), "\u{CD95}\u{D558}\u{CD95}\u{D558}"), None);
    assert!(c.ask(&mut r, now), "a Hangul letter is a letter");
    assert_eq!(asked(&mut r).len(), 1);
    c.get(&ws("T2"), "\u{0663}\u{0660}");
    assert!(!c.ask(&mut r, now), "digits of another script only: still no emoji's");
}

#[test]
fn with_the_diagnostics_on_the_list_says_wanted_asked_applied_and_failed_by_a_hash() {
    let dir = std::env::temp_dir().join(format!("slakio-tui-diag-custom-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("pictures.log");
    let diag = Diag::to(path.clone());
    let (mut c, mut r, now) =
        (Customs { diag: diag.clone(), ..Customs::default() }, Requests::default(), Instant::now());
    c.get(&ws("TSECRET1"), "secret_party");
    c.get(&ws("TSECRET2"), "secret_party");
    assert!(c.ask(&mut r, now));
    let ids = asked(&mut r);
    let blob = Custom::Picture("https://example.invalid/secret.png".into());
    assert!(c.answered(
        ids[0].0,
        vec![("secret_party".into(), blob), ("yes".into(), Custom::Standard("+1".into()))],
        false
    ));
    assert!(c.failed(ids[1].0, &FailKind::Api { code: "internal_error".into() }, now));
    c.get(&ws("TSECRET2"), "secret_party");
    c.ask(&mut r, now);
    diag.flush();
    let text = std::fs::read_to_string(&path).unwrap();
    let (one, two) = (diag.id("TSECRET1"), diag.id("TSECRET2"));
    for line in [
        format!("emoji-list wanted ui ws={one}"),
        format!("emoji-list asked ui ws={one}"),
        format!("emoji-list applied ok ws={one} names=2 pictures=1"),
        format!("emoji-list failed api-internal_error ws={two} retry=60"),
        format!("emoji-list skipped barred ws={two} retry=60"),
    ] {
        assert!(text.contains(&line), "no `{line}` in\n{text}");
    }
    assert!(!text.contains("SECRET") && !text.contains("secret") && !text.contains("example"), "{text}");
}

/// Ask workspace `T1`'s list at `at` and fail it with `kind`; when it may be asked again.
fn fail_at(c: &mut Customs, r: &mut Requests, at: Instant, kind: &FailKind) -> Option<Instant> {
    c.get(&ws("T1"), "party");
    assert!(c.ask(r, at), "asked at {at:?}");
    let id = asked(r)[0].0;
    assert!(c.failed(id, kind, at));
    c.failed.get(&ws("T1")).copied().flatten()
}

#[test]
fn slack_s_passing_errors_are_asked_again_a_few_times_and_a_refusal_never() {
    use super::super::RETRY_AFTER;
    let (mut c, mut r, now) = (Customs::default(), Requests::default(), Instant::now());
    let passing = FailKind::Api { code: "internal_error".into() };
    let first = fail_at(&mut c, &mut r, now, &passing).expect("asked again");
    assert_eq!(first - now, RETRY_AFTER);
    let second = fail_at(&mut c, &mut r, first, &passing).expect("asked again");
    assert_eq!(second - first, RETRY_AFTER * 2, "twice as long");
    assert_eq!(fail_at(&mut c, &mut r, second, &passing), None, "the third in a row is the last");
    c.get(&ws("T1"), "party");
    assert!(!c.ask(&mut r, second + BACKOFF_MAX * 10));
    for code in ["not_authed", "invalid_auth", "missing_scope", "not_allowed_token_type", "account_inactive"] {
        c.forget(&ws("T1"));
        let kind = FailKind::Api { code: code.into() };
        assert_eq!(fail_at(&mut c, &mut r, now, &kind), None, "{code}: never");
    }
    c.forget(&ws("T1"));
    assert_eq!(fail_at(&mut c, &mut r, now, &FailKind::Auth), None);
    // A success ends the run of failures.
    c.forget(&ws("T1"));
    let at = fail_at(&mut c, &mut r, now, &passing).unwrap();
    c.get(&ws("T1"), "party");
    assert!(c.ask(&mut r, at));
    let id = asked(&mut r)[0].0;
    assert!(c.answered(id, Vec::new(), false));
    assert_eq!(c.tries.get(&ws("T1")), None);
}

#[test]
fn a_busy_or_offline_backend_is_no_try_of_the_list() {
    use super::super::{RETRY_AFTER, RETRY_SOON};
    let (mut c, mut r, now) = (Customs::default(), Requests::default(), Instant::now());
    let busy = fail_at(&mut c, &mut r, now, &FailKind::Busy).unwrap();
    assert_eq!(busy - now, RETRY_SOON);
    let offline = fail_at(&mut c, &mut r, busy, &FailKind::Offline).unwrap();
    assert_eq!(fail_at(&mut c, &mut r, offline, &FailKind::Network).unwrap() - offline, RETRY_AFTER, "the first try");
    // Three passing errors in a row, a busy backend between them: still asked after the second.
    c.forget(&ws("T1"));
    let passing = FailKind::Api { code: "internal_error".into() };
    let first = fail_at(&mut c, &mut r, now, &passing).unwrap();
    let soon = fail_at(&mut c, &mut r, first, &FailKind::Busy).unwrap();
    let second = fail_at(&mut c, &mut r, soon, &passing).expect("the second passing error is asked again");
    assert_eq!(fail_at(&mut c, &mut r, second, &passing), None, "the third in a row is the last");
}

#[test]
fn a_list_that_keeps_failing_waits_longer_each_time_up_to_a_cap_and_heeds_slack_s_pause() {
    use super::super::RETRY_AFTER;
    use std::time::Duration;
    let (mut c, mut r, mut at) = (Customs::default(), Requests::default(), Instant::now());
    let mut waits = Vec::new();
    for _ in 0..8 {
        let again = fail_at(&mut c, &mut r, at, &FailKind::Network).expect("the network is asked again");
        waits.push((again - at).as_secs());
        at = again;
    }
    assert_eq!(waits, [60, 120, 240, 480, 900, 900, 900, 900], "doubling, at most {BACKOFF_MAX:?}");
    c.forget(&ws("T1"));
    let slow = FailKind::RateLimited { retry_after: Some(Duration::from_secs(600)) };
    let now = Instant::now();
    assert_eq!(fail_at(&mut c, &mut r, now, &slow).unwrap() - now, Duration::from_secs(600), "Slack's pause");
    c.forget(&ws("T1"));
    let quick = FailKind::RateLimited { retry_after: Some(Duration::from_secs(5)) };
    assert_eq!(fail_at(&mut c, &mut r, now, &quick).unwrap() - now, RETRY_AFTER, "never sooner than the wait");
    c.forget(&ws("T1"));
    let long = FailKind::RateLimited { retry_after: Some(Duration::from_secs(7200)) };
    assert_eq!(fail_at(&mut c, &mut r, now, &long).unwrap() - now, BACKOFF_MAX);
}

#[test]
fn a_name_the_list_has_not_is_told_once_a_workspace() {
    let dir = std::env::temp_dir().join(format!("slakio-tui-diag-missing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("pictures.log");
    let diag = Diag::to(path.clone());
    let (mut c, mut r, now) =
        (Customs { diag: diag.clone(), ..Customs::default() }, Requests::default(), Instant::now());
    c.get(&ws("T1"), "party");
    c.ask(&mut r, now);
    let id = asked(&mut r)[0].0;
    c.answered(id, vec![("party".into(), Custom::Standard("tada".into()))], false);
    for name in ["gone", "other", "30"] {
        assert_eq!(c.get(&ws("T1"), name), None);
    }
    diag.flush();
    let text = std::fs::read_to_string(&path).unwrap();
    let line = format!("emoji-list missing ui ws={}", diag.id("T1"));
    assert_eq!(text.matches(&line).count(), 1, "once: {text}");
    let _ = std::fs::remove_dir_all(&dir);
}

fn listed(c: &mut Customs, r: &mut Requests, now: Instant, w: &str, emoji: Vec<(String, Custom)>) {
    c.get(&ws(w), "party");
    c.ask(r, now);
    let id = asked(r)[0].0;
    assert!(c.answered(id, emoji, false));
}

#[test]
fn a_live_change_patches_the_list_in_place_and_asks_nothing() {
    let (mut c, mut r, now) = (Customs::default(), Requests::default(), Instant::now());
    let pic = |n: &str| format!("https://{}/T1/{n}/abc.png", slakio_core::images::EMOJI_HOSTS[0]);
    let added = Change::Added { name: "sand".into(), value: pic("sand") };
    assert!(!c.changed(&ws("T1"), &added), "no list yet: nothing to patch (the list will say it)");
    listed(&mut c, &mut r, now, "T1", vec![("party".into(), Custom::Picture(pic("party")))]);
    assert!(c.changed(&ws("T1"), &added));
    assert_eq!(c.get(&ws("T1"), "sand"), Some(&Custom::Picture(pic("sand"))));
    let hostile = Change::Added { name: "far".into(), value: "https://evil.example/far.png".into() };
    c.changed(&ws("T1"), &hostile);
    assert_eq!(c.get(&ws("T1"), "far"), None, "never trusted");
    c.changed(&ws("T1"), &Change::Renamed { from: "sand".into(), to: "dune".into(), value: pic("dune") });
    assert_eq!((c.get(&ws("T1"), "sand"), c.get(&ws("T1"), "dune")), (None, Some(&Custom::Picture(pic("dune")))));
    c.changed(&ws("T1"), &Change::Removed { names: vec!["dune".into()] });
    assert_eq!(c.get(&ws("T1"), "dune"), None);
    assert!(!c.ask(&mut r, now), "nothing asked");
    assert!(asked(&mut r).is_empty());
}

#[test]
fn a_change_not_read_keeps_the_list_stale_and_reads_it_again_only_as_the_budget_allows() {
    let (mut c, mut r, now) = (Customs::default(), Requests::default(), Instant::now());
    listed(&mut c, &mut r, now, "T1", vec![("party".into(), Custom::Standard("tada".into()))]);
    assert!(!c.changed(&ws("T1"), &Change::Unread), "nothing drawn changed");
    assert_eq!(c.get(&ws("T1"), "party"), Some(&Custom::Standard("tada".into())), "kept meanwhile");
    assert!(!c.ask(&mut r, now + REREAD_AFTER - Duration::from_secs(1)), "within its fifteen minutes: none");
    c.get(&ws("T1"), "party");
    assert!(c.ask(&mut r, now + REREAD_AFTER), "stale: a name it has reads it again, once allowed");
    let id = asked(&mut r)[0].0;
    assert!(c.answered(id, vec![("party".into(), Custom::Standard("+1".into()))], false));
    c.get(&ws("T1"), "party");
    assert!(!c.ask(&mut r, now + REREAD_AFTER * 3), "read again: no longer stale");
}

#[test]
fn a_change_while_the_list_comes_is_patched_over_its_answer_and_cancels_nothing() {
    let (mut c, mut r, now) = (Customs::default(), Requests::default(), Instant::now());
    let pic = |n: &str| format!("https://{}/T1/{n}/abc.png", slakio_core::images::EMOJI_HOSTS[0]);
    c.get(&ws("T1"), "party");
    assert!(c.ask(&mut r, now));
    let id = asked(&mut r)[0].0;
    assert!(!c.changed(&ws("T1"), &Change::Added { name: "sand".into(), value: pic("sand") }));
    assert!(c.answered(id, vec![("party".into(), Custom::Picture(pic("party")))], false), "its answer is taken");
    assert_eq!(c.get(&ws("T1"), "sand"), Some(&Custom::Picture(pic("sand"))), "the change is not lost");
    // A read again on its way: the old list is patched at once and its answer after it.
    c.get(&ws("T1"), "dune");
    assert!(c.ask(&mut r, now + REREAD_AFTER));
    let id = asked(&mut r)[0].0;
    assert!(c.changed(&ws("T1"), &Change::Removed { names: vec!["party".into()] }));
    assert_eq!(c.sets[&ws("T1")].get("party"), None, "the old list at once");
    assert!(c.answered(id, vec![("party".into(), Custom::Picture(pic("party")))], false));
    assert_eq!(c.sets[&ws("T1")].get("party"), None, "and over the answer, which may predate it");
    // More than are kept: the answer is stale, read again once its fifteen minutes allow.
    c.get(&ws("T1"), "dune");
    let at = now + REREAD_AFTER * 2;
    assert!(c.ask(&mut r, at));
    let id = asked(&mut r)[0].0;
    for k in 0..=PENDING_MAX {
        c.changed(&ws("T1"), &Change::Added { name: format!("e{k}"), value: pic("e") });
    }
    assert!(c.answered(id, Vec::new(), false));
    c.get(&ws("T1"), "e0");
    assert!(!c.ask(&mut r, at + REREAD_AFTER - Duration::from_secs(1)), "never sooner");
    c.get(&ws("T1"), "e0");
    assert!(c.ask(&mut r, at + REREAD_AFTER), "stale: read again");
}

#[test]
fn a_burst_of_live_changes_reads_the_list_at_most_once_a_quarter_hour() {
    let (mut c, mut r, now) = (Customs::default(), Requests::default(), Instant::now());
    let pic = |n: &str| format!("https://{}/T1/{n}/abc.png", slakio_core::images::EMOJI_HOSTS[0]);
    let mut reads = 0;
    let round = |c: &mut Customs, r: &mut Requests, at: Instant, change: Change| {
        c.changed(&ws("T1"), &change);
        c.get(&ws("T1"), "party");
        c.get(&ws("T1"), "sand-cat");
        c.ask(r, at);
        asked(r)
    };
    c.get(&ws("T1"), "party");
    c.ask(&mut r, now);
    let first = asked(&mut r);
    reads += first.len();
    for k in 0..20 {
        let change = if k % 2 == 0 { Change::Unread } else { Change::Added { name: format!("e{k}"), value: pic("e") } };
        reads += round(&mut c, &mut r, now, change).len();
    }
    assert!(c.answered(first[0].0, vec![("party".into(), Custom::Picture(pic("party")))], false), "never cancelled");
    for k in 0..20 {
        let change = if k % 2 == 0 { Change::Unread } else { Change::Added { name: format!("f{k}"), value: pic("f") } };
        reads += round(&mut c, &mut r, now + Duration::from_secs(k), change).len();
    }
    assert_eq!(reads, 1, "the first read only, within fifteen minutes");
    let again = round(&mut c, &mut r, now + REREAD_AFTER, Change::Unread);
    assert_eq!(again.len(), 1, "one more once fifteen minutes passed");
    assert!(c.answered(again[0].0, vec![("party".into(), Custom::Picture(pic("party")))], false));
    for k in 0..20 {
        assert!(round(&mut c, &mut r, now + REREAD_AFTER + Duration::from_secs(k), Change::Unread).is_empty());
    }
}

#[test]
fn a_barred_or_backed_off_list_stays_so_after_live_changes() {
    use super::super::RETRY_AFTER;
    let (mut c, mut r, now) = (Customs::default(), Requests::default(), Instant::now());
    let pic = |n: &str| format!("https://{}/T1/{n}/abc.png", slakio_core::images::EMOJI_HOSTS[0]);
    assert_eq!(fail_at(&mut c, &mut r, now, &FailKind::Api { code: "missing_scope".into() }), None);
    for change in [Change::Unread, Change::Added { name: "sand".into(), value: pic("sand") }, Change::Unread] {
        c.changed(&ws("T1"), &change);
        c.get(&ws("T1"), "party");
        assert!(!c.ask(&mut r, now + BACKOFF_MAX * 10), "barred for the run: {change:?}");
    }
    c.forget(&ws("T1"));
    let again = fail_at(&mut c, &mut r, now, &FailKind::Network).expect("asked again later");
    assert_eq!(again - now, RETRY_AFTER);
    c.changed(&ws("T1"), &Change::Unread);
    c.get(&ws("T1"), "party");
    assert!(!c.ask(&mut r, again - Duration::from_secs(1)), "its wait holds");
    assert_eq!(c.tries.get(&ws("T1")), Some(&1), "its run of failures holds");
    c.get(&ws("T1"), "party");
    assert!(c.ask(&mut r, again), "once its wait is over");
}

#[test]
fn a_name_the_list_lacks_reads_it_again_at_most_once_every_fifteen_minutes_per_workspace() {
    let (mut c, mut r, t0) = (Customs::default(), Requests::default(), Instant::now());
    let blob = || vec![("party".to_string(), Custom::Picture("x".into()))];
    listed(&mut c, &mut r, t0, "T1", blob());
    listed(&mut c, &mut r, t0 + REREAD_AFTER / 2, "T2", blob());
    let missing = |c: &Customs, w: &str| assert_eq!(c.get(&ws(w), "sand-cat"), None);
    missing(&c, "T1");
    assert!(!c.ask(&mut r, t0 + Duration::from_secs(1)), "the list is fresh: nothing");
    // Known names never ask, however late.
    c.get(&ws("T1"), "party");
    c.get(&ws("T1"), "30");
    assert!(!c.ask(&mut r, t0 + REREAD_AFTER), "a name it has asks nothing");
    // Fifteen minutes on: one read again, for T1 only (T2's was asked later).
    missing(&c, "T1");
    missing(&c, "T1");
    missing(&c, "T2");
    assert!(c.ask(&mut r, t0 + REREAD_AFTER));
    assert_eq!(asked(&mut r).iter().map(|(_, w)| w.clone()).collect::<Vec<_>>(), [Some(ws("T1"))], "exactly one");
    missing(&c, "T1");
    assert!(!c.ask(&mut r, t0 + REREAD_AFTER + Duration::from_secs(1)), "on its way: not again");
    assert_eq!(c.get(&ws("T1"), "party"), Some(&Custom::Picture("x".into())), "the old list stays meanwhile");
    missing(&c, "T2");
    assert!(c.ask(&mut r, t0 + REREAD_AFTER / 2 + REREAD_AFTER), "T2's own fifteen minutes");
    assert_eq!(asked(&mut r).iter().map(|(_, w)| w.clone()).collect::<Vec<_>>(), [Some(ws("T2"))]);
}

#[test]
fn a_list_read_again_replaces_the_old_one_and_the_next_read_waits_its_fifteen_minutes() {
    let (mut c, mut r, t0) = (Customs::default(), Requests::default(), Instant::now());
    listed(&mut c, &mut r, t0, "T1", vec![("party".into(), Custom::Picture("x".into()))]);
    c.get(&ws("T1"), "sand-cat");
    let at = t0 + REREAD_AFTER;
    assert!(c.ask(&mut r, at));
    let id = asked(&mut r)[0].0;
    assert!(c.answered(id, vec![("sand-cat".into(), Custom::Picture("y".into()))], false));
    assert_eq!(c.get(&ws("T1"), "sand-cat"), Some(&Custom::Picture("y".into())));
    assert_eq!(c.get(&ws("T1"), "party"), None, "replaced, not merged");
    assert!(!c.ask(&mut r, at + REREAD_AFTER - Duration::from_secs(1)), "a second within fifteen minutes: none");
    c.get(&ws("T1"), "other");
    assert!(c.ask(&mut r, at + REREAD_AFTER), "after fifteen minutes, one more");
    assert_eq!(asked(&mut r).len(), 1);
}

#[test]
fn a_list_cut_at_its_cap_is_never_read_again_for_a_name_it_lacks() {
    let (mut c, mut r, t0) = (Customs::default(), Requests::default(), Instant::now());
    c.get(&ws("T1"), "party");
    c.ask(&mut r, t0);
    let id = asked(&mut r)[0].0;
    c.answered(id, Vec::new(), true);
    c.get(&ws("T1"), "sand-cat");
    assert!(!c.ask(&mut r, t0 + REREAD_AFTER * 4));
}

#[test]
fn removing_only_an_alias_live_keeps_the_emoji_a_picture_and_asks_nothing() {
    let (mut c, mut r, now) = (Customs::default(), Requests::default(), Instant::now());
    let pic = Custom::Picture(format!("https://{}/T1/party/abc.png", slakio_core::images::EMOJI_HOSTS[0]));
    listed(&mut c, &mut r, now, "T1", vec![("party".into(), pic.clone()), ("party2".into(), pic.clone())]);
    assert!(c.changed(&ws("T1"), &Change::Removed { names: vec!["party2".into()] }));
    assert_eq!(c.sets[&ws("T1")].get("party2"), None, "the alias went");
    assert_eq!(c.get(&ws("T1"), "party"), Some(&pic), "the emoji the alias named stays a picture");
    assert!(!c.ask(&mut r, now + REREAD_AFTER), "nothing missing on screen: no list asked");
    assert!(asked(&mut r).is_empty());
}
