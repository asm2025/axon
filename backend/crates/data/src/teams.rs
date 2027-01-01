//! The teams, their `owners` rows, and their members.

use std::collections::HashMap;

use axon_core::{TeamId, TeamRole, UserId, UserStatus};
use sqlx::{Acquire, PgConnection, PgTransaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::stored;
use crate::users::STATUS;
use crate::{DataError, LOCAL_ISSUER, Pagination, ResultSet, page_bounds};

/// A team.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamRow {
    pub id: TeamId,
    pub name: String,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

/// A member of a team.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberRow {
    pub user_id: UserId,
    pub display_name: String,
    pub email: Option<String>,
    pub status: UserStatus,
    pub role: TeamRole,
    pub joined_at: OffsetDateTime,
}

/// A team with no active owner, and the members an admin may see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerlessTeam {
    pub team: TeamRow,
    pub members: Vec<OwnerlessMember>,
    pub can_delete: bool,
}

/// An owner or active member of an ownerless team.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerlessMember {
    pub user_id: UserId,
    pub display_name: String,
    pub email: Option<String>,
    pub role: TeamRole,
}

/// A team a user belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Membership {
    pub team: TeamRow,
    pub role: TeamRole,
    /// Who created the last invite the user redeemed for this team, if any: the tombstone once
    /// that user is deleted.
    pub invited_by: Option<UserId>,
}

/// A team as stored.
struct Record {
    id: Uuid,
    name: String,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

impl From<Record> for TeamRow {
    fn from(record: Record) -> Self {
        Self {
            id: TeamId::from_uuid(record.id),
            name: record.name,
            created_at: record.created_at,
            updated_at: record.updated_at,
        }
    }
}

/// How many times [`lock_for_member`] takes its locks before it gives up. Each retry follows a
/// membership change that committed while it waited, so a user whose teams change this often is
/// better asked to try again.
pub const LOCK_ATTEMPTS: usize = 8;
/// The column of a member's role, as [`DataError::Decode`] names it.
const ROLE: &str = "team_members.role";

/// Inserts a team, its `owners` row, and `creator` as its owner.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses the team.
pub async fn create(
    tx: &mut PgTransaction<'_>,
    id: TeamId,
    name: &str,
    creator: UserId,
) -> Result<TeamRow, DataError> {
    sqlx::query!(
        "INSERT INTO owners (id, kind) VALUES ($1, 'team')",
        id.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    let record = sqlx::query_as!(
        Record,
        "INSERT INTO teams (id, name) VALUES ($1, $2)
         RETURNING id, name, created_at, updated_at",
        id.as_uuid(),
        name
    )
    .fetch_one(&mut **tx)
    .await?;
    add_member(tx, id, creator, TeamRole::Owner).await?;
    Ok(record.into())
}

/// The team `id`.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn get(conn: &mut PgConnection, id: TeamId) -> Result<Option<TeamRow>, DataError> {
    let record = sqlx::query_as!(
        Record,
        "SELECT id, name, created_at, updated_at FROM teams WHERE id = $1",
        id.as_uuid()
    )
    .fetch_optional(conn)
    .await?;
    Ok(record.map(TeamRow::from))
}

/// Gives the team `id` another name.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses the name.
pub async fn rename(
    conn: &mut PgConnection,
    id: TeamId,
    name: &str,
) -> Result<Option<TeamRow>, DataError> {
    let record = sqlx::query_as!(
        Record,
        "UPDATE teams SET name = $2, updated_at = now() WHERE id = $1
         RETURNING id, name, created_at, updated_at",
        id.as_uuid(),
        name
    )
    .fetch_optional(conn)
    .await?;
    Ok(record.map(TeamRow::from))
}

/// Deletes a team with its `owners` row, and so its memberships, invites and provider keys. `false`
/// when there is no such team. The caller holds the team ([`lock`]).
///
/// The invites and then the keys are locked in id order first. The deletion of a user who has left
/// the team writes the same rows without holding the team, and the cascade would take them in any
/// order, so the two could deadlock.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses.
pub async fn delete(tx: &mut PgTransaction<'_>, id: TeamId) -> Result<bool, DataError> {
    sqlx::query!(
        "SELECT id FROM team_invites WHERE team_id = $1 ORDER BY id FOR UPDATE",
        id.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    sqlx::query!(
        "SELECT id FROM provider_credentials WHERE owner_id = $1 ORDER BY id FOR UPDATE",
        id.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    sqlx::query!(
        "SELECT id FROM routes WHERE owner_id = $1 ORDER BY id FOR UPDATE",
        id.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    sqlx::query!(
        "SELECT id FROM usage_events WHERE owner_id = $1 ORDER BY id FOR UPDATE",
        id.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    let done = sqlx::query!(
        "DELETE FROM owners WHERE id = $1 AND kind = 'team'",
        id.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Locks the team `id` until `tx` ends, waiting for whoever holds it. `false` when there is no such
/// team. Take it before any check of how many owners the team has, and before any lock on a user or
/// another row (see "Transactions and locks" in the crate documentation).
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn lock(tx: &mut PgTransaction<'_>, id: TeamId) -> Result<bool, DataError> {
    let found = sqlx::query!(
        "SELECT id FROM teams WHERE id = $1 FOR UPDATE",
        id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(found.is_some())
}

/// Locks every team `user` belongs to, in id order, and then the user, until `tx` ends. Returns the
/// teams in id order. Meanwhile no owner of those teams changes under [`lock`], and `user` neither
/// creates nor joins a team, so what [`sole_owned_by`] says of it next stays true.
///
/// No team is locked while the user is held: when the user's teams change before the user is locked,
/// every lock taken here is released and all are taken again, up to [`LOCK_ATTEMPTS`] times in
/// all.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked, and [`DataError::LockContended`] when
/// the user's teams changed during every attempt.
pub async fn lock_for_member(
    tx: &mut PgTransaction<'_>,
    user: UserId,
) -> Result<Vec<TeamId>, DataError> {
    for _ in 0..LOCK_ATTEMPTS {
        // A savepoint: rolling back to it releases the locks taken since.
        let mut attempt = tx.begin().await?;
        let locked = sqlx::query_scalar!(
            "SELECT t.id FROM teams t
             JOIN team_members m ON m.team_id = t.id
             WHERE m.user_id = $1
             ORDER BY t.id
             FOR UPDATE OF t",
            user.as_uuid()
        )
        .fetch_all(&mut *attempt)
        .await?;
        // After the teams, as the lock order has it. A new membership refers to this row.
        sqlx::query!(
            "SELECT id FROM users WHERE id = $1 FOR UPDATE",
            user.as_uuid()
        )
        .fetch_optional(&mut *attempt)
        .await?;
        // A membership can commit, or go, while the statements above wait. None can be added now.
        let current = sqlx::query_scalar!(
            "SELECT team_id FROM team_members WHERE user_id = $1 ORDER BY team_id",
            user.as_uuid()
        )
        .fetch_all(&mut *attempt)
        .await?;
        if current == locked {
            attempt.commit().await?;
            return Ok(locked.into_iter().map(TeamId::from_uuid).collect());
        }
        attempt.rollback().await?;
    }
    Err(DataError::LockContended)
}

/// The role of `user` in `team`, `None` when it is not a member.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked, and [`DataError::Decode`] when the role
/// cannot be read.
pub async fn member_role(
    conn: &mut PgConnection,
    team: TeamId,
    user: UserId,
) -> Result<Option<TeamRole>, DataError> {
    let role = sqlx::query_scalar!(
        "SELECT role FROM team_members WHERE team_id = $1 AND user_id = $2",
        team.as_uuid(),
        user.as_uuid()
    )
    .fetch_optional(conn)
    .await?;
    role.as_deref().map(|role| stored(role, ROLE)).transpose()
}

/// The members of `team`, in the order they joined.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked, and [`DataError::Decode`] when a row
/// cannot be read.
pub async fn members(conn: &mut PgConnection, team: TeamId) -> Result<Vec<MemberRow>, DataError> {
    let records = sqlx::query!(
        "SELECT m.user_id, u.display_name, u.email, u.status, m.role, m.created_at
         FROM team_members m
         JOIN users u ON u.id = m.user_id
         WHERE m.team_id = $1
         ORDER BY m.created_at, m.user_id",
        team.as_uuid()
    )
    .fetch_all(conn)
    .await?;
    records
        .into_iter()
        .map(|record| {
            Ok(MemberRow {
                user_id: UserId::from_uuid(record.user_id),
                display_name: record.display_name,
                email: record.email,
                status: stored(&record.status, STATUS)?,
                role: stored(&record.role, ROLE)?,
                joined_at: record.created_at,
            })
        })
        .collect()
}

/// The teams of `user`, by name and then by id.
///
/// # Errors
///
/// As [`members`].
pub async fn memberships(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<Vec<Membership>, DataError> {
    // A user who left a team and came back has redeemed several invites for it.
    let records = sqlx::query!(
        r#"SELECT t.id, t.name, t.created_at, t.updated_at, m.role,
             i.created_by AS "invited_by?"
         FROM team_members m
         JOIN teams t ON t.id = m.team_id
         LEFT JOIN (
             SELECT DISTINCT ON (team_id) team_id, created_by
             FROM team_invites
             WHERE redeemed_by = $1
             ORDER BY team_id, redeemed_at DESC
         ) i ON i.team_id = m.team_id
         WHERE m.user_id = $1
         ORDER BY t.name, t.id"#,
        user.as_uuid()
    )
    .fetch_all(conn)
    .await?;
    records
        .into_iter()
        .map(|record| {
            Ok(Membership {
                team: TeamRow {
                    id: TeamId::from_uuid(record.id),
                    name: record.name,
                    created_at: record.created_at,
                    updated_at: record.updated_at,
                },
                role: stored(&record.role, ROLE)?,
                invited_by: record.invited_by.map(UserId::from_uuid),
            })
        })
        .collect()
}

/// Makes `user` a member of `team`. `false` when it already is one, whose role then stays.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses, as for a missing team or user.
pub async fn add_member(
    conn: &mut PgConnection,
    team: TeamId,
    user: UserId,
    role: TeamRole,
) -> Result<bool, DataError> {
    let done = sqlx::query!(
        "INSERT INTO team_members (team_id, user_id, role) VALUES ($1, $2, $3)
         ON CONFLICT DO NOTHING",
        team.as_uuid(),
        user.as_uuid(),
        role.as_str()
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Sets the role of a member. `false` when `user` is not a member of `team`. Whether the team keeps
/// an owner is for the caller to check, under [`lock`].
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses.
pub async fn set_member_role(
    conn: &mut PgConnection,
    team: TeamId,
    user: UserId,
    role: TeamRole,
) -> Result<bool, DataError> {
    let done = sqlx::query!(
        "UPDATE team_members SET role = $3, updated_at = now() WHERE team_id = $1 AND user_id = $2",
        team.as_uuid(),
        user.as_uuid(),
        role.as_str()
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Removes a member. `false` when `user` is not a member of `team`. Whether the team keeps an owner
/// is for the caller to check, under [`lock`].
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses.
pub async fn remove_member(
    conn: &mut PgConnection,
    team: TeamId,
    user: UserId,
) -> Result<bool, DataError> {
    let done = sqlx::query!(
        "DELETE FROM team_members WHERE team_id = $1 AND user_id = $2",
        team.as_uuid(),
        user.as_uuid()
    )
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Whether `team` has an `active` owner besides `besides`. The local user of `api_key` mode counts
/// only when `include_local`, which is for `api_key` mode.
///
/// The status is stable only under [`crate::users::lock_admins`]. A caller without that lock may see
/// an owner disabled a moment later, which leaves the team without an active owner, as 01 allows.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn has_active_owner(
    conn: &mut PgConnection,
    team: TeamId,
    besides: UserId,
    include_local: bool,
) -> Result<bool, DataError> {
    let found = sqlx::query_scalar!(
        r#"SELECT EXISTS (
            SELECT 1 FROM team_members m
            JOIN users u ON u.id = m.user_id
            WHERE m.team_id = $1 AND m.role = 'owner' AND u.status = 'active'
                AND m.user_id <> $2
                AND ($3 OR u.issuer <> $4)
        ) AS "found!""#,
        team.as_uuid(),
        besides.as_uuid(),
        include_local,
        LOCAL_ISSUER
    )
    .fetch_one(conn)
    .await?;
    Ok(found)
}

/// Whether `team` has no active owner that counts: the same condition as [`list_ownerless`] lists,
/// and must change with it. A team that does not exist is not ownerless. The local user of
/// `api_key` mode counts only when `include_local`, which is for `api_key` mode.
///
/// The status is stable only under [`crate::users::lock_admins`].
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn is_ownerless(
    conn: &mut PgConnection,
    team: TeamId,
    include_local: bool,
) -> Result<bool, DataError> {
    let found = sqlx::query_scalar!(
        r#"SELECT EXISTS (
            SELECT 1 FROM teams t
            WHERE t.id = $1
                AND NOT EXISTS (
                    SELECT 1 FROM team_members m
                    JOIN users u ON u.id = m.user_id
                    WHERE m.team_id = t.id AND m.role = 'owner' AND u.status = 'active'
                        AND ($2 OR u.issuer <> $3)
                ) AND (
                    NOT EXISTS (
                        SELECT 1 FROM team_members m
                        JOIN users u ON u.id = m.user_id
                        WHERE m.team_id = t.id AND m.role = 'owner' AND u.issuer = $3
                    ) OR EXISTS (
                        SELECT 1 FROM team_members m
                        JOIN users u ON u.id = m.user_id
                        WHERE m.team_id = t.id AND u.status = 'active' AND u.issuer <> $3
                    )
                )
        ) AS "found!""#,
        team.as_uuid(),
        include_local,
        LOCAL_ISSUER
    )
    .fetch_one(conn)
    .await?;
    Ok(found)
}

/// Whether the local user is an owner of `team`.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn owned_by_local_user(conn: &mut PgConnection, team: TeamId) -> Result<bool, DataError> {
    let found = sqlx::query_scalar!(
        r#"SELECT EXISTS (
            SELECT 1 FROM team_members m
            JOIN users u ON u.id = m.user_id
            WHERE m.team_id = $1 AND m.role = 'owner' AND u.issuer = $2
        ) AS "found!""#,
        team.as_uuid(),
        LOCAL_ISSUER
    )
    .fetch_one(conn)
    .await?;
    Ok(found)
}

/// Whether `team` stays with the local user alone once `leaver` is gone: the local user is another
/// owner of it, and no other OIDC user is an active member. The local user never leaves a team to
/// itself. Must change together with [`sole_owned_by`], which leaves out the teams this holds for.
///
/// Read under the team lock, not the admin lock, when a member leaves. A member enabled or approved
/// a moment later is then in a team without an active owner, which is listed again.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn returns_to_local_user(
    conn: &mut PgConnection,
    team: TeamId,
    leaver: UserId,
) -> Result<bool, DataError> {
    let found = sqlx::query_scalar!(
        r#"SELECT (
            EXISTS (
                SELECT 1 FROM team_members m
                JOIN users u ON u.id = m.user_id
                WHERE m.team_id = $1 AND m.role = 'owner' AND u.issuer = $3
                    AND m.user_id <> $2
            ) AND NOT EXISTS (
                SELECT 1 FROM team_members m
                JOIN users u ON u.id = m.user_id
                WHERE m.team_id = $1 AND u.status = 'active' AND u.issuer <> $3
                    AND m.user_id <> $2
            )
        ) AS "found!""#,
        team.as_uuid(),
        leaver.as_uuid(),
        LOCAL_ISSUER
    )
    .fetch_one(conn)
    .await?;
    Ok(found)
}

/// One page of the teams with no `active` owner, by name and then by id, each with its owners and
/// its `active` members, in the order they joined, and whether an admin may delete it. The local
/// `api_key` user is left out of the members and counts as an owner only when `include_local`,
/// which is for `api_key` mode. `can_delete` is false when the local user owns the team.
///
/// The statements are not one snapshot, so a team settled meanwhile can still appear; its actions
/// then answer 409 when it now has an active owner, or 404 when it is gone. They also answer 409
/// when the local user owns the team and its last active OIDC member is gone, and a team with
/// `can_delete` false always refuses the deletion.
///
/// # Errors
///
/// [`DataError::InvalidPagination`] for a page out of range, [`DataError::Query`] when the database
/// cannot be asked, and [`DataError::Decode`] when a role cannot be read.
pub async fn list_ownerless(
    conn: &mut PgConnection,
    page: Pagination,
    include_local: bool,
) -> Result<ResultSet<OwnerlessTeam>, DataError> {
    let (limit, offset) = page_bounds(page)?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "total!" FROM teams t
         WHERE NOT EXISTS (
             SELECT 1 FROM team_members m
             JOIN users u ON u.id = m.user_id
             WHERE m.team_id = t.id AND m.role = 'owner' AND u.status = 'active'
                 AND ($1 OR u.issuer <> $2)
         ) AND (
             NOT EXISTS (
                 SELECT 1 FROM team_members m
                 JOIN users u ON u.id = m.user_id
                 WHERE m.team_id = t.id AND m.role = 'owner' AND u.issuer = $2
             ) OR EXISTS (
                 SELECT 1 FROM team_members m
                 JOIN users u ON u.id = m.user_id
                 WHERE m.team_id = t.id AND u.status = 'active' AND u.issuer <> $2
             )
         )"#,
        include_local,
        LOCAL_ISSUER
    )
    .fetch_one(&mut *conn)
    .await?;
    let records = sqlx::query!(
        r#"SELECT t.id, t.name, t.created_at, t.updated_at,
             NOT EXISTS (
                 SELECT 1 FROM team_members m
                 JOIN users u ON u.id = m.user_id
                 WHERE m.team_id = t.id AND m.role = 'owner' AND u.issuer = $4
             ) AS "can_delete!"
         FROM teams t
         WHERE NOT EXISTS (
             SELECT 1 FROM team_members m
             JOIN users u ON u.id = m.user_id
             WHERE m.team_id = t.id AND m.role = 'owner' AND u.status = 'active'
                 AND ($3 OR u.issuer <> $4)
         ) AND (
             NOT EXISTS (
                 SELECT 1 FROM team_members m
                 JOIN users u ON u.id = m.user_id
                 WHERE m.team_id = t.id AND m.role = 'owner' AND u.issuer = $4
             ) OR EXISTS (
                 SELECT 1 FROM team_members m
                 JOIN users u ON u.id = m.user_id
                 WHERE m.team_id = t.id AND u.status = 'active' AND u.issuer <> $4
             )
         )
         ORDER BY t.name, t.id LIMIT $1 OFFSET $2"#,
        limit,
        offset,
        include_local,
        LOCAL_ISSUER
    )
    .fetch_all(&mut *conn)
    .await?;
    let ids: Vec<Uuid> = records.iter().map(|record| record.id).collect();
    let mut by_team = ownerless_members(conn, &ids).await?;
    Ok(ResultSet {
        data: records
            .into_iter()
            .map(|record| OwnerlessTeam {
                members: by_team.remove(&record.id).unwrap_or_default(),
                team: TeamRow {
                    id: TeamId::from_uuid(record.id),
                    name: record.name,
                    created_at: record.created_at,
                    updated_at: record.updated_at,
                },
                can_delete: record.can_delete,
            })
            .collect(),
        total: total.unsigned_abs(),
        pagination: Some(page),
    })
}

/// The owners and `active` members of the teams `ids`, in the order they joined, by team. The local
/// user of `api_key` mode is left out.
async fn ownerless_members(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, Vec<OwnerlessMember>>, DataError> {
    let member_records = sqlx::query!(
        r#"SELECT m.team_id, m.user_id, u.display_name, u.email, m.role
         FROM team_members m
         JOIN users u ON u.id = m.user_id
         WHERE m.team_id = ANY($1::uuid[])
             AND (m.role = 'owner' OR u.status = 'active')
             AND u.issuer <> $2
         ORDER BY m.created_at, m.user_id"#,
        ids,
        LOCAL_ISSUER
    )
    .fetch_all(conn)
    .await?;
    let mut by_team: HashMap<Uuid, Vec<OwnerlessMember>> = HashMap::new();
    for record in member_records {
        by_team
            .entry(record.team_id)
            .or_default()
            .push(OwnerlessMember {
                user_id: UserId::from_uuid(record.user_id),
                display_name: record.display_name,
                email: record.email,
                role: stored(&record.role, ROLE)?,
            });
    }
    Ok(by_team)
}

/// The teams `user` owns that have no other `active` owner, in id order. The local user of
/// `api_key` mode counts as an other owner only when `include_local`, which is for `api_key` mode.
/// Teams that [`returns_to_local_user`] holds for `user` are left out; the two must change
/// together.
///
/// Takes no lock. To act on the answer, as deleting the user does, call [`lock_for_member`] first, in
/// the same transaction. The status is stable only under [`crate::users::lock_admins`]. A caller
/// without that lock may see an owner disabled a moment later, which leaves the team without an
/// active owner, as 01 allows.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn sole_owned_by(
    conn: &mut PgConnection,
    user: UserId,
    include_local: bool,
) -> Result<Vec<TeamId>, DataError> {
    let teams = sqlx::query_scalar!(
        "SELECT m.team_id FROM team_members m
         WHERE m.user_id = $1 AND m.role = 'owner' AND NOT EXISTS (
             SELECT 1 FROM team_members o
             JOIN users u ON u.id = o.user_id
             WHERE o.team_id = m.team_id AND o.role = 'owner' AND u.status = 'active'
                 AND o.user_id <> m.user_id
                 AND ($2 OR u.issuer <> $3)
         ) AND NOT (
             EXISTS (
                 SELECT 1 FROM team_members l
                 JOIN users u ON u.id = l.user_id
                 WHERE l.team_id = m.team_id AND l.role = 'owner' AND u.issuer = $3
                     AND l.user_id <> m.user_id
             ) AND NOT EXISTS (
                 SELECT 1 FROM team_members o
                 JOIN users u ON u.id = o.user_id
                 WHERE o.team_id = m.team_id AND u.status = 'active' AND u.issuer <> $3
                     AND o.user_id <> m.user_id
             )
         )
         ORDER BY m.team_id",
        user.as_uuid(),
        include_local,
        LOCAL_ISSUER
    )
    .fetch_all(conn)
    .await?;
    Ok(teams.into_iter().map(TeamId::from_uuid).collect())
}
