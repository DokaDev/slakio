use super::*;
use crate::governor::{FakeClock, Limits, network_on, switches, writes_on};
use crate::method::Method;

const ADD: WriteMethod = WriteMethod::ReactionsAdd;
const REMOVE: WriteMethod = WriteMethod::ReactionsRemove;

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

fn cap(r: Result<Admitted, SlackError>) -> bool {
    matches!(r, Err(SlackError::CapReached { .. }))
}

#[test]
fn the_defaults_are_a_small_budget() {
    let l = Limits::default();
    assert_eq!((l.write_per_minute, l.write_per_hour, l.write_per_process), (12, 120, 500));
    assert_eq!((l.lane_write_in_flight, l.write_spacing), (1, Duration::from_millis(250)));
}

#[test]
fn writes_have_a_process_wide_minute_hour_and_run_window_counted_at_admit() {
    rt().block_on(async {
        let (g, clock) = governor(Limits { write_per_minute: 3, write_per_hour: 5, ..quick() });
        let (a, b) = (g.lane(), g.lane());
        // Admitted and dropped unsent: each one still counts.
        drop(g.admit_write(&a, ADD).await.unwrap());
        drop(g.admit_write(&a, REMOVE).await.unwrap());
        drop(g.admit_write(&b, ADD).await.unwrap());
        assert!(cap(g.admit_write(&b, ADD).await), "every workspace together");
        assert!(cap(g.admit_write(&a, REMOVE).await));
        assert_eq!((g.writes_sent(), g.sent()), (3, 3), "counted in the shared totals too");
        clock.advance(WINDOW);
        drop(g.admit_write(&a, ADD).await.unwrap());
        drop(g.admit_write(&b, ADD).await.unwrap());
        assert!(cap(g.admit_write(&a, ADD).await), "the hour holds five");
        // Reads go on meanwhile.
        drop(g.admit_in(&a, Method::ClientCounts, Priority::User).await.unwrap());
        clock.advance(HOUR);
        drop(g.admit_write(&a, ADD).await.unwrap());
        assert_eq!(g.writes_sent(), 6);
        assert!(!g.writes_locked());
    });
}

#[test]
fn a_write_counts_as_the_users_in_the_shared_minute() {
    rt().block_on(async {
        let (g, _) = governor(Limits { per_minute: 4, background_per_minute: 2, ..quick() });
        let lane = g.lane();
        drop(g.admit_write(&lane, ADD).await.unwrap());
        drop(g.admit_write(&lane, ADD).await.unwrap());
        let background = g.admit_in(&lane, Method::ClientCounts, Priority::Background).await;
        assert!(cap(background), "the background share is full of writes");
        drop(g.admit_write(&lane, ADD).await.unwrap());
        drop(g.admit_write(&lane, ADD).await.unwrap());
        assert!(cap(g.admit_write(&lane, ADD).await), "the shared minute is full");
        assert_eq!(g.writes_sent(), 4, "a write the shared caps refuse is not counted");
    });
}

#[test]
fn the_run_write_ceiling_locks_writes_for_the_run() {
    rt().block_on(async {
        let (g, clock) = governor(Limits { write_per_process: 3, ..quick() });
        let lane = g.lane();
        for _ in 0..3 {
            drop(g.admit_write(&lane, ADD).await.unwrap());
        }
        assert!(g.writes_locked(), "reaching the ceiling locks writes");
        assert_eq!(g.admit_write(&lane, REMOVE).await.unwrap_err(), WRITES_LOCKED);
        clock.advance(HOUR * 3);
        assert!(g.switch(false) && g.switch(true));
        assert_eq!(g.admit_write(&lane, ADD).await.unwrap_err(), WRITES_LOCKED, "for the rest of the run");
        assert_eq!(g.writes_open(), Err(WRITES_LOCKED));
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
        for m in [ADD, REMOVE] {
            let e = g.admit_write(&lane, m).await.unwrap_err();
            assert_eq!(e, SlackError::RateLimited { retry_after: Some(Duration::from_secs(5)) }, "{m:?}");
        }
        drop(g.admit_in(&lane, Method::ClientCounts, Priority::User).await.unwrap());
        clock.advance(Duration::from_secs(5));
        drop(g.admit_write(&lane, ADD).await.unwrap());
        // A read paused leaves writes alone.
        g.pause(Method::ConversationsHistory, None);
        assert!(g.admit_in(&lane, Method::ConversationsHistory, Priority::User).await.is_err());
        drop(g.admit_write(&lane, REMOVE).await.unwrap());
        // Refused while paused: not counted.
        g.pause_writes(None);
        assert!(g.admit_write(&lane, ADD).await.is_err());
        assert_eq!(g.writes_sent(), 2);
    });
}

#[test]
fn retry_after_pause_is_capped_at_ten_minutes() {
    rt().block_on(async {
        let (g, clock) = governor(quick());
        let lane = g.lane();
        g.pause_writes(Some(Duration::from_secs(3600)));
        let e = g.admit_write(&lane, ADD).await.unwrap_err();
        assert_eq!(e, SlackError::RateLimited { retry_after: Some(WRITE_PAUSE_MAX) });
        assert_eq!(WRITE_PAUSE_MAX, Duration::from_secs(600));
        clock.advance(WRITE_PAUSE_MAX - Duration::from_secs(1));
        assert!(g.admit_write(&lane, ADD).await.is_err());
        clock.advance(Duration::from_secs(1));
        drop(g.admit_write(&lane, ADD).await.unwrap());
        // Without a Retry-After: the default pause.
        g.pause_writes(None);
        let e = g.admit_write(&lane, ADD).await.unwrap_err();
        assert_eq!(e, SlackError::RateLimited { retry_after: Some(DEFAULT_PAUSE) });
    });
}

#[test]
fn write_lock_refuses_before_counting_and_again_before_sending() {
    rt().block_on(async {
        let (g, _) = governor(quick());
        let lane = g.lane();
        g.lock_writes();
        assert_eq!(g.admit_write(&lane, ADD).await.unwrap_err(), WRITES_LOCKED);
        assert_eq!((g.writes_sent(), g.sent()), (0, 0), "nothing counted");
        // Let through, then locked before it is sent: the second look refuses it.
        let (g, _) = governor(quick());
        let lane = g.lane();
        let admitted = g.admit_write(&lane, ADD).await.unwrap();
        assert_eq!(g.writes_open(), Ok(()));
        g.lock_writes();
        assert_eq!(g.writes_open(), Err(WRITES_LOCKED));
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
        assert_eq!(g.admit_write(&lane, ADD).await.unwrap_err(), WRITES_OFF);
        assert_eq!(g.admit_write(&lane, REMOVE).await.unwrap_err(), WRITES_OFF);
        assert_eq!((g.writes_sent(), g.sent()), (0, 0), "nothing counted");
        assert!(!g.writes_locked(), "switched off, not locked");
        // On again: let through, then switched off before it is sent, the second look refuses it.
        g.set_reactions(true);
        let admitted = g.admit_write(&lane, ADD).await.unwrap();
        assert_eq!(g.writes_open(), Ok(()));
        g.set_reactions(false);
        assert_eq!(g.writes_open(), Err(WRITES_OFF));
        drop(admitted);
        g.set_reactions(true);
        assert_eq!(g.writes_open(), Ok(()));
        assert!(g.admit_write(&lane, ADD).await.is_ok());
        assert_eq!(g.writes_sent(), 2);
        // The lock wins: switched on again, writes stay locked.
        g.lock_writes();
        g.set_reactions(false);
        g.set_reactions(true);
        assert!(g.reactions_on());
        assert_eq!(g.admit_write(&lane, ADD).await.unwrap_err(), WRITES_LOCKED);
        assert_eq!(g.writes_open(), Err(WRITES_LOCKED));
        // Told apart from the lock and from the network switched off.
        assert_ne!(WRITES_OFF.detail(), WRITES_LOCKED.detail());
        assert_eq!(WRITES_OFF.kind(), slakio_core::backend::FailKind::Offline);
    });
}

#[test]
fn with_the_network_off_no_write_is_let_through() {
    rt().block_on(async {
        let g = Governor::new(quick(), Box::new(FakeClock::default()), false);
        let e = g.admit_write(&g.lane(), ADD).await.unwrap_err();
        assert!(matches!(e, SlackError::Offline { .. }), "{e:?}");
        assert_eq!(g.writes_sent(), 0);
    });
}

#[test]
fn one_write_of_a_lane_at_a_time_and_spaced() {
    rt().block_on(async {
        let (g, _) = governor(Limits { write_spacing: Duration::from_millis(100), ..Limits::default() });
        let lane = g.lane();
        let first = g.admit_write(&lane, ADD).await.unwrap();
        let second = tokio::time::timeout(Duration::from_millis(300), g.admit_write(&lane, ADD)).await;
        assert!(second.is_err(), "the lane's one write slot is taken");
        drop(first);
        let started = std::time::Instant::now();
        drop(g.admit_write(&lane, ADD).await.unwrap());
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
        assert_eq!(g.admit_write(&g.lane(), ADD).await.unwrap_err(), WRITES_LOCKED);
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
        assert_eq!(off.admit_write(&off.lane(), ADD).await.unwrap_err(), WRITES_LOCKED);
        assert_eq!(off.writes_sent(), 0);
        let on = run(&[]);
        assert!(!on.writes_locked());
        assert!(on.admit_write(&on.lane(), ADD).await.is_ok());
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
