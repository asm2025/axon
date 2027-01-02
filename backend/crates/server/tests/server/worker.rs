//! The worker and its tasks.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axon_core::{
    Actor, Clock, IdGenerator, KeyStatus, OwnerScope, ProviderCredentialId, SequentialIdGenerator,
    SystemClock, SystemIdGenerator, UserId, UserRole, UserStatus,
};
use axon_crypto::Keyring;
use axon_data::audit::{AuditEvent, AuditLog};
use axon_data::credentials::CredentialRow;
use axon_data::users::{self, NewUser, Profile, UserRow};
use axon_data::worker_tasks::{self, TaskOutcome};
use axon_keys::{CreateStoredKey, KeyStore};
use axon_server::audit_retention::audit_retention;
use axon_server::secrets_rewrap::{secrets_rewrap, secrets_rewrap_with_batch};
use axon_server::worker::{TaskReport, TaskSpec, Worker};
use secrecy::{ExposeSecret, SecretString};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use time::OffsetDateTime;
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
    // The lower bound catches an immediate retry; the upper one gives a loaded test host room
    // for the 500 ms interval and the 50 ms poll.
    assert!(
        (Duration::from_millis(300)..Duration::from_millis(2500)).contains(&later),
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

/// The base64 of 32 copies of `0x11`, a `v1` master key.
const K1: &str = "v1:ERERERERERERERERERERERERERERERERERERERERERE=";
/// The base64 of 32 copies of `0x22`, a `v2` master key.
const K2: &str = "v2:IiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiI=";

fn keyring(entries: &[&str]) -> Keyring {
    let secrets: Vec<SecretString> = entries
        .iter()
        .map(|entry| SecretString::from((*entry).to_owned()))
        .collect();
    Keyring::parse(&secrets).unwrap()
}

#[expect(clippy::disallowed_methods, reason = "tests build actors directly")]
fn actor(user: &UserRow) -> Actor {
    Actor::new(user.id, user.role)
}

fn store(pool: &PgPool, keyring: Arc<Keyring>) -> KeyStore {
    let ids: Arc<dyn IdGenerator> = Arc::new(SystemIdGenerator);
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let audit = Arc::new(AuditLog::new(Arc::clone(&ids)));
    KeyStore::new(pool.clone(), keyring, ids, clock, audit)
}

async fn provider(pool: &PgPool, id: &str) {
    sqlx::query("INSERT INTO providers (id, enabled, experimental) VALUES ($1, true, false)")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
}

async fn active_user(pool: &PgPool, name: &str) -> UserRow {
    let user = NewUser {
        id: UserId::generate(&SystemIdGenerator),
        issuer: "https://issuer.test".to_owned(),
        subject: name.to_owned(),
        profile: Profile {
            email: Some(format!("{name}@example.test")),
            email_verified: false,
            display_name: name.to_owned(),
        },
        role: UserRole::Member,
        status: UserStatus::Active,
    };
    let mut tx = pool.begin().await.unwrap();
    let row = users::insert(&mut tx, &user).await.unwrap().unwrap();
    tx.commit().await.unwrap();
    row
}

async fn create_key(
    store: &KeyStore,
    scope: OwnerScope,
    provider_id: &str,
    label: &str,
    secret: Option<&SecretString>,
) -> CredentialRow {
    let config = BTreeMap::new();
    let input = CreateStoredKey {
        provider_id,
        label,
        secret,
        config: &config,
        status: KeyStatus::Unchecked,
        checked_at: None,
        notice_accepted_at: None,
        settings: &axon_core::gateway::KeySettings::default(),
    };
    store.create(scope, &input).await.unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn secrets_rewrap_rotates_all_keys_in_batches_and_preserves_concurrent_rotate(pool: PgPool) {
    provider(&pool, "groq").await;
    let alice = active_user(&pool, "alice").await;
    let scope = OwnerScope::personal(actor(&alice));
    let v1_store = store(&pool, Arc::new(keyring(&[K1])));
    let mut secrets: BTreeMap<ProviderCredentialId, SecretString> = BTreeMap::new();
    for n in 0..5 {
        let secret = SecretString::from(format!("sk-key-{n}-1234567890abcdef"));
        let row = create_key(&v1_store, scope, "groq", &format!("key-{n}"), Some(&secret)).await;
        secrets.insert(row.id, secret);
    }
    let keyless = create_key(&v1_store, scope, "groq", "keyless", None).await;
    assert!(!keyless.has_secret);

    let target_id = *secrets.keys().next().unwrap();
    let target = v1_store.get(scope, target_id).await.unwrap();
    let rotated_secret = SecretString::from("sk-rotated-concurrently-1234567890");
    let v2_keyring = Arc::new(keyring(&[K2, K1]));
    let v2_v1_store = store(&pool, Arc::clone(&v2_keyring));
    let task = secrets_rewrap_with_batch(
        pool.clone(),
        Arc::clone(&v2_keyring),
        Duration::from_secs(3600),
        2,
    );
    assert_eq!(task.name, "secrets_rewrap");

    let (report, rotated) = tokio::join!(
        (task.run)(),
        v2_v1_store.rotate(
            scope,
            target_id,
            target.revision,
            &rotated_secret,
            KeyStatus::Valid,
            Some(OffsetDateTime::now_utc()),
        )
    );
    let report = report.unwrap();
    let rotated = rotated.unwrap();
    assert_eq!(report.counts[1], ("failed", 0));
    assert_eq!(report.counts[2], ("remaining", 0));
    let rewrapped = report.counts[0];
    assert_eq!(rewrapped.0, "rewrapped");
    // The rotation seals its new secret under v2, so the count depends on whether the re-wrap
    // task's batch read comes before (5, including the rotated key) or after (4, the rotated key
    // is already current) the rotation commits. Either way nothing stays stale.
    assert!(
        (4..=5).contains(&rewrapped.1),
        "{} keys rewrapped",
        rewrapped.1
    );
    assert_eq!(rotated.id, target_id);
    assert_eq!(rotated.revision, target.revision + 1);

    // Nothing stale is left for the next tick.
    let second = (task.run)().await.unwrap();
    assert_eq!(
        second.counts,
        vec![
            ("rewrapped", 0),
            ("failed", 0),
            ("remaining", 0),
            ("key_version", 2)
        ]
    );

    // Every sealed value opens with only the new master key, and the rotated key keeps its new
    // plaintext.
    let v2_store = store(&pool, Arc::new(keyring(&[K2])));
    for (id, original) in &secrets {
        let opened = v2_store.open(scope, *id).await.unwrap();
        let expected = if *id == target_id {
            &rotated_secret
        } else {
            original
        };
        assert_eq!(
            opened.secret.unwrap().expose_secret(),
            expected.expose_secret()
        );
    }
    assert!(
        v2_store
            .open(scope, keyless.id)
            .await
            .unwrap()
            .secret
            .is_none()
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn two_workers_run_secrets_rewrap_idempotently(pool: PgPool) {
    provider(&pool, "groq").await;
    let alice = active_user(&pool, "alice").await;
    let scope = OwnerScope::personal(actor(&alice));
    let v1_store = store(&pool, Arc::new(keyring(&[K1])));
    let mut secrets = Vec::new();
    for n in 0..3 {
        let secret = SecretString::from(format!("sk-idem-{n}-1234567890abcdef"));
        let row = create_key(&v1_store, scope, "groq", &format!("key-{n}"), Some(&secret)).await;
        secrets.push((row.id, secret));
    }

    let (logs, _guard) = capture_logs();
    let task = secrets_rewrap(pool.clone(), Arc::new(keyring(&[K2, K1])), INTERVAL);
    let probe = task.clone();
    let first = Worker::new(pool.clone(), vec![task.clone()], POLL);
    let second = Worker::new(pool.clone(), vec![task], POLL);
    first.register().await.unwrap();
    second.register().await.unwrap();
    let stop = CancellationToken::new();
    let first = first.spawn(stop.clone());
    sleep(Duration::from_millis(25)).await;
    let second = second.spawn(stop.clone());
    timeout(Duration::from_secs(5), async {
        while !logs
            .text()
            .contains("rewrapped=3 failed=0 remaining=0 key_version=2")
        {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    stop.cancel();
    first.join().await;
    second.join().await;

    let text = logs.text();
    assert!(!text.contains("WARN"), "{text}");
    assert!(!text.contains("ERROR"), "{text}");
    assert_eq!(
        last_outcome(&pool, "secrets_rewrap").await,
        Some(TaskOutcome::Succeeded)
    );
    let after = (probe.run)().await.unwrap();
    assert_eq!(
        after.counts,
        vec![
            ("rewrapped", 0),
            ("failed", 0),
            ("remaining", 0),
            ("key_version", 2)
        ]
    );
    let v2_store = store(&pool, Arc::new(keyring(&[K2])));
    for (id, secret) in &secrets {
        let opened = v2_store.open(scope, *id).await.unwrap();
        assert_eq!(
            opened.secret.unwrap().expose_secret(),
            secret.expose_secret()
        );
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn secrets_rewrap_logs_only_counts(pool: PgPool) {
    const SENTINEL: &str = "sk_REWRAP_SENTINEL_SECRET_VALUE";
    provider(&pool, "groq").await;
    let alice = active_user(&pool, "alice").await;
    let scope = OwnerScope::personal(actor(&alice));
    let v1_store = store(&pool, Arc::new(keyring(&[K1])));
    let secret = SecretString::from(SENTINEL);
    let created = create_key(&v1_store, scope, "groq", "sentinel", Some(&secret)).await;
    let hint = created.hint.clone().unwrap();
    assert_eq!(hint, "sk_R...ALUE");

    let (logs, _guard) = capture_logs();
    let task = secrets_rewrap(pool.clone(), Arc::new(keyring(&[K2, K1])), INTERVAL);
    let worker = Worker::new(pool.clone(), vec![task], POLL);
    worker.register().await.unwrap();
    let stop = CancellationToken::new();
    let handle = worker.spawn(stop.clone());
    timeout(Duration::from_secs(5), async {
        while !logs
            .text()
            .contains("rewrapped=1 failed=0 remaining=0 key_version=2")
        {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    stop.cancel();
    handle.join().await;

    let text = logs.text();
    assert!(text.contains("secrets_rewrap"), "{text}");
    assert!(
        text.contains("rewrapped=1 failed=0 remaining=0 key_version=2"),
        "{text}"
    );
    assert!(!text.contains(SENTINEL), "{text}");
    assert!(!text.contains(&hint), "{text}");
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
