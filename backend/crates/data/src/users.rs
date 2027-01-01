//! The users, and the `owners` row each of them has.

use axon_core::{TeamId, TeamInviteId, UserId, UserRole, UserStatus};
use sqlx::{PgConnection, PgTransaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::stored;
use crate::page_bounds;
use crate::user_changes::notify_user_changed;
use crate::{
    DataError, LOCAL_ISSUER, LOCAL_SUBJECT, Pagination, ResultSet, TOMBSTONE_USER_ID, invites,
    teams,
};

/// The advisory lock taken first by whatever can leave the deployment without an active admin, by
/// every enabling and disabling, and by the admin actions on a team without an active owner, which
/// rely on no status changing meanwhile: `axonadmn`.
pub const ADMIN_LOCK_KEY: i64 = 0x6178_6f6e_6164_6d6e;
const LOCAL_DISPLAY_NAME: &str = "Local admin";
/// The column of a user's status, as [`DataError::Decode`] names it.
pub(crate) const STATUS: &str = "users.status";

/// A user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserRow {
    pub id: UserId,
    pub issuer: String,
    pub subject: String,
    pub email: Option<String>,
    pub email_verified: bool,
    pub display_name: String,
    pub role: UserRole,
    pub status: UserStatus,
    pub last_seen_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

/// A user to insert.
pub struct NewUser {
    pub id: UserId,
    pub issuer: String,
    pub subject: String,
    pub profile: Profile,
    pub role: UserRole,
    pub status: UserStatus,
}

/// What the identity provider says about a user.
pub struct Profile {
    pub email: Option<String>,
    pub email_verified: bool,
    pub display_name: String,
}

/// Which users [`list`] returns. The default is all of them.
#[derive(Default)]
pub struct UserFilter {
    /// Text the email or the display name contains, whatever its case.
    pub search: Option<String>,
    pub status: Option<UserStatus>,
}

/// A row as stored, its enums still text.
struct Record {
    id: Uuid,
    issuer: String,
    subject: String,
    email: Option<String>,
    email_verified: bool,
    display_name: String,
    role: String,
    status: String,
    last_seen_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

impl TryFrom<Record> for UserRow {
    type Error = DataError;

    fn try_from(record: Record) -> Result<Self, DataError> {
        Ok(Self {
            id: UserId::from_uuid(record.id),
            issuer: record.issuer,
            subject: record.subject,
            email: record.email,
            email_verified: record.email_verified,
            display_name: record.display_name,
            role: stored(&record.role, "users.role")?,
            status: stored(&record.status, STATUS)?,
            last_seen_at: record.last_seen_at,
            created_at: record.created_at,
            updated_at: record.updated_at,
        })
    }
}

fn row(record: Option<Record>) -> Result<Option<UserRow>, DataError> {
    record.map(UserRow::try_from).transpose()
}

/// Inserts a user and its `owners` row. `None` means that the `(issuer, subject)` already has a
/// user, inserted by another request: the caller must then roll `tx` back, which drops the `owners`
/// row inserted here.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses the user.
pub async fn insert(
    tx: &mut PgTransaction<'_>,
    user: &NewUser,
) -> Result<Option<UserRow>, DataError> {
    sqlx::query!(
        "INSERT INTO owners (id, kind) VALUES ($1, 'user')",
        user.id.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    let record = sqlx::query_as!(
        Record,
        "INSERT INTO users
             (id, issuer, subject, email, email_verified, display_name, role, status)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (issuer, subject) DO NOTHING
         RETURNING id, issuer, subject, email, email_verified, display_name, role, status,
             last_seen_at, created_at, updated_at",
        user.id.as_uuid(),
        user.issuer,
        user.subject,
        user.profile.email.as_deref(),
        user.profile.email_verified,
        user.profile.display_name,
        user.role.as_str(),
        user.status.as_str(),
    )
    .fetch_optional(&mut **tx)
    .await?;
    row(record)
}

/// The user `id`, whoever it is.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked, and [`DataError::Decode`] when the row
/// cannot be read.
pub async fn get(conn: &mut PgConnection, id: UserId) -> Result<Option<UserRow>, DataError> {
    let record = sqlx::query_as!(
        Record,
        "SELECT id, issuer, subject, email, email_verified, display_name, role, status,
             last_seen_at, created_at, updated_at
         FROM users WHERE id = $1",
        id.as_uuid()
    )
    .fetch_optional(conn)
    .await?;
    row(record)
}

/// The user `id`, whoever it is, its row locked until `tx` ends: no one else writes or deletes it
/// meanwhile. The row is what the last committed change left, waited for if need be. It comes third
/// in the lock order (see the crate documentation).
///
/// # Errors
///
/// As [`get`].
pub async fn get_for_update(
    tx: &mut PgTransaction<'_>,
    id: UserId,
) -> Result<Option<UserRow>, DataError> {
    let record = sqlx::query_as!(
        Record,
        "SELECT id, issuer, subject, email, email_verified, display_name, role, status,
             last_seen_at, created_at, updated_at
         FROM users WHERE id = $1 FOR UPDATE",
        id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    row(record)
}

/// The user `id` as administration sees it: neither the tombstone nor the local user.
///
/// # Errors
///
/// As [`get`].
pub async fn get_visible(
    conn: &mut PgConnection,
    id: UserId,
) -> Result<Option<UserRow>, DataError> {
    let record = sqlx::query_as!(
        Record,
        "SELECT id, issuer, subject, email, email_verified, display_name, role, status,
             last_seen_at, created_at, updated_at
         FROM users WHERE id = $1 AND id <> $2 AND issuer <> $3",
        id.as_uuid(),
        TOMBSTONE_USER_ID.as_uuid(),
        LOCAL_ISSUER
    )
    .fetch_optional(conn)
    .await?;
    row(record)
}

/// The user an identity provider knows as `subject`.
///
/// # Errors
///
/// As [`get`].
pub async fn find_by_subject(
    conn: &mut PgConnection,
    issuer: &str,
    subject: &str,
) -> Result<Option<UserRow>, DataError> {
    let record = sqlx::query_as!(
        Record,
        "SELECT id, issuer, subject, email, email_verified, display_name, role, status,
             last_seen_at, created_at, updated_at
         FROM users WHERE issuer = $1 AND subject = $2",
        issuer,
        subject
    )
    .fetch_optional(conn)
    .await?;
    row(record)
}

/// Writes what a sign-in says about the user, and when it was seen. `updated_at` moves only when the
/// profile changes. Role and status stay, and no notification is sent.
///
/// # Errors
///
/// As [`get`].
pub async fn update_profile(
    conn: &mut PgConnection,
    id: UserId,
    profile: &Profile,
    seen_at: OffsetDateTime,
) -> Result<Option<UserRow>, DataError> {
    let record = sqlx::query_as!(
        Record,
        "UPDATE users SET
             email = $2,
             email_verified = $3,
             display_name = $4,
             last_seen_at = $5,
             updated_at = CASE
                 WHEN (email, email_verified, display_name) IS DISTINCT FROM ($2, $3, $4)
                 THEN now()
                 ELSE updated_at
             END
         WHERE id = $1
         RETURNING id, issuer, subject, email, email_verified, display_name, role, status,
             last_seen_at, created_at, updated_at",
        id.as_uuid(),
        profile.email.as_deref(),
        profile.email_verified,
        profile.display_name,
        seen_at
    )
    .fetch_optional(conn)
    .await?;
    row(record)
}

/// Sets the status of a user and announces the change. Whether the transition is allowed is for the
/// caller to decide.
///
/// # Errors
///
/// As [`get`].
pub async fn set_status(
    tx: &mut PgTransaction<'_>,
    id: UserId,
    status: UserStatus,
) -> Result<Option<UserRow>, DataError> {
    let record = sqlx::query_as!(
        Record,
        "UPDATE users SET status = $2, updated_at = now() WHERE id = $1
         RETURNING id, issuer, subject, email, email_verified, display_name, role, status,
             last_seen_at, created_at, updated_at",
        id.as_uuid(),
        status.as_str()
    )
    .fetch_optional(&mut **tx)
    .await?;
    announced(tx, record).await
}

/// Sets the role of a user and announces the change. Whether the change is allowed is for the caller
/// to decide.
///
/// # Errors
///
/// As [`get`].
pub async fn set_role(
    tx: &mut PgTransaction<'_>,
    id: UserId,
    role: UserRole,
) -> Result<Option<UserRow>, DataError> {
    let record = sqlx::query_as!(
        Record,
        "UPDATE users SET role = $2, updated_at = now() WHERE id = $1
         RETURNING id, issuer, subject, email, email_verified, display_name, role, status,
             last_seen_at, created_at, updated_at",
        id.as_uuid(),
        role.as_str()
    )
    .fetch_optional(&mut **tx)
    .await?;
    announced(tx, record).await
}

/// The row a statement changed, announced when there is one.
async fn announced(
    tx: &mut PgTransaction<'_>,
    record: Option<Record>,
) -> Result<Option<UserRow>, DataError> {
    let user = row(record)?;
    if let Some(user) = &user {
        notify_user_changed(tx, user.id).await?;
    }
    Ok(user)
}

/// Deletes a user with its `owners` row, and so its memberships and personal tokens and provider
/// keys, and announces it. The invites it made that are open at `now` are revoked first and
/// returned, each with its team, in no particular order, for the caller to record. Every invite it
/// created or redeemed and every provider key it created or updated points at the tombstone from
/// then on. `None` when there is no such user, and for the tombstone and the local user, which stay.
///
/// Takes the locks of [`teams::lock_for_member`]. The caller takes them itself before it checks with
/// [`teams::sole_owned_by`] that no team loses its only active owner.
///
/// # Errors
///
/// [`DataError::Query`] when the database refuses.
#[expect(
    clippy::too_many_lines,
    reason = "one transaction walks the row lock order in place"
)]
pub async fn delete(
    tx: &mut PgTransaction<'_>,
    id: UserId,
    now: OffsetDateTime,
) -> Result<Option<Vec<(TeamInviteId, TeamId)>>, DataError> {
    teams::lock_for_member(tx, id).await?;
    // The lock keeps new references to the user from appearing until the transaction ends.
    let found = sqlx::query!(
        "SELECT id FROM users WHERE id = $1 AND id <> $2 AND issuer <> $3 FOR UPDATE",
        id.as_uuid(),
        TOMBSTONE_USER_ID.as_uuid(),
        LOCAL_ISSUER
    )
    .fetch_optional(&mut **tx)
    .await?;
    if found.is_none() {
        return Ok(None);
    }
    // In id order, as `teams::delete` takes them: a team the user has left is not locked here.
    sqlx::query!(
        "SELECT id FROM team_invites
         WHERE created_by = $1 OR redeemed_by = $1
         ORDER BY id FOR UPDATE",
        id.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    // Under the lock, so that no invite of this user can be committed after this and stay open.
    let revoked = invites::revoke_open_by_creator(tx, id, None, now).await?;
    sqlx::query!(
        "UPDATE team_invites SET created_by = $2 WHERE created_by = $1",
        id.as_uuid(),
        TOMBSTONE_USER_ID.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE team_invites SET redeemed_by = $2 WHERE redeemed_by = $1",
        id.as_uuid(),
        TOMBSTONE_USER_ID.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "SELECT id FROM provider_credentials
         WHERE created_by = $1 OR updated_by = $1
         ORDER BY id FOR UPDATE",
        id.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE provider_credentials SET created_by = $2 WHERE created_by = $1",
        id.as_uuid(),
        TOMBSTONE_USER_ID.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE provider_credentials SET updated_by = $2 WHERE updated_by = $1",
        id.as_uuid(),
        TOMBSTONE_USER_ID.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "SELECT id FROM routes
         WHERE created_by = $1 OR updated_by = $1
         ORDER BY id FOR UPDATE",
        id.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE routes SET created_by = $2 WHERE created_by = $1",
        id.as_uuid(),
        TOMBSTONE_USER_ID.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE routes SET updated_by = $2 WHERE updated_by = $1",
        id.as_uuid(),
        TOMBSTONE_USER_ID.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "SELECT id FROM usage_events
         WHERE actor_id = $1
         ORDER BY id FOR UPDATE",
        id.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE usage_events SET actor_id = $2 WHERE actor_id = $1",
        id.as_uuid(),
        TOMBSTONE_USER_ID.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!("DELETE FROM owners WHERE id = $1", id.as_uuid())
        .execute(&mut **tx)
        .await?;
    notify_user_changed(tx, id).await?;
    Ok(Some(revoked))
}

/// Locks the user `id` until `tx` ends, waiting for whoever holds it. No one else updates or
/// deletes the row meanwhile, while rows that only refer to the user, such as a token or a provider
/// key, can still be added. `false` when there is no such user. Take it after teams and before any
/// other row (see "Transactions and locks" in the crate documentation).
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn lock(tx: &mut PgTransaction<'_>, id: UserId) -> Result<bool, DataError> {
    // Not `FOR UPDATE`, which would also hold up every row that only refers to the user.
    let found = sqlx::query!(
        "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE",
        id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(found.is_some())
}

/// Takes [`ADMIN_LOCK_KEY`] until `tx` ends, waiting for whoever holds it.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn lock_admins(tx: &mut PgTransaction<'_>) -> Result<(), DataError> {
    sqlx::query!("SELECT pg_advisory_xact_lock($1)", ADMIN_LOCK_KEY)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// How many admins are active. The tombstone never counts, and the local user only when
/// `include_local`, which is for `api_key` mode.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn count_active_admins(
    conn: &mut PgConnection,
    include_local: bool,
) -> Result<i64, DataError> {
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM users
         WHERE role = 'admin' AND status = 'active' AND id <> $1 AND ($2 OR issuer <> $3)"#,
        TOMBSTONE_USER_ID.as_uuid(),
        include_local,
        LOCAL_ISSUER
    )
    .fetch_one(conn)
    .await?;
    Ok(count)
}

/// The local user of `api_key` mode, as an active admin: inserted with `new_id` when there is none,
/// and otherwise given that role and status back if it lost them. Takes [`lock_admins`].
///
/// # Errors
///
/// As [`get`].
pub async fn ensure_local_admin(
    tx: &mut PgTransaction<'_>,
    new_id: UserId,
) -> Result<UserRow, DataError> {
    lock_admins(tx).await?;
    let record = sqlx::query_as!(
        Record,
        "UPDATE users SET role = 'admin', status = 'active', updated_at = now()
         WHERE issuer = $1 AND subject = $2 AND (role <> 'admin' OR status <> 'active')
         RETURNING id, issuer, subject, email, email_verified, display_name, role, status,
             last_seen_at, created_at, updated_at",
        LOCAL_ISSUER,
        LOCAL_SUBJECT
    )
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(restored) = announced(tx, record).await? {
        return Ok(restored);
    }
    if let Some(unchanged) = find_by_subject(tx, LOCAL_ISSUER, LOCAL_SUBJECT).await? {
        return Ok(unchanged);
    }
    let local = NewUser {
        id: new_id,
        issuer: LOCAL_ISSUER.to_owned(),
        subject: LOCAL_SUBJECT.to_owned(),
        profile: Profile {
            email: None,
            email_verified: false,
            display_name: LOCAL_DISPLAY_NAME.to_owned(),
        },
        role: UserRole::Admin,
        status: UserStatus::Active,
    };
    // Only this function inserts the local user, under the lock, so there is no conflict.
    insert(tx, &local)
        .await?
        .ok_or_else(|| sqlx::Error::RowNotFound.into())
}

/// The `ILIKE` pattern of the texts that contain `text`, its wildcards taken literally.
fn containing(text: &str) -> String {
    let escaped = text
        .replace('\\', r"\\")
        .replace('%', r"\%")
        .replace('_', r"\_");
    format!("%{escaped}%")
}

/// One page of the users `filter` selects, the newest first, without the tombstone and the local
/// user.
///
/// # Errors
///
/// [`DataError::InvalidPagination`] for a page out of range, and as [`get`].
pub async fn list(
    conn: &mut PgConnection,
    filter: &UserFilter,
    page: Pagination,
) -> Result<ResultSet<UserRow>, DataError> {
    let (limit, offset) = page_bounds(page)?;
    let pattern = filter.search.as_deref().map(containing);
    let status = filter.status.map(UserStatus::as_str);

    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "total!" FROM users
         WHERE id <> $1 AND issuer <> $2
             AND ($3::text IS NULL OR status = $3)
             AND ($4::text IS NULL
                 OR email ILIKE $4 ESCAPE '\' OR display_name ILIKE $4 ESCAPE '\')"#,
        TOMBSTONE_USER_ID.as_uuid(),
        LOCAL_ISSUER,
        status,
        pattern.as_deref()
    )
    .fetch_one(&mut *conn)
    .await?;
    let records = sqlx::query_as!(
        Record,
        r"SELECT id, issuer, subject, email, email_verified, display_name, role, status,
             last_seen_at, created_at, updated_at
         FROM users
         WHERE id <> $1 AND issuer <> $2
             AND ($3::text IS NULL OR status = $3)
             AND ($4::text IS NULL
                 OR email ILIKE $4 ESCAPE '\' OR display_name ILIKE $4 ESCAPE '\')
         ORDER BY created_at DESC, id DESC
         LIMIT $5 OFFSET $6",
        TOMBSTONE_USER_ID.as_uuid(),
        LOCAL_ISSUER,
        status,
        pattern.as_deref(),
        limit,
        offset
    )
    .fetch_all(conn)
    .await?;

    Ok(ResultSet {
        data: records
            .into_iter()
            .map(UserRow::try_from)
            .collect::<Result<_, _>>()?,
        total: total.unsigned_abs(),
        pagination: Some(page),
    })
}
