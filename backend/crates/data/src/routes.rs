//! The routes of an owner: a model name, its ordered steps, and the keys they name.

use std::collections::HashMap;

use axon_core::{OwnerId, ProviderCredentialId, RouteId, RouteStepId, UserId};
use sqlx::{Acquire as _, PgConnection, PgTransaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::DataError;

/// The unique constraint that refuses a duplicate alias for one owner.
const ALIAS_UNIQUE: &str = "routes_owner_id_alias_key";

/// The position of a step, as [`DataError::Decode`] names it.
const POSITION: &str = "route_steps.position";

/// One step of a route as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteStepRow {
    pub id: RouteStepId,
    pub route_id: RouteId,
    pub owner_id: OwnerId,
    pub position: u32,
    pub provider_id: String,
    pub model_id: String,
    pub credential_id: Option<ProviderCredentialId>,
}

/// A route as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteRow {
    pub id: RouteId,
    pub owner_id: OwnerId,
    pub alias: String,
    pub created_by: UserId,
    pub updated_by: UserId,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

/// A route with its steps in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteWithSteps {
    pub route: RouteRow,
    pub steps: Vec<RouteStepRow>,
}

/// A step to write.
pub struct NewRouteStep<'a> {
    pub id: RouteStepId,
    pub provider_id: &'a str,
    pub model_id: &'a str,
    pub credential_id: Option<ProviderCredentialId>,
}

/// What a create or update did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteWriteOutcome {
    Saved(RouteWithSteps),
    NotFound,
    DuplicateAlias,
    /// A step named a key that the owner does not have for that provider.
    InvalidCredential,
}

struct RouteRecord {
    id: Uuid,
    owner_id: Uuid,
    alias: String,
    created_by: Uuid,
    updated_by: Uuid,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

struct StepRecord {
    id: Uuid,
    route_id: Uuid,
    owner_id: Uuid,
    position: i32,
    provider_id: String,
    model_id: String,
    credential_id: Option<Uuid>,
}

impl TryFrom<RouteRecord> for RouteRow {
    type Error = DataError;

    fn try_from(record: RouteRecord) -> Result<Self, DataError> {
        Ok(Self {
            id: RouteId::from_uuid(record.id),
            owner_id: OwnerId::from_uuid(record.owner_id),
            alias: record.alias,
            created_by: UserId::from_uuid(record.created_by),
            updated_by: UserId::from_uuid(record.updated_by),
            created_at: record.created_at,
            updated_at: record.updated_at,
        })
    }
}

impl TryFrom<StepRecord> for RouteStepRow {
    type Error = DataError;

    fn try_from(record: StepRecord) -> Result<Self, DataError> {
        let position =
            u32::try_from(record.position).map_err(|_| DataError::Decode { column: POSITION })?;
        Ok(Self {
            id: RouteStepId::from_uuid(record.id),
            route_id: RouteId::from_uuid(record.route_id),
            owner_id: OwnerId::from_uuid(record.owner_id),
            position,
            provider_id: record.provider_id,
            model_id: record.model_id,
            credential_id: record.credential_id.map(ProviderCredentialId::from_uuid),
        })
    }
}

/// Whether `error` is a unique violation of `constraint`.
fn is_unique_violation(error: &sqlx::Error, constraint: &str) -> bool {
    error.as_database_error().is_some_and(|database| {
        database.code().as_deref() == Some("23505") && database.constraint() == Some(constraint)
    })
}

/// Locks every key the steps name, in id order, for key share, and checks that each belongs to
/// `owner` and names the step's provider. The caller calls this before it touches `routes`, so a
/// deletion of the key or its creator waits on the key first.
async fn lock_step_credentials(
    tx: &mut PgTransaction<'_>,
    owner: OwnerId,
    steps: &[NewRouteStep<'_>],
) -> Result<bool, DataError> {
    let mut ids: Vec<Uuid> = steps
        .iter()
        .filter_map(|step| step.credential_id)
        .map(ProviderCredentialId::as_uuid)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(true);
    }
    let rows = sqlx::query!(
        "SELECT id, provider_id FROM provider_credentials
         WHERE owner_id = $1 AND id = ANY($2)
         ORDER BY id FOR KEY SHARE",
        owner.as_uuid(),
        &ids
    )
    .fetch_all(&mut **tx)
    .await?;
    let providers: HashMap<Uuid, String> = rows
        .into_iter()
        .map(|row| (row.id, row.provider_id))
        .collect();
    for step in steps {
        let Some(credential_id) = step.credential_id else {
            continue;
        };
        match providers.get(&credential_id.as_uuid()) {
            Some(provider_id) if provider_id == step.provider_id => {}
            _ => return Ok(false),
        }
    }
    Ok(true)
}

/// Inserts the steps of `route_id` in order, numbering them from 0.
async fn insert_steps(
    tx: &mut PgTransaction<'_>,
    route_id: RouteId,
    owner: OwnerId,
    steps: &[NewRouteStep<'_>],
) -> Result<Vec<RouteStepRow>, DataError> {
    let mut rows = Vec::with_capacity(steps.len());
    for (index, step) in steps.iter().enumerate() {
        let position = i32::try_from(index).map_err(|_| DataError::Decode { column: POSITION })?;
        let record = sqlx::query_as!(
            StepRecord,
            r#"INSERT INTO route_steps
                   (id, route_id, owner_id, position, provider_id, model_id, credential_id)
               VALUES ($1, $2, $3, $4, $5, $6, $7)
               RETURNING id, route_id, owner_id, position, provider_id, model_id, credential_id"#,
            step.id.as_uuid(),
            route_id.as_uuid(),
            owner.as_uuid(),
            position,
            step.provider_id,
            step.model_id,
            step.credential_id.map(ProviderCredentialId::as_uuid)
        )
        .fetch_one(&mut **tx)
        .await?;
        rows.push(RouteStepRow::try_from(record)?);
    }
    Ok(rows)
}

/// The steps of `route_id` of `owner`, in stored position order.
async fn load_steps(
    conn: &mut PgConnection,
    route_id: RouteId,
    owner: OwnerId,
) -> Result<Vec<RouteStepRow>, DataError> {
    let records = sqlx::query_as!(
        StepRecord,
        r#"SELECT id, route_id, owner_id, position, provider_id, model_id, credential_id
           FROM route_steps
           WHERE route_id = $1 AND owner_id = $2
           ORDER BY position ASC"#,
        route_id.as_uuid(),
        owner.as_uuid()
    )
    .fetch_all(conn)
    .await?;
    records.into_iter().map(RouteStepRow::try_from).collect()
}

/// Every route of `owner`, ordered by alias, with its steps.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked, and [`DataError::Decode`] when a row
/// cannot be read.
pub async fn list_for_owner(
    conn: &mut PgConnection,
    owner: OwnerId,
) -> Result<Vec<RouteWithSteps>, DataError> {
    let routes = sqlx::query_as!(
        RouteRecord,
        r#"SELECT id, owner_id, alias, created_by, updated_by, created_at, updated_at
           FROM routes
           WHERE owner_id = $1
           ORDER BY alias ASC"#,
        owner.as_uuid()
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut list = Vec::with_capacity(routes.len());
    for route in routes {
        let route = RouteRow::try_from(route)?;
        let steps = load_steps(conn, route.id, owner).await?;
        list.push(RouteWithSteps { route, steps });
    }
    Ok(list)
}

/// The route `id` of `owner`, with its steps.
///
/// # Errors
///
/// As [`list_for_owner`].
pub async fn get_for_owner(
    conn: &mut PgConnection,
    owner: OwnerId,
    id: RouteId,
) -> Result<Option<RouteWithSteps>, DataError> {
    let route = sqlx::query_as!(
        RouteRecord,
        r#"SELECT id, owner_id, alias, created_by, updated_by, created_at, updated_at
           FROM routes
           WHERE owner_id = $1 AND id = $2"#,
        owner.as_uuid(),
        id.as_uuid()
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(route) = route else {
        return Ok(None);
    };
    let route = RouteRow::try_from(route)?;
    let steps = load_steps(conn, route.id, owner).await?;
    Ok(Some(RouteWithSteps { route, steps }))
}

/// The route of `owner` with `alias`, with its steps.
///
/// # Errors
///
/// As [`list_for_owner`].
pub async fn find_by_alias(
    conn: &mut PgConnection,
    owner: OwnerId,
    alias: &str,
) -> Result<Option<RouteWithSteps>, DataError> {
    let route = sqlx::query_as!(
        RouteRecord,
        r#"SELECT id, owner_id, alias, created_by, updated_by, created_at, updated_at
           FROM routes
           WHERE owner_id = $1 AND alias = $2"#,
        owner.as_uuid(),
        alias
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(route) = route else {
        return Ok(None);
    };
    let route = RouteRow::try_from(route)?;
    let steps = load_steps(conn, route.id, owner).await?;
    Ok(Some(RouteWithSteps { route, steps }))
}

/// Creates the route `id` of `owner`. Locks the keys the steps name before it writes.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses a row, and [`DataError::Decode`] when a row
/// cannot be read.
pub async fn create(
    tx: &mut PgTransaction<'_>,
    id: RouteId,
    owner: OwnerId,
    alias: &str,
    steps: &[NewRouteStep<'_>],
    actor: UserId,
) -> Result<RouteWriteOutcome, DataError> {
    if !lock_step_credentials(tx, owner, steps).await? {
        return Ok(RouteWriteOutcome::InvalidCredential);
    }
    let route = {
        let mut attempt = tx.begin().await?;
        let inserted = sqlx::query_as!(
            RouteRecord,
            r#"INSERT INTO routes (id, owner_id, alias, created_by, updated_by)
               VALUES ($1, $2, $3, $4, $4)
               RETURNING id, owner_id, alias, created_by, updated_by, created_at, updated_at"#,
            id.as_uuid(),
            owner.as_uuid(),
            alias,
            actor.as_uuid()
        )
        .fetch_one(&mut *attempt)
        .await;
        match inserted {
            Ok(route) => {
                let route = RouteRow::try_from(route)?;
                attempt.commit().await?;
                route
            }
            Err(error) if is_unique_violation(&error, ALIAS_UNIQUE) => {
                attempt.rollback().await?;
                return Ok(RouteWriteOutcome::DuplicateAlias);
            }
            Err(error) => return Err(error.into()),
        }
    };
    let rows = insert_steps(tx, id, owner, steps).await?;
    Ok(RouteWriteOutcome::Saved(RouteWithSteps {
        route,
        steps: rows,
    }))
}

/// Changes the route `id` of `owner`: `alias` when given, and the whole step list when `steps` is
/// given. Locks the keys the new steps name before it writes.
///
/// # Errors
///
/// As [`create`].
pub async fn update(
    tx: &mut PgTransaction<'_>,
    owner: OwnerId,
    id: RouteId,
    alias: Option<&str>,
    steps: Option<&[NewRouteStep<'_>]>,
    actor: UserId,
) -> Result<RouteWriteOutcome, DataError> {
    if let Some(steps) = steps
        && !lock_step_credentials(tx, owner, steps).await?
    {
        return Ok(RouteWriteOutcome::InvalidCredential);
    }
    let route = {
        let mut attempt = tx.begin().await?;
        let updated = sqlx::query_as!(
            RouteRecord,
            r#"UPDATE routes
               SET alias = COALESCE($3::text, alias), updated_by = $4, updated_at = now()
               WHERE owner_id = $1 AND id = $2
               RETURNING id, owner_id, alias, created_by, updated_by, created_at, updated_at"#,
            owner.as_uuid(),
            id.as_uuid(),
            alias,
            actor.as_uuid()
        )
        .fetch_optional(&mut *attempt)
        .await;
        match updated {
            Ok(Some(route)) => {
                let route = RouteRow::try_from(route)?;
                attempt.commit().await?;
                route
            }
            Ok(None) => {
                attempt.rollback().await?;
                return Ok(RouteWriteOutcome::NotFound);
            }
            Err(error) if is_unique_violation(&error, ALIAS_UNIQUE) => {
                attempt.rollback().await?;
                return Ok(RouteWriteOutcome::DuplicateAlias);
            }
            Err(error) => return Err(error.into()),
        }
    };
    let rows = if let Some(steps) = steps {
        sqlx::query!(
            "DELETE FROM route_steps WHERE route_id = $1 AND owner_id = $2",
            id.as_uuid(),
            owner.as_uuid()
        )
        .execute(&mut **tx)
        .await?;
        insert_steps(tx, id, owner, steps).await?
    } else {
        load_steps(&mut *tx, id, owner).await?
    };
    Ok(RouteWriteOutcome::Saved(RouteWithSteps {
        route,
        steps: rows,
    }))
}

/// Deletes the route `id` of `owner`, cascading its steps. `false` when there is no such route.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses the statement.
pub async fn delete(
    tx: &mut PgTransaction<'_>,
    owner: OwnerId,
    id: RouteId,
) -> Result<bool, DataError> {
    let done = sqlx::query!(
        "DELETE FROM routes WHERE owner_id = $1 AND id = $2",
        owner.as_uuid(),
        id.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    Ok(done.rows_affected() > 0)
}
