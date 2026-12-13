//! The schedule of the periodic tasks: a row for each, which all workers share. The times are the
//! database's, so the clocks of the workers do not matter.

use std::str::FromStr;
use std::time::Duration;

use axon_core::ParseEnumError;
use sqlx::PgConnection;
use sqlx::postgres::types::PgInterval;
use time::OffsetDateTime;

use crate::DataError;
use crate::error::stored;

/// How a run of a task ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskOutcome {
    Succeeded,
    Failed,
}

impl TaskOutcome {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
        }
    }
}

impl FromStr for TaskOutcome {
    type Err = ParseEnumError;

    /// Parsing is exact: case-sensitive, no trimming.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "succeeded" => Ok(Self::Succeeded),
            "failed" => Ok(Self::Failed),
            _ => Err(ParseEnumError {
                kind: "task outcome",
                value: text.to_owned(),
            }),
        }
    }
}

/// The schedule of a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskRow {
    pub name: String,
    pub next_run_at: OffsetDateTime,
    pub last_started_at: Option<OffsetDateTime>,
    pub last_finished_at: Option<OffsetDateTime>,
    pub last_outcome: Option<TaskOutcome>,
}

/// A row as stored, its outcome still text.
struct Record {
    name: String,
    next_run_at: OffsetDateTime,
    last_started_at: Option<OffsetDateTime>,
    last_finished_at: Option<OffsetDateTime>,
    last_outcome: Option<String>,
}

impl TryFrom<Record> for TaskRow {
    type Error = DataError;

    fn try_from(record: Record) -> Result<Self, DataError> {
        Ok(Self {
            name: record.name,
            next_run_at: record.next_run_at,
            last_started_at: record.last_started_at,
            last_finished_at: record.last_finished_at,
            last_outcome: record
                .last_outcome
                .as_deref()
                .map(|outcome| stored(outcome, "worker_tasks.last_outcome"))
                .transpose()?,
        })
    }
}

/// Adds the task `name`, due at once. A task that is already there keeps its schedule.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses.
pub async fn register(conn: &mut PgConnection, name: &str) -> Result<(), DataError> {
    sqlx::query!(
        "INSERT INTO worker_tasks (name, next_run_at) VALUES ($1, now())
         ON CONFLICT (name) DO NOTHING",
        name
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Claims the run of the task `name` when it is due, and schedules the next one `interval` from
/// now. `None` when it is not due, so that of the workers asking at once only one runs it.
///
/// Call it outside a transaction: an open one keeps the row locked until it ends, and the other
/// workers wait for it.
///
/// # Errors
///
/// [`DataError::InvalidInterval`] unless `interval` is whole microseconds and fits a Postgres
/// interval, [`DataError::Query`] when the database refuses, and [`DataError::Decode`] when the row
/// cannot be read.
pub async fn claim(
    conn: &mut PgConnection,
    name: &str,
    interval: Duration,
) -> Result<Option<TaskRow>, DataError> {
    // The conversion's error says no more than the variant does.
    let interval = PgInterval::try_from(interval).map_err(|_| DataError::InvalidInterval)?;
    let record = sqlx::query_as!(
        Record,
        "UPDATE worker_tasks SET next_run_at = now() + $2, last_started_at = now()
         WHERE name = $1 AND next_run_at <= now()
         RETURNING name, next_run_at, last_started_at, last_finished_at, last_outcome",
        name,
        interval
    )
    .fetch_optional(conn)
    .await?;
    record.map(TaskRow::try_from).transpose()
}

/// Records that the run of the task `name` ended now, with `outcome`.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses.
pub async fn finish(
    conn: &mut PgConnection,
    name: &str,
    outcome: TaskOutcome,
) -> Result<(), DataError> {
    sqlx::query!(
        "UPDATE worker_tasks SET last_finished_at = now(), last_outcome = $2 WHERE name = $1",
        name,
        outcome.as_str()
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The schedule of the task `name`.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked, and [`DataError::Decode`] when the row
/// cannot be read.
pub async fn get(conn: &mut PgConnection, name: &str) -> Result<Option<TaskRow>, DataError> {
    let record = sqlx::query_as!(
        Record,
        "SELECT name, next_run_at, last_started_at, last_finished_at, last_outcome
         FROM worker_tasks WHERE name = $1",
        name
    )
    .fetch_optional(conn)
    .await?;
    record.map(TaskRow::try_from).transpose()
}
