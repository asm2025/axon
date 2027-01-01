//! The provider credentials: sealed secrets and their non-secret fields, per owner and provider.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use axon_core::gateway::KeySettings;
use axon_core::{KeyStatus, OwnerId, ProviderCredentialId, UserId};
use serde_json::Value;
use sqlx::{PgConnection, PgTransaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::DataError;
use crate::error::stored;

/// The column of a key's status, as [`DataError::Decode`] names it.
const STATUS: &str = "provider_credentials.status";
/// The column of a key's config, as [`DataError::Decode`] names it.
const CONFIG: &str = "provider_credentials.config";
/// The column of a key's settings, as [`DataError::Decode`] names it.
const SETTINGS: &str = "provider_credentials.settings";

/// A provider key, without its secret. Its `Debug` shows neither the hint nor a config value, only
/// the config names: a base URL can carry a token in its path.
#[derive(Clone, PartialEq, Eq)]
pub struct CredentialRow {
    pub id: ProviderCredentialId,
    pub owner_id: OwnerId,
    pub provider_id: String,
    pub label: String,
    pub has_secret: bool,
    pub config: BTreeMap<String, String>,
    pub settings: KeySettings,
    pub hint: Option<String>,
    pub status: KeyStatus,
    pub is_default: bool,
    pub revision: i64,
    pub checked_at: Option<OffsetDateTime>,
    pub rotated_at: Option<OffsetDateTime>,
    pub notice_accepted_at: Option<OffsetDateTime>,
    pub route_names: Vec<String>,
    pub created_by: UserId,
    pub updated_by: UserId,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

impl fmt::Debug for CredentialRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CredentialRow")
            .field("id", &self.id)
            .field("owner_id", &self.owner_id)
            .field("provider_id", &self.provider_id)
            .field("label", &self.label)
            .field("has_secret", &self.has_secret)
            .field("config", &self.config.keys().collect::<Vec<_>>())
            .field("settings", &self.settings)
            .field("hint", &self.hint.as_deref().map(|_| "[REDACTED]"))
            .field("status", &self.status)
            .field("is_default", &self.is_default)
            .field("revision", &self.revision)
            .field("checked_at", &self.checked_at)
            .field("rotated_at", &self.rotated_at)
            .field("notice_accepted_at", &self.notice_accepted_at)
            .field("route_names", &self.route_names)
            .field("created_by", &self.created_by)
            .field("updated_by", &self.updated_by)
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

/// A provider key with its stored, sealed secret, when it has one.
#[derive(Clone, PartialEq, Eq)]
pub struct SealedCredentialRow {
    pub row: CredentialRow,
    pub secret: Option<Vec<u8>>,
}

impl fmt::Debug for SealedCredentialRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SealedCredentialRow")
            .field("row", &self.row)
            .field("secret", &self.secret.as_ref().map(Vec::len))
            .finish()
    }
}

/// A provider key to insert.
pub struct NewCredential<'a> {
    pub id: ProviderCredentialId,
    pub owner_id: OwnerId,
    pub provider_id: &'a str,
    pub label: &'a str,
    pub secret: Option<&'a [u8]>,
    pub config: &'a BTreeMap<String, String>,
    pub settings: &'a KeySettings,
    pub hint: Option<&'a str>,
    pub status: KeyStatus,
    pub checked_at: Option<OffsetDateTime>,
    pub notice_accepted_at: Option<OffsetDateTime>,
    pub actor: UserId,
}

/// Changes to a provider key; a field left out stays as it is.
pub struct CredentialPatch<'a> {
    pub label: Option<&'a str>,
    pub is_default: Option<bool>,
    pub config: Option<&'a BTreeMap<String, String>>,
    pub settings: Option<&'a KeySettings>,
    pub secret: Option<&'a [u8]>,
    pub hint: Option<Option<&'a str>>,
    pub status: Option<KeyStatus>,
    pub checked_at: Option<Option<OffsetDateTime>>,
    pub rotated_at: Option<OffsetDateTime>,
    pub expected_revision: Option<i64>,
    pub actor: UserId,
}

/// The result of a check of a stored key, with what the key held when the check started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckResult {
    /// The revision that was checked.
    pub expected_revision: i64,
    /// The `checked_at` read with it.
    pub previous_checked_at: Option<OffsetDateTime>,
    pub status: KeyStatus,
    /// When the check started.
    pub checked_at: OffsetDateTime,
}

/// What a write that names a key by id did.
#[expect(
    clippy::large_enum_variant,
    reason = "the interface returns the updated row directly, without a box"
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateOutcome {
    Updated(CredentialRow),
    NotFound,
    /// The key has another revision than expected or, for [`set_status`], a newer check.
    RevisionMoved,
}

/// A row as stored, without its secret.
struct Record {
    id: Uuid,
    owner_id: Uuid,
    provider_id: String,
    label: String,
    has_secret: bool,
    config: Value,
    settings: Value,
    hint: Option<String>,
    status: String,
    is_default: bool,
    revision: i64,
    checked_at: Option<OffsetDateTime>,
    rotated_at: Option<OffsetDateTime>,
    notice_accepted_at: Option<OffsetDateTime>,
    route_names: Vec<String>,
    created_by: Uuid,
    updated_by: Uuid,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

/// A row as stored, with its secret.
struct SealedRecord {
    id: Uuid,
    owner_id: Uuid,
    provider_id: String,
    label: String,
    has_secret: bool,
    config: Value,
    settings: Value,
    hint: Option<String>,
    status: String,
    is_default: bool,
    revision: i64,
    checked_at: Option<OffsetDateTime>,
    rotated_at: Option<OffsetDateTime>,
    notice_accepted_at: Option<OffsetDateTime>,
    route_names: Vec<String>,
    created_by: Uuid,
    updated_by: Uuid,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
    secret: Option<Vec<u8>>,
}

impl TryFrom<Record> for CredentialRow {
    type Error = DataError;

    fn try_from(record: Record) -> Result<Self, DataError> {
        Ok(Self {
            id: ProviderCredentialId::from_uuid(record.id),
            owner_id: OwnerId::from_uuid(record.owner_id),
            provider_id: record.provider_id,
            label: record.label,
            has_secret: record.has_secret,
            config: config_map(record.config)?,
            settings: settings_value(record.settings)?,
            hint: record.hint,
            status: stored(&record.status, STATUS)?,
            is_default: record.is_default,
            revision: record.revision,
            checked_at: record.checked_at,
            rotated_at: record.rotated_at,
            notice_accepted_at: record.notice_accepted_at,
            route_names: record.route_names,
            created_by: UserId::from_uuid(record.created_by),
            updated_by: UserId::from_uuid(record.updated_by),
            created_at: record.created_at,
            updated_at: record.updated_at,
        })
    }
}

impl TryFrom<SealedRecord> for SealedCredentialRow {
    type Error = DataError;

    fn try_from(record: SealedRecord) -> Result<Self, DataError> {
        let row = CredentialRow::try_from(Record {
            id: record.id,
            owner_id: record.owner_id,
            provider_id: record.provider_id,
            label: record.label,
            has_secret: record.has_secret,
            config: record.config,
            settings: record.settings,
            hint: record.hint,
            status: record.status,
            is_default: record.is_default,
            revision: record.revision,
            checked_at: record.checked_at,
            rotated_at: record.rotated_at,
            notice_accepted_at: record.notice_accepted_at,
            route_names: record.route_names,
            created_by: record.created_by,
            updated_by: record.updated_by,
            created_at: record.created_at,
            updated_at: record.updated_at,
        })?;
        Ok(Self {
            row,
            secret: record.secret,
        })
    }
}

/// The JSONB form of a key's non-secret fields.
fn config_json(config: &BTreeMap<String, String>) -> Value {
    Value::Object(
        config
            .iter()
            .map(|(key, value)| (key.clone(), Value::String(value.clone())))
            .collect(),
    )
}

/// Reads a key's non-secret fields from JSONB.
fn config_map(value: Value) -> Result<BTreeMap<String, String>, DataError> {
    serde_json::from_value(value).map_err(|_| DataError::Decode { column: CONFIG })
}

/// The JSONB form of a key's settings.
fn settings_json(settings: &KeySettings) -> Result<Value, DataError> {
    serde_json::to_value(settings).map_err(|_| DataError::Decode { column: SETTINGS })
}

/// Reads a key's settings from JSONB, ignoring unknown fields.
fn settings_value(value: Value) -> Result<KeySettings, DataError> {
    serde_json::from_value(value).map_err(|_| DataError::Decode { column: SETTINGS })
}

/// Locks every key of `owner` for `provider_id`, in id order, until `tx` ends. A write that can
/// touch more than one key of the owner and provider takes this before it writes, so that two of
/// them serialized with [`crate::users::delete`] cannot deadlock.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn lock_rows(
    tx: &mut PgTransaction<'_>,
    owner: OwnerId,
    provider_id: &str,
) -> Result<(), DataError> {
    let _locked: Vec<Uuid> = sqlx::query_scalar!(
        "SELECT id FROM provider_credentials
         WHERE owner_id = $1 AND provider_id = $2
         ORDER BY id FOR UPDATE",
        owner.as_uuid(),
        provider_id
    )
    .fetch_all(&mut **tx)
    .await?;
    Ok(())
}

/// The keys of `owner`, ordered by provider, the default first within a provider, then by creation
/// and id.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked, and [`DataError::Decode`] when a row
/// cannot be read.
pub async fn list_for_owner(
    conn: &mut PgConnection,
    owner: OwnerId,
) -> Result<Vec<CredentialRow>, DataError> {
    let records = sqlx::query_as!(
        Record,
        r#"SELECT id, owner_id, provider_id, label,
               secret IS NOT NULL AS "has_secret!", config, settings, hint, status, is_default, revision,
               checked_at, rotated_at, notice_accepted_at, created_by, updated_by,
               COALESCE(ARRAY(SELECT DISTINCT r.alias FROM route_steps rs
                   JOIN routes r ON r.id = rs.route_id
                   WHERE rs.credential_id = provider_credentials.id ORDER BY r.alias),
                   ARRAY[]::text[]) AS "route_names!",
               created_at, updated_at
           FROM provider_credentials
           WHERE owner_id = $1
           ORDER BY provider_id ASC, is_default DESC, created_at ASC, id ASC"#,
        owner.as_uuid()
    )
    .fetch_all(conn)
    .await?;
    records.into_iter().map(CredentialRow::try_from).collect()
}

/// The key `id` of `owner`.
///
/// # Errors
///
/// As [`list_for_owner`].
pub async fn get_for_owner(
    conn: &mut PgConnection,
    owner: OwnerId,
    id: ProviderCredentialId,
) -> Result<Option<CredentialRow>, DataError> {
    let record = sqlx::query_as!(
        Record,
        r#"SELECT id, owner_id, provider_id, label,
               secret IS NOT NULL AS "has_secret!", config, settings, hint, status, is_default, revision,
               checked_at, rotated_at, notice_accepted_at, created_by, updated_by,
               COALESCE(ARRAY(SELECT DISTINCT r.alias FROM route_steps rs
                   JOIN routes r ON r.id = rs.route_id
                   WHERE rs.credential_id = provider_credentials.id ORDER BY r.alias),
                   ARRAY[]::text[]) AS "route_names!",
               created_at, updated_at
           FROM provider_credentials
           WHERE owner_id = $1 AND id = $2"#,
        owner.as_uuid(),
        id.as_uuid()
    )
    .fetch_optional(conn)
    .await?;
    record.map(CredentialRow::try_from).transpose()
}

/// The key `id` of `owner`, with its stored secret.
///
/// # Errors
///
/// As [`list_for_owner`].
pub async fn get_sealed_for_owner(
    conn: &mut PgConnection,
    owner: OwnerId,
    id: ProviderCredentialId,
) -> Result<Option<SealedCredentialRow>, DataError> {
    let record = sqlx::query_as!(
        SealedRecord,
        r#"SELECT id, owner_id, provider_id, label,
               secret IS NOT NULL AS "has_secret!", config, settings, hint, status, is_default, revision,
               checked_at, rotated_at, notice_accepted_at, created_by, updated_by,
               COALESCE(ARRAY(SELECT DISTINCT r.alias FROM route_steps rs
                   JOIN routes r ON r.id = rs.route_id
                   WHERE rs.credential_id = provider_credentials.id ORDER BY r.alias),
                   ARRAY[]::text[]) AS "route_names!",
               created_at, updated_at, secret
           FROM provider_credentials
           WHERE owner_id = $1 AND id = $2"#,
        owner.as_uuid(),
        id.as_uuid()
    )
    .fetch_optional(conn)
    .await?;
    record.map(SealedCredentialRow::try_from).transpose()
}

/// Inserts a key. The first key of `owner` for a provider is its default; later keys are not.
///
/// The caller holds the owner's team or user row, which is what keeps two first keys apart.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses the row, and [`DataError::Decode`] when a row
/// cannot be read.
pub async fn insert(
    tx: &mut PgTransaction<'_>,
    new: &NewCredential<'_>,
) -> Result<CredentialRow, DataError> {
    let record = sqlx::query_as!(
        Record,
        r#"INSERT INTO provider_credentials
               (id, owner_id, provider_id, label, secret, config, settings, hint, status,
                is_default, checked_at, notice_accepted_at, created_by, updated_by)
           VALUES (
               $1, $2, $3, $4, $5, $6, $12, $7, $8,
               NOT EXISTS (
                   SELECT 1 FROM provider_credentials
                   WHERE owner_id = $2 AND provider_id = $3
               ),
               $9, $10, $11, $11
           )
           RETURNING id, owner_id, provider_id, label,
               secret IS NOT NULL AS "has_secret!", config, settings, hint, status, is_default, revision,
               checked_at, rotated_at, notice_accepted_at, created_by, updated_by,
               COALESCE(ARRAY(SELECT DISTINCT r.alias FROM route_steps rs
                   JOIN routes r ON r.id = rs.route_id
                   WHERE rs.credential_id = provider_credentials.id ORDER BY r.alias),
                   ARRAY[]::text[]) AS "route_names!",
               created_at, updated_at"#,
        new.id.as_uuid(),
        new.owner_id.as_uuid(),
        new.provider_id,
        new.label,
        new.secret,
        config_json(new.config),
        new.hint,
        new.status.as_str(),
        new.checked_at,
        new.notice_accepted_at,
        new.actor.as_uuid(),
        settings_json(new.settings)?
    )
    .fetch_one(&mut **tx)
    .await?;
    CredentialRow::try_from(record)
}

/// Locks the owner's keys for the key's provider when the patch names `is_default`. When it makes
/// the key the default, it first checks that the key exists and still has the expected revision,
/// then clears the old default. Returns an outcome to stop with, or `None` to go on.
async fn prepare_default_update(
    tx: &mut PgTransaction<'_>,
    owner: OwnerId,
    id: ProviderCredentialId,
    patch: &CredentialPatch<'_>,
) -> Result<Option<UpdateOutcome>, DataError> {
    if patch.is_default.is_none() {
        return Ok(None);
    }
    let found = sqlx::query_scalar!(
        "SELECT provider_id FROM provider_credentials WHERE owner_id = $1 AND id = $2",
        owner.as_uuid(),
        id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    let Some(provider_id) = found else {
        return Ok(None);
    };
    lock_rows(tx, owner, &provider_id).await?;
    if patch.is_default != Some(true) {
        return Ok(None);
    }
    let revision = sqlx::query_scalar!(
        "SELECT revision FROM provider_credentials WHERE owner_id = $1 AND id = $2",
        owner.as_uuid(),
        id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    match revision {
        None => Ok(Some(UpdateOutcome::NotFound)),
        Some(revision)
            if patch
                .expected_revision
                .is_some_and(|expected| expected != revision) =>
        {
            Ok(Some(UpdateOutcome::RevisionMoved))
        }
        Some(_) => {
            sqlx::query!(
                "UPDATE provider_credentials SET is_default = false
                 WHERE owner_id = $1 AND provider_id = $2 AND is_default AND id <> $3",
                owner.as_uuid(),
                provider_id,
                id.as_uuid()
            )
            .execute(&mut **tx)
            .await?;
            Ok(None)
        }
    }
}

/// Applies `patch` to the key `id` of `owner`, when its revision still matches
/// `expected_revision`, if the patch names one. A write of `secret` or `config` raises the
/// revision; other fields leave it alone.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses the row, and [`DataError::Decode`] when a row
/// cannot be read.
pub async fn update(
    tx: &mut PgTransaction<'_>,
    owner: OwnerId,
    id: ProviderCredentialId,
    patch: &CredentialPatch<'_>,
) -> Result<UpdateOutcome, DataError> {
    if let Some(outcome) = prepare_default_update(tx, owner, id, patch).await? {
        return Ok(outcome);
    }

    let (config_set, config_value) = match patch.config {
        Some(config) => (true, config_json(config)),
        None => (false, Value::Null),
    };
    let secret_set = patch.secret.is_some();
    let (hint_set, hint_value) = match patch.hint {
        Some(hint) => (true, hint),
        None => (false, None),
    };
    let (checked_set, checked_value) = match patch.checked_at {
        Some(checked_at) => (true, checked_at),
        None => (false, None),
    };
    let status = patch.status.map(KeyStatus::as_str);
    let (settings_set, settings_value) = match patch.settings {
        Some(settings) => (true, Some(settings_json(settings)?)),
        None => (false, None),
    };
    let record = sqlx::query_as!(
        Record,
        r#"UPDATE provider_credentials SET
               label = COALESCE($3, label),
               is_default = COALESCE($4, is_default),
               config = CASE WHEN $5 THEN $6 ELSE config END,
               settings = CASE WHEN $17 THEN $18 ELSE settings END,
               secret = CASE WHEN $7 THEN $8 ELSE secret END,
               hint = CASE WHEN $9 THEN $10 ELSE hint END,
               status = COALESCE($11, status),
               checked_at = CASE WHEN $12 THEN $13 ELSE checked_at END,
               rotated_at = COALESCE($14, rotated_at),
               revision = revision + CASE WHEN $5 OR $7 THEN 1 ELSE 0 END,
               updated_by = $15,
               updated_at = now()
           WHERE owner_id = $1 AND id = $2
               AND ($16::bigint IS NULL OR revision = $16)
           RETURNING id, owner_id, provider_id, label,
               secret IS NOT NULL AS "has_secret!", config, settings, hint, status, is_default, revision,
               checked_at, rotated_at, notice_accepted_at, created_by, updated_by,
               COALESCE(ARRAY(SELECT DISTINCT r.alias FROM route_steps rs
                   JOIN routes r ON r.id = rs.route_id
                   WHERE rs.credential_id = provider_credentials.id ORDER BY r.alias),
                   ARRAY[]::text[]) AS "route_names!",
               created_at, updated_at"#,
        owner.as_uuid(),
        id.as_uuid(),
        patch.label,
        patch.is_default,
        config_set,
        config_value,
        secret_set,
        patch.secret,
        hint_set,
        hint_value,
        status,
        checked_set,
        checked_value,
        patch.rotated_at,
        patch.actor.as_uuid(),
        patch.expected_revision,
        settings_set,
        settings_value
    )
    .fetch_optional(&mut **tx)
    .await?;
    match record {
        Some(record) => Ok(UpdateOutcome::Updated(CredentialRow::try_from(record)?)),
        None => missing_outcome(tx, owner, id).await,
    }
}

/// Replaces the secret and the fields a check wrote, when the revision is still
/// `expected_revision`. The revision rises by one.
///
/// # Errors
///
/// As [`update`].
#[expect(
    clippy::too_many_arguments,
    reason = "each argument is one field the statement writes"
)]
pub async fn rotate(
    tx: &mut PgTransaction<'_>,
    owner: OwnerId,
    id: ProviderCredentialId,
    expected_revision: i64,
    secret: &[u8],
    hint: Option<&str>,
    status: KeyStatus,
    checked_at: Option<OffsetDateTime>,
    rotated_at: OffsetDateTime,
    actor: UserId,
) -> Result<UpdateOutcome, DataError> {
    let record = sqlx::query_as!(
        Record,
        r#"UPDATE provider_credentials SET
               secret = $3,
               hint = $4,
               status = $5,
               checked_at = $6,
               rotated_at = $7,
               revision = revision + 1,
               updated_by = $8,
               updated_at = now()
           WHERE owner_id = $1 AND id = $2 AND revision = $9
           RETURNING id, owner_id, provider_id, label,
               secret IS NOT NULL AS "has_secret!", config, settings, hint, status, is_default, revision,
               checked_at, rotated_at, notice_accepted_at, created_by, updated_by,
               COALESCE(ARRAY(SELECT DISTINCT r.alias FROM route_steps rs
                   JOIN routes r ON r.id = rs.route_id
                   WHERE rs.credential_id = provider_credentials.id ORDER BY r.alias),
                   ARRAY[]::text[]) AS "route_names!",
               created_at, updated_at"#,
        owner.as_uuid(),
        id.as_uuid(),
        secret,
        hint,
        status.as_str(),
        checked_at,
        rotated_at,
        actor.as_uuid(),
        expected_revision
    )
    .fetch_optional(&mut **tx)
    .await?;
    match record {
        Some(record) => Ok(UpdateOutcome::Updated(CredentialRow::try_from(record)?)),
        None => missing_outcome(tx, owner, id).await,
    }
}

/// Writes the result of a check, when the revision is still the one that was checked and no check
/// that started later has been written meanwhile. The revision stays as it is.
///
/// A `checked_at` that has not changed since it was read never refuses the write, so a clock that
/// was ahead cannot block later checks.
///
/// # Errors
///
/// As [`update`].
pub async fn set_status(
    tx: &mut PgTransaction<'_>,
    owner: OwnerId,
    id: ProviderCredentialId,
    check: &CheckResult,
    actor: UserId,
) -> Result<UpdateOutcome, DataError> {
    let record = sqlx::query_as!(
        Record,
        r#"UPDATE provider_credentials SET
               status = $3,
               checked_at = $4,
               updated_by = $5,
               updated_at = now()
           WHERE owner_id = $1 AND id = $2 AND revision = $6
               AND (checked_at IS NULL OR checked_at <= $4
                    OR checked_at IS NOT DISTINCT FROM $7)
           RETURNING id, owner_id, provider_id, label,
               secret IS NOT NULL AS "has_secret!", config, settings, hint, status, is_default, revision,
               checked_at, rotated_at, notice_accepted_at, created_by, updated_by,
               COALESCE(ARRAY(SELECT DISTINCT r.alias FROM route_steps rs
                   JOIN routes r ON r.id = rs.route_id
                   WHERE rs.credential_id = provider_credentials.id ORDER BY r.alias),
                   ARRAY[]::text[]) AS "route_names!",
               created_at, updated_at"#,
        owner.as_uuid(),
        id.as_uuid(),
        check.status.as_str(),
        check.checked_at,
        actor.as_uuid(),
        check.expected_revision,
        check.previous_checked_at
    )
    .fetch_optional(&mut **tx)
    .await?;
    match record {
        Some(record) => Ok(UpdateOutcome::Updated(CredentialRow::try_from(record)?)),
        None => missing_outcome(tx, owner, id).await,
    }
}

/// Tells [`UpdateOutcome::NotFound`] from [`UpdateOutcome::RevisionMoved`] after a guarded write
/// changed no row.
async fn missing_outcome(
    tx: &mut PgTransaction<'_>,
    owner: OwnerId,
    id: ProviderCredentialId,
) -> Result<UpdateOutcome, DataError> {
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS(
               SELECT 1 FROM provider_credentials WHERE owner_id = $1 AND id = $2
           ) AS "exists!""#,
        owner.as_uuid(),
        id.as_uuid()
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(if exists {
        UpdateOutcome::RevisionMoved
    } else {
        UpdateOutcome::NotFound
    })
}

/// Deletes the key `id` of `owner`, returning it, and when it was the default, makes the oldest
/// remaining key of that owner and provider the default. `None` when there is no such key.
///
/// Locks the owner's keys for that provider first, in id order.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses the row, and [`DataError::Decode`] when a row
/// cannot be read.
pub async fn delete_and_promote_default(
    tx: &mut PgTransaction<'_>,
    owner: OwnerId,
    id: ProviderCredentialId,
) -> Result<Option<CredentialRow>, DataError> {
    let provider_id = sqlx::query_scalar!(
        "SELECT provider_id FROM provider_credentials WHERE owner_id = $1 AND id = $2",
        owner.as_uuid(),
        id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    let Some(provider_id) = provider_id else {
        return Ok(None);
    };
    lock_rows(tx, owner, &provider_id).await?;
    let record = sqlx::query_as!(
        Record,
        r#"DELETE FROM provider_credentials WHERE owner_id = $1 AND id = $2
           RETURNING id, owner_id, provider_id, label,
               secret IS NOT NULL AS "has_secret!", config, settings, hint, status, is_default, revision,
               checked_at, rotated_at, notice_accepted_at, created_by, updated_by,
               COALESCE(ARRAY(SELECT DISTINCT r.alias FROM route_steps rs
                   JOIN routes r ON r.id = rs.route_id
                   WHERE rs.credential_id = provider_credentials.id ORDER BY r.alias),
                   ARRAY[]::text[]) AS "route_names!",
               created_at, updated_at"#,
        owner.as_uuid(),
        id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    let Some(record) = record else {
        return Ok(None);
    };
    let deleted = CredentialRow::try_from(record)?;
    if deleted.is_default {
        sqlx::query!(
            "UPDATE provider_credentials SET is_default = true, updated_at = now()
             WHERE id = (
                 SELECT id FROM provider_credentials
                 WHERE owner_id = $1 AND provider_id = $2
                 ORDER BY created_at ASC, id ASC
                 LIMIT 1
             )",
            owner.as_uuid(),
            provider_id
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(Some(deleted))
}

/// A page of sealed secrets whose header is not `current_header`, in id order after `after`. A key
/// without a secret is left out.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn list_stale_secrets(
    conn: &mut PgConnection,
    current_header: &[u8; 5],
    after: Option<ProviderCredentialId>,
    limit: i64,
) -> Result<Vec<(ProviderCredentialId, Vec<u8>)>, DataError> {
    let rows = sqlx::query!(
        r#"SELECT id, secret AS "secret!"
           FROM provider_credentials
           WHERE secret IS NOT NULL
               AND substring(secret FROM 1 FOR 5) <> $1
               AND ($2::uuid IS NULL OR id > $2)
           ORDER BY id
           LIMIT $3"#,
        current_header.as_slice(),
        after.map(ProviderCredentialId::as_uuid),
        limit
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (ProviderCredentialId::from_uuid(row.id), row.secret))
        .collect())
}

/// Replaces the secret `id` with `replacement` only while it still holds `expected_old`. `true`
/// when it wrote. The revision and the times stay as they are.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses the row.
pub async fn compare_and_swap_secret(
    conn: &mut PgConnection,
    id: ProviderCredentialId,
    expected_old: &[u8],
    replacement: &[u8],
) -> Result<bool, DataError> {
    let done = sqlx::query!(
        "UPDATE provider_credentials SET secret = $3
         WHERE id = $1 AND secret = $2",
        id.as_uuid(),
        expected_old,
        replacement
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// How many sealed secrets have a header other than `current_header`.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn count_stale_secrets(
    conn: &mut PgConnection,
    current_header: &[u8; 5],
) -> Result<u64, DataError> {
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM provider_credentials
           WHERE secret IS NOT NULL
               AND substring(secret FROM 1 FOR 5) <> $1"#,
        current_header.as_slice()
    )
    .fetch_one(conn)
    .await?;
    Ok(count.unsigned_abs())
}

/// The default key of `owner` for `provider_id`.
///
/// # Errors
///
/// As [`list_for_owner`].
pub async fn get_default_for_owner(
    conn: &mut PgConnection,
    owner: OwnerId,
    provider_id: &str,
) -> Result<Option<CredentialRow>, DataError> {
    let record = sqlx::query_as!(
        Record,
        r#"SELECT id, owner_id, provider_id, label,
               secret IS NOT NULL AS "has_secret!", config, settings, hint, status, is_default, revision,
               checked_at, rotated_at, notice_accepted_at, created_by, updated_by,
               COALESCE(ARRAY(SELECT DISTINCT r.alias FROM route_steps rs
                   JOIN routes r ON r.id = rs.route_id
                   WHERE rs.credential_id = provider_credentials.id ORDER BY r.alias),
                   ARRAY[]::text[]) AS "route_names!",
               created_at, updated_at
           FROM provider_credentials
           WHERE owner_id = $1 AND provider_id = $2 AND is_default"#,
        owner.as_uuid(),
        provider_id
    )
    .fetch_optional(conn)
    .await?;
    record.map(CredentialRow::try_from).transpose()
}

/// Every provider `owner` has at least one key for, whatever the key's status.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn providers_with_keys(
    conn: &mut PgConnection,
    owner: OwnerId,
) -> Result<BTreeSet<String>, DataError> {
    let providers: Vec<String> = sqlx::query_scalar!(
        "SELECT DISTINCT provider_id FROM provider_credentials WHERE owner_id = $1",
        owner.as_uuid()
    )
    .fetch_all(conn)
    .await?;
    Ok(providers.into_iter().collect())
}

/// Marks the key `id` of `owner` as `auth_failed`, only when its revision is still
/// `expected_revision` and it is not already marked. The revision stays as it is. `true` when it
/// wrote.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn mark_auth_failed(
    conn: &mut PgConnection,
    owner: OwnerId,
    id: ProviderCredentialId,
    expected_revision: i64,
) -> Result<bool, DataError> {
    let done = sqlx::query!(
        "UPDATE provider_credentials SET status = 'auth_failed', updated_at = now()
         WHERE owner_id = $1 AND id = $2 AND revision = $3 AND status <> 'auth_failed'",
        owner.as_uuid(),
        id.as_uuid(),
        expected_revision
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}
