//! The circuit breaker and the rate-limit windows.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::sync::Arc;
use std::time::Duration;

use axon_core::{Clock as _, ManualClock, ProviderCredentialId};
use axon_router::{CircuitBreaker, KeyIdentity, RateLimitTracker, RateLimitWindow};
use time::OffsetDateTime;

fn t0() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap()
}

fn key_id(n: u128) -> KeyIdentity {
    let id = format!("00000000-0000-7000-8000-{n:012}");
    KeyIdentity::Credential {
        id: id.parse::<ProviderCredentialId>().unwrap(),
        revision: 1,
    }
}

fn fail(breaker: &CircuitBreaker, key: &KeyIdentity, model: &str) {
    breaker.admit(key, model).unwrap().transient_failure();
}

fn step(clock: &ManualClock, seconds: i64) {
    clock.advance(time::Duration::seconds(seconds));
}

#[test]
fn circuit_breaker_transitions_backoff_single_trial_and_cancel_recovery() {
    let manual = ManualClock::new(t0());
    let breaker = CircuitBreaker::new(Arc::new(manual.clone()));
    let key = key_id(1);
    let model = "m";

    // Four failures within 60 s keep the circuit closed.
    for _ in 0..4 {
        fail(&breaker, &key, model);
    }
    assert!(breaker.admit(&key, model).is_ok());
    // An answer resets the count (a 404, a 429 or a refused key included).
    breaker.admit(&key, model).unwrap().answered();
    for _ in 0..4 {
        fail(&breaker, &key, model);
    }
    assert!(breaker.admit(&key, model).is_ok());

    // Failures more than 60 s apart prune the expired ones and never open it.
    let spaced = key_id(2);
    for _ in 0..4 {
        fail(&breaker, &spaced, model);
        step(&manual, 61);
    }
    assert!(breaker.admit(&spaced, model).is_ok());

    // Five consecutive failures within 60 s open the circuit for 30 s.
    let opening = key_id(3);
    for _ in 0..5 {
        fail(&breaker, &opening, model);
    }
    assert_eq!(
        breaker.admit(&opening, model).unwrap_err(),
        Duration::from_secs(30)
    );
    step(&manual, 10);
    assert_eq!(
        breaker.admit(&opening, model).unwrap_err(),
        Duration::from_secs(20)
    );
    step(&manual, 19);
    assert_eq!(
        breaker.admit(&opening, model).unwrap_err(),
        Duration::from_secs(1)
    );
    step(&manual, 1);

    // At open_until exactly one caller gets the trial; a concurrent second caller waits 1 s.
    let trial = breaker.admit(&opening, model).unwrap();
    assert_eq!(
        breaker.admit(&opening, model).unwrap_err(),
        Duration::from_secs(1)
    );
    // Dropping the trial without a result releases half-open for the next caller.
    drop(trial);
    let trial = breaker.admit(&opening, model).unwrap();
    assert_eq!(
        breaker.admit(&opening, model).unwrap_err(),
        Duration::from_secs(1)
    );

    // Trial failures double the wait up to 5 minutes.
    trial.transient_failure();
    let mut expected: u64 = 60;
    for _ in 0..4 {
        assert_eq!(
            breaker.admit(&opening, model).unwrap_err(),
            Duration::from_secs(expected),
            "wait {expected}"
        );
        step(&manual, expected.cast_signed());
        let trial = breaker.admit(&opening, model).unwrap();
        trial.transient_failure();
        expected = (expected * 2).min(300);
    }
    assert_eq!(expected, 300);
    assert_eq!(
        breaker.admit(&opening, model).unwrap_err(),
        Duration::from_secs(300)
    );
    step(&manual, 300);

    // A trial success closes the circuit and resets the consecutive failures.
    breaker.admit(&opening, model).unwrap().answered();
    assert!(breaker.admit(&opening, model).is_ok());
    for _ in 0..4 {
        fail(&breaker, &opening, model);
    }
    assert!(breaker.admit(&opening, model).is_ok());

    // Different (key, model) pairs are isolated.
    let other_key = key_id(4);
    assert!(breaker.admit(&other_key, model).is_ok());
    assert!(breaker.admit(&opening, "other-model").is_ok());
}

#[test]
fn late_results_do_not_move_the_circuit() {
    let manual = ManualClock::new(t0());
    let breaker = CircuitBreaker::new(Arc::new(manual.clone()));
    let key = key_id(1);
    let model = "m";
    let permits: Vec<_> = (0..10)
        .map(|_| breaker.admit(&key, model).unwrap())
        .collect();
    let mut permits = permits.into_iter();
    for _ in 0..5 {
        permits.next().unwrap().transient_failure();
    }
    let late: Vec<_> = permits.collect();
    assert_eq!(
        breaker.admit(&key, model).unwrap_err(),
        Duration::from_secs(30)
    );
    // Late answers and failures of the old generation change nothing.
    let mut late = late.into_iter();
    late.next().unwrap().answered();
    late.next().unwrap().answered();
    for permit in late {
        permit.transient_failure();
    }
    assert_eq!(
        breaker.admit(&key, model).unwrap_err(),
        Duration::from_secs(30)
    );
    step(&manual, 10);
    assert_eq!(
        breaker.admit(&key, model).unwrap_err(),
        Duration::from_secs(20)
    );

    // Also while a trial runs.
    step(&manual, 20);
    let trial = breaker.admit(&key, model).unwrap();
    let other = key_id(2);
    let old: Vec<_> = (0..10)
        .map(|_| breaker.admit(&other, model).unwrap())
        .collect();
    let mut old = old.into_iter();
    for _ in 0..5 {
        old.next().unwrap().transient_failure();
    }
    for permit in old {
        permit.answered();
    }
    assert_eq!(
        breaker.admit(&other, model).unwrap_err(),
        Duration::from_secs(30)
    );
    // The trial of the first circuit is still running.
    assert_eq!(
        breaker.admit(&key, model).unwrap_err(),
        Duration::from_secs(1)
    );
    trial.answered();
    assert!(breaker.admit(&key, model).is_ok());
}

#[test]
fn circuit_and_window_maps_stay_bounded() {
    let manual = ManualClock::new(t0());
    let breaker = CircuitBreaker::with_max_entries(Arc::new(manual.clone()), 3);
    let key = key_id(1);

    fail(&breaker, &key, "m0");
    assert_eq!(breaker.entry_count(), 1);
    step(&manual, 61);
    fail(&breaker, &key, "m1");
    assert_eq!(breaker.entry_count(), 1, "the expired closed entry went");

    // An open circuit survives the pruning of expired ones.
    for _ in 0..4 {
        fail(&breaker, &key, "m1");
    }
    assert_eq!(breaker.entry_count(), 1);
    assert!(breaker.admit(&key, "m1").is_err());
    step(&manual, 331);
    fail(&breaker, &key, "m2");
    assert_eq!(breaker.entry_count(), 1, "the stale open circuit went");
    assert!(breaker.admit(&key, "m1").is_ok());

    // Past the cap the entry with the oldest failure goes.
    for model in ["a", "b", "c", "d"] {
        step(&manual, 1);
        for _ in 0..5 {
            fail(&breaker, &key, model);
        }
        assert!(breaker.entry_count() <= 3, "{model}");
    }
    assert_eq!(breaker.entry_count(), 3);
    // "a" had the oldest failure and was evicted; "b", "c" and "d" are still open.
    assert!(breaker.admit(&key, "a").is_ok());
    assert!(breaker.admit(&key, "b").is_err());
    assert!(breaker.admit(&key, "c").is_err());
    assert!(breaker.admit(&key, "d").is_err());

    let tracker = RateLimitTracker::with_max_entries(Arc::new(manual.clone()), 3);
    for n in 0..4 {
        tracker.record_rate_limited(key_id(10 + n), Some(Duration::from_secs(30)), None);
        assert!(tracker.entry_count() <= 3, "{n}");
    }
    assert_eq!(tracker.entry_count(), 3);

    // Passed windows go at the next write.
    let windows = RateLimitTracker::new(Arc::new(manual.clone()));
    let base = manual.now();
    windows.record_window(
        key_id(20),
        RateLimitWindow {
            remaining_requests: Some(0),
            reset_requests_at: Some(base + time::Duration::seconds(5)),
            ..RateLimitWindow::default()
        },
    );
    assert!(windows.wait_for(&key_id(20)).is_some());
    assert_eq!(windows.entry_count(), 1);
    step(&manual, 6);
    windows.record_window(key_id(21), RateLimitWindow::default());
    assert_eq!(windows.entry_count(), 0);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one test exercises every rule of the rate-limit windows"
)]
fn rate_limit_tracker_blocks_until_reset_for_retry_after_and_zero_remaining() {
    let manual = ManualClock::new(t0());
    let tracker = RateLimitTracker::new(Arc::new(manual.clone()));
    let key = key_id(1);

    // Zero remaining requests with a future reset blocks until the reset.
    tracker.record_window(
        key.clone(),
        RateLimitWindow {
            remaining_requests: Some(0),
            reset_requests_at: Some(t0() + time::Duration::seconds(10)),
            ..RateLimitWindow::default()
        },
    );
    assert_eq!(tracker.wait_for(&key), Some(Duration::from_secs(10)));
    step(&manual, 4);
    assert_eq!(tracker.wait_for(&key), Some(Duration::from_secs(6)));
    step(&manual, 6);
    assert_eq!(tracker.wait_for(&key), None);

    // Zero remaining tokens with a future reset blocks until the reset.
    let tokens = key_id(2);
    tracker.record_window(
        tokens.clone(),
        RateLimitWindow {
            remaining_tokens: Some(0),
            reset_tokens_at: Some(manual.now() + time::Duration::seconds(20)),
            ..RateLimitWindow::default()
        },
    );
    assert_eq!(tracker.wait_for(&tokens), Some(Duration::from_secs(20)));
    step(&manual, 20);
    assert_eq!(tracker.wait_for(&tokens), None);

    // retry_after blocks for its wait; without one and no future reset nothing blocks.
    let limited = key_id(3);
    tracker.record_rate_limited(limited.clone(), Some(Duration::from_secs(12)), None);
    assert_eq!(tracker.wait_for(&limited), Some(Duration::from_secs(12)));
    step(&manual, 5);
    assert_eq!(tracker.wait_for(&limited), Some(Duration::from_secs(7)));
    step(&manual, 7);
    assert_eq!(tracker.wait_for(&limited), None);
    let bare = key_id(4);
    tracker.record_rate_limited(bare.clone(), None, None);
    assert_eq!(tracker.wait_for(&bare), None);

    // Both limits active returns the longer wait; different keys are isolated.
    let now = manual.now();
    let both = key_id(5);
    tracker.record_window(
        both.clone(),
        RateLimitWindow {
            remaining_requests: Some(0),
            reset_requests_at: Some(now + time::Duration::seconds(20)),
            remaining_tokens: Some(0),
            reset_tokens_at: Some(now + time::Duration::seconds(35)),
        },
    );
    assert_eq!(tracker.wait_for(&both), Some(Duration::from_secs(35)));
    assert_eq!(tracker.wait_for(&key_id(6)), None);

    // A used-up token limit survives a report with request headers alone, and the reverse.
    let split = key_id(7);
    tracker.record_window(
        split.clone(),
        RateLimitWindow {
            remaining_tokens: Some(0),
            reset_tokens_at: Some(now + time::Duration::seconds(30)),
            ..RateLimitWindow::default()
        },
    );
    tracker.record_window(
        split.clone(),
        RateLimitWindow {
            remaining_requests: Some(5),
            reset_requests_at: Some(now + time::Duration::seconds(5)),
            ..RateLimitWindow::default()
        },
    );
    assert_eq!(tracker.wait_for(&split), Some(Duration::from_secs(30)));

    let reverse = key_id(8);
    tracker.record_window(
        reverse.clone(),
        RateLimitWindow {
            remaining_requests: Some(0),
            reset_requests_at: Some(now + time::Duration::seconds(20)),
            ..RateLimitWindow::default()
        },
    );
    tracker.record_window(
        reverse.clone(),
        RateLimitWindow {
            remaining_tokens: Some(4),
            reset_tokens_at: Some(now + time::Duration::seconds(3)),
            ..RateLimitWindow::default()
        },
    );
    assert_eq!(tracker.wait_for(&reverse), Some(Duration::from_secs(20)));

    // A report on the same dimension replaces it.
    tracker.record_window(
        split.clone(),
        RateLimitWindow {
            remaining_tokens: Some(10),
            reset_tokens_at: None,
            ..RateLimitWindow::default()
        },
    );
    assert_eq!(tracker.wait_for(&split), None);

    // A report after a retry_after does not end that wait.
    let held = key_id(9);
    tracker.record_rate_limited(held.clone(), Some(Duration::from_secs(12)), None);
    tracker.record_window(
        held.clone(),
        RateLimitWindow {
            remaining_requests: Some(5),
            reset_requests_at: Some(now + time::Duration::seconds(3)),
            ..RateLimitWindow::default()
        },
    );
    assert_eq!(tracker.wait_for(&held), Some(Duration::from_secs(12)));
}

#[test]
fn half_open_trial_survives_pruning_and_old_generations_stay_dead() {
    let manual = ManualClock::new(t0());
    let breaker = CircuitBreaker::new(Arc::new(manual.clone()));
    let key = key_id(1);
    let model = "m";
    let permits: Vec<_> = (0..10)
        .map(|_| breaker.admit(&key, model).unwrap())
        .collect();
    let mut permits = permits.into_iter();
    for _ in 0..5 {
        permits.next().unwrap().transient_failure();
    }
    let old: Vec<_> = permits.collect();
    step(&manual, 30);
    breaker.admit(&key, model).unwrap().answered();
    // The closed entry was answered and its generation moved; old permits change nothing.
    for permit in old {
        permit.transient_failure();
    }
    for _ in 0..4 {
        breaker.admit(&key, model).unwrap().transient_failure();
    }
    assert!(breaker.admit(&key, model).is_ok());

    // A half-open trial is never pruned while it runs, however long it takes.
    let second = key_id(2);
    for _ in 0..5 {
        fail(&breaker, &second, model);
    }
    step(&manual, 30);
    let trial = breaker.admit(&second, model).unwrap();
    step(&manual, 400);
    assert_eq!(
        breaker.admit(&second, model).unwrap_err(),
        Duration::from_secs(1)
    );
    trial.answered();
    assert!(breaker.admit(&second, model).is_ok());
}

#[test]
fn an_answer_does_not_hide_the_failures_of_overlapping_calls() {
    let manual = ManualClock::new(t0());
    let breaker = CircuitBreaker::new(Arc::new(manual.clone()));
    let key = key_id(1);
    fail(&breaker, &key, "m");
    let mut running: Vec<_> = (0..6).map(|_| breaker.admit(&key, "m").unwrap()).collect();
    running.pop().unwrap().answered();
    for permit in running {
        permit.transient_failure();
    }
    assert_eq!(
        breaker.admit(&key, "m").unwrap_err(),
        Duration::from_secs(30)
    );
}

#[test]
fn failures_of_calls_that_outlive_their_circuit_entry_still_count() {
    let manual = ManualClock::new(t0());
    let breaker = CircuitBreaker::new(Arc::new(manual.clone()));
    let key = key_id(1);
    // The circuit has opened and closed before, so it is not a fresh one.
    for _ in 0..5 {
        fail(&breaker, &key, "m");
    }
    step(&manual, 30);
    breaker.admit(&key, "m").unwrap().answered();
    fail(&breaker, &key, "m");
    step(&manual, 5);
    let running: Vec<_> = (0..5).map(|_| breaker.admit(&key, "m").unwrap()).collect();
    step(&manual, 60);
    for permit in running {
        permit.transient_failure();
    }
    assert_eq!(
        breaker.admit(&key, "m").unwrap_err(),
        Duration::from_secs(30)
    );
}

#[test]
fn a_new_failure_does_not_let_calls_from_before_the_circuit_opened_count() {
    let manual = ManualClock::new(t0());
    let breaker = CircuitBreaker::new(Arc::new(manual.clone()));
    let key = key_id(1);
    let old: Vec<_> = (0..5).map(|_| breaker.admit(&key, "m").unwrap()).collect();
    for _ in 0..5 {
        fail(&breaker, &key, "m");
    }
    step(&manual, 30);
    breaker.admit(&key, "m").unwrap().answered();
    fail(&breaker, &key, "m");
    step(&manual, 61);
    for permit in old {
        permit.transient_failure();
    }
    assert!(breaker.admit(&key, "m").is_ok());
}

#[test]
fn a_rate_limit_never_blocks_a_key_for_more_than_a_day() {
    let manual = ManualClock::new(t0());
    let tracker = RateLimitTracker::new(Arc::new(manual.clone()));
    let day = Duration::from_hours(24);
    for (n, wait) in [
        Duration::from_secs(u64::MAX),
        Duration::from_secs(1_798_000_000_000),
        Duration::from_hours(25),
    ]
    .into_iter()
    .enumerate()
    {
        let key = key_id(1 + u128::try_from(n).unwrap());
        tracker.record_rate_limited(key.clone(), Some(wait), None);
        assert_eq!(tracker.wait_for(&key), Some(day), "{wait:?}");
    }

    let reset = key_id(10);
    tracker.record_window(
        reset.clone(),
        RateLimitWindow {
            remaining_requests: Some(0),
            reset_requests_at: Some(t0() + time::Duration::days(400)),
            remaining_tokens: Some(0),
            reset_tokens_at: Some(t0() + time::Duration::days(400)),
        },
    );
    assert_eq!(tracker.wait_for(&reset), Some(day));
}
