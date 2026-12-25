//! The user service: a user's own profile and deletion, and administration. The deployments are in
//! `oidc` mode on `https://issuer.test` unless a test starts `api_key` mode.

use std::sync::Arc;
use std::time::Duration;

use axon_auth::testkit::t0;
use axon_auth::{Principal, ServiceError, UserPatch, Users};
use axon_core::{
    AuditKind, SystemIdGenerator, TeamId, TeamInviteId, TeamRole, UserId, UserRole, UserStatus,
};
use axon_data::audit::{AuditFilter, AuditRecord};
use axon_data::invites::{self, NewInvite};
use axon_data::user_changes::{UserChange, UserChanges};
use axon_data::users::{self, Profile, UserFilter, UserRow};
use axon_data::{LOCAL_ISSUER, LOCAL_SUBJECT, Pagination, TOMBSTONE_USER_ID, teams};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use time::Duration as TimeDuration;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

use crate::support::{self, Started, start_api_key, start_oidc};

fn page() -> Pagination {
    Pagination {
        page: 1,
        page_size: 100,
    }
}

async fn make(
    pool: &PgPool,
    name: &str,
    role: UserRole,
    status: UserStatus,
) -> (UserRow, Principal) {
    let row = support::user(pool, name, role, status).await;
    let principal = Principal::from(&row);
    (row, principal)
}

async fn admin(pool: &PgPool, name: &str) -> (UserRow, Principal) {
    make(pool, name, UserRole::Admin, UserStatus::Active).await
}

async fn member(pool: &PgPool, name: &str) -> (UserRow, Principal) {
    make(pool, name, UserRole::Member, UserStatus::Active).await
}

async fn fetch(pool: &PgPool, id: UserId) -> Option<UserRow> {
    let mut conn = pool.acquire().await.unwrap();
    users::get(&mut conn, id).await.unwrap()
}

async fn set_role(pool: &PgPool, id: UserId, role: UserRole) {
    let mut tx = pool.begin().await.unwrap();
    users::set_role(&mut tx, id, role).await.unwrap().unwrap();
    tx.commit().await.unwrap();
}

async fn set_status(pool: &PgPool, id: UserId, status: UserStatus) {
    let mut tx = pool.begin().await.unwrap();
    users::set_status(&mut tx, id, status)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
}

async fn new_team(pool: &PgPool, name: &str, owner: UserId) -> TeamId {
    let id = TeamId::generate(&SystemIdGenerator);
    let mut tx = pool.begin().await.unwrap();
    teams::create(&mut tx, id, name, owner).await.unwrap();
    tx.commit().await.unwrap();
    id
}

/// An invite into `team` by `creator`, who owns it, expiring `lifetime` after `t0`.
async fn new_invite(
    pool: &PgPool,
    team: TeamId,
    creator: UserId,
    lifetime: TimeDuration,
) -> TeamInviteId {
    let id = TeamInviteId::generate(&SystemIdGenerator);
    let hash: [u8; 32] = std::array::from_fn(|i| id.as_uuid().as_bytes()[i % 16]);
    let invite = NewInvite {
        id,
        team_id: team,
        code_hash: &hash,
        email: None,
        created_by: creator,
        expires_at: t0() + lifetime,
    };
    let mut tx = pool.begin().await.unwrap();
    invites::create(&mut tx, &invite).await.unwrap().unwrap();
    tx.commit().await.unwrap();
    id
}

async fn redeem(pool: &PgPool, invite: TeamInviteId, team: TeamId, user: UserId) {
    let mut tx = pool.begin().await.unwrap();
    assert!(invites::redeem(&mut tx, invite, user, t0()).await.unwrap());
    assert!(
        teams::add_member(&mut tx, team, user, TeamRole::Member)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
}

/// Every audit event about or by `user`, as `(kind, actor, subject user)`, sorted by kind.
async fn events(pool: &PgPool, user: UserId) -> Vec<(String, UserId, Option<UserId>)> {
    let rows: Vec<(String, Uuid, Option<Uuid>)> = sqlx::query_as(
        "SELECT kind, actor_id, subject_user_id FROM audit_log
         WHERE actor_id = $1 OR subject_user_id = $1 ORDER BY kind",
    )
    .bind(user.as_uuid())
    .fetch_all(pool)
    .await
    .unwrap();
    rows.into_iter()
        .map(|(kind, actor, subject)| {
            (
                kind,
                UserId::from_uuid(actor),
                subject.map(UserId::from_uuid),
            )
        })
        .collect()
}

/// Fails unless no audit event is about or by `user`.
async fn assert_no_events(pool: &PgPool, user: UserId) {
    let found = events(pool, user).await;
    assert!(found.is_empty(), "{found:?}");
}

async fn audit_rows(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM audit_log")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn local_user(pool: &PgPool) -> UserRow {
    let mut conn = pool.acquire().await.unwrap();
    users::find_by_subject(&mut conn, LOCAL_ISSUER, LOCAL_SUBJECT)
        .await
        .unwrap()
        .unwrap()
}

fn patch(role: Option<UserRole>, status: Option<UserStatus>) -> UserPatch {
    UserPatch { role, status }
}

fn status_patch(status: UserStatus) -> UserPatch {
    patch(None, Some(status))
}

fn role_patch(role: UserRole) -> UserPatch {
    patch(Some(role), None)
}

fn is_validation<T: std::fmt::Debug>(result: &Result<T, ServiceError>) -> bool {
    matches!(result, Err(ServiceError::Validation(_)))
}

async fn service(pool: &PgPool) -> (Started, Users) {
    let started = start_oidc(pool).await;
    let users = Users::new(started.ctx.clone());
    (started, users)
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn me_works_for_pending_users(pool: PgPool) {
    let (_, users) = service(&pool).await;
    let (owner, _) = member(&pool, "owner").await;
    let (pending, principal) = make(&pool, "newcomer", UserRole::Member, UserStatus::Pending).await;
    let team = new_team(&pool, "crew", owner.id).await;
    let invite = new_invite(&pool, team, owner.id, TimeDuration::days(7)).await;
    redeem(&pool, invite, team, pending.id).await;

    let me = users.me(&principal).await.unwrap();

    assert_eq!(me.user, pending);
    assert_eq!(me.teams.len(), 1);
    assert_eq!(me.teams[0].team.id, team);
    assert_eq!(me.teams[0].role, TeamRole::Member);
    assert_eq!(me.teams[0].invited_by, Some(owner.id));
    // A row that is gone is not found.
    let (gone, gone_principal) = member(&pool, "gone").await;
    sqlx::query("DELETE FROM owners WHERE id = $1")
        .bind(gone.id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        users.me(&gone_principal).await,
        Err(ServiceError::NotFound)
    ));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn allowed_status_transitions_and_their_events(pool: PgPool) {
    use UserStatus::{Active, Disabled, Pending};
    let (_, users) = service(&pool).await;
    let (actor, p) = admin(&pool, "root").await;
    let allowed = [
        (Pending, Active, "user_approved"),
        (Pending, Disabled, "user_disabled"),
        (Active, Disabled, "user_disabled"),
        (Disabled, Active, "user_enabled"),
    ];
    let mut n = 0;
    for from in [Pending, Active, Disabled] {
        for to in [Pending, Active, Disabled] {
            n += 1;
            let (target, _) = make(&pool, &format!("t{n}"), UserRole::Member, from).await;
            let result = users.update(&p, target.id, &status_patch(to)).await;
            if let Some((_, _, kind)) = allowed.iter().find(|(f, t, _)| (*f, *t) == (from, to)) {
                assert_eq!(result.unwrap().status, to, "{from} to {to}");
                assert_eq!(
                    events(&pool, target.id).await,
                    vec![((*kind).to_owned(), actor.id, Some(target.id))],
                    "{from} to {to}"
                );
            } else {
                assert!(is_validation(&result), "{from} to {to}: {result:?}");
                assert_eq!(fetch(&pool, target.id).await.unwrap().status, from);
                assert_no_events(&pool, target.id).await;
            }
        }
    }
    let (target, _) = make(&pool, "empty", UserRole::Member, Active).await;
    let result = users.update(&p, target.id, &UserPatch::default()).await;
    assert!(is_validation(&result), "{result:?}");
    assert_no_events(&pool, target.id).await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_pending_user_can_be_disabled_without_approval(pool: PgPool) {
    let (_, users) = service(&pool).await;
    let (_, p) = admin(&pool, "root").await;
    let (target, _) = make(&pool, "newcomer", UserRole::Member, UserStatus::Pending).await;

    users
        .update(&p, target.id, &status_patch(UserStatus::Disabled))
        .await
        .unwrap();

    let kinds: Vec<String> = events(&pool, target.id)
        .await
        .into_iter()
        .map(|event| event.0)
        .collect();
    assert_eq!(kinds, ["user_disabled"]);
    let approved: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE kind = 'user_approved'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(approved, 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn role_changes_need_an_approved_user(pool: PgPool) {
    let (_, users) = service(&pool).await;
    let (actor, p) = admin(&pool, "root").await;
    let (target, _) = make(&pool, "newcomer", UserRole::Member, UserStatus::Pending).await;

    // Whether or not it would change anything.
    for role in [UserRole::Admin, UserRole::Member] {
        let result = users.update(&p, target.id, &role_patch(role)).await;
        assert!(is_validation(&result), "{role}: {result:?}");
    }
    assert_no_events(&pool, target.id).await;

    // Approved and promoted at once: the status goes first, so the role check sees `active`.
    let promoted = users
        .update(
            &p,
            target.id,
            &patch(Some(UserRole::Admin), Some(UserStatus::Active)),
        )
        .await
        .unwrap();
    assert_eq!(
        (promoted.role, promoted.status),
        (UserRole::Admin, UserStatus::Active)
    );
    assert_eq!(
        events(&pool, target.id).await,
        vec![
            ("role_changed".to_owned(), actor.id, Some(target.id)),
            ("user_approved".to_owned(), actor.id, Some(target.id)),
        ]
    );
    let details: serde_json::Value =
        sqlx::query_scalar("SELECT details FROM audit_log WHERE kind = 'role_changed'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        details,
        serde_json::json!({"from": "member", "to": "admin"})
    );

    // A disabled user's role can change, and the same role again records nothing.
    let (disabled, _) = make(&pool, "off", UserRole::Member, UserStatus::Disabled).await;
    let same = users
        .update(&p, disabled.id, &role_patch(UserRole::Member))
        .await
        .unwrap();
    assert_eq!(same.role, UserRole::Member);
    assert_no_events(&pool, disabled.id).await;
    let changed = users
        .update(&p, disabled.id, &role_patch(UserRole::Admin))
        .await
        .unwrap();
    assert_eq!(changed.role, UserRole::Admin);
    assert_eq!(events(&pool, disabled.id).await.len(), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_last_admin_is_guarded(pool: PgPool) {
    let (_, users) = service(&pool).await;
    let (only, only_p) = admin(&pool, "only").await;
    // A second admin whose principal outlives their role, to act while `only` is the last.
    let (second, second_p) = admin(&pool, "second").await;
    set_role(&pool, second.id, UserRole::Member).await;
    let before = audit_rows(&pool).await;

    for change in [
        status_patch(UserStatus::Disabled),
        role_patch(UserRole::Member),
        patch(Some(UserRole::Member), Some(UserStatus::Disabled)),
    ] {
        for actor in [&only_p, &second_p] {
            let result = users.update(actor, only.id, &change).await;
            assert!(
                matches!(result, Err(ServiceError::LastAdmin)),
                "{change:?}: {result:?}"
            );
        }
    }
    let result = users.delete(&second_p, only.id).await;
    assert!(matches!(result, Err(ServiceError::LastAdmin)), "{result:?}");

    let row = fetch(&pool, only.id).await.unwrap();
    assert_eq!(
        (row.role, row.status),
        (UserRole::Admin, UserStatus::Active)
    );
    assert_eq!(audit_rows(&pool).await, before);

    // Another active admin lifts the guard.
    let (third, third_p) = admin(&pool, "third").await;
    users
        .update(&third_p, only.id, &role_patch(UserRole::Member))
        .await
        .unwrap();
    // `third` is now the last one.
    let result = users
        .update(&third_p, third.id, &status_patch(UserStatus::Disabled))
        .await;
    assert!(matches!(result, Err(ServiceError::LastAdmin)), "{result:?}");
    // A disabled admin is not counted, and a pending one is no admin to count: only `third` is.
    let (_, _) = make(&pool, "off", UserRole::Admin, UserStatus::Disabled).await;
    let result = users.delete(&second_p, third.id).await;
    assert!(matches!(result, Err(ServiceError::LastAdmin)), "{result:?}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_local_admin_counts_in_api_key_mode(pool: PgPool) {
    let started = start_api_key(&pool).await;
    let users = Users::new(started.ctx.clone());
    let local = local_user(&pool).await;
    let local_p = Principal::from(&local);
    let (oidc_admin, _) = admin(&pool, "oidc").await;

    // The local admin is the second one, so the only OIDC admin can go.
    let demoted = users
        .update(&local_p, oidc_admin.id, &role_patch(UserRole::Member))
        .await
        .unwrap();
    assert_eq!(demoted.role, UserRole::Member);
    let (other, _) = admin(&pool, "other").await;
    users.delete(&local_p, other.id).await.unwrap();
    assert!(fetch(&pool, other.id).await.is_none());

    // In `oidc` mode the same shape is the last admin: the local user does not count there.
    let oidc = start_oidc(&pool).await;
    let oidc_users = Users::new(oidc.ctx.clone());
    let (sole, _) = admin(&pool, "sole").await;
    let result = oidc_users
        .update(&local_p, sole.id, &role_patch(UserRole::Member))
        .await;
    assert!(matches!(result, Err(ServiceError::LastAdmin)), "{result:?}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn mutual_demotion_leaves_one_admin(pool: PgPool) {
    let (_, users) = service(&pool).await;
    let (a, a_p) = admin(&pool, "a").await;
    let (b, b_p) = admin(&pool, "b").await;

    // Rounds, because one interleaving of two requests proves little.
    for round in 0..6 {
        let demote = role_patch(UserRole::Member);
        let (first, second) = tokio::join!(
            users.update(&a_p, b.id, &demote),
            users.update(&b_p, a.id, &demote),
        );
        let ok = u8::from(first.is_ok()) + u8::from(second.is_ok());
        let last = u8::from(matches!(first, Err(ServiceError::LastAdmin)))
            + u8::from(matches!(second, Err(ServiceError::LastAdmin)));
        assert_eq!((ok, last), (1, 1), "round {round}: {first:?} {second:?}");
        let mut conn = pool.acquire().await.unwrap();
        assert_eq!(
            users::count_active_admins(&mut conn, false).await.unwrap(),
            1
        );
        drop(conn);
        set_role(&pool, a.id, UserRole::Admin).await;
        set_role(&pool, b.id, UserRole::Admin).await;
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn mutual_disabling_leaves_one_admin(pool: PgPool) {
    let (_, users) = service(&pool).await;
    let (a, a_p) = admin(&pool, "a").await;
    let (b, b_p) = admin(&pool, "b").await;

    for round in 0..6 {
        let disable = status_patch(UserStatus::Disabled);
        let (first, second) = tokio::join!(
            users.update(&a_p, b.id, &disable),
            users.update(&b_p, a.id, &disable),
        );
        let ok = u8::from(first.is_ok()) + u8::from(second.is_ok());
        let last = u8::from(matches!(first, Err(ServiceError::LastAdmin)))
            + u8::from(matches!(second, Err(ServiceError::LastAdmin)));
        assert_eq!((ok, last), (1, 1), "round {round}: {first:?} {second:?}");
        let mut conn = pool.acquire().await.unwrap();
        assert_eq!(
            users::count_active_admins(&mut conn, false).await.unwrap(),
            1
        );
        drop(conn);
        for id in [a.id, b.id] {
            if fetch(&pool, id).await.unwrap().status == UserStatus::Disabled {
                set_status(&pool, id, UserStatus::Active).await;
            }
        }
    }
}

/// How many backends wait for a lock in this test's database.
async fn lock_waiters(pool: &PgPool) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM pg_stat_activity
         WHERE datname = current_database() AND state = 'active' AND wait_event_type = 'Lock'",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Waits until `count` backends wait for a lock.
async fn wait_for_lock_waiters(pool: &PgPool, count: i64) {
    let waiting = timeout(Duration::from_secs(20), async {
        loop {
            if lock_waiters(pool).await == count {
                return;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(waiting.is_ok(), "{count} calls do not wait for a lock");
}

/// A user service on a pool of its own, wide enough for every call to hold a connection while it
/// waits; the test's pool serves the lock holder and the questions.
async fn wide_service(pool: &PgPool, started: &Started) -> Arc<Users> {
    let mut ctx = started.ctx.clone();
    ctx.pool = PgPoolOptions::new()
        .max_connections(8)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    Arc::new(Users::new(ctx))
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_disabled_while_their_request_waits_is_refused(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let users = wide_service(&pool, &started).await;
    let (_, _) = admin(&pool, "a").await;
    let (b, b_p) = admin(&pool, "b").await;
    let (pending, _) = make(&pool, "newcomer", UserRole::Member, UserStatus::Pending).await;
    let (victim, _) = member(&pool, "victim").await;
    let audit_before = audit_rows(&pool).await;

    // A disables B inside a transaction that stays open.
    let mut holder = pool.begin().await.unwrap();
    users::lock_admins(&mut holder).await.unwrap();
    users::set_status(&mut holder, b.id, UserStatus::Disabled)
        .await
        .unwrap()
        .unwrap();

    // B, who is still an active admin as far as the cached principal says, queues behind it with an
    // update and with a deletion.
    let update = {
        let (users, p, id) = (users.clone(), b_p.clone(), pending.id);
        tokio::spawn(async move {
            users
                .update(&p, id, &status_patch(UserStatus::Active))
                .await
        })
    };
    let delete = {
        let (users, p, id) = (users.clone(), b_p.clone(), victim.id);
        tokio::spawn(async move { users.delete(&p, id).await })
    };
    wait_for_lock_waiters(&pool, 2).await;
    assert!(!update.is_finished() && !delete.is_finished());

    holder.commit().await.unwrap();

    let updated = timeout(Duration::from_secs(20), update)
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(updated, Err(ServiceError::AccountDisabled)),
        "{updated:?}"
    );
    let deleted = timeout(Duration::from_secs(20), delete)
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(deleted, Err(ServiceError::AccountDisabled)),
        "{deleted:?}"
    );
    // Nothing they asked for happened.
    assert_eq!(
        fetch(&pool, pending.id).await.unwrap().status,
        UserStatus::Pending
    );
    assert!(fetch(&pool, victim.id).await.is_some());
    assert_eq!(audit_rows(&pool).await, audit_before);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_demoted_while_their_request_waits_is_refused(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let users = wide_service(&pool, &started).await;
    let (_, _) = admin(&pool, "a").await;
    let (b, b_p) = admin(&pool, "b").await;
    let (target, _) = member(&pool, "target").await;

    let mut holder = pool.begin().await.unwrap();
    users::lock_admins(&mut holder).await.unwrap();
    users::set_role(&mut holder, b.id, UserRole::Member)
        .await
        .unwrap()
        .unwrap();
    let call = {
        let (users, p, id) = (users.clone(), b_p.clone(), target.id);
        tokio::spawn(async move { users.update(&p, id, &role_patch(UserRole::Admin)).await })
    };
    wait_for_lock_waiters(&pool, 1).await;
    holder.commit().await.unwrap();

    let result = timeout(Duration::from_secs(20), call)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(result, Err(ServiceError::Forbidden)), "{result:?}");
    assert_eq!(
        fetch(&pool, target.id).await.unwrap().role,
        UserRole::Member
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_deleting_another_and_themselves_leaves_one(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let users = wide_service(&pool, &started).await;

    // Rounds, because one interleaving of two requests proves little. A's two calls name different
    // users, so only the admin lock keeps one admin. A survivor is disabled so that it does not
    // count in the next round.
    for round in 0..6 {
        let (a, a_p) = admin(&pool, &format!("a{round}")).await;
        let (b, _) = admin(&pool, &format!("b{round}")).await;
        let name = format!("a{round}");
        let (deleted_other, deleted_self) =
            tokio::join!(users.delete(&a_p, b.id), users.delete_me(&a_p, &name));
        let ok = u8::from(deleted_other.is_ok()) + u8::from(deleted_self.is_ok());
        let last = u8::from(matches!(deleted_other, Err(ServiceError::LastAdmin)))
            + u8::from(matches!(deleted_self, Err(ServiceError::LastAdmin)));
        assert_eq!(
            (ok, last),
            (1, 1),
            "round {round}: {deleted_other:?} {deleted_self:?}"
        );
        let mut conn = pool.acquire().await.unwrap();
        assert_eq!(
            users::count_active_admins(&mut conn, false).await.unwrap(),
            1,
            "round {round}"
        );
        drop(conn);
        for survivor in [a.id, b.id] {
            if fetch(&pool, survivor).await.is_some() {
                set_status(&pool, survivor, UserStatus::Disabled).await;
            }
        }
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn hidden_users_answer_not_found(pool: PgPool) {
    let started = start_api_key(&pool).await;
    let users = Users::new(started.ctx.clone());
    let (_, p) = admin(&pool, "root").await;
    let local = local_user(&pool).await;
    let before = audit_rows(&pool).await;

    for hidden in [TOMBSTONE_USER_ID, local.id] {
        assert!(matches!(
            users.get(&p, hidden).await,
            Err(ServiceError::NotFound)
        ));
        for change in [
            status_patch(UserStatus::Disabled),
            role_patch(UserRole::Member),
        ] {
            assert!(matches!(
                users.update(&p, hidden, &change).await,
                Err(ServiceError::NotFound)
            ));
        }
        assert!(matches!(
            users.delete(&p, hidden).await,
            Err(ServiceError::NotFound)
        ));
    }

    let listed = users
        .list(&p, &UserFilter::default(), page())
        .await
        .unwrap();
    assert_eq!(listed.total, 1);
    assert!(
        listed
            .data
            .iter()
            .all(|u| u.id != TOMBSTONE_USER_ID && u.id != local.id)
    );
    assert_eq!(audit_rows(&pool).await, before);
    let still = local_user(&pool).await;
    assert_eq!(
        (still.role, still.status),
        (UserRole::Admin, UserStatus::Active)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn non_admins_are_refused(pool: PgPool) {
    let (_, users) = service(&pool).await;
    let (target, _) = member(&pool, "target").await;
    let (_, active) = member(&pool, "plain").await;
    let (_, pending) = make(&pool, "waiting", UserRole::Member, UserStatus::Pending).await;
    let (_, disabled) = make(&pool, "off", UserRole::Admin, UserStatus::Disabled).await;

    for (p, expect) in [
        (&active, "forbidden"),
        (&pending, "pending"),
        (&disabled, "disabled"),
    ] {
        let results = [
            users
                .list(p, &UserFilter::default(), page())
                .await
                .map(drop),
            users.get(p, target.id).await.map(drop),
            users
                .update(p, target.id, &status_patch(UserStatus::Disabled))
                .await
                .map(drop),
            users.delete(p, target.id).await.map(drop),
            users
                .audit(p, &AuditFilter::default(), page())
                .await
                .map(drop),
        ];
        for result in results {
            let matched = match expect {
                "forbidden" => matches!(result, Err(ServiceError::Forbidden)),
                "pending" => matches!(result, Err(ServiceError::AccountPending)),
                _ => matches!(result, Err(ServiceError::AccountDisabled)),
            };
            assert!(matched, "{expect}: {result:?}");
        }
    }
    assert_eq!(
        fetch(&pool, target.id).await.unwrap().status,
        UserStatus::Active
    );
    assert_eq!(audit_rows(&pool).await, 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn deletion_guards_and_effects(pool: PgPool) {
    let (started, users) = service(&pool).await;
    let (admin_row, p) = admin(&pool, "root").await;
    let (target, _) = member(&pool, "leaving").await;
    let (heir, _) = member(&pool, "heir").await;
    let team = new_team(&pool, "crew", target.id).await;
    let open_a = new_invite(&pool, team, target.id, TimeDuration::days(7)).await;
    let open_b = new_invite(&pool, team, target.id, TimeDuration::days(3)).await;
    let _expired = new_invite(&pool, team, target.id, -TimeDuration::days(1)).await;
    let redeemed = new_invite(&pool, team, target.id, TimeDuration::days(7)).await;
    redeem(&pool, redeemed, team, heir.id).await;
    let token = support::grant_token(&pool, target.id).await;
    drop(token);
    let mut listener = UserChanges::listen(&pool).await.unwrap();
    let before = audit_rows(&pool).await;

    // The only owner stays.
    let result = users.delete(&p, target.id).await;
    match result {
        Err(ServiceError::SoleTeamOwner { teams }) => assert_eq!(teams, [team]),
        other => panic!("{other:?}"),
    }
    assert!(fetch(&pool, target.id).await.is_some());
    assert_eq!(audit_rows(&pool).await, before);
    let open: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM team_invites WHERE created_by = $1 AND revoked_at IS NULL",
    )
    .bind(target.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(open, 4);

    // With a second owner they can go.
    let mut conn = pool.acquire().await.unwrap();
    assert!(
        teams::set_member_role(&mut conn, team, heir.id, TeamRole::Owner)
            .await
            .unwrap()
    );
    drop(conn);
    // What the setup committed is delivered first; read it away.
    while timeout(Duration::from_millis(300), listener.next())
        .await
        .is_ok()
    {}
    users.delete(&p, target.id).await.unwrap();

    assert!(fetch(&pool, target.id).await.is_none());
    let owners: i64 = sqlx::query_scalar("SELECT count(*) FROM owners WHERE id = $1")
        .bind(target.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(owners, 0);
    let tokens: i64 = sqlx::query_scalar("SELECT count(*) FROM gateway_tokens WHERE user_id = $1")
        .bind(target.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(tokens, 0);
    // The team and its other owner stay, and what the user made now names the tombstone.
    assert_eq!(
        teams::member_role(&mut pool.acquire().await.unwrap(), team, heir.id)
            .await
            .unwrap(),
        Some(TeamRole::Owner)
    );
    let rows: Vec<(Uuid, Uuid, bool)> =
        sqlx::query_as("SELECT id, created_by, revoked_at IS NOT NULL FROM team_invites")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(rows.len(), 4);
    for (id, created_by, revoked) in rows {
        assert_eq!(created_by, TOMBSTONE_USER_ID.as_uuid());
        let open = id == open_a.as_uuid() || id == open_b.as_uuid();
        assert_eq!(revoked, open, "{id}");
    }
    let redeemer: Option<Uuid> =
        sqlx::query_scalar("SELECT redeemed_by FROM team_invites WHERE id = $1")
            .bind(redeemed.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(redeemer, Some(heir.id.as_uuid()));

    // One event for each revoked invite, then the deletion, all by the admin.
    let mut conn = pool.acquire().await.unwrap();
    let all = started
        .ctx
        .audit
        .list(
            &mut conn,
            &AuditFilter {
                user: Some(admin_row.id),
                ..AuditFilter::default()
            },
            page(),
        )
        .await
        .unwrap();
    let recorded: Vec<&AuditRecord> = all
        .data
        .iter()
        .filter(|r| r.kind == AuditKind::TeamInviteRevoked)
        .collect();
    assert_eq!(recorded.len(), 2);
    let mut revoked_ids: Vec<Uuid> = recorded.iter().filter_map(|r| r.subject_id).collect();
    revoked_ids.sort();
    let mut expected = vec![open_a.as_uuid(), open_b.as_uuid()];
    expected.sort();
    assert_eq!(revoked_ids, expected);
    assert!(recorded.iter().all(|r| r.subject_team_id == Some(team)));
    let deleted: Vec<&AuditRecord> = all
        .data
        .iter()
        .filter(|r| r.kind == AuditKind::UserDeleted)
        .collect();
    assert_eq!(deleted.len(), 1);
    assert_eq!(deleted[0].actor_id, admin_row.id);
    assert_eq!(deleted[0].subject_user_id, Some(target.id));
    assert_eq!(audit_rows(&pool).await, before + 3);

    // And every process hears of it.
    let heard = timeout(Duration::from_secs(5), async {
        loop {
            if listener.next().await.unwrap() == UserChange::Changed(target.id) {
                return;
            }
        }
    })
    .await;
    assert!(heard.is_ok(), "no notification for the deleted user");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn admins_delete_others_not_themselves(pool: PgPool) {
    let (_, users) = service(&pool).await;
    let (me, p) = admin(&pool, "root").await;
    let (_, _) = admin(&pool, "second").await;

    let result = users.delete(&p, me.id).await;

    assert!(is_validation(&result), "{result:?}");
    assert!(fetch(&pool, me.id).await.is_some());
    assert_eq!(audit_rows(&pool).await, 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn delete_me_rules(pool: PgPool) {
    let (_, users) = service(&pool).await;
    let (alice, p) = make(&pool, "alice", UserRole::Member, UserStatus::Active).await;

    // The confirmation is the display name, exactly.
    for wrong in ["", "Alice", "alice ", " alice", "bob"] {
        let result = users.delete_me(&p, wrong).await;
        assert!(is_validation(&result), "{wrong:?}: {result:?}");
    }
    assert!(fetch(&pool, alice.id).await.is_some());
    assert_eq!(audit_rows(&pool).await, 0);

    // The stored name counts, not the one the principal was cached with.
    let mut conn = pool.acquire().await.unwrap();
    users::update_profile(
        &mut conn,
        alice.id,
        &Profile {
            email: alice.email.clone(),
            email_verified: false,
            display_name: "Alice Liddell".to_owned(),
        },
        t0(),
    )
    .await
    .unwrap()
    .unwrap();
    drop(conn);
    assert_eq!(p.display_name, "alice");
    let result = users.delete_me(&p, "alice").await;
    assert!(is_validation(&result), "{result:?}");
    assert!(fetch(&pool, alice.id).await.is_some());

    users.delete_me(&p, "Alice Liddell").await.unwrap();

    assert!(fetch(&pool, alice.id).await.is_none());
    assert_eq!(
        events(&pool, alice.id).await,
        vec![("user_deleted".to_owned(), alice.id, Some(alice.id))]
    );
    assert!(matches!(
        users.delete_me(&p, "Alice Liddell").await,
        Err(ServiceError::NotFound)
    ));

    // A pending account cannot, and nor can one disabled since it was cached.
    let (_, pending) = make(&pool, "waiting", UserRole::Member, UserStatus::Pending).await;
    assert!(matches!(
        users.delete_me(&pending, "waiting").await,
        Err(ServiceError::AccountPending)
    ));
    let (stale, stale_p) = member(&pool, "stale").await;
    set_status(&pool, stale.id, UserStatus::Disabled).await;
    assert!(matches!(
        users.delete_me(&stale_p, "stale").await,
        Err(ServiceError::AccountDisabled)
    ));
    assert!(fetch(&pool, stale.id).await.is_some());

    // The last admin keeps their account, and a team's only owner theirs.
    let (sole, sole_p) = admin(&pool, "sole").await;
    let result = users.delete_me(&sole_p, "sole").await;
    assert!(matches!(result, Err(ServiceError::LastAdmin)), "{result:?}");
    let (owner, owner_p) = member(&pool, "owner").await;
    let team = new_team(&pool, "crew", owner.id).await;
    let result = users.delete_me(&owner_p, "owner").await;
    assert!(
        matches!(&result, Err(ServiceError::SoleTeamOwner { teams }) if *teams == [team]),
        "{result:?}"
    );
    assert!(fetch(&pool, sole.id).await.is_some());
    assert!(fetch(&pool, owner.id).await.is_some());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn delete_me_is_refused_in_api_key_mode(pool: PgPool) {
    let started = start_api_key(&pool).await;
    let users = Users::new(started.ctx.clone());
    let (alice, p) = member(&pool, "alice").await;
    let local_p = Principal::from(&local_user(&pool).await);

    for who in [&p, &local_p] {
        let result = users.delete_me(who, &who.display_name).await;
        assert!(matches!(result, Err(ServiceError::Forbidden)), "{result:?}");
    }

    assert!(fetch(&pool, alice.id).await.is_some());
    assert_eq!(audit_rows(&pool).await, 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn audit_list_is_admin_only_and_filters(pool: PgPool) {
    let (_, users) = service(&pool).await;
    let (root, p) = admin(&pool, "root").await;
    let (alice, alice_p) = make(&pool, "alice", UserRole::Member, UserStatus::Pending).await;
    let (bob, _) = make(&pool, "bob", UserRole::Member, UserStatus::Pending).await;
    users
        .update(&p, alice.id, &status_patch(UserStatus::Active))
        .await
        .unwrap();
    users
        .update(&p, bob.id, &status_patch(UserStatus::Disabled))
        .await
        .unwrap();
    users
        .update(&p, alice.id, &role_patch(UserRole::Admin))
        .await
        .unwrap();

    let refused = users.audit(&alice_p, &AuditFilter::default(), page()).await;
    assert!(matches!(refused, Err(ServiceError::AccountPending)));
    let (_, plain) = member(&pool, "plain").await;
    let refused = users.audit(&plain, &AuditFilter::default(), page()).await;
    assert!(matches!(refused, Err(ServiceError::Forbidden)));

    let all = users
        .audit(&p, &AuditFilter::default(), page())
        .await
        .unwrap();
    assert_eq!(all.total, 3);
    let approved = users
        .audit(
            &p,
            &AuditFilter {
                kind: Some(AuditKind::UserApproved),
                ..AuditFilter::default()
            },
            page(),
        )
        .await
        .unwrap();
    assert_eq!(approved.total, 1);
    assert_eq!(approved.data[0].subject_user_id, Some(alice.id));
    assert_eq!(approved.data[0].actor_id, root.id);
    let about_bob = users
        .audit(
            &p,
            &AuditFilter {
                user: Some(bob.id),
                ..AuditFilter::default()
            },
            page(),
        )
        .await
        .unwrap();
    assert_eq!(about_bob.total, 1);
    assert_eq!(about_bob.data[0].kind, AuditKind::UserDisabled);
    let paged = users
        .audit(
            &p,
            &AuditFilter::default(),
            Pagination {
                page: 2,
                page_size: 2,
            },
        )
        .await
        .unwrap();
    assert_eq!((paged.total, paged.data.len()), (3, 1));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn list_and_get_show_what_an_admin_needs(pool: PgPool) {
    let (_, users) = service(&pool).await;
    let (_, p) = admin(&pool, "root").await;
    let (alice, _) = make(&pool, "alice", UserRole::Member, UserStatus::Pending).await;
    let (bob, _) = member(&pool, "bob").await;
    let team = new_team(&pool, "crew", bob.id).await;

    let pending = users
        .list(
            &p,
            &UserFilter {
                status: Some(UserStatus::Pending),
                ..UserFilter::default()
            },
            page(),
        )
        .await
        .unwrap();
    assert_eq!(
        pending.data.iter().map(|u| u.id).collect::<Vec<_>>(),
        [alice.id]
    );
    let found = users
        .list(
            &p,
            &UserFilter {
                search: Some("BOB@".to_owned()),
                ..UserFilter::default()
            },
            page(),
        )
        .await
        .unwrap();
    assert_eq!(
        found.data.iter().map(|u| u.id).collect::<Vec<_>>(),
        [bob.id]
    );

    let detail = users.get(&p, bob.id).await.unwrap();
    assert_eq!(detail.user, bob);
    assert_eq!(detail.teams.len(), 1);
    assert_eq!(detail.teams[0].team.id, team);
    assert!(matches!(
        users.get(&p, UserId::generate(&SystemIdGenerator)).await,
        Err(ServiceError::NotFound)
    ));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_disabled_co_owner_does_not_free_the_owner(pool: PgPool) {
    let (_, users) = service(&pool).await;
    let (_, root) = admin(&pool, "root").await;
    let (owner, owner_p) = member(&pool, "owner").await;
    let (off, _) = member(&pool, "off").await;
    let team = new_team(&pool, "crew", owner.id).await;
    let mut conn = pool.acquire().await.unwrap();
    assert!(
        teams::add_member(&mut conn, team, off.id, TeamRole::Owner)
            .await
            .unwrap()
    );
    set_status(&pool, off.id, UserStatus::Disabled).await;

    for result in [
        users.delete(&root, owner.id).await,
        users.delete_me(&owner_p, "owner").await,
    ] {
        assert!(
            matches!(&result, Err(ServiceError::SoleTeamOwner { teams }) if *teams == [team]),
            "{result:?}"
        );
    }
    // The disabled one holds nothing up while the owner is active.
    users.delete(&root, off.id).await.unwrap();
}
