//! The task that drops the audit events older than the retention.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axon_core::Clock;
use axon_data::DataError;
use axon_data::audit::AuditLog;
use sqlx::PgPool;

use crate::worker::{TaskReport, TaskSpec};

/// The task `audit_retention`: every `interval` it deletes the events that happened more than
/// `retention` before `clock`'s now, and reports how many as `deleted`.
#[must_use]
pub fn audit_retention(
    pool: PgPool,
    audit: Arc<AuditLog>,
    clock: Arc<dyn Clock>,
    retention: Duration,
    interval: Duration,
) -> TaskSpec {
    TaskSpec {
        name: "audit_retention",
        interval,
        run: Arc::new(move || {
            let pool = pool.clone();
            let audit = Arc::clone(&audit);
            let clock = Arc::clone(&clock);
            Box::pin(async move {
                let retention = time::Duration::try_from(retention)
                    .context("the audit retention is too long to count back from")?;
                let cutoff = clock
                    .now()
                    .checked_sub(retention)
                    .context("the audit retention reaches before the first date")?;
                let mut connection = pool.acquire().await.map_err(DataError::from)?;
                let deleted = audit.delete_before(&mut connection, cutoff).await?;
                Ok(TaskReport {
                    counts: vec![("deleted", deleted)],
                })
            })
        }),
    }
}
