//! The users repository.

use std::pin::pin;
use std::time::Duration;

use axon_core::{
    GatewayTokenId, IdGenerator, ProviderCredentialId, RouteId, RouteStepId, SystemIdGenerator,
    TeamId, TeamInviteId, TeamRole, UserId, UserRole, UserStatus,
};
use axon_data::tokens::{self, NewToken, TokenInsert};
use axon_data::users::{self, Profile, UserFilter, UserRow};
use axon_data::{
    DataError, LOCAL_ISSUER, LOCAL_SUBJECT, Pagination, TOMBSTONE_USER_ID, invites, teams,
};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::time::timeout;
use uuid::Uuid;

use crate::support::{self, set_status};

fn id() -> UserId {
    UserId::generate(&SystemIdGenerator)
}

/// The display names of a page, and the total of its filter.
async fn list(
    pool: &PgPool,
    search: Option<&str>,
    status: Option<UserStatus>,
    page: u64,
    page_size: u64,
) -> Result<(Vec<String>, u64), DataError> {
    let mut connection = pool.acquire().await.unwrap();
    let filter = UserFilter {
        search: search.map(str::to_owned),
        status,
    };
    let result = users::list(&mut connection, &filter, Pagination { page, page_size }).await?;
    assert_eq!(result.pagination, Some(Pagination { page, page_size }));
    let names = result.data.into_iter().map(|user| user.display_name);
    Ok((names.collect(), result.total))
}

async fn get(pool: &PgPool, id: UserId) -> Option<UserRow> {
    let mut connection = pool.acquire().await.unwrap();
    users::get(&mut connection, id).await.unwrap()
}

async fn set_role(pool: &PgPool, id: UserId, role: UserRole) -> Option<UserRow> {
    let mut tx = pool.begin().await.unwrap();
    let row = users::set_role(&mut tx, id, role).await.unwrap();
    tx.commit().await.unwrap();
    row
}

fn now() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap()
}

/// Deletes `id` at [`now`] and commits.
async fn delete(pool: &PgPool, id: UserId) -> Option<Vec<(TeamInviteId, TeamId)>> {
    let mut tx = pool.begin().await.unwrap();
    let revoked = users::delete(&mut tx, id, now()).await.unwrap();
    tx.commit().await.unwrap();
    revoked
}

async fn insert_provider_key(
    pool: &PgPool,
    id: ProviderCredentialId,
    owner: Uuid,
    created_by: Uuid,
    updated_by: Uuid,
) {
    sqlx::query(
        "INSERT INTO provider_credentials
             (id, owner_id, provider_id, label, status, created_by, updated_by)
         VALUES ($1, $2, 'groq', 'Key', 'unchecked', $3, $4)",
    )
    .bind(id.as_uuid())
    .bind(owner)
    .bind(created_by)
    .bind(updated_by)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn insert_then_conflict_returns_none(pool: PgPool) {
    let first = support::new_user("ada", UserRole::Member, UserStatus::Pending);
    let row = support::insert(&pool, &first).await;
    assert_eq!(row.id, first.id);
    assert_eq!(row.issuer, first.issuer);
    assert_eq!(row.subject, "ada");
    assert_eq!(row.email.as_deref(), Some("ada@example.test"));
    assert!(!row.email_verified);
    assert_eq!(row.display_name, "ada");
    assert_eq!(row.role, UserRole::Member);
    assert_eq!(row.status, UserStatus::Pending);
    assert_eq!(row.last_seen_at, None);
    assert_eq!(row.created_at, row.updated_at);

    let second = support::new_user("ada", UserRole::Admin, UserStatus::Active);
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(users::insert(&mut tx, &second).await.unwrap(), None);
    tx.rollback().await.unwrap();

    let owners: i64 = sqlx::query_scalar("SELECT count(*) FROM owners WHERE id = $1")
        .bind(second.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(owners, 0);
    assert_eq!(get(&pool, first.id).await, Some(row));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn find_get_and_get_visible(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let local = support::local_admin(&pool).await;
    let mut connection = pool.acquire().await.unwrap();

    assert_eq!(
        users::find_by_subject(&mut connection, &ada.issuer, "ada")
            .await
            .unwrap(),
        Some(ada.clone())
    );
    assert_eq!(
        users::find_by_subject(&mut connection, "https://other.test", "ada")
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        users::get(&mut connection, ada.id).await.unwrap(),
        Some(ada.clone())
    );
    assert_eq!(
        users::get_visible(&mut connection, ada.id).await.unwrap(),
        Some(ada)
    );
    assert_eq!(users::get(&mut connection, id()).await.unwrap(), None);
    assert_eq!(
        users::get_visible(&mut connection, id()).await.unwrap(),
        None
    );
    for hidden in [TOMBSTONE_USER_ID, local.id] {
        assert!(users::get(&mut connection, hidden).await.unwrap().is_some());
        assert_eq!(
            users::get_visible(&mut connection, hidden).await.unwrap(),
            None
        );
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn get_for_update_locks_the_row(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let lock_at_once = || {
        sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE NOWAIT").bind(ada.id.as_uuid())
    };
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(users::get_for_update(&mut tx, id()).await.unwrap(), None);
    lock_at_once().fetch_one(&pool).await.unwrap();

    assert_eq!(
        users::get_for_update(&mut tx, ada.id).await.unwrap(),
        Some(ada.clone())
    );

    let refused = lock_at_once().fetch_one(&pool).await.unwrap_err();
    let code = refused
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code);
    // `lock_not_available`.
    assert_eq!(code.as_deref(), Some("55P03"));
    tx.rollback().await.unwrap();
    lock_at_once().fetch_one(&pool).await.unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn lock_reports_missing_users_and_holds_the_row(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let lock_at_once = || {
        sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE NOWAIT").bind(ada.id.as_uuid())
    };
    let mut tx = pool.begin().await.unwrap();

    assert!(!users::lock(&mut tx, id()).await.unwrap());
    assert!(users::lock(&mut tx, ada.id).await.unwrap());

    let refused = lock_at_once().fetch_one(&pool).await.unwrap_err();
    let code = refused
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code);
    assert_eq!(code.as_deref(), Some("55P03"));

    tx.rollback().await.unwrap();
    lock_at_once().fetch_one(&pool).await.unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn update_profile_leaves_role_and_status(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Admin, UserStatus::Disabled).await;
    let mut connection = pool.acquire().await.unwrap();
    let profile = Profile {
        email: None,
        email_verified: true,
        display_name: "Ada".to_owned(),
    };
    let first_seen = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    let later = first_seen + Duration::from_secs(60);

    let changed = users::update_profile(&mut connection, ada.id, &profile, first_seen)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(changed.email, None);
    assert!(changed.email_verified);
    assert_eq!(changed.display_name, "Ada");
    assert_eq!(changed.last_seen_at, Some(first_seen));
    assert_eq!(changed.role, UserRole::Admin);
    assert_eq!(changed.status, UserStatus::Disabled);
    assert!(changed.updated_at > ada.updated_at);

    let seen = users::update_profile(&mut connection, ada.id, &profile, later)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(seen.last_seen_at, Some(later));
    assert_eq!(seen.updated_at, changed.updated_at);

    let renamed = Profile {
        display_name: "Countess".to_owned(),
        ..profile
    };
    let latest = later + Duration::from_secs(60);
    let row = users::update_profile(&mut connection, ada.id, &renamed, latest)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.display_name, "Countess");
    assert_eq!(row.last_seen_at, Some(latest));
    assert!(row.updated_at > seen.updated_at);

    assert_eq!(
        users::update_profile(&mut connection, id(), &renamed, latest)
            .await
            .unwrap(),
        None
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn set_status_and_role_write_and_bump_updated_at(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Pending).await;

    let active = set_status(&pool, ada.id, UserStatus::Active).await.unwrap();
    assert_eq!(active.status, UserStatus::Active);
    assert_eq!(active.role, UserRole::Member);
    assert!(active.updated_at > ada.updated_at);

    let admin = set_role(&pool, ada.id, UserRole::Admin).await.unwrap();
    assert_eq!(admin.role, UserRole::Admin);
    assert_eq!(admin.status, UserStatus::Active);
    assert!(admin.updated_at > active.updated_at);
    assert_eq!(get(&pool, ada.id).await, Some(admin));

    assert_eq!(set_status(&pool, id(), UserStatus::Active).await, None);
    assert_eq!(set_role(&pool, id(), UserRole::Admin).await, None);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn delete_reassigns_invites_and_cascades(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let local = support::local_admin(&pool).await;
    let team = support::team(&pool, "Team", bob.id).await.id;
    let now = OffsetDateTime::now_utc();
    let mut tx = pool.begin().await.unwrap();
    // Ada owns the team, so that she can invite.
    assert!(
        teams::add_member(&mut tx, team, ada.id, TeamRole::Owner)
            .await
            .unwrap()
    );
    let token = NewToken {
        id: GatewayTokenId::generate(&SystemIdGenerator),
        user_id: ada.id,
        team_id: None,
        name: "token",
        prefix: "axon_abcdefg",
        hash: &[0; 32],
        expires_at: None,
    };
    let inserted = tokens::insert_capped(&mut tx, &token, 50, now)
        .await
        .unwrap();
    assert!(matches!(inserted, TokenInsert::Inserted(_)), "{inserted:?}");
    tx.commit().await.unwrap();
    // Ada created the first invite and redeemed the second.
    let expires_at = now + time::Duration::days(7);
    for (code, created_by, redeemed_by) in [(1_u8, ada.id, bob.id), (2_u8, bob.id, ada.id)] {
        let invite = support::invite(&pool, team, created_by, code, expires_at).await;
        let mut tx = pool.begin().await.unwrap();
        assert!(
            invites::redeem(&mut tx, invite.id, redeemed_by, now)
                .await
                .unwrap()
        );
        tx.commit().await.unwrap();
    }

    // Both invites are redeemed, so none is open.
    assert_eq!(delete(&pool, ada.id).await, Some(vec![]));

    let invites: Vec<(Uuid, Uuid)> =
        sqlx::query_as("SELECT created_by, redeemed_by FROM team_invites ORDER BY code_hash")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        invites,
        [
            (TOMBSTONE_USER_ID.as_uuid(), bob.id.as_uuid()),
            (bob.id.as_uuid(), TOMBSTONE_USER_ID.as_uuid()),
        ]
    );
    let left: (i64, i64, i64) = sqlx::query_as(
        "SELECT
             (SELECT count(*) FROM owners WHERE id = $1),
             (SELECT count(*) FROM team_members WHERE user_id = $1),
             (SELECT count(*) FROM gateway_tokens)",
    )
    .bind(ada.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, (0, 0, 0), "owners, members, tokens");
    assert_eq!(get(&pool, ada.id).await, None);

    assert_eq!(delete(&pool, ada.id).await, None);
    assert_eq!(delete(&pool, TOMBSTONE_USER_ID).await, None);
    assert_eq!(delete(&pool, local.id).await, None);
    assert!(get(&pool, TOMBSTONE_USER_ID).await.is_some());
    assert!(get(&pool, local.id).await.is_some());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn deleting_user_cascades_personal_keys_and_tombstones_team_keys(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let team = support::team(&pool, "Team", bob.id).await;
    sqlx::query("INSERT INTO providers (id, enabled, experimental) VALUES ('groq', true, false)")
        .execute(&pool)
        .await
        .unwrap();
    let personal = ProviderCredentialId::generate(&SystemIdGenerator);
    let team_created_by_ada = ProviderCredentialId::generate(&SystemIdGenerator);
    let team_updated_by_ada = ProviderCredentialId::generate(&SystemIdGenerator);
    insert_provider_key(
        &pool,
        personal,
        ada.id.as_uuid(),
        ada.id.as_uuid(),
        ada.id.as_uuid(),
    )
    .await;
    insert_provider_key(
        &pool,
        team_created_by_ada,
        team.id.as_uuid(),
        ada.id.as_uuid(),
        bob.id.as_uuid(),
    )
    .await;
    insert_provider_key(
        &pool,
        team_updated_by_ada,
        team.id.as_uuid(),
        bob.id.as_uuid(),
        ada.id.as_uuid(),
    )
    .await;

    assert_eq!(delete(&pool, ada.id).await, Some(vec![]));

    let personal_left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM provider_credentials WHERE id = $1")
            .bind(personal.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(personal_left, 0, "the personal key cascaded with its owner");

    let tombstone = TOMBSTONE_USER_ID.as_uuid();
    let rows: Vec<(Uuid, Uuid)> =
        sqlx::query_as("SELECT created_by, updated_by FROM provider_credentials WHERE id = $1")
            .bind(team_created_by_ada.as_uuid())
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(rows, [(tombstone, bob.id.as_uuid())]);
    let rows: Vec<(Uuid, Uuid)> =
        sqlx::query_as("SELECT created_by, updated_by FROM provider_credentials WHERE id = $1")
            .bind(team_updated_by_ada.as_uuid())
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(rows, [(bob.id.as_uuid(), tombstone)]);
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM provider_credentials")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(total, 2, "the team's keys stay");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn deleting_user_cascades_personal_routes_and_tombstones_team_routes(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let team = support::team(&pool, "Team", bob.id).await;
    let ids = SystemIdGenerator;
    let personal = RouteId::generate(&ids);
    let created_by_ada = RouteId::generate(&ids);
    let updated_by_ada = RouteId::generate(&ids);
    for (id, owner, alias, created_by, updated_by) in [
        (
            personal,
            ada.id.as_uuid(),
            "mine",
            ada.id.as_uuid(),
            ada.id.as_uuid(),
        ),
        (
            created_by_ada,
            team.id.as_uuid(),
            "chat",
            ada.id.as_uuid(),
            bob.id.as_uuid(),
        ),
        (
            updated_by_ada,
            team.id.as_uuid(),
            "code",
            bob.id.as_uuid(),
            ada.id.as_uuid(),
        ),
    ] {
        sqlx::query(
            "INSERT INTO routes (id, owner_id, alias, created_by, updated_by)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(id.as_uuid())
        .bind(owner)
        .bind(alias)
        .bind(created_by)
        .bind(updated_by)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO route_steps (id, route_id, owner_id, position, provider_id, model_id)
         VALUES ($1, $2, $3, 0, 'groq', 'm')",
    )
    .bind(RouteStepId::generate(&ids).as_uuid())
    .bind(personal.as_uuid())
    .bind(ada.id.as_uuid())
    .execute(&pool)
    .await
    .unwrap();

    assert_eq!(delete(&pool, ada.id).await, Some(vec![]));

    let personal_left: i64 = sqlx::query_scalar("SELECT count(*) FROM routes WHERE id = $1")
        .bind(personal.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        personal_left, 0,
        "the personal route cascaded with its owner"
    );
    let steps_left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM route_steps WHERE route_id = $1")
            .bind(personal.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(steps_left, 0, "the personal route's steps cascaded");

    let tombstone = TOMBSTONE_USER_ID.as_uuid();
    let rows: Vec<(Uuid, Uuid)> =
        sqlx::query_as("SELECT created_by, updated_by FROM routes WHERE id = $1")
            .bind(created_by_ada.as_uuid())
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(rows, [(tombstone, bob.id.as_uuid())]);
    let rows: Vec<(Uuid, Uuid)> =
        sqlx::query_as("SELECT created_by, updated_by FROM routes WHERE id = $1")
            .bind(updated_by_ada.as_uuid())
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(rows, [(bob.id.as_uuid(), tombstone)]);
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM routes")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(total, 2, "the team's routes stay");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn delete_revokes_an_invite_made_after_an_earlier_revoke(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let team = support::team(&pool, "Team", ada.id).await;
    let mut connection = pool.acquire().await.unwrap();
    let earlier = invites::revoke_open_by_creator(&mut connection, ada.id, None, now())
        .await
        .unwrap();
    assert_eq!(earlier, []);
    let late = support::invite(&pool, team.id, ada.id, 1, now() + Duration::from_secs(60)).await;
    let expired = support::invite(&pool, team.id, ada.id, 2, now()).await;

    assert_eq!(delete(&pool, ada.id).await, Some(vec![(late.id, team.id)]));

    let left: Vec<(Uuid, Uuid, Option<OffsetDateTime>)> =
        sqlx::query_as("SELECT id, created_by, revoked_at FROM team_invites ORDER BY code_hash")
            .fetch_all(&pool)
            .await
            .unwrap();
    let tombstone = TOMBSTONE_USER_ID.as_uuid();
    assert_eq!(
        left,
        [
            (late.id.as_uuid(), tombstone, Some(now())),
            (expired.id.as_uuid(), tombstone, None),
        ]
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn count_active_admins_skips_hidden_users(pool: PgPool) {
    support::user(&pool, "ada", UserRole::Admin, UserStatus::Active).await;
    support::user(&pool, "bob", UserRole::Admin, UserStatus::Disabled).await;
    support::user(&pool, "cat", UserRole::Member, UserStatus::Active).await;
    support::local_admin(&pool).await;
    // The tombstone is never counted, whatever its row says.
    set_role(&pool, TOMBSTONE_USER_ID, UserRole::Admin).await;
    set_status(&pool, TOMBSTONE_USER_ID, UserStatus::Active).await;
    let mut connection = pool.acquire().await.unwrap();

    let without = users::count_active_admins(&mut connection, false).await;
    let with = users::count_active_admins(&mut connection, true).await;

    assert_eq!(without.unwrap(), 1);
    assert_eq!(with.unwrap(), 2);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn ensure_local_admin_is_idempotent_and_restores_access(pool: PgPool) {
    let first = support::local_admin(&pool).await;
    assert_eq!(first.issuer, LOCAL_ISSUER);
    assert_eq!(first.subject, LOCAL_SUBJECT);
    assert_eq!(first.display_name, "Local admin");
    assert_eq!(first.email, None);
    assert_eq!(first.role, UserRole::Admin);
    assert_eq!(first.status, UserStatus::Active);

    let second = support::local_admin(&pool).await;
    assert_eq!(second, first);

    set_status(&pool, first.id, UserStatus::Disabled).await;
    set_role(&pool, first.id, UserRole::Member).await;
    let restored = support::local_admin(&pool).await;
    assert_eq!(restored.id, first.id);
    assert_eq!(restored.role, UserRole::Admin);
    assert_eq!(restored.status, UserStatus::Active);
    assert_eq!(get(&pool, first.id).await, Some(restored));

    let owners: i64 = sqlx::query_scalar("SELECT count(*) FROM owners")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(owners, 2, "the tombstone and one local user");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn lock_admins_serializes_transactions(pool: PgPool) {
    let mut first = pool.begin().await.unwrap();
    users::lock_admins(&mut first).await.unwrap();
    let mut second = pool.begin().await.unwrap();
    let mut waiting = pin!(users::lock_admins(&mut second));

    let early = timeout(Duration::from_millis(200), &mut waiting).await;
    assert!(early.is_err(), "the second lock did not wait");

    first.commit().await.unwrap();
    timeout(Duration::from_secs(5), waiting)
        .await
        .unwrap()
        .unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn list_filters_pages_and_counts(pool: PgPool) {
    let mut ada = support::new_user("ada", UserRole::Member, UserStatus::Active);
    ada.profile.display_name = "Lovelace".to_owned();
    ada.profile.email = Some("countess@example.test".to_owned());
    support::insert(&pool, &ada).await;
    for (name, status) in [
        ("bob", UserStatus::Pending),
        ("cat", UserStatus::Active),
        ("dan", UserStatus::Disabled),
        ("eve", UserStatus::Pending),
    ] {
        support::user(&pool, name, UserRole::Member, status).await;
    }
    support::local_admin(&pool).await;
    let names = |names: &[&str]| {
        names
            .iter()
            .map(|&name| name.to_owned())
            .collect::<Vec<_>>()
    };

    // Newest first; neither the tombstone nor the local user.
    assert_eq!(
        list(&pool, None, None, 1, 100).await.unwrap(),
        (names(&["eve", "dan", "cat", "bob", "Lovelace"]), 5)
    );
    assert_eq!(
        list(&pool, None, None, 2, 2).await.unwrap(),
        (names(&["cat", "bob"]), 5)
    );
    assert_eq!(
        list(&pool, None, None, 3, 2).await.unwrap(),
        (names(&["Lovelace"]), 5)
    );
    assert_eq!(
        list(&pool, None, None, 4, 2).await.unwrap(),
        (names(&[]), 5)
    );
    assert_eq!(
        list(&pool, None, Some(UserStatus::Pending), 1, 1)
            .await
            .unwrap(),
        (names(&["eve"]), 2)
    );
    assert_eq!(
        list(&pool, Some("COUNTESS"), None, 1, 10).await.unwrap(),
        (names(&["Lovelace"]), 1)
    );
    assert_eq!(
        list(&pool, Some("lOVELA"), None, 1, 10).await.unwrap(),
        (names(&["Lovelace"]), 1)
    );
    assert_eq!(
        list(&pool, Some("example.test"), Some(UserStatus::Active), 1, 10)
            .await
            .unwrap(),
        (names(&["cat", "Lovelace"]), 2)
    );
    // The local user's display name.
    assert_eq!(
        list(&pool, Some("local"), None, 1, 10).await.unwrap(),
        (names(&[]), 0)
    );
    assert_eq!(
        list(&pool, Some("Deleted"), None, 1, 10).await.unwrap(),
        (names(&[]), 0)
    );

    for (page, page_size) in [(0, 10), (1, 0), (1, 101), (u64::MAX, 10)] {
        assert!(
            matches!(
                list(&pool, None, None, page, page_size).await,
                Err(DataError::InvalidPagination)
            ),
            "page {page}, page_size {page_size}"
        );
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn search_treats_wildcards_as_text(pool: PgPool) {
    for name in ["a_b", "axb", "50%", r"back\slash"] {
        support::user(&pool, name, UserRole::Member, UserStatus::Active).await;
    }

    for (search, found) in [
        ("a_b", "a_b"),
        ("50%", "50%"),
        ("%", "50%"),
        ("_", "a_b"),
        (r"\", r"back\slash"),
    ] {
        assert_eq!(
            list(&pool, Some(search), None, 1, 10).await.unwrap(),
            (vec![found.to_owned()], 1),
            "{search:?}"
        );
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn errors_never_show_row_values(pool: PgPool) {
    let email = format!("leak-{}@example.test", SystemIdGenerator.next_uuid());
    let mut user = support::new_user("ada", UserRole::Member, UserStatus::Active);
    user.profile.display_name = String::new();
    user.profile.email = Some(email.clone());
    let mut tx = pool.begin().await.unwrap();

    let error = users::insert(&mut tx, &user).await.unwrap_err();

    assert_eq!(error.to_string(), "database query failed");
    let said = support::everything_said(&error);
    assert!(said.iter().any(|text| text.contains("23514")), "{said:?}");
    assert!(
        said.iter().all(|text| !text.contains(&email)),
        "an error quotes the email"
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_unreadable_value_names_its_column(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let mut connection = pool.acquire().await.unwrap();

    for (change, column) in [
        (
            "ALTER TABLE users DROP CONSTRAINT users_role_check; UPDATE users SET role = 'root'",
            "users.role",
        ),
        (
            "ALTER TABLE users DROP CONSTRAINT users_status_check;
             UPDATE users SET role = 'member', status = 'banned'",
            "users.status",
        ),
    ] {
        sqlx::raw_sql(change).execute(&pool).await.unwrap();

        let error = users::get(&mut connection, ada.id).await.unwrap_err();

        assert!(
            matches!(error, DataError::Decode { column: named } if named == column),
            "{error:?}"
        );
    }
}
