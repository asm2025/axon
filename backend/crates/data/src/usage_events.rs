//! The usage events of gateway calls: one row per admitted call, metrics only.

use std::str::FromStr;

use axon_core::gateway::WireFormat;
use axon_core::{OwnerId, UsageEventId, UserId};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::DataError;
use crate::error::stored;

const OUTCOME: &str = "usage_events.outcome";

/// How a gateway call ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageOutcome {
    Succeeded,
    Failed,
    Canceled,
}

impl UsageOutcome {
    /// The `snake_case` spelling stored and returned in the API.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Canceled => "canceled",
        }
    }
}

impl FromStr for UsageOutcome {
    type Err = DataError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "succeeded" => Ok(Self::Succeeded),
            "failed" => Ok(Self::Failed),
            "canceled" => Ok(Self::Canceled),
            _ => Err(DataError::Decode { column: OUTCOME }),
        }
    }
}

/// A usage event to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewUsageEvent {
    pub id: UsageEventId,
    pub occurred_at: OffsetDateTime,
    pub actor_id: UserId,
    pub owner_id: OwnerId,
    pub front_door: WireFormat,
    pub requested_model: String,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_input_tokens: i64,
    pub tokens_estimated: bool,
    pub ttft_ms: Option<i32>,
    pub total_ms: i32,
    pub steps_tried: i32,
    pub outcome: UsageOutcome,
    pub error_code: Option<String>,
}

/// A stored usage event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageEventRow {
    pub id: UsageEventId,
    pub occurred_at: OffsetDateTime,
    pub actor_id: UserId,
    pub owner_id: OwnerId,
    pub front_door: String,
    pub requested_model: String,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_input_tokens: i64,
    pub tokens_estimated: bool,
    pub ttft_ms: Option<i32>,
    pub total_ms: i32,
    pub steps_tried: i32,
    pub outcome: UsageOutcome,
    pub error_code: Option<String>,
}

struct Record {
    id: Uuid,
    occurred_at: OffsetDateTime,
    actor_id: Uuid,
    owner_id: Uuid,
    front_door: String,
    requested_model: String,
    provider_id: Option<String>,
    model_id: Option<String>,
    input_tokens: i64,
    output_tokens: i64,
    cached_input_tokens: i64,
    tokens_estimated: bool,
    ttft_ms: Option<i32>,
    total_ms: i32,
    steps_tried: i32,
    outcome: String,
    error_code: Option<String>,
}

impl TryFrom<Record> for UsageEventRow {
    type Error = DataError;

    fn try_from(record: Record) -> Result<Self, DataError> {
        Ok(Self {
            id: UsageEventId::from_uuid(record.id),
            occurred_at: record.occurred_at,
            actor_id: UserId::from_uuid(record.actor_id),
            owner_id: OwnerId::from_uuid(record.owner_id),
            front_door: record.front_door,
            requested_model: record.requested_model,
            provider_id: record.provider_id,
            model_id: record.model_id,
            input_tokens: record.input_tokens,
            output_tokens: record.output_tokens,
            cached_input_tokens: record.cached_input_tokens,
            tokens_estimated: record.tokens_estimated,
            ttft_ms: record.ttft_ms,
            total_ms: record.total_ms,
            steps_tried: record.steps_tried,
            outcome: stored(&record.outcome, OUTCOME)?,
            error_code: record.error_code,
        })
    }
}

/// Inserts `event` and returns the row as stored.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses the row.
pub async fn insert(
    conn: &mut PgConnection,
    event: &NewUsageEvent,
) -> Result<UsageEventRow, DataError> {
    let record = sqlx::query_as!(
        Record,
        "INSERT INTO usage_events
             (id, occurred_at, actor_id, owner_id, front_door, requested_model, provider_id,
              model_id, input_tokens, output_tokens, cached_input_tokens, tokens_estimated,
              ttft_ms, total_ms, steps_tried, outcome, error_code)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)
         RETURNING id, occurred_at, actor_id, owner_id, front_door, requested_model,
             provider_id, model_id, input_tokens, output_tokens, cached_input_tokens,
             tokens_estimated, ttft_ms, total_ms, steps_tried, outcome, error_code",
        event.id.as_uuid(),
        event.occurred_at,
        event.actor_id.as_uuid(),
        event.owner_id.as_uuid(),
        event.front_door.as_str(),
        event.requested_model,
        event.provider_id.as_deref(),
        event.model_id.as_deref(),
        event.input_tokens,
        event.output_tokens,
        event.cached_input_tokens,
        event.tokens_estimated,
        event.ttft_ms,
        event.total_ms,
        event.steps_tried,
        event.outcome.as_str(),
        event.error_code.as_deref(),
    )
    .fetch_one(conn)
    .await?;
    UsageEventRow::try_from(record)
}

/// The usage events of `owner`, newest first, at most `limit`.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked, and [`DataError::Decode`] when a row
/// cannot be read.
pub async fn list_for_owner(
    conn: &mut PgConnection,
    owner: OwnerId,
    limit: i64,
) -> Result<Vec<UsageEventRow>, DataError> {
    let records = sqlx::query_as!(
        Record,
        "SELECT id, occurred_at, actor_id, owner_id, front_door, requested_model,
             provider_id, model_id, input_tokens, output_tokens, cached_input_tokens,
             tokens_estimated, ttft_ms, total_ms, steps_tried, outcome, error_code
         FROM usage_events
         WHERE owner_id = $1
         ORDER BY occurred_at DESC, id DESC
         LIMIT $2",
        owner.as_uuid(),
        limit,
    )
    .fetch_all(conn)
    .await?;
    records.into_iter().map(UsageEventRow::try_from).collect()
}
