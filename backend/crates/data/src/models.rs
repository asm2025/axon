//! The model catalog: the compiled catalog and the overrides written into the `models` table.

use std::str::FromStr;

use axon_core::gateway::{ModelCapabilities, ReasoningEffort, ReasoningEfforts};
use sqlx::{PgConnection, PgTransaction};
use time::{Date, OffsetDateTime};

use crate::DataError;

/// The advisory lock key of the catalog: `axoncatl`.
const CATALOG_LOCK_KEY: i64 = 0x6178_6f6e_6361_746c;

/// The column of a model's context window, as [`DataError::Decode`] names it.
const CONTEXT_WINDOW: &str = "models.context_window";
/// The column of a model's output limit, as [`DataError::Decode`] names it.
const MAX_OUTPUT_TOKENS: &str = "models.max_output_tokens";
/// The column of a model's reasoning effort levels, as [`DataError::Decode`] names it.
const REASONING_EFFORTS: &str = "models.reasoning_efforts";

/// A model as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelRow {
    pub provider_id: String,
    pub model_id: String,
    pub display_name: Option<String>,
    pub capabilities: ModelCapabilities,
    pub source_date: Date,
    pub updated_at: OffsetDateTime,
}

/// A model of the compiled catalog to upsert.
pub struct CatalogModelInput<'a> {
    pub provider_id: &'a str,
    pub model_id: &'a str,
    pub display_name: Option<&'a str>,
    pub capabilities: &'a ModelCapabilities,
    pub source_date: Date,
}

/// An override of one model's capability flags and limits.
pub struct ModelOverrideInput<'a> {
    pub provider_id: &'a str,
    pub model_id: &'a str,
    pub display_name: Option<&'a str>,
    pub vision: Option<bool>,
    pub documents: Option<bool>,
    pub tools: Option<bool>,
    pub json_schema: Option<bool>,
    pub reasoning: Option<bool>,
    pub reasoning_efforts: Option<&'a [ReasoningEffort]>,
    pub context_window: Option<u32>,
    pub max_output_tokens: Option<u32>,
}

/// The reasoning effort levels of one existing model to set.
pub struct ModelEffortsInput<'a> {
    pub provider_id: &'a str,
    pub model_id: &'a str,
    pub efforts: &'a [ReasoningEffort],
}

/// A row as stored.
struct Record {
    provider_id: String,
    model_id: String,
    display_name: Option<String>,
    vision: Option<bool>,
    documents: Option<bool>,
    tools: Option<bool>,
    json_schema: Option<bool>,
    reasoning: Option<bool>,
    reasoning_efforts: Option<Vec<String>>,
    context_window: Option<i32>,
    max_output_tokens: Option<i32>,
    source_date: Date,
    updated_at: OffsetDateTime,
}

fn read_limit(value: Option<i32>, column: &'static str) -> Result<Option<u32>, DataError> {
    value
        .map(|limit| u32::try_from(limit).map_err(|_| DataError::Decode { column }))
        .transpose()
}

fn read_efforts(value: Option<Vec<String>>) -> Result<Option<ReasoningEfforts>, DataError> {
    value
        .map(|levels| {
            levels
                .into_iter()
                .map(|level| {
                    ReasoningEffort::from_str(&level).map_err(|()| DataError::Decode {
                        column: REASONING_EFFORTS,
                    })
                })
                .collect()
        })
        .transpose()
}

/// Joins the effort levels for `UNNEST`: `None` stays SQL NULL, an empty list becomes `""`.
fn effort_text(efforts: Option<&[ReasoningEffort]>) -> Option<String> {
    efforts.map(|levels| {
        levels
            .iter()
            .map(|level| level.as_str())
            .collect::<Vec<_>>()
            .join(",")
    })
}

fn write_limit(value: Option<u32>, column: &'static str) -> Result<Option<i32>, DataError> {
    value
        .map(|limit| i32::try_from(limit).map_err(|_| DataError::Decode { column }))
        .transpose()
}

impl TryFrom<Record> for ModelRow {
    type Error = DataError;

    fn try_from(record: Record) -> Result<Self, DataError> {
        Ok(Self {
            provider_id: record.provider_id,
            model_id: record.model_id,
            display_name: record.display_name,
            capabilities: ModelCapabilities {
                vision: record.vision,
                documents: record.documents,
                tools: record.tools,
                json_schema: record.json_schema,
                reasoning: record.reasoning,
                reasoning_efforts: read_efforts(record.reasoning_efforts)?,
                context_window: read_limit(record.context_window, CONTEXT_WINDOW)?,
                max_output_tokens: read_limit(record.max_output_tokens, MAX_OUTPUT_TOKENS)?,
            },
            source_date: record.source_date,
            updated_at: record.updated_at,
        })
    }
}

/// Takes the catalog's advisory lock until `tx` ends, waiting for whoever holds it. The holder
/// takes none of the other locks of the crate.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn lock_catalog(tx: &mut PgTransaction<'_>) -> Result<(), DataError> {
    sqlx::query!("SELECT pg_advisory_xact_lock($1)", CATALOG_LOCK_KEY)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// The newest `source_date` in the table, or `None` when it is empty.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn max_source_date(conn: &mut PgConnection) -> Result<Option<Date>, DataError> {
    let newest = sqlx::query_scalar!("SELECT max(source_date) FROM models")
        .fetch_one(conn)
        .await?;
    Ok(newest)
}

/// Every model whose provider is not disabled in `providers`, ordered by provider and model. A
/// provider that has no row in `providers` is not hidden.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked, and [`DataError::Decode`] when a row
/// cannot be read.
pub async fn list_for_enabled_providers(
    conn: &mut PgConnection,
) -> Result<Vec<ModelRow>, DataError> {
    let records = sqlx::query_as!(
        Record,
        r#"SELECT m.provider_id, m.model_id, m.display_name, m.vision, m.documents, m.tools,
               m.json_schema, m.reasoning, m.reasoning_efforts, m.context_window,
               m.max_output_tokens, m.source_date, m.updated_at
           FROM models m
           LEFT JOIN providers p ON p.id = m.provider_id
           WHERE COALESCE(p.enabled, true)
           ORDER BY m.provider_id ASC, m.model_id ASC"#
    )
    .fetch_all(conn)
    .await?;
    records.into_iter().map(ModelRow::try_from).collect()
}

/// The model `(provider_id, model_id)`.
///
/// # Errors
///
/// As [`list_for_enabled_providers`].
pub async fn get(
    conn: &mut PgConnection,
    provider_id: &str,
    model_id: &str,
) -> Result<Option<ModelRow>, DataError> {
    let record = sqlx::query_as!(
        Record,
        r#"SELECT provider_id, model_id, display_name, vision, documents, tools,
               json_schema, reasoning, reasoning_efforts, context_window, max_output_tokens,
               source_date, updated_at
           FROM models
           WHERE provider_id = $1 AND model_id = $2"#,
        provider_id,
        model_id
    )
    .fetch_optional(conn)
    .await?;
    record.map(ModelRow::try_from).transpose()
}

/// Upserts every compiled model, never overwriting a row whose `source_date` is newer, then
/// deletes every row with `source_date <= $1` that `models` does not hold. The caller holds
/// [`lock_catalog`].
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses a row, and [`DataError::Decode`] when a limit
/// does not fit its column.
pub async fn replace_compiled(
    tx: &mut PgTransaction<'_>,
    models: &[CatalogModelInput<'_>],
    source_date: Date,
) -> Result<(), DataError> {
    let mut provider_ids = Vec::with_capacity(models.len());
    let mut model_ids = Vec::with_capacity(models.len());
    let mut display_names = Vec::with_capacity(models.len());
    let mut vision = Vec::with_capacity(models.len());
    let mut documents = Vec::with_capacity(models.len());
    let mut tools = Vec::with_capacity(models.len());
    let mut json_schema = Vec::with_capacity(models.len());
    let mut reasoning = Vec::with_capacity(models.len());
    let mut reasoning_efforts = Vec::with_capacity(models.len());
    let mut context_windows = Vec::with_capacity(models.len());
    let mut max_output_tokens = Vec::with_capacity(models.len());
    let mut source_dates = Vec::with_capacity(models.len());
    for model in models {
        provider_ids.push(model.provider_id.to_owned());
        model_ids.push(model.model_id.to_owned());
        display_names.push(model.display_name.map(str::to_owned));
        vision.push(model.capabilities.vision);
        documents.push(model.capabilities.documents);
        tools.push(model.capabilities.tools);
        json_schema.push(model.capabilities.json_schema);
        reasoning.push(model.capabilities.reasoning);
        if let Some(efforts) = model.capabilities.reasoning_efforts {
            let levels: Vec<ReasoningEffort> = efforts.iter().collect();
            reasoning_efforts.push(effort_text(Some(&levels)));
        } else {
            reasoning_efforts.push(None);
        }
        context_windows.push(write_limit(
            model.capabilities.context_window,
            CONTEXT_WINDOW,
        )?);
        max_output_tokens.push(write_limit(
            model.capabilities.max_output_tokens,
            MAX_OUTPUT_TOKENS,
        )?);
        source_dates.push(model.source_date);
    }
    sqlx::query!(
        r#"INSERT INTO models
               (provider_id, model_id, display_name, vision, documents, tools, json_schema,
                reasoning, reasoning_efforts, context_window, max_output_tokens, source_date)
           SELECT provider_id, model_id, display_name, vision, documents, tools, json_schema,
               reasoning,
               CASE WHEN efforts IS NULL THEN NULL ELSE string_to_array(efforts, ',') END,
               context_window, max_output_tokens, source_date
           FROM UNNEST(
               $1::text[], $2::text[], $3::text[], $4::bool[], $5::bool[], $6::bool[],
               $7::bool[], $8::bool[], $9::text[], $10::int4[], $11::int4[], $12::date[]
           ) AS incoming(provider_id, model_id, display_name, vision, documents, tools,
               json_schema, reasoning, efforts, context_window, max_output_tokens, source_date)
           ON CONFLICT (provider_id, model_id) DO UPDATE SET
               display_name = EXCLUDED.display_name,
               vision = EXCLUDED.vision,
               documents = EXCLUDED.documents,
               tools = EXCLUDED.tools,
               json_schema = EXCLUDED.json_schema,
               reasoning = EXCLUDED.reasoning,
               reasoning_efforts = EXCLUDED.reasoning_efforts,
               context_window = EXCLUDED.context_window,
               max_output_tokens = EXCLUDED.max_output_tokens,
               source_date = EXCLUDED.source_date,
               updated_at = now()
           WHERE models.source_date <= EXCLUDED.source_date"#,
        &provider_ids,
        &model_ids,
        &display_names as &[Option<String>],
        &vision as &[Option<bool>],
        &documents as &[Option<bool>],
        &tools as &[Option<bool>],
        &json_schema as &[Option<bool>],
        &reasoning as &[Option<bool>],
        &reasoning_efforts as &[Option<String>],
        &context_windows as &[Option<i32>],
        &max_output_tokens as &[Option<i32>],
        &source_dates
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        r#"DELETE FROM models
           WHERE source_date <= $1
               AND NOT EXISTS (
                   SELECT 1 FROM UNNEST($2::text[], $3::text[]) AS incoming(provider_id, model_id)
                   WHERE incoming.provider_id = models.provider_id
                       AND incoming.model_id = models.model_id
               )"#,
        source_date,
        &provider_ids,
        &model_ids
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Applies the capability overrides to matching rows, keeping their `source_date`, and inserts
/// rows that only the overrides hold with `fallback_date`.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses a row, and [`DataError::Decode`] when a limit
/// does not fit its column.
pub async fn apply_overrides(
    tx: &mut PgTransaction<'_>,
    overrides: &[ModelOverrideInput<'_>],
    fallback_date: Date,
) -> Result<(), DataError> {
    for entry in overrides {
        let context_window = write_limit(entry.context_window, CONTEXT_WINDOW)?;
        let max_output_tokens = write_limit(entry.max_output_tokens, MAX_OUTPUT_TOKENS)?;
        let efforts = effort_text(entry.reasoning_efforts);
        sqlx::query!(
            r#"INSERT INTO models
                   (provider_id, model_id, display_name, vision, documents, tools, json_schema,
                    reasoning, reasoning_efforts, context_window, max_output_tokens, source_date,
                    updated_at)
               VALUES (
                   $1, $2, $3, $4, $5, $6, $7, $8,
                   CASE WHEN $9::text IS NULL THEN NULL ELSE string_to_array($9, ',') END,
                   $10, $11, $12, now()
               )
               ON CONFLICT (provider_id, model_id) DO UPDATE SET
                   display_name = COALESCE(EXCLUDED.display_name, models.display_name),
                   vision = COALESCE(EXCLUDED.vision, models.vision),
                   documents = COALESCE(EXCLUDED.documents, models.documents),
                   tools = COALESCE(EXCLUDED.tools, models.tools),
                   json_schema = COALESCE(EXCLUDED.json_schema, models.json_schema),
                   reasoning = COALESCE(EXCLUDED.reasoning, models.reasoning),
                   reasoning_efforts = COALESCE(
                       EXCLUDED.reasoning_efforts, models.reasoning_efforts
                   ),
                   context_window = COALESCE(EXCLUDED.context_window, models.context_window),
                   max_output_tokens = COALESCE(
                       EXCLUDED.max_output_tokens, models.max_output_tokens
                   ),
                   updated_at = now()"#,
            entry.provider_id,
            entry.model_id,
            entry.display_name,
            entry.vision,
            entry.documents,
            entry.tools,
            entry.json_schema,
            entry.reasoning,
            efforts,
            context_window,
            max_output_tokens,
            fallback_date
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// Sets the reasoning effort levels of existing models, leaving `source_date` alone. Models that
/// do not exist are skipped.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses a row.
pub async fn apply_efforts(
    tx: &mut PgTransaction<'_>,
    efforts: &[ModelEffortsInput<'_>],
) -> Result<(), DataError> {
    for entry in efforts {
        let text = effort_text(Some(entry.efforts));
        sqlx::query!(
            r#"UPDATE models
               SET reasoning_efforts = CASE
                       WHEN $3::text IS NULL THEN NULL
                       ELSE string_to_array($3, ',')
                   END,
                   updated_at = now()
               WHERE provider_id = $1 AND model_id = $2"#,
            entry.provider_id,
            entry.model_id,
            text
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}
