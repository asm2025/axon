//! The providers table: which providers this deployment knows, and whether each is turned on.

use sqlx::{PgConnection, PgTransaction};
use time::OffsetDateTime;

use crate::DataError;

/// A provider as the table holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderRow {
    pub id: String,
    pub enabled: bool,
    pub experimental: bool,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

/// A provider to sync into the table at startup.
pub struct ProviderSeed<'a> {
    pub id: &'a str,
    pub experimental: bool,
}

/// A row as stored.
struct Record {
    id: String,
    enabled: bool,
    experimental: bool,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

impl From<Record> for ProviderRow {
    fn from(record: Record) -> Self {
        Self {
            id: record.id,
            enabled: record.enabled,
            experimental: record.experimental,
            created_at: record.created_at,
            updated_at: record.updated_at,
        }
    }
}

/// Inserts every seed that the table does not hold yet and updates the rest. A new provider starts
/// enabled when it is not experimental. An existing provider keeps the `enabled` an admin chose,
/// while its `experimental` follows the registry.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses a row.
pub async fn upsert_all(
    tx: &mut PgTransaction<'_>,
    seeds: &[ProviderSeed<'_>],
) -> Result<(), DataError> {
    for seed in seeds {
        sqlx::query!(
            "INSERT INTO providers (id, enabled, experimental)
             VALUES ($1, NOT $2, $2)
             ON CONFLICT (id) DO UPDATE SET
                 experimental = EXCLUDED.experimental,
                 updated_at = CASE
                     WHEN providers.experimental IS DISTINCT FROM EXCLUDED.experimental
                     THEN now()
                     ELSE providers.updated_at
                 END",
            seed.id,
            seed.experimental
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// Every provider, in id order.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<ProviderRow>, DataError> {
    let records = sqlx::query_as!(
        Record,
        "SELECT id, enabled, experimental, created_at, updated_at
         FROM providers
         ORDER BY id"
    )
    .fetch_all(conn)
    .await?;
    Ok(records.into_iter().map(ProviderRow::from).collect())
}

/// The provider `id`.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn get(conn: &mut PgConnection, id: &str) -> Result<Option<ProviderRow>, DataError> {
    let record = sqlx::query_as!(
        Record,
        "SELECT id, enabled, experimental, created_at, updated_at
         FROM providers
         WHERE id = $1",
        id
    )
    .fetch_optional(conn)
    .await?;
    Ok(record.map(ProviderRow::from))
}

/// Sets whether the provider `id` is enabled, and says whether the value changed. `None` when there
/// is no such provider. The row is locked until `tx` ends.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses the row.
pub async fn set_enabled(
    tx: &mut PgTransaction<'_>,
    id: &str,
    enabled: bool,
) -> Result<Option<(ProviderRow, bool)>, DataError> {
    let record = sqlx::query_as!(
        Record,
        "SELECT id, enabled, experimental, created_at, updated_at
         FROM providers
         WHERE id = $1
         FOR UPDATE",
        id
    )
    .fetch_optional(&mut **tx)
    .await?;
    let Some(record) = record else {
        return Ok(None);
    };
    let row = ProviderRow::from(record);
    if row.enabled == enabled {
        return Ok(Some((row, false)));
    }
    let record = sqlx::query_as!(
        Record,
        "UPDATE providers SET enabled = $2, updated_at = now()
         WHERE id = $1
         RETURNING id, enabled, experimental, created_at, updated_at",
        id,
        enabled
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(Some((ProviderRow::from(record), true)))
}
