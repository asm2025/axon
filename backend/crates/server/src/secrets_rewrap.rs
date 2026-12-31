//! The task that re-wraps sealed provider credentials under the current master key.

use std::sync::Arc;
use std::time::Duration;

use axon_crypto::Keyring;
use axon_keys::{DEFAULT_REWRAP_BATCH, rewrap_all};
use sqlx::PgPool;

use crate::worker::{TaskReport, TaskSpec};

/// The task `secrets_rewrap`: every `interval` it re-wraps the sealed secrets that a master key
/// other than the current one sealed, in batches of [`DEFAULT_REWRAP_BATCH`], and reports how many
/// it `rewrapped`, how many `failed`, and how many `remaining` under a version other than
/// `key_version`, the current one: an operator who removes an old key must know which key a tick's
/// `remaining=0` speaks of.
#[must_use]
pub fn secrets_rewrap(pool: PgPool, keyring: Arc<Keyring>, interval: Duration) -> TaskSpec {
    secrets_rewrap_with_batch(pool, keyring, interval, DEFAULT_REWRAP_BATCH)
}

/// As [`secrets_rewrap`], reading at most `batch_size` stale values per query.
#[must_use]
pub fn secrets_rewrap_with_batch(
    pool: PgPool,
    keyring: Arc<Keyring>,
    interval: Duration,
    batch_size: i64,
) -> TaskSpec {
    TaskSpec {
        name: "secrets_rewrap",
        interval,
        run: Arc::new(move || {
            let pool = pool.clone();
            let keyring = Arc::clone(&keyring);
            let key_version = keyring.current_version().get();
            Box::pin(async move {
                let report = rewrap_all(&pool, &keyring, batch_size).await?;
                Ok(TaskReport {
                    counts: vec![
                        ("rewrapped", report.rewrapped),
                        ("failed", report.failed),
                        ("remaining", report.remaining),
                        ("key_version", u64::from(key_version)),
                    ],
                })
            })
        }),
    }
}
