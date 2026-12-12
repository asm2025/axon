//! The worker schedule.

use std::pin::pin;
use std::time::Duration;

use axon_data::DataError;
use axon_data::worker_tasks::{self, TaskOutcome, TaskRow};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::time::timeout;

const NAME: &str = "cleanup";
const HOUR: Duration = Duration::from_secs(3600);

async fn register(pool: &PgPool) {
    let mut connection = pool.acquire().await.unwrap();
    worker_tasks::register(&mut connection, NAME).await.unwrap();
}

async fn claim(pool: &PgPool, interval: Duration) -> Result<Option<TaskRow>, DataError> {
    let mut connection = pool.acquire().await.unwrap();
    worker_tasks::claim(&mut connection, NAME, interval).await
}

async fn get(pool: &PgPool) -> TaskRow {
    let mut connection = pool.acquire().await.unwrap();
    worker_tasks::get(&mut connection, NAME)
        .await
        .unwrap()
        .unwrap()
}

async fn finish(pool: &PgPool, outcome: TaskOutcome) {
    let mut connection = pool.acquire().await.unwrap();
    worker_tasks::finish(&mut connection, NAME, outcome)
        .await
        .unwrap();
}

/// How far ahead of its claim the next run is.
fn scheduled_after(row: &TaskRow) -> time::Duration {
    row.next_run_at - row.last_started_at.unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn register_is_idempotent_and_due_at_once(pool: PgPool) {
    register(&pool).await;
    register(&pool).await;
    // The database's clock, which is the one the schedule goes by.
    let before: OffsetDateTime = sqlx::query_scalar("SELECT now()")
        .fetch_one(&pool)
        .await
        .unwrap();
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM worker_tasks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 1);

    let row = claim(&pool, HOUR).await.unwrap().unwrap();

    assert_eq!(row.name, NAME);
    assert_eq!((row.last_finished_at, row.last_outcome), (None, None));
    assert!(row.last_started_at.unwrap() >= before);
    assert_eq!(scheduled_after(&row), time::Duration::HOUR);
    assert_eq!(get(&pool).await, row);

    // Registering again leaves the schedule as it is.
    register(&pool).await;
    assert_eq!(get(&pool).await, row);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_second_claim_before_the_interval_gets_nothing(pool: PgPool) {
    let mut connection = pool.acquire().await.unwrap();
    assert_eq!(
        worker_tasks::get(&mut connection, NAME).await.unwrap(),
        None
    );
    assert_eq!(claim(&pool, HOUR).await.unwrap(), None);
    register(&pool).await;
    let claimed = claim(&pool, HOUR).await.unwrap().unwrap();

    assert_eq!(claim(&pool, HOUR).await.unwrap(), None);
    assert_eq!(get(&pool).await, claimed);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn concurrent_claims_have_one_winner(pool: PgPool) {
    register(&pool).await;
    // The first claim is held open, so that the second one finds the row still due and locked.
    let mut first = pool.begin().await.unwrap();
    let mut second = pool.acquire().await.unwrap();
    let won = worker_tasks::claim(&mut first, NAME, HOUR).await.unwrap();
    assert!(won.is_some());

    let mut waiting = pin!(worker_tasks::claim(&mut second, NAME, HOUR));
    let early = timeout(Duration::from_millis(200), &mut waiting).await;
    assert!(early.is_err(), "the second claim did not wait");
    first.commit().await.unwrap();

    let lost = timeout(Duration::from_secs(5), waiting).await.unwrap();
    assert_eq!(lost.unwrap(), None);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn due_again_after_the_interval(pool: PgPool) {
    register(&pool).await;
    claim(&pool, HOUR).await.unwrap().unwrap();
    sqlx::query("UPDATE worker_tasks SET next_run_at = now() - interval '1 second'")
        .execute(&pool)
        .await
        .unwrap();

    let row = claim(&pool, 2 * HOUR).await.unwrap().unwrap();

    assert_eq!(scheduled_after(&row), 2 * time::Duration::HOUR);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn finish_records_the_outcome(pool: PgPool) {
    register(&pool).await;
    let claimed = claim(&pool, HOUR).await.unwrap().unwrap();

    finish(&pool, TaskOutcome::Failed).await;

    let failed = get(&pool).await;
    let finished_at = failed.last_finished_at.unwrap();
    assert!(finished_at >= claimed.last_started_at.unwrap());
    assert_eq!(
        failed,
        TaskRow {
            last_finished_at: Some(finished_at),
            last_outcome: Some(TaskOutcome::Failed),
            ..claimed
        }
    );

    finish(&pool, TaskOutcome::Succeeded).await;

    let succeeded = get(&pool).await;
    assert_eq!(succeeded.last_outcome, Some(TaskOutcome::Succeeded));
    assert!(succeeded.last_finished_at.unwrap() > finished_at);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_unrepresentable_interval_is_refused(pool: PgPool) {
    register(&pool).await;
    let registered = get(&pool).await;

    // Too fine, and too long, which the last one is without being too fine.
    for interval in [
        Duration::from_nanos(1_500),
        Duration::MAX,
        Duration::from_secs(u64::MAX),
    ] {
        let error = claim(&pool, interval).await.unwrap_err();

        assert!(matches!(error, DataError::InvalidInterval), "{error:?}");
        assert_eq!(
            error.to_string(),
            "a task interval must be whole microseconds and fit a Postgres interval"
        );
    }
    assert_eq!(get(&pool).await, registered);
}
