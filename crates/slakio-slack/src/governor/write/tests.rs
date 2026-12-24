use super::*;
use crate::governor::{FakeClock, Limits, network_on, switches, writes_on};
use crate::method::Method;
use slakio_core::model::ConversationId;
use tokio::time::Instant;

const ADD: WriteMethod = WriteMethod::ReactionsAdd;
const REMOVE: WriteMethod = WriteMethod::ReactionsRemove;
const POST: WriteMethod = WriteMethod::ChatPostMessage;
const DELETE: WriteMethod = WriteMethod::ChatDelete;

/// Limits with no spacing between writes (the fake clock does not move by itself).
fn quick() -> Limits {
    Limits { write_spacing: Duration::ZERO, ..Limits::default() }
}

fn governor(limits: Limits) -> (Arc<Governor>, FakeClock) {
    let clock = FakeClock::default();
    (Governor::new(limits, Box::new(clock.clone()), true), clock)
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

/// A runtime whose clock stands still but for the waits, which pass at once.
fn paused() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build().unwrap()
}

/// A clock that moves with the runtime's (paused) time, so the governor sees the waits pass.
struct Ticking(Instant);

impl crate::governor::Clock for Ticking {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }

    fn wall(&self) -> Duration {
        self.0.elapsed()
    }
}

/// A governor on the runtime's time ([`Ticking`]).
fn ticking(limits: Limits) -> Arc<Governor> {
    Governor::new(limits, Box::new(Ticking(Instant::now())), true)
}

/// Limits with no spacing between posts either.
fn quick_posts() -> Limits {
    Limits { post_conversation_spacing: Duration::ZERO, ..quick() }
}

/// Conversation `c` of workspace `team`.
fn at<'a>(team: &'a str, c: &'a ConversationId) -> Option<PostPlace<'a>> {
    Some(PostPlace { team, conversation: c })
}

fn why(r: Result<Admitted, SlackError>) -> &'static str {
    match r {
        Err(SlackError::CapReached { why }) => why,
        other => panic!("not a cap: {other:?}"),
    }
}

fn cap(r: Result<Admitted, SlackError>) -> bool {
    matches!(r, Err(SlackError::CapReached { .. }))
}

#[test]
fn the_defaults_are_a_small_budget() {
    let l = Limits::default();
    assert_eq!((l.write_per_minute, l.write_per_hour, l.write_per_process), (20, 250, 800));
    assert_eq!((l.reaction_per_minute, l.reaction_per_hour, l.reaction_per_process), (12, 120, 500));
    assert_eq!((l.post_per_minute, l.post_per_hour, l.post_per_process), (10, 150, 400));
    assert_eq!((l.delete_per_minute, l.delete_per_hour, l.delete_per_process), (5, 40, 100));
    assert_eq!((l.post_conversation_spacing, l.post_conversation_queue), (Duration::from_millis(1100), 3));
    assert_eq!((l.lane_write_in_flight, l.write_spacing), (1, Duration::from_millis(250)));
}

#[test]
fn writes_have_a_process_wide_minute_hour_and_run_window_counted_at_admit() {
    rt().block_on(async {
        let (g, clock) = governor(Limits { write_per_minute: 3, write_per_hour: 5, ..quick() });
        let (a, b) = (g.lane(), g.lane());
        // Admitted and dropped unsent: each one still counts.
        drop(g.admit_write(&a, ADD, None).await.unwrap());
        drop(g.admit_write(&a, REMOVE, None).await.unwrap());
        drop(g.admit_write(&b, ADD, None).await.unwrap());
        assert!(cap(g.admit_write(&b, ADD, None).await), "every workspace together");
        assert!(cap(g.admit_write(&a, REMOVE, None).await));
        assert_eq!((g.writes_sent(), g.sent()), (3, 3), "counted in the shared totals too");
        clock.advance(WINDOW);
        drop(g.admit_write(&a, ADD, None).await.unwrap());
        drop(g.admit_write(&b, ADD, None).await.unwrap());
        assert!(cap(g.admit_write(&a, ADD, None).await), "the hour holds five");
        // Reads go on meanwhile.
        drop(g.admit_in(&a, Method::ClientCounts, Priority::User).await.unwrap());
        clock.advance(HOUR);
        drop(g.admit_write(&a, ADD, None).await.unwrap());
        assert_eq!(g.writes_sent(), 6);
        assert!(!g.writes_locked());
    });
}

#[test]
fn a_write_counts_as_the_users_in_the_shared_minute() {
    rt().block_on(async {
        let (g, _) = governor(Limits { per_minute: 4, background_per_minute: 2, ..quick() });
        let lane = g.lane();
        drop(g.admit_write(&lane, ADD, None).await.unwrap());
        drop(g.admit_write(&lane, ADD, None).await.unwrap());
        let background = g.admit_in(&lane, Method::ClientCounts, Priority::Background).await;
        assert!(cap(background), "the background share is full of writes");
        drop(g.admit_write(&lane, ADD, None).await.unwrap());
        drop(g.admit_write(&lane, ADD, None).await.unwrap());
        assert!(cap(g.admit_write(&lane, ADD, None).await), "the shared minute is full");
        assert_eq!(g.writes_sent(), 4, "a write the shared caps refuse is not counted");
    });
}

#[test]
fn the_run_write_ceiling_locks_writes_for_the_run() {
    rt().block_on(async {
        let (g, clock) = governor(Limits { write_per_process: 3, ..quick() });
        let lane = g.lane();
        for _ in 0..3 {
            drop(g.admit_write(&lane, ADD, None).await.unwrap());
        }
        assert!(g.writes_locked(), "reaching the ceiling locks writes");
        assert_eq!(g.admit_write(&lane, REMOVE, None).await.unwrap_err(), WRITES_LOCKED);
        clock.advance(HOUR * 3);
        assert!(g.switch(false) && g.switch(true));
        assert_eq!(g.admit_write(&lane, ADD, None).await.unwrap_err(), WRITES_LOCKED, "for the rest of the run");
        assert_eq!(g.writes_open(ADD), Err(WRITES_LOCKED));
        assert!(g.is_on(), "reads go on");
        drop(g.admit_in(&lane, Method::ClientCounts, Priority::User).await.unwrap());
        assert_eq!(g.writes_sent(), 3);
    });
}

#[test]
fn a_write_429_pauses_both_write_methods_not_reads_and_a_read_429_not_writes() {
    rt().block_on(async {
        let (g, clock) = governor(quick());
        let lane = g.lane();
        g.pause_writes(Some(Duration::from_secs(5)));
        let c = ConversationId::new("C1");
        for (m, place) in [(ADD, None), (REMOVE, None), (POST, at("T1", &c))] {
            let e = g.admit_write(&lane, m, place).await.unwrap_err();
            assert_eq!(e, SlackError::RateLimited { retry_after: Some(Duration::from_secs(5)) }, "{m:?}");
        }
        drop(g.admit_in(&lane, Method::ClientCounts, Priority::User).await.unwrap());
        clock.advance(Duration::from_secs(5));
        drop(g.admit_write(&lane, ADD, None).await.unwrap());
        // A read paused leaves writes alone.
        g.pause(Method::ConversationsHistory, None);
        assert!(g.admit_in(&lane, Method::ConversationsHistory, Priority::User).await.is_err());
        drop(g.admit_write(&lane, REMOVE, None).await.unwrap());
        // Refused while paused: not counted.
        g.pause_writes(None);
        assert!(g.admit_write(&lane, ADD, None).await.is_err());
        assert_eq!(g.writes_sent(), 2);
    });
}

#[test]
fn retry_after_pause_is_capped_at_ten_minutes() {
    rt().block_on(async {
        let (g, clock) = governor(quick());
        let lane = g.lane();
        g.pause_writes(Some(Duration::from_secs(3600)));
        let e = g.admit_write(&lane, ADD, None).await.unwrap_err();
        assert_eq!(e, SlackError::RateLimited { retry_after: Some(WRITE_PAUSE_MAX) });
        assert_eq!(WRITE_PAUSE_MAX, Duration::from_secs(600));
        clock.advance(WRITE_PAUSE_MAX - Duration::from_secs(1));
        assert!(g.admit_write(&lane, ADD, None).await.is_err());
        clock.advance(Duration::from_secs(1));
        drop(g.admit_write(&lane, ADD, None).await.unwrap());
        // Without a Retry-After: the default pause.
        g.pause_writes(None);
        let e = g.admit_write(&lane, ADD, None).await.unwrap_err();
        assert_eq!(e, SlackError::RateLimited { retry_after: Some(DEFAULT_PAUSE) });
    });
}

#[test]
fn write_lock_refuses_before_counting_and_again_before_sending() {
    rt().block_on(async {
        let (g, _) = governor(quick());
        let lane = g.lane();
        g.lock_writes();
        assert_eq!(g.admit_write(&lane, ADD, None).await.unwrap_err(), WRITES_LOCKED);
        assert_eq!((g.writes_sent(), g.sent()), (0, 0), "nothing counted");
        // Let through, then locked before it is sent: the second look refuses it.
        let (g, _) = governor(quick());
        let lane = g.lane();
        let admitted = g.admit_write(&lane, ADD, None).await.unwrap();
        assert_eq!(g.writes_open(ADD), Ok(()));
        g.lock_writes();
        assert_eq!(g.writes_open(ADD), Err(WRITES_LOCKED));
        drop(admitted);
    });
}

#[test]
fn reactions_switched_off_refuse_before_counting_and_again_before_sending_until_on() {
    rt().block_on(async {
        let (g, _) = governor(quick());
        let lane = g.lane();
        assert!(g.reactions_on(), "on unless switched off");
        g.set_reactions(false);
        assert!(!g.reactions_on());
        assert_eq!(g.admit_write(&lane, ADD, None).await.unwrap_err(), WRITES_OFF);
        assert_eq!(g.admit_write(&lane, REMOVE, None).await.unwrap_err(), WRITES_OFF);
        assert_eq!((g.writes_sent(), g.sent()), (0, 0), "nothing counted");
        assert!(!g.writes_locked(), "switched off, not locked");
        // On again: let through, then switched off before it is sent, the second look refuses it.
        g.set_reactions(true);
        let admitted = g.admit_write(&lane, ADD, None).await.unwrap();
        assert_eq!(g.writes_open(ADD), Ok(()));
        g.set_reactions(false);
        assert_eq!(g.writes_open(ADD), Err(WRITES_OFF));
        drop(admitted);
        g.set_reactions(true);
        assert_eq!(g.writes_open(ADD), Ok(()));
        assert!(g.admit_write(&lane, ADD, None).await.is_ok());
        assert_eq!(g.writes_sent(), 2);
        // The lock wins: switched on again, writes stay locked.
        g.lock_writes();
        g.set_reactions(false);
        g.set_reactions(true);
        assert!(g.reactions_on());
        assert_eq!(g.admit_write(&lane, ADD, None).await.unwrap_err(), WRITES_LOCKED);
        assert_eq!(g.writes_open(ADD), Err(WRITES_LOCKED));
        // Told apart from the lock and from the network switched off.
        assert_ne!(WRITES_OFF.detail(), WRITES_LOCKED.detail());
        assert_eq!(WRITES_OFF.kind(), slakio_core::backend::FailKind::Offline);
    });
}

#[test]
fn with_the_network_off_no_write_is_let_through() {
    rt().block_on(async {
        let g = Governor::new(quick(), Box::new(FakeClock::default()), false);
        let e = g.admit_write(&g.lane(), ADD, None).await.unwrap_err();
        assert!(matches!(e, SlackError::Offline { .. }), "{e:?}");
        assert_eq!(g.writes_sent(), 0);
    });
}

#[test]
fn one_write_of_a_lane_at_a_time_and_spaced() {
    rt().block_on(async {
        let (g, _) = governor(Limits { write_spacing: Duration::from_millis(100), ..Limits::default() });
        let lane = g.lane();
        let first = g.admit_write(&lane, ADD, None).await.unwrap();
        let second = tokio::time::timeout(Duration::from_millis(300), g.admit_write(&lane, ADD, None)).await;
        assert!(second.is_err(), "the lane's one write slot is taken");
        drop(first);
        let started = std::time::Instant::now();
        drop(g.admit_write(&lane, ADD, None).await.unwrap());
        assert!(started.elapsed() >= Duration::from_millis(90), "spaced from the one before");
    });
}

#[test]
fn slakio_writes_off_locks_writes_and_a_typo_is_an_error() {
    assert_eq!(writes_on(None), Ok(true));
    assert_eq!(writes_on(Some("on")), Ok(true));
    assert_eq!(writes_on(Some("")), Ok(true));
    assert_eq!(writes_on(Some("off")), Ok(false));
    assert_eq!(writes_on(Some("OFF")), Ok(false));
    for bad in ["0", "no", "false", "of"] {
        let e = writes_on(Some(bad)).unwrap_err();
        assert!(e.contains("SLAKIO_WRITES") && e.contains("not understood"), "{e}");
    }
    // Both switches read together; either one not understood is an error.
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| std::ffi::OsString::from(v))
    };
    assert_eq!(switches(env(&[]), "on"), Ok((true, true)));
    assert_eq!(switches(env(&[("SLAKIO_WRITES", "off")]), "on"), Ok((true, false)));
    assert!(switches(env(&[("SLAKIO_WRITES", "maybe")]), "on").is_err());
    assert!(switches(env(&[("SLAKIO_NETWORK", "maybe")]), "on").is_err());
    assert_eq!(network_on(None, "on"), Ok(true));
    // `off` locks writes for the run, and nothing in the program lifts it.
    rt().block_on(async {
        let (g, _) = governor(quick());
        if !writes_on(Some("off")).unwrap() {
            g.lock_writes();
        }
        assert!(g.switch(true));
        assert_eq!(g.admit_write(&g.lane(), ADD, None).await.unwrap_err(), WRITES_LOCKED);
    });
}

#[test]
fn slakio_writes_off_in_the_environment_locks_the_run_s_governor() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| std::ffi::OsString::from(v))
    };
    rt().block_on(async {
        let run =
            |pairs| Governor::for_run(quick(), Box::new(FakeClock::default()), switches(env(pairs), "on").unwrap());
        let off = run(&[("SLAKIO_WRITES", "off")]);
        assert!(off.writes_locked() && off.is_on(), "writes locked, reads not");
        assert_eq!(off.admit_write(&off.lane(), ADD, None).await.unwrap_err(), WRITES_LOCKED);
        let c = ConversationId::new("C1");
        assert_eq!(off.admit_write(&off.lane(), POST, at("T1", &c)).await.unwrap_err(), WRITES_LOCKED);
        assert_eq!(off.writes_open(POST), Err(WRITES_LOCKED));
        assert_eq!(off.writes_sent(), 0);
        let on = run(&[]);
        assert!(!on.writes_locked());
        assert!(on.admit_write(&on.lane(), ADD, None).await.is_ok());
        let no_network = run(&[("SLAKIO_NETWORK", "off")]);
        assert!(!no_network.is_on() && !no_network.writes_locked());
    });
}

#[cfg(unix)]
#[test]
fn a_switch_that_is_not_text_is_an_error_not_unset() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    for name in ["SLAKIO_WRITES", "SLAKIO_NETWORK"] {
        let env = |k: &str| (k == name).then(|| OsString::from_vec(b"of\xfff".to_vec()));
        let e = switches(env, "on").unwrap_err();
        assert!(e.contains(name) && e.contains("not text"), "{e}");
    }
}

#[test]
fn posts_have_their_own_minute_hour_and_run_windows_counted_at_admit() {
    rt().block_on(async {
        let limits = Limits { post_per_minute: 2, post_per_hour: 3, post_per_process: 4, ..quick_posts() };
        let (g, clock) = governor(limits);
        let (lane, c) = (g.lane(), ConversationId::new("C1"));
        // Admitted and dropped unsent: each one still counts.
        drop(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap());
        drop(g.admit_write(&lane, POST, at("T2", &c)).await.unwrap());
        assert_eq!(why(g.admit_write(&lane, POST, at("T1", &c)).await), "the per-minute message cap is reached");
        drop(g.admit_write(&lane, ADD, None).await.unwrap());
        assert_eq!((g.writes_sent(), g.sent()), (3, 3), "a post refused is not counted");
        clock.advance(WINDOW);
        drop(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap());
        assert_eq!(why(g.admit_write(&lane, POST, at("T1", &c)).await), "the hourly message budget is reached");
        clock.advance(HOUR);
        drop(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap());
        assert!(g.posts_locked() && !g.writes_locked(), "the fourth post reaches the run's ceiling");
        assert_eq!(why(g.admit_write(&lane, POST, at("T1", &c)).await), POST_RUN_REACHED);
        assert_eq!(g.writes_sent(), 5);
        // A post without a place is never let through.
        let e = g.admit_write(&lane, POST, None).await.unwrap_err();
        assert!(matches!(e, SlackError::NotAllowed { .. }), "{e:?}");
        assert_eq!(g.writes_sent(), 5);
    });
}

#[test]
fn raising_the_shared_windows_does_not_raise_the_reaction_ceilings() {
    rt().block_on(async {
        let wide = Limits {
            write_per_minute: 1_000,
            write_per_hour: 10_000,
            write_per_process: 100_000,
            per_minute: 10_000,
            per_hour: 100_000,
            per_process: 1_000_000,
            ..quick_posts()
        };
        let (g, clock) = governor(wide);
        let (lane, c) = (g.lane(), ConversationId::new("C1"));
        for _ in 0..12 {
            drop(g.admit_write(&lane, ADD, None).await.unwrap());
        }
        assert_eq!(why(g.admit_write(&lane, REMOVE, None).await), "the per-minute reaction cap is reached");
        for _ in 1..10 {
            clock.advance(WINDOW);
            for _ in 0..12 {
                drop(g.admit_write(&lane, ADD, None).await.unwrap());
            }
        }
        clock.advance(WINDOW);
        assert_eq!(why(g.admit_write(&lane, ADD, None).await), "the hourly reaction budget is reached");
        while g.writes_sent() < 500 {
            clock.advance(HOUR);
            for _ in 0..12.min(500 - g.writes_sent()) {
                drop(g.admit_write(&lane, ADD, None).await.unwrap());
            }
        }
        clock.advance(HOUR);
        assert_eq!(why(g.admit_write(&lane, ADD, None).await), REACTION_RUN_REACHED);
        assert_eq!(g.writes_open(REMOVE), Err(SlackError::CapReached { why: REACTION_RUN_REACHED }));
        assert!(!g.writes_locked() && !g.posts_locked(), "reactions locked, nothing else");
        drop(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap());
        assert_eq!(g.writes_sent(), 501);
    });
}

#[test]
fn the_spacing_is_keyed_by_team_and_conversation() {
    paused().block_on(async {
        let g = ticking(quick());
        let lane = g.lane();
        let (c1, c2) = (ConversationId::new("C1"), ConversationId::new("C2"));
        let start = Instant::now();
        drop(g.admit_write(&lane, POST, at("T1", &c1)).await.unwrap());
        drop(g.admit_write(&lane, POST, at("T2", &c1)).await.unwrap());
        drop(g.admit_write(&lane, POST, at("T1", &c2)).await.unwrap());
        assert_eq!(start.elapsed(), Duration::ZERO, "three places, none waits");
        drop(g.admit_write(&lane, POST, at("T1", &c1)).await.unwrap());
        assert_eq!(start.elapsed(), Duration::from_millis(1100), "the same place waits");
    });
}

#[test]
fn posts_to_one_conversation_are_spaced_1100ms_and_a_fourth_waiting_is_refused() {
    paused().block_on(async {
        let g = ticking(quick());
        let (lane, c) = (g.lane(), ConversationId::new("C1"));
        let start = Instant::now();
        drop(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap());
        assert_eq!(start.elapsed(), Duration::ZERO, "the first goes at once");
        let post = || async {
            let r = g.admit_write(&lane, POST, at("T1", &c)).await.map(drop);
            (r, start.elapsed())
        };
        let (a, b, c3, d) = tokio::join!(post(), post(), post(), post());
        let ms = Duration::from_millis;
        assert_eq!(a, (Ok(()), ms(1100)), "the first of the run set the next turn");
        assert_eq!(b, (Ok(()), ms(2200)));
        assert_eq!(c3, (Ok(()), ms(3300)));
        let (refused, when) = d;
        assert!(matches!(refused, Err(SlackError::CapReached { .. })), "{refused:?}");
        assert_eq!(when, Duration::ZERO, "refused at once");
        assert_eq!((g.writes_sent(), g.sent()), (4, 4), "the fourth waiting is not counted");
        // The queue is free again.
        drop(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap());
        assert_eq!(start.elapsed(), ms(4400));
    });
}

/// A post waiting for its turn while `then` happens: what became of it, and when.
async fn waiting_while(then: fn(&Governor)) -> (Result<(), SlackError>, Duration, u32) {
    let g = ticking(quick());
    let (lane, c) = (g.lane(), ConversationId::new("C1"));
    drop(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap());
    let start = Instant::now();
    let (r, ()) = tokio::join!(async { g.admit_write(&lane, POST, at("T1", &c)).await.map(drop) }, async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        then(&g);
    });
    (r, start.elapsed(), g.writes_sent())
}

#[test]
fn a_post_waiting_in_the_queue_is_refused_not_sent_after_messages_off_sign_out_or_net_off() {
    paused().block_on(async {
        let full = Duration::from_millis(1100);
        let (r, when, sent) = waiting_while(|g| g.set_messages(false)).await;
        assert_eq!((r, when, sent), (Err(MESSAGES_OFF), full, 2), "refused after its wait");
        let (r, when, _) = waiting_while(|g| g.lock_writes()).await;
        assert_eq!((r, when), (Err(WRITES_LOCKED), full));
        let (r, _, _) = waiting_while(|g| g.lock_posts()).await;
        assert_eq!(r, Err(SlackError::CapReached { why: POST_RUN_REACHED }));
        let (r, _, _) = waiting_while(|g| g.pause_writes(None)).await;
        assert!(matches!(r, Err(SlackError::RateLimited { .. })), "{r:?}");
        let (r, when, _) = waiting_while(|g| g.stop()).await;
        assert!(matches!(r, Err(SlackError::Offline { .. })), "{r:?}");
        assert_eq!(when, Duration::from_millis(500), "the network off ends the wait");
        // Nothing switched: it goes after its wait.
        let (r, when, _) = waiting_while(|_| {}).await;
        assert_eq!((r, when), (Ok(()), full));
    });
}

#[test]
fn the_post_run_ceiling_locks_posts_not_reactions() {
    rt().block_on(async {
        let (g, clock) = governor(Limits { post_per_process: 2, ..quick_posts() });
        let (lane, c) = (g.lane(), ConversationId::new("C1"));
        assert!(!g.posts_locked());
        drop(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap());
        drop(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap());
        assert!(g.posts_locked() && !g.writes_locked());
        assert_eq!(why(g.admit_write(&lane, POST, at("T1", &c)).await), POST_RUN_REACHED);
        assert_eq!(g.writes_open(POST), Err(SlackError::CapReached { why: POST_RUN_REACHED }));
        assert_eq!(g.writes_open(ADD), Ok(()));
        drop(g.admit_write(&lane, ADD, None).await.unwrap());
        // Nothing unlocks it: not the messages switch, not time.
        g.set_messages(false);
        g.set_messages(true);
        clock.advance(HOUR * 3);
        assert_eq!(why(g.admit_write(&lane, POST, at("T1", &c)).await), POST_RUN_REACHED);
        assert_eq!(g.writes_sent(), 3);
    });
}

#[test]
fn messages_off_refuses_new_and_queued_posts_and_lets_one_in_flight_finish() {
    paused().block_on(async {
        let (g, _) = governor(quick());
        let (lane, c) = (g.lane(), ConversationId::new("C1"));
        assert!(g.messages_on(), "on unless switched off");
        let in_flight = g.admit_write(&lane, POST, at("T1", &c)).await.unwrap();
        assert_eq!(g.writes_open(POST), Ok(()));
        // Switched off while one waits behind the one in flight; the one in flight is not taken
        // back: it finishes and gives its slots back, and the one waiting is then refused.
        let (queued, ()) = tokio::join!(async { g.admit_write(&lane, POST, at("T1", &c)).await.map(drop) }, async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            g.set_messages(false);
            assert_eq!(g.writes_open(POST), Err(MESSAGES_OFF), "the last look refuses one not yet sent");
            tokio::time::sleep(Duration::from_millis(100)).await;
            drop(in_flight);
        });
        assert_eq!(queued, Err(MESSAGES_OFF), "the one waiting is never let through");
        assert!(!g.messages_on());
        assert_eq!(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap_err(), MESSAGES_OFF);
        assert_eq!(g.writes_sent(), 2, "a new one refused is not counted");
        g.set_messages(true);
        drop(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap());
        assert_eq!(g.writes_sent(), 3);
    });
}

#[test]
fn reactions_off_does_not_stop_posts_and_messages_off_does_not_stop_reactions() {
    rt().block_on(async {
        let (g, _) = governor(quick_posts());
        let (lane, c) = (g.lane(), ConversationId::new("C1"));
        g.set_reactions(false);
        assert_eq!(g.admit_write(&lane, ADD, None).await.unwrap_err(), WRITES_OFF);
        assert_eq!(g.writes_open(ADD), Err(WRITES_OFF));
        assert_eq!(g.writes_open(POST), Ok(()));
        drop(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap());
        assert!(g.messages_on());
        g.set_reactions(true);
        g.set_messages(false);
        assert_eq!(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap_err(), MESSAGES_OFF);
        assert_eq!(g.writes_open(POST), Err(MESSAGES_OFF));
        assert_eq!(g.writes_open(REMOVE), Ok(()));
        drop(g.admit_write(&lane, REMOVE, None).await.unwrap());
        assert!(g.reactions_on());
        assert_eq!(g.writes_sent(), 2);
        assert_ne!(MESSAGES_OFF.detail(), WRITES_OFF.detail());
    });
}

#[test]
fn posts_to_one_conversation_leave_1100ms_apart_even_behind_a_busy_lane() {
    paused().block_on(async {
        let g = ticking(quick());
        let (lane, c) = (g.lane(), ConversationId::new("C1"));
        let start = Instant::now();
        // A slow write (a reaction) holds the lane's one write slot for 3 s.
        let held = g.admit_write(&lane, ADD, None).await.unwrap();
        let busy = async {
            tokio::time::sleep(Duration::from_secs(3)).await;
            drop(held);
        };
        // Two posts to one conversation, the second 300 ms after the first: each is let out
        // (and sent at once) when the governor admits it.
        let post = |after: u64| {
            let (g, lane, c) = (&g, &lane, &c);
            async move {
                tokio::time::sleep(Duration::from_millis(after)).await;
                let admitted = g.admit_write(lane, POST, at("T1", c)).await.unwrap();
                let out = start.elapsed();
                drop(admitted);
                out
            }
        };
        let ((), first, second) = tokio::join!(busy, post(0), post(300));
        assert_eq!(first, Duration::from_secs(3), "the first goes when the lane is free");
        assert!(second >= first + Duration::from_millis(1100), "{first:?} then {second:?}");
    });
}

#[test]
fn deletions_have_their_own_minute_hour_and_run_windows_and_take_no_other_kinds() {
    rt().block_on(async {
        let limits = Limits { delete_per_minute: 2, delete_per_hour: 3, delete_per_process: 4, ..quick_posts() };
        let (g, clock) = governor(limits);
        let (lane, c) = (g.lane(), ConversationId::new("C1"));
        let delete = || async { g.admit_write(&lane, DELETE, at("T1", &c)).await };
        drop(delete().await.unwrap());
        drop(delete().await.unwrap());
        assert_eq!(why(delete().await), "the per-minute deletion cap is reached");
        // The other kinds go on, and none of theirs counted as a deletion.
        drop(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap());
        drop(g.admit_write(&lane, ADD, None).await.unwrap());
        assert_eq!(g.writes_sent(), 4, "one refused is not counted");
        clock.advance(WINDOW);
        drop(delete().await.unwrap());
        assert_eq!(why(delete().await), "the hourly deletion budget is reached");
        clock.advance(HOUR);
        drop(delete().await.unwrap());
        clock.advance(HOUR * 3);
        assert_eq!(why(delete().await), DELETE_RUN_REACHED, "for the run, whatever the time");
        assert_eq!(g.writes_open(DELETE), Err(SlackError::CapReached { why: DELETE_RUN_REACHED }));
        assert!(!g.posts_locked() && !g.writes_locked());
        assert_eq!((g.writes_open(POST), g.writes_open(ADD)), (Ok(()), Ok(())));
    });
}

#[test]
fn a_deletion_stands_under_the_shared_windows_the_lock_the_messages_switch_and_the_pause() {
    rt().block_on(async {
        let (g, clock) = governor(Limits { write_per_minute: 2, ..quick_posts() });
        let (lane, c) = (g.lane(), ConversationId::new("C1"));
        let delete = || async { g.admit_write(&lane, DELETE, at("T1", &c)).await.map(drop) };
        drop(g.admit_write(&lane, POST, at("T1", &c)).await.unwrap());
        delete().await.unwrap();
        assert_eq!(delete().await, Err(SlackError::CapReached { why: "the per-minute write cap is reached" }));
        clock.advance(WINDOW);
        g.set_reactions(false);
        assert_eq!(g.writes_open(DELETE), Ok(()), "the reactions switch is not a deletion's");
        g.set_messages(false);
        assert_eq!((delete().await, g.writes_open(DELETE)), (Err(MESSAGES_OFF), Err(MESSAGES_OFF)));
        g.set_messages(true);
        g.pause_writes(Some(Duration::from_secs(5)));
        assert!(matches!(delete().await, Err(SlackError::RateLimited { .. })));
        clock.advance(Duration::from_secs(5));
        delete().await.unwrap();
        g.lock_writes();
        g.set_messages(true);
        assert_eq!((delete().await, g.writes_open(DELETE)), (Err(WRITES_LOCKED), Err(WRITES_LOCKED)));
        assert_eq!(g.writes_sent(), 3);
    });
}
