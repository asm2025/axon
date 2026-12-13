//! The invites into a team. Only the hash of a code is stored, and no row carries it.
//!
//! An invite is open while it is neither redeemed nor revoked and `expires_at` is still to come.

use axon_core::{TeamId, TeamInviteId, UserId};
use sqlx::{PgConnection, PgTransaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::DataError;

/// An invite, without the hash of its code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InviteRow {
    pub id: TeamInviteId,
    pub team_id: TeamId,
    pub email: Option<String>,
    pub created_by: UserId,
    pub expires_at: OffsetDateTime,
    pub redeemed_by: Option<UserId>,
    pub redeemed_at: Option<OffsetDateTime>,
    pub revoked_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

/// An invite to insert.
pub struct NewInvite<'a> {
    pub id: TeamInviteId,
    pub team_id: TeamId,
    pub code_hash: &'a [u8; 32],
    pub email: Option<String>,
    pub created_by: UserId,
    pub expires_at: OffsetDateTime,
}

/// An open invite, with the name of the team it leads into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenInvite {
    pub invite: InviteRow,
    pub team_name: String,
}

/// A row as stored.
struct Record {
    id: Uuid,
    team_id: Uuid,
    email: Option<String>,
    created_by: Uuid,
    expires_at: OffsetDateTime,
    redeemed_by: Option<Uuid>,
    redeemed_at: Option<OffsetDateTime>,
    revoked_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
}

impl From<Record> for InviteRow {
    fn from(record: Record) -> Self {
        Self {
            id: TeamInviteId::from_uuid(record.id),
            team_id: TeamId::from_uuid(record.team_id),
            email: record.email,
            created_by: UserId::from_uuid(record.created_by),
            expires_at: record.expires_at,
            redeemed_by: record.redeemed_by.map(UserId::from_uuid),
            redeemed_at: record.redeemed_at,
            revoked_at: record.revoked_at,
            created_at: record.created_at,
        }
    }
}

/// Inserts an invite, if its creator owns the team: `None` when there is no such team, or the
/// creator is not one of its owners.
///
/// Locks the team, then the creator's membership, until `tx` ends. A demotion or a removal under way
/// is waited for and then counted, and one that comes later waits and then sees the invite, so that
/// [`revoke_open_by_creator`] misses none.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses the invite.
pub async fn create(
    tx: &mut PgTransaction<'_>,
    invite: &NewInvite<'_>,
) -> Result<Option<InviteRow>, DataError> {
    let team = sqlx::query!(
        "SELECT id FROM teams WHERE id = $1 FOR KEY SHARE",
        invite.team_id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    if team.is_none() {
        return Ok(None);
    }
    // The user row before the membership, as the lock order has it. The insert's foreign key
    // would take the same lock later.
    lock_user(tx, invite.created_by).await?;
    let owner = sqlx::query!(
        "SELECT user_id FROM team_members
         WHERE team_id = $1 AND user_id = $2 AND role = 'owner'
         FOR SHARE",
        invite.team_id.as_uuid(),
        invite.created_by.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    if owner.is_none() {
        return Ok(None);
    }
    let record = sqlx::query_as!(
        Record,
        "INSERT INTO team_invites (id, team_id, code_hash, email, created_by, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6)
         RETURNING id, team_id, email, created_by, expires_at, redeemed_by, redeemed_at,
             revoked_at, created_at",
        invite.id.as_uuid(),
        invite.team_id.as_uuid(),
        invite.code_hash.as_slice(),
        invite.email.as_deref(),
        invite.created_by.as_uuid(),
        invite.expires_at
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(Some(record.into()))
}

/// The invites of `team` that are open at `now`, the newest first.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn list_open(
    conn: &mut PgConnection,
    team: TeamId,
    now: OffsetDateTime,
) -> Result<Vec<InviteRow>, DataError> {
    let records = sqlx::query_as!(
        Record,
        "SELECT id, team_id, email, created_by, expires_at, redeemed_by, redeemed_at,
             revoked_at, created_at
         FROM team_invites
         WHERE team_id = $1
             AND redeemed_at IS NULL AND revoked_at IS NULL AND expires_at > $2
         ORDER BY created_at DESC, id DESC",
        team.as_uuid(),
        now
    )
    .fetch_all(conn)
    .await?;
    Ok(records.into_iter().map(InviteRow::from).collect())
}

/// The invite whose code hashes to `code_hash`, if it is open at `now`.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn find_open_by_hash(
    conn: &mut PgConnection,
    code_hash: &[u8; 32],
    now: OffsetDateTime,
) -> Result<Option<OpenInvite>, DataError> {
    let record = sqlx::query!(
        "SELECT i.id, i.team_id, i.email, i.created_by, i.expires_at, i.redeemed_by,
             i.redeemed_at, i.revoked_at, i.created_at, t.name AS team_name
         FROM team_invites i
         JOIN teams t ON t.id = i.team_id
         WHERE i.code_hash = $1
             AND i.redeemed_at IS NULL AND i.revoked_at IS NULL AND i.expires_at > $2",
        code_hash.as_slice(),
        now
    )
    .fetch_optional(conn)
    .await?;
    Ok(record.map(|record| OpenInvite {
        invite: Record {
            id: record.id,
            team_id: record.team_id,
            email: record.email,
            created_by: record.created_by,
            expires_at: record.expires_at,
            redeemed_by: record.redeemed_by,
            redeemed_at: record.redeemed_at,
            revoked_at: record.revoked_at,
            created_at: record.created_at,
        }
        .into(),
        team_name: record.team_name,
    }))
}

/// Marks the invite `id` as redeemed by `user`. `false` when it is not open at `now`, so of two
/// concurrent calls one wins.
///
/// Locks the invite's team until `tx` ends, before the invite itself: deleting a team takes them in
/// that order, so the two cannot deadlock.
///
/// The caller adds the member in the same transaction, and rolls back when `user` already is one, so
/// that the code stays unused.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses.
pub async fn redeem(
    tx: &mut PgTransaction<'_>,
    id: TeamInviteId,
    user: UserId,
    now: OffsetDateTime,
) -> Result<bool, DataError> {
    sqlx::query!(
        "SELECT t.id FROM teams t
         JOIN team_invites i ON i.team_id = t.id
         WHERE i.id = $1
         FOR KEY SHARE OF t",
        id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    // The user row before the invite, as the lock order has it. The update's foreign key would
    // take the same lock later.
    lock_user(tx, user).await?;
    let redeemed = sqlx::query!(
        "UPDATE team_invites SET redeemed_by = $2, redeemed_at = $3
         WHERE id = $1 AND redeemed_at IS NULL AND revoked_at IS NULL AND expires_at > $3
         RETURNING id",
        id.as_uuid(),
        user.as_uuid(),
        now
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(redeemed.is_some())
}

/// Revokes the invite `id` of `team`. `false` when that team has no such invite open at `now`.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses.
pub async fn revoke(
    conn: &mut PgConnection,
    team: TeamId,
    id: TeamInviteId,
    now: OffsetDateTime,
) -> Result<bool, DataError> {
    let done = sqlx::query!(
        "UPDATE team_invites SET revoked_at = $3
         WHERE id = $2 AND team_id = $1
             AND redeemed_at IS NULL AND revoked_at IS NULL AND expires_at > $3",
        team.as_uuid(),
        id.as_uuid(),
        now
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Revokes the invites that `creator` made and that are open at `now`: those into `team`, or with
/// `None` those into every team. Returns each revoked invite with its team, in no particular order.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses.
pub async fn revoke_open_by_creator(
    conn: &mut PgConnection,
    creator: UserId,
    team: Option<TeamId>,
    now: OffsetDateTime,
) -> Result<Vec<(TeamInviteId, TeamId)>, DataError> {
    let revoked = sqlx::query!(
        "UPDATE team_invites SET revoked_at = $3
         WHERE created_by = $1 AND ($2::uuid IS NULL OR team_id = $2)
             AND redeemed_at IS NULL AND revoked_at IS NULL AND expires_at > $3
         RETURNING id, team_id",
        creator.as_uuid(),
        team.map(TeamId::as_uuid),
        now
    )
    .fetch_all(conn)
    .await?;
    Ok(revoked
        .into_iter()
        .map(|invite| {
            (
                TeamInviteId::from_uuid(invite.id),
                TeamId::from_uuid(invite.team_id),
            )
        })
        .collect())
}

/// Keeps `user` from being deleted until `tx` ends, as a row that refers to it does. A missing user
/// is left for the foreign key to refuse.
async fn lock_user(tx: &mut PgTransaction<'_>, user: UserId) -> Result<(), DataError> {
    sqlx::query!(
        "SELECT id FROM users WHERE id = $1 FOR KEY SHARE",
        user.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(())
}
