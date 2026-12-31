//! The gateway tokens. Only the hash of a token is stored, and no row carries it.
//!
//! A token is live while it is not revoked and `expires_at`, when it has one, is still to come.

use axon_core::{GatewayTokenId, TeamId, UserId};
use sqlx::{PgConnection, PgTransaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::DataError;

/// A token, without its hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenRow {
    pub id: GatewayTokenId,
    pub user_id: UserId,
    pub team_id: Option<TeamId>,
    pub team_name: Option<String>,
    pub name: String,
    pub prefix: String,
    pub expires_at: Option<OffsetDateTime>,
    pub last_used_at: Option<OffsetDateTime>,
    pub revoked_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

/// A token to insert.
pub struct NewToken<'a> {
    pub id: GatewayTokenId,
    pub user_id: UserId,
    pub team_id: Option<TeamId>,
    pub name: &'a str,
    pub prefix: &'a str,
    pub hash: &'a [u8; 32],
    pub expires_at: Option<OffsetDateTime>,
}

/// A live token, as authentication needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveToken {
    pub id: GatewayTokenId,
    pub user_id: UserId,
    pub team_id: Option<TeamId>,
    /// The issuer of the owner, which says which auth mode the owner belongs to.
    pub owner_issuer: String,
}

/// What [`revoke`] revoked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RevokedToken {
    pub team_id: Option<TeamId>,
}

/// What [`insert_capped`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenInsert {
    Inserted(TokenRow),
    /// The user already has as many live tokens as the cap allows.
    CapReached,
    NoSuchUser,
}

/// A row as stored.
struct Record {
    id: Uuid,
    user_id: Uuid,
    team_id: Option<Uuid>,
    team_name: Option<String>,
    name: String,
    prefix: String,
    expires_at: Option<OffsetDateTime>,
    last_used_at: Option<OffsetDateTime>,
    revoked_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
}

impl From<Record> for TokenRow {
    fn from(record: Record) -> Self {
        Self {
            id: GatewayTokenId::from_uuid(record.id),
            user_id: UserId::from_uuid(record.user_id),
            team_id: record.team_id.map(TeamId::from_uuid),
            team_name: record.team_name,
            name: record.name,
            prefix: record.prefix,
            expires_at: record.expires_at,
            last_used_at: record.last_used_at,
            revoked_at: record.revoked_at,
            created_at: record.created_at,
        }
    }
}

/// Inserts a token, unless its user already has `cap` tokens that are live at `now`, or there is no
/// such user.
///
/// Locks the user until `tx` ends, so that concurrent calls for one user count one after the other
/// and cannot pass the cap together. `tx` must be READ COMMITTED, so that the count sees what the
/// previous holder of the lock committed.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses the token.
pub async fn insert_capped(
    tx: &mut PgTransaction<'_>,
    token: &NewToken<'_>,
    cap: i64,
    now: OffsetDateTime,
) -> Result<TokenInsert, DataError> {
    // Not `FOR UPDATE`, which would also hold up every row that only refers to the user.
    let user = sqlx::query!(
        "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE",
        token.user_id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    if user.is_none() {
        return Ok(TokenInsert::NoSuchUser);
    }
    // A statement of its own, after the lock: it sees what the previous holder committed.
    let live = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM gateway_tokens
         WHERE user_id = $1 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > $2)"#,
        token.user_id.as_uuid(),
        now
    )
    .fetch_one(&mut **tx)
    .await?;
    if live >= cap {
        return Ok(TokenInsert::CapReached);
    }
    let record = sqlx::query_as!(
        Record,
        r#"INSERT INTO gateway_tokens (id, user_id, team_id, name, prefix, hash, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         RETURNING id, user_id, team_id,
             (SELECT name FROM teams WHERE id = gateway_tokens.team_id) AS "team_name?",
             name, prefix, expires_at, last_used_at, revoked_at, created_at"#,
        token.id.as_uuid(),
        token.user_id.as_uuid(),
        token.team_id.map(TeamId::as_uuid),
        token.name,
        token.prefix,
        token.hash.as_slice(),
        token.expires_at
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(TokenInsert::Inserted(record.into()))
}

/// The tokens of `user` that are not revoked, the expired ones included, the newest first.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn list_for_user(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<Vec<TokenRow>, DataError> {
    let records = sqlx::query_as!(
        Record,
        "SELECT g.id, g.user_id, g.team_id, t.name AS \"team_name?\", g.name, g.prefix,
             g.expires_at, g.last_used_at, g.revoked_at, g.created_at
         FROM gateway_tokens g
         LEFT JOIN teams t ON t.id = g.team_id
         WHERE g.user_id = $1 AND g.revoked_at IS NULL
         ORDER BY g.created_at DESC, g.id DESC",
        user.as_uuid()
    )
    .fetch_all(conn)
    .await?;
    Ok(records.into_iter().map(TokenRow::from).collect())
}

/// Revokes the token `id` of `user`. `None` when that user has no such token left to revoke.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses.
pub async fn revoke(
    conn: &mut PgConnection,
    user: UserId,
    id: GatewayTokenId,
    now: OffsetDateTime,
) -> Result<Option<RevokedToken>, DataError> {
    let record = sqlx::query!(
        "UPDATE gateway_tokens SET revoked_at = $3
         WHERE id = $2 AND user_id = $1 AND revoked_at IS NULL
         RETURNING team_id",
        user.as_uuid(),
        id.as_uuid(),
        now
    )
    .fetch_optional(conn)
    .await?;
    Ok(record.map(|record| RevokedToken {
        team_id: record.team_id.map(TeamId::from_uuid),
    }))
}

/// The live tokens of `user` for `team` at `now`, in creation order.
///
/// Locks the rows it returns until the transaction ends (`FOR UPDATE`).
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn list_live_for_member(
    conn: &mut PgConnection,
    team: TeamId,
    user: UserId,
    now: OffsetDateTime,
) -> Result<Vec<GatewayTokenId>, DataError> {
    let ids = sqlx::query_scalar!(
        r#"SELECT id FROM gateway_tokens
         WHERE team_id = $1 AND user_id = $2 AND revoked_at IS NULL
             AND (expires_at IS NULL OR expires_at > $3)
         ORDER BY created_at, id
         FOR UPDATE"#,
        team.as_uuid(),
        user.as_uuid(),
        now
    )
    .fetch_all(conn)
    .await?;
    Ok(ids.into_iter().map(GatewayTokenId::from_uuid).collect())
}

/// The token that hashes to `hash`, if it is live at `now`.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn find_live_by_hash(
    conn: &mut PgConnection,
    hash: &[u8; 32],
    now: OffsetDateTime,
) -> Result<Option<LiveToken>, DataError> {
    let record = sqlx::query!(
        "SELECT t.id, t.user_id, t.team_id, u.issuer AS owner_issuer
         FROM gateway_tokens t
         JOIN users u ON u.id = t.user_id
         WHERE t.hash = $1 AND t.revoked_at IS NULL
             AND (t.expires_at IS NULL OR t.expires_at > $2)",
        hash.as_slice(),
        now
    )
    .fetch_optional(conn)
    .await?;
    Ok(record.map(|record| LiveToken {
        id: GatewayTokenId::from_uuid(record.id),
        user_id: UserId::from_uuid(record.user_id),
        team_id: record.team_id.map(TeamId::from_uuid),
        owner_issuer: record.owner_issuer,
    }))
}

/// Records that the token `id` was used at `now`. Writes only when no use is recorded in the minute
/// before, so that a busy token costs one write a minute; `true` when it wrote.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses.
pub async fn touch(
    conn: &mut PgConnection,
    id: GatewayTokenId,
    now: OffsetDateTime,
) -> Result<bool, DataError> {
    let done = sqlx::query!(
        "UPDATE gateway_tokens SET last_used_at = $2
         WHERE id = $1
             AND (last_used_at IS NULL OR last_used_at < $2::timestamptz - interval '1 minute')",
        id.as_uuid(),
        now
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}
