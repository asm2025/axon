//! The worker and its tasks.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axon_core::{SequentialIdGenerator, SystemClock, SystemIdGenerator, UserId};
use axon_data::audit::{AuditEvent, AuditLog};
use axon_data::worker_tasks::{self, TaskOutcome};
use axon_server::audit_retention::audit_retention;
use axon_server::worker::{TaskReport, TaskSpec, Worker};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

use axon_auth::testkit::capture_logs;

use crate::support::{is_set_soon, last_outcome, never_ending};

const POLL: Duration = Duration::from_millis(50);
const INTERVAL: Duration = Duration::from_millis(500);

/// A task whose tick is the synchronous `run`.
fn spec<F>(name: &'static str, interval: Duration, run: F) -> TaskSpec
where
    F: Fn() -> anyhow::Result<TaskReport> + Send + Sync + 'static,
{
    let run = Arc::new(run);
    TaskSpec {
        name,
        interval,
        run: Arc::new(move || {
            let run = Arc::clone(&run);
            Box::pin(async move { run() })
        }),
    }
}

/// Waits, for up to `limit`, until the last outcome of the task `name` is `wanted`.
async fn wait_for_outcome(pool: &PgPool, name: &str, wanted: TaskOutcome, limit: Duration) {
    timeout(limit, async {
        while last_outcome(pool, name).await != Some(wanted) {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

/// With two runners of one task, each interval runs once. The gaps are read from the schedule the
/// database keeps, not from clocks of the test: a claim sets `last_started_at = now()` and
/// `next_run_at = now() + interval` in one statement, and the next claim needs `next_run_at <=
/// now()`, so two claims of the same task are at least one interval apart on the database's own
/// clock, whatever the load of the machine. A second run in an interval would show as a smaller gap.
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn two_runners_run_each_interval_once(pool: PgPool) {
    let claims = Arc::new(Mutex::new(Vec::new()));
    let (recorder, database) = (Arc::clone(&claims), pool.clone());
    let task = TaskSpec {
        name: "count",
        interval: INTERVAL,
        run: Arc::new(move || {
            let (recorder, database) = (Arc::clone(&recorder), database.clone());
            Box::pin(async move {
                // The claim that started this run, as the database stored it: nobody can claim the
                // task again before the interval is over, so it is still the last one.
                let mut connection = database.acquire().await?;
                let row = worker_tasks::get(&mut connection, "count").await?;
                recorder
                    .lock()
                    .unwrap()
                    .push(row.and_then(|row| row.last_started_at));
                Ok(TaskReport::default())
            })
        }),
    };
    let first = Worker::new(pool.clone(), vec![task.clone()], POLL);
    let second = Worker::new(pool.clone(), vec![task], POLL);
    first.register().await.unwrap();
    second.register().await.unwrap();
    let stop = CancellationToken::new();

    let first = first.spawn(stop.clone());
    sleep(Duration::from_millis(25)).await;
    let second = second.spawn(stop.clone());
    sleep(Duration::from_millis(1600)).await;
    stop.cancel();
    first.join().await;
    second.join().await;

    let claims: Vec<_> = claims
        .lock()
        .unwrap()
        .iter()
        .map(|claim| claim.expect("a run has a claim"))
        .collect();
    // 0, 0.5, 1 and 1.5 s at best; two runners without the schedule would give about twice that.
    assert!((2..=4).contains(&claims.len()), "{} runs", claims.len());
    let interval = time::Duration::try_from(INTERVAL).unwrap();
    for pair in claims.windows(2) {
        assert!(
            pair[1] - pair[0] >= interval,
            "{:?} apart",
            pair[1] - pair[0]
        );
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_crashed_tick_runs_again_at_the_next_interval(pool: PgPool) {
    let runs = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&runs);
    let task = spec("flaky", INTERVAL, move || {
        assert!(
            counter.fetch_add(1, Ordering::SeqCst) > 0,
            "the first run crashes"
        );
        Ok(TaskReport::default())
    });
    let worker = Worker::new(pool.clone(), vec![task], POLL);
    worker.register().await.unwrap();
    let stop = CancellationToken::new();
    let handle = worker.spawn(stop.clone());

    wait_for_outcome(&pool, "flaky", TaskOutcome::Failed, Duration::from_secs(2)).await;
    let failed_at = Instant::now();
    wait_for_outcome(
        &pool,
        "flaky",
        TaskOutcome::Succeeded,
        Duration::from_secs(3),
    )
    .await;
    let later = failed_at.elapsed();

    stop.cancel();
    handle.join().await;
    assert_eq!(runs.load(Ordering::SeqCst), 2);
    assert!(
        (Duration::from_millis(300)..Duration::from_millis(1500)).contains(&later),
        "{later:?} later"
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn shutdown_waits_for_a_running_tick(pool: PgPool) {
    let started = Arc::new(AtomicBool::new(false));
    let ended = Arc::new(AtomicBool::new(false));
    let (began, finished) = (Arc::clone(&started), Arc::clone(&ended));
    let task = TaskSpec {
        name: "slow",
        interval: INTERVAL,
        run: Arc::new(move || {
            let (began, finished) = (Arc::clone(&began), Arc::clone(&finished));
            Box::pin(async move {
                began.store(true, Ordering::SeqCst);
                sleep(Duration::from_millis(300)).await;
                finished.store(true, Ordering::SeqCst);
                Ok(TaskReport::default())
            })
        }),
    };
    let worker = Worker::new(pool.clone(), vec![task], POLL);
    worker.register().await.unwrap();
    let stop = CancellationToken::new();
    let handle = worker.spawn(stop.clone());
    timeout(Duration::from_secs(2), async {
        while !started.load(Ordering::SeqCst) {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();

    stop.cancel();
    assert!(!ended.load(Ordering::SeqCst));
    handle.join().await;

    assert!(ended.load(Ordering::SeqCst));
    assert_eq!(
        last_outcome(&pool, "slow").await,
        Some(TaskOutcome::Succeeded)
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_failing_claim_keeps_the_loop_alive() {
    let (log, _guard) = capture_logs();
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(100))
        .connect_lazy("postgres://127.0.0.1:1/none")
        .unwrap();
    let task = spec("unreachable", INTERVAL, || Ok(TaskReport::default()));
    let stop = CancellationToken::new();
    let handle = Worker::new(pool, vec![task], POLL).spawn(stop.clone());

    sleep(Duration::from_millis(500)).await;

    assert!(handle.is_running());
    let text = log.text();
    let warned = text
        .lines()
        .any(|line| line.contains("WARN") && line.contains("task=\"unreachable\""));
    assert!(warned, "no warning in:\n{text}");
    stop.cancel();
    timeout(Duration::from_secs(2), handle.join())
        .await
        .unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn audit_retention_deletes_only_old_events(pool: PgPool) {
    let audit = Arc::new(AuditLog::new(Arc::new(SequentialIdGenerator::new())));
    let now = time::OffsetDateTime::now_utc();
    let user = UserId::generate(&SystemIdGenerator);
    let mut ids = Vec::new();
    for age in [time::Duration::days(400), time::Duration::days(1)] {
        let mut connection = pool.acquire().await.unwrap();
        let id = audit
            .record(&mut connection, &AuditEvent::BootstrapAdminGranted { user })
            .await
            .unwrap();
        sqlx::query("UPDATE audit_log SET occurred_at = $2 WHERE id = $1")
            .bind(id.as_uuid())
            .bind(now - age)
            .execute(&mut *connection)
            .await
            .unwrap();
        ids.push(id);
    }
    let task = audit_retention(
        pool.clone(),
        audit,
        Arc::new(SystemClock),
        Duration::from_hours(365 * 24),
        Duration::from_secs(3600),
    );
    assert_eq!(task.name, "audit_retention");

    let report = (task.run)().await.unwrap();

    assert_eq!(report.counts, vec![("deleted", 1)]);
    let left: Vec<uuid::Uuid> = sqlx::query_scalar("SELECT id FROM audit_log")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(left, vec![ids[1].as_uuid()]);
}

/// A running worker whose only tick never ends, once that tick has begun.
async fn stuck_worker(
    pool: PgPool,
) -> (
    axon_server::worker::WorkerHandle,
    CancellationToken,
    Arc<AtomicBool>,
) {
    let (task, started, dropped) = never_ending("stuck", INTERVAL);
    let worker = Worker::new(pool, vec![task], POLL);
    worker.register().await.unwrap();
    let stop = CancellationToken::new();
    let handle = worker.spawn(stop.clone());
    assert!(is_set_soon(&started).await, "the tick did not begin");
    (handle, stop, dropped)
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_join_that_times_out_aborts_the_loops_and_their_ticks(pool: PgPool) {
    let (handle, stop, dropped) = stuck_worker(pool).await;
    stop.cancel();

    let waited = timeout(Duration::from_millis(100), handle.join()).await;

    assert!(waited.is_err(), "a tick that never ends cannot be joined");
    assert!(is_set_soon(&dropped).await, "the tick was left running");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn abort_stops_a_running_tick(pool: PgPool) {
    let (handle, _stop, dropped) = stuck_worker(pool).await;
    assert!(handle.is_running());
    assert!(!dropped.load(Ordering::SeqCst));

    handle.abort();

    assert!(is_set_soon(&dropped).await, "the tick was left running");
}

fn probe() {
    tracing::info!("callsite-probe");
}

/// A callsite that a thread without a subscriber reaches first is still logged to a capture on
/// another thread (see `ALWAYS_REGISTERED` in `axon_http::testkit`): run alone, this fails
/// without it.
#[test]
fn a_capture_hears_a_callsite_that_a_thread_without_a_subscriber_reached_first() {
    let (buffer, _guard) = capture_logs();

    std::thread::spawn(probe).join().unwrap();
    probe();

    assert!(
        buffer.text().contains("callsite-probe"),
        "{}",
        buffer.text()
    );
}
