//! The admin actions on a team without an active owner. The deployments are in `oidc` mode on
//! `https://issuer.test`, the issuer of `support::user`'s rows.

use std::time::Duration;

use axon_auth::testkit::LOCAL_KEY;
use axon_auth::{AuthContext, Principal, RouteGroup, ServiceError, Teams, UserPatch, Users};
use axon_core::{SystemIdGenerator, TeamId, TeamRole, UserId, UserRole, UserStatus};
use axon_data::teams::{self, OwnerlessMember};
use axon_data::users::UserRow;
use axon_data::{Pagination, users};
use secrecy::SecretString;
use sqlx::PgPool;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use uuid::Uuid;

use crate::support::{self, Started, start_api_key, start_oidc};

const WAIT: Duration = Duration::from_secs(20);

fn page(page: u64, page_size: u64) -> Pagination {
    Pagination { page, page_size }
}

fn status_patch(status: UserStatus) -> UserPatch {
    UserPatch {
        status: Some(status),
        role: None,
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

async fn join(pool: &PgPool, team: TeamId, user: UserId, role: TeamRole) {
    let mut conn = pool.acquire().await.unwrap();
    assert!(
        teams::add_member(&mut conn, team, user, role)
            .await
            .unwrap()
    );
}

async fn role_of(pool: &PgPool, team: TeamId, user: UserId) -> Option<TeamRole> {
    let mut conn = pool.acquire().await.unwrap();
    teams::member_role(&mut conn, team, user).await.unwrap()
}

async fn audit_rows(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM audit_log")
        .fetch_one(pool)
        .await
        .unwrap()
}

fn shown(user: &UserRow, role: TeamRole) -> OwnerlessMember {
    OwnerlessMember {
        user_id: user.id,
        display_name: user.display_name.clone(),
        email: user.email.clone(),
        role,
    }
}

/// The admin `root`, the team "Crew" created by `owner`, with `heir` as an active member, and
/// `owner` disabled through `Users::update`.
struct Scene {
    ctx: AuthContext,
    root: UserRow,
    owner: UserRow,
    heir: UserRow,
    crew: TeamId,
}

impl Scene {
    async fn new(pool: &PgPool) -> Self {
        let started = start_oidc(pool).await;
        Self::with_context(pool, started.ctx).await
    }

    /// A scene whose services use `support::wide_context`, for the race tests.
    async fn wide(pool: &PgPool) -> Self {
        let started = start_oidc(pool).await;
        let ctx = support::wide_context(pool, &started).await;
        Self::with_context(pool, ctx).await
    }

    async fn with_context(pool: &PgPool, ctx: AuthContext) -> Self {
        let teams = Teams::new(ctx.clone());
        let users_service = Users::new(ctx.clone());
        let (root, root_p) = admin(pool, "root").await;
        let (owner, owner_p) = member(pool, "owner").await;
        let (heir, _) = member(pool, "heir").await;
        let crew = teams.create(&owner_p, "Crew").await.unwrap().id;
        join(pool, crew, heir.id, TeamRole::Member).await;
        let disabled = users_service
            .update(&root_p, owner.id, &status_patch(UserStatus::Disabled))
            .await
            .expect("disabling the sole owner succeeds");
        assert_eq!(disabled.status, UserStatus::Disabled);
        Self {
            ctx,
            root,
            owner,
            heir,
            crew,
        }
    }

    fn teams(&self) -> Teams {
        Teams::new(self.ctx.clone())
    }

    fn users(&self) -> Users {
        Users::new(self.ctx.clone())
    }

    fn root_p(&self) -> Principal {
        Principal::from(&self.root)
    }

    fn spawn_make_owner(&self, user: UserId) -> JoinHandle<Result<(), ServiceError>> {
        let teams = self.teams();
        let root = self.root_p();
        let crew = self.crew;
        tokio::spawn(async move { teams.make_owner(&root, crew, user).await })
    }

    fn spawn_remove_owner(&self, user: UserId) -> JoinHandle<Result<(), ServiceError>> {
        let teams = self.teams();
        let root = self.root_p();
        let crew = self.crew;
        tokio::spawn(async move { teams.remove_owner(&root, crew, user).await })
    }

    fn spawn_delete(&self, name: &str) -> JoinHandle<Result<(), ServiceError>> {
        let teams = self.teams();
        let root = self.root_p();
        let crew = self.crew;
        let name = name.to_owned();
        tokio::spawn(async move { teams.delete_ownerless(&root, crew, &name).await })
    }
}

/// A deployment that ran in `api_key` mode, where the local user created "Crew", with an invite,
/// and "Private", and that now runs in `oidc` mode with the admin `root`.
struct Switched {
    api_key: Started,
    oidc: Started,
    local_p: Principal,
    root_p: Principal,
    crew: TeamId,
    private: TeamId,
    code: SecretString,
}

impl Switched {
    async fn new(pool: &PgPool) -> Self {
        let api_key = start_api_key(pool).await;
        let local_p = api_key.call(LOCAL_KEY, RouteGroup::Api).await.unwrap();
        let teams = Teams::new(api_key.ctx.clone());
        let crew = teams.create(&local_p, "Crew").await.unwrap().id;
        let private = teams.create(&local_p, "Private").await.unwrap().id;
        let code = teams
            .create_invite(&local_p, crew, None)
            .await
            .unwrap()
            .code;
        let oidc = start_oidc(pool).await;
        let (_, root_p) = admin(pool, "root").await;
        Self {
            api_key,
            oidc,
            local_p,
            root_p,
            crew,
            private,
            code,
        }
    }

    fn teams(&self) -> Teams {
        Teams::new(self.oidc.ctx.clone())
    }

    fn users(&self) -> Users {
        Users::new(self.oidc.ctx.clone())
    }

    fn api_key_teams(&self) -> Teams {
        Teams::new(self.api_key.ctx.clone())
    }
}

async fn refused(
    teams: &Teams,
    p: &Principal,
    crew: TeamId,
    target: UserId,
) -> [Result<(), ServiceError>; 4] {
    let list = teams.list_ownerless(p, page(1, 50)).await.map(|_| ());
    let promote = teams.make_owner(p, crew, target).await;
    let delete = teams.delete_ownerless(p, crew, "Crew").await;
    let demote = teams.remove_owner(p, crew, target).await;
    [list, promote, delete, demote]
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn disabling_the_sole_owner_lists_the_team(pool: PgPool) {
    let scene = Scene::new(&pool).await;

    let list = scene
        .teams()
        .list_ownerless(&scene.root_p(), page(1, 50))
        .await
        .unwrap();
    assert_eq!(list.total, 1);
    assert_eq!(list.data.len(), 1);
    assert_eq!(list.data[0].team.id, scene.crew);
    assert_eq!(list.data[0].team.name, "Crew");
    assert_eq!(
        list.data[0].members,
        [
            shown(&scene.owner, TeamRole::Owner),
            shown(&scene.heir, TeamRole::Member)
        ]
    );

    scene
        .users()
        .update(
            &scene.root_p(),
            scene.owner.id,
            &status_patch(UserStatus::Active),
        )
        .await
        .unwrap();
    let list = scene
        .teams()
        .list_ownerless(&scene.root_p(), page(1, 50))
        .await
        .unwrap();
    assert_eq!(list.total, 0);
    assert_eq!(list.data, []);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_makes_an_active_member_the_owner(pool: PgPool) {
    let scene = Scene::new(&pool).await;

    let refused = scene.users().delete(&scene.root_p(), scene.owner.id).await;
    assert!(
        matches!(&refused, Err(ServiceError::SoleTeamOwner { teams }) if *teams == [scene.crew]),
        "{refused:?}"
    );
    scene
        .teams()
        .make_owner(&scene.root_p(), scene.crew, scene.heir.id)
        .await
        .unwrap();
    assert_eq!(
        role_of(&pool, scene.crew, scene.heir.id).await,
        Some(TeamRole::Owner)
    );
    assert_eq!(
        role_of(&pool, scene.crew, scene.owner.id).await,
        Some(TeamRole::Owner)
    );
    let list = scene
        .teams()
        .list_ownerless(&scene.root_p(), page(1, 50))
        .await
        .unwrap();
    assert_eq!(list.total, 0);
    scene
        .users()
        .delete(&scene.root_p(), scene.owner.id)
        .await
        .unwrap();

    let rows: Vec<(Uuid, Option<Uuid>, serde_json::Value)> = sqlx::query_as(
        "SELECT actor_id, subject_user_id, details FROM audit_log
         WHERE kind = 'team_role_changed'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, scene.root.id.as_uuid());
    assert_eq!(rows[0].1, Some(scene.heir.id.as_uuid()));
    assert_eq!(
        rows[0].2,
        serde_json::json!({"from": "member", "to": "owner"})
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_deletes_an_ownerless_team(pool: PgPool) {
    let scene = Scene::new(&pool).await;

    let wrong = scene
        .teams()
        .delete_ownerless(&scene.root_p(), scene.crew, "crew")
        .await;
    assert!(
        matches!(wrong, Err(ServiceError::Validation(_))),
        "{wrong:?}"
    );
    let mut conn = pool.acquire().await.unwrap();
    assert!(teams::get(&mut conn, scene.crew).await.unwrap().is_some());
    drop(conn);

    scene
        .teams()
        .delete_ownerless(&scene.root_p(), scene.crew, "Crew")
        .await
        .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    assert!(teams::get(&mut conn, scene.crew).await.unwrap().is_none());
    drop(conn);
    let actors: Vec<Uuid> =
        sqlx::query_scalar("SELECT actor_id FROM audit_log WHERE kind = 'team_deleted'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(actors, [scene.root.id.as_uuid()]);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_active_owner_is_a_conflict(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let teams = Teams::new(started.ctx.clone());
    let (_, root_p) = admin(&pool, "root").await;
    let (owner, owner_p) = member(&pool, "owner").await;
    let (member_row, _) = member(&pool, "member").await;
    let (outsider, _) = member(&pool, "outsider").await;
    let crew = teams.create(&owner_p, "Crew").await.unwrap().id;
    join(&pool, crew, member_row.id, TeamRole::Member).await;
    let before = audit_rows(&pool).await;

    for result in [
        teams.make_owner(&root_p, crew, member_row.id).await,
        teams.make_owner(&root_p, crew, outsider.id).await,
        teams.remove_owner(&root_p, crew, owner.id).await,
        teams.delete_ownerless(&root_p, crew, "Crew").await,
        teams.delete_ownerless(&root_p, crew, "wrong").await,
    ] {
        assert!(matches!(result, Err(ServiceError::Conflict)), "{result:?}");
    }
    assert_eq!(audit_rows(&pool).await, before);
    assert_eq!(
        role_of(&pool, crew, member_row.id).await,
        Some(TeamRole::Member)
    );
    assert_eq!(role_of(&pool, crew, owner.id).await, Some(TeamRole::Owner));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn only_an_active_member_is_made_owner(pool: PgPool) {
    let scene = Scene::new(&pool).await;
    let teams = scene.teams();
    let root_p = scene.root_p();
    let mut tx = pool.begin().await.unwrap();
    let local = users::ensure_local_admin(&mut tx, UserId::generate(&SystemIdGenerator))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    join(&pool, scene.crew, local.id, TeamRole::Member).await;
    let (pending, _) = make(&pool, "pending", UserRole::Member, UserStatus::Pending).await;
    let (disabled, _) = make(&pool, "disabled", UserRole::Member, UserStatus::Disabled).await;
    join(&pool, scene.crew, pending.id, TeamRole::Member).await;
    join(&pool, scene.crew, disabled.id, TeamRole::Member).await;
    let unknown_user = UserId::generate(&SystemIdGenerator);
    let unknown_team = TeamId::generate(&SystemIdGenerator);

    for target in [scene.root.id, unknown_user, local.id] {
        let result = teams.make_owner(&root_p, scene.crew, target).await;
        assert!(
            matches!(result, Err(ServiceError::NotFound)),
            "{target:?}: {result:?}"
        );
    }
    for target in [scene.owner.id, pending.id, disabled.id] {
        let result = teams.make_owner(&root_p, scene.crew, target).await;
        assert!(
            matches!(result, Err(ServiceError::Validation(_))),
            "{target:?}: {result:?}"
        );
    }
    assert!(matches!(
        teams.make_owner(&root_p, unknown_team, scene.heir.id).await,
        Err(ServiceError::NotFound)
    ));
    assert!(matches!(
        teams.delete_ownerless(&root_p, unknown_team, "None").await,
        Err(ServiceError::NotFound)
    ));
    assert_eq!(
        role_of(&pool, scene.crew, scene.heir.id).await,
        Some(TeamRole::Member)
    );
    assert_eq!(
        role_of(&pool, scene.crew, scene.owner.id).await,
        Some(TeamRole::Owner)
    );
    assert_eq!(role_of(&pool, scene.crew, root_p.user_id).await, None);
    assert_eq!(
        role_of(&pool, scene.crew, local.id).await,
        Some(TeamRole::Member)
    );
    assert_eq!(
        role_of(&pool, scene.crew, pending.id).await,
        Some(TeamRole::Member)
    );
    assert_eq!(
        role_of(&pool, scene.crew, disabled.id).await,
        Some(TeamRole::Member)
    );
    let changed: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE kind = 'team_role_changed'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(changed, 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_who_is_a_member_may_take_the_team(pool: PgPool) {
    let scene = Scene::new(&pool).await;
    join(&pool, scene.crew, scene.root.id, TeamRole::Member).await;

    scene
        .teams()
        .make_owner(&scene.root_p(), scene.crew, scene.root.id)
        .await
        .unwrap();
    assert_eq!(
        role_of(&pool, scene.crew, scene.root.id).await,
        Some(TeamRole::Owner)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn non_admins_settle_nothing(pool: PgPool) {
    let scene = Scene::new(&pool).await;
    let teams = scene.teams();
    let heir_p = Principal::from(&scene.heir);
    let (_, pending_p) = make(&pool, "pending", UserRole::Member, UserStatus::Pending).await;
    let (_, disabled_p) = make(&pool, "offadmin", UserRole::Admin, UserStatus::Disabled).await;
    let before = audit_rows(&pool).await;

    for result in refused(&teams, &heir_p, scene.crew, scene.heir.id).await {
        assert!(matches!(result, Err(ServiceError::Forbidden)), "{result:?}");
    }
    for result in refused(&teams, &pending_p, scene.crew, scene.heir.id).await {
        assert!(
            matches!(result, Err(ServiceError::AccountPending)),
            "{result:?}"
        );
    }
    for result in refused(&teams, &disabled_p, scene.crew, scene.heir.id).await {
        assert!(
            matches!(result, Err(ServiceError::AccountDisabled)),
            "{result:?}"
        );
    }
    assert_eq!(audit_rows(&pool).await, before);
    assert_eq!(
        role_of(&pool, scene.crew, scene.heir.id).await,
        Some(TeamRole::Member)
    );
    let mut conn = pool.acquire().await.unwrap();
    assert!(teams::get(&mut conn, scene.crew).await.unwrap().is_some());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_owner_enabled_meanwhile_wins(pool: PgPool) {
    let scene = Scene::wide(&pool).await;
    let before = audit_rows(&pool).await;
    // The enabling, as `Users::update` does it, stays open.
    let mut holder = pool.begin().await.unwrap();
    users::lock_admins(&mut holder).await.unwrap();
    users::set_status(&mut holder, scene.owner.id, UserStatus::Active)
        .await
        .unwrap()
        .unwrap();

    let promote = scene.spawn_make_owner(scene.heir.id);
    let demote = scene.spawn_remove_owner(scene.owner.id);
    let delete = scene.spawn_delete("Crew");
    support::wait_for_lock_waiters(&pool, 3).await;
    holder.commit().await.unwrap();

    let promoted = timeout(WAIT, promote).await.unwrap().unwrap();
    assert!(
        matches!(promoted, Err(ServiceError::Conflict)),
        "{promoted:?}"
    );
    let demoted = timeout(WAIT, demote).await.unwrap().unwrap();
    assert!(
        matches!(demoted, Err(ServiceError::Conflict)),
        "{demoted:?}"
    );
    let deleted = timeout(WAIT, delete).await.unwrap().unwrap();
    assert!(
        matches!(deleted, Err(ServiceError::Conflict)),
        "{deleted:?}"
    );
    assert_eq!(audit_rows(&pool).await, before);
    assert_eq!(
        role_of(&pool, scene.crew, scene.owner.id).await,
        Some(TeamRole::Owner)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_disabled_while_waiting_settles_nothing(pool: PgPool) {
    let scene = Scene::wide(&pool).await;
    let before = audit_rows(&pool).await;
    let mut holder = pool.begin().await.unwrap();
    users::lock_admins(&mut holder).await.unwrap();
    users::set_status(&mut holder, scene.root.id, UserStatus::Disabled)
        .await
        .unwrap()
        .unwrap();

    let promote = scene.spawn_make_owner(scene.heir.id);
    let demote = scene.spawn_remove_owner(scene.owner.id);
    let delete = scene.spawn_delete("Crew");
    support::wait_for_lock_waiters(&pool, 3).await;
    holder.commit().await.unwrap();

    let promoted = timeout(WAIT, promote).await.unwrap().unwrap();
    assert!(
        matches!(promoted, Err(ServiceError::AccountDisabled)),
        "{promoted:?}"
    );
    let demoted = timeout(WAIT, demote).await.unwrap().unwrap();
    assert!(
        matches!(demoted, Err(ServiceError::AccountDisabled)),
        "{demoted:?}"
    );
    let deleted = timeout(WAIT, delete).await.unwrap().unwrap();
    assert!(
        matches!(deleted, Err(ServiceError::AccountDisabled)),
        "{deleted:?}"
    );
    assert_eq!(audit_rows(&pool).await, before);
    assert_eq!(
        role_of(&pool, scene.crew, scene.owner.id).await,
        Some(TeamRole::Owner)
    );
    assert_eq!(
        role_of(&pool, scene.crew, scene.heir.id).await,
        Some(TeamRole::Member)
    );
    let mut conn = pool.acquire().await.unwrap();
    assert!(teams::get(&mut conn, scene.crew).await.unwrap().is_some());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_mode_switch_lists_the_shared_team(pool: PgPool) {
    let switched = Switched::new(&pool).await;
    let (heir, heir_p) = member(&pool, "heir").await;
    switched
        .teams()
        .redeem_invite(&heir_p, &switched.code)
        .await
        .unwrap();

    let list = switched
        .teams()
        .list_ownerless(&switched.root_p, page(1, 50))
        .await
        .unwrap();
    assert_eq!(list.total, 1);
    assert_eq!(list.data[0].team.id, switched.crew);
    assert_eq!(list.data[0].team.name, "Crew");
    assert_eq!(list.data[0].members, [shown(&heir, TeamRole::Member)]);
    assert!(!list.data[0].can_delete);

    switched
        .teams()
        .make_owner(&switched.root_p, switched.crew, heir.id)
        .await
        .unwrap();
    let list = switched
        .teams()
        .list_ownerless(&switched.root_p, page(1, 50))
        .await
        .unwrap();
    assert_eq!(list.total, 0);
    assert_eq!(list.data, []);

    assert_eq!(
        role_of(&pool, switched.crew, switched.local_p.user_id).await,
        Some(TeamRole::Owner)
    );
    switched
        .teams()
        .remove_member(&heir_p, switched.crew, switched.local_p.user_id)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_cannot_delete_a_team_of_the_local_user(pool: PgPool) {
    let switched = Switched::new(&pool).await;
    let (heir, heir_p) = member(&pool, "heir").await;
    switched
        .teams()
        .redeem_invite(&heir_p, &switched.code)
        .await
        .unwrap();
    let before = audit_rows(&pool).await;

    for name in ["Crew", "wrong"] {
        let refused = switched
            .teams()
            .delete_ownerless(&switched.root_p, switched.crew, name)
            .await;
        assert!(
            matches!(refused, Err(ServiceError::Conflict)),
            "{name}: {refused:?}"
        );
    }
    assert_eq!(audit_rows(&pool).await, before);
    let mut conn = pool.acquire().await.unwrap();
    assert!(
        teams::get(&mut conn, switched.crew)
            .await
            .unwrap()
            .is_some()
    );
    drop(conn);

    switched
        .teams()
        .make_owner(&switched.root_p, switched.crew, heir.id)
        .await
        .unwrap();
    switched
        .teams()
        .delete(&heir_p, switched.crew, "Crew")
        .await
        .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    assert!(
        teams::get(&mut conn, switched.crew)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        teams::get(&mut conn, switched.private)
            .await
            .unwrap()
            .is_some()
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_team_of_the_local_user_alone_stays_with_it(pool: PgPool) {
    let switched = Switched::new(&pool).await;
    let list = switched
        .teams()
        .list_ownerless(&switched.root_p, page(1, 50))
        .await
        .unwrap();
    assert_eq!(list.total, 0);
    assert_eq!(list.data, []);
    let before = audit_rows(&pool).await;

    let promote = switched
        .teams()
        .make_owner(&switched.root_p, switched.private, switched.root_p.user_id)
        .await;
    assert!(
        matches!(promote, Err(ServiceError::Conflict)),
        "{promote:?}"
    );
    let delete = switched
        .teams()
        .delete_ownerless(&switched.root_p, switched.private, "Private")
        .await;
    assert!(matches!(delete, Err(ServiceError::Conflict)), "{delete:?}");
    assert_eq!(audit_rows(&pool).await, before);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_team_is_listed_once_its_member_is_approved(pool: PgPool) {
    let switched = Switched::new(&pool).await;
    let (pending, pending_p) = make(&pool, "pending", UserRole::Member, UserStatus::Pending).await;
    switched
        .teams()
        .redeem_invite(&pending_p, &switched.code)
        .await
        .unwrap();

    let list = switched
        .teams()
        .list_ownerless(&switched.root_p, page(1, 50))
        .await
        .unwrap();
    assert_eq!(list.total, 0);
    let promote = switched
        .teams()
        .make_owner(&switched.root_p, switched.crew, pending.id)
        .await;
    assert!(
        matches!(promote, Err(ServiceError::Conflict)),
        "{promote:?}"
    );

    switched
        .users()
        .update(
            &switched.root_p,
            pending.id,
            &status_patch(UserStatus::Active),
        )
        .await
        .unwrap();
    let list = switched
        .teams()
        .list_ownerless(&switched.root_p, page(1, 50))
        .await
        .unwrap();
    assert_eq!(list.total, 1);
    assert_eq!(list.data[0].team.id, switched.crew);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_local_user_does_not_keep_a_team(pool: PgPool) {
    let switched = Switched::new(&pool).await;
    let (heir, heir_p) = member(&pool, "heir").await;
    let (mate, _) = member(&pool, "mate").await;
    join(&pool, switched.crew, heir.id, TeamRole::Owner).await;
    join(&pool, switched.crew, mate.id, TeamRole::Member).await;

    let leave = switched
        .teams()
        .remove_member(&heir_p, switched.crew, heir.id)
        .await;
    assert!(
        matches!(leave, Err(ServiceError::LastTeamOwner)),
        "{leave:?}"
    );
    let demote = switched
        .teams()
        .set_member_role(&heir_p, switched.crew, heir.id, TeamRole::Member)
        .await;
    assert!(
        matches!(demote, Err(ServiceError::LastTeamOwner)),
        "{demote:?}"
    );
    let delete = switched.users().delete(&switched.root_p, heir.id).await;
    assert!(
        matches!(&delete, Err(ServiceError::SoleTeamOwner { teams }) if *teams == [switched.crew]),
        "{delete:?}"
    );
    let delete_me = switched.users().delete_me(&heir_p, "heir").await;
    assert!(
        matches!(&delete_me, Err(ServiceError::SoleTeamOwner { teams }) if *teams == [switched.crew]),
        "{delete_me:?}"
    );

    let list = switched
        .api_key_teams()
        .list_ownerless(&switched.local_p, page(1, 50))
        .await
        .unwrap();
    assert_eq!(list.total, 0);
    switched
        .api_key_teams()
        .set_member_role(&switched.local_p, switched.crew, heir.id, TeamRole::Member)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_last_oidc_owner_leaves_the_team_to_the_local_user(pool: PgPool) {
    let switched = Switched::new(&pool).await;
    let (heir, heir_p) = member(&pool, "heir").await;
    let (pending, _) = make(&pool, "pending", UserRole::Member, UserStatus::Pending).await;
    join(&pool, switched.crew, heir.id, TeamRole::Owner).await;
    join(&pool, switched.crew, pending.id, TeamRole::Member).await;

    let demote = switched
        .teams()
        .set_member_role(&heir_p, switched.crew, heir.id, TeamRole::Member)
        .await;
    assert!(
        matches!(demote, Err(ServiceError::LastTeamOwner)),
        "{demote:?}"
    );
    switched
        .teams()
        .remove_member(&heir_p, switched.crew, heir.id)
        .await
        .unwrap();
    let list = switched
        .teams()
        .list_ownerless(&switched.root_p, page(1, 50))
        .await
        .unwrap();
    assert_eq!(list.total, 0);
    let detail = switched
        .api_key_teams()
        .get(&switched.local_p, switched.crew)
        .await
        .unwrap();
    assert_eq!(detail.role, TeamRole::Owner);

    switched
        .users()
        .update(
            &switched.root_p,
            pending.id,
            &status_patch(UserStatus::Active),
        )
        .await
        .unwrap();
    let list = switched
        .teams()
        .list_ownerless(&switched.root_p, page(1, 50))
        .await
        .unwrap();
    assert_eq!(list.total, 1);
    assert_eq!(list.data[0].team.id, switched.crew);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_account_shared_with_the_local_user_alone_can_be_deleted(pool: PgPool) {
    let switched = Switched::new(&pool).await;
    let (heir, _) = member(&pool, "heir").await;
    let (mate, mate_p) = member(&pool, "mate").await;
    join(&pool, switched.crew, heir.id, TeamRole::Owner).await;
    join(&pool, switched.private, mate.id, TeamRole::Owner).await;
    switched
        .users()
        .update(
            &switched.root_p,
            heir.id,
            &status_patch(UserStatus::Disabled),
        )
        .await
        .unwrap();

    let list = switched
        .teams()
        .list_ownerless(&switched.root_p, page(1, 50))
        .await
        .unwrap();
    assert_eq!(list.total, 0);
    let delete = switched
        .teams()
        .delete_ownerless(&switched.root_p, switched.crew, "Crew")
        .await;
    assert!(matches!(delete, Err(ServiceError::Conflict)), "{delete:?}");
    switched
        .users()
        .delete(&switched.root_p, heir.id)
        .await
        .unwrap();
    switched.users().delete_me(&mate_p, "mate").await.unwrap();

    let mut conn = pool.acquire().await.unwrap();
    for team in [switched.crew, switched.private] {
        assert!(teams::get(&mut conn, team).await.unwrap().is_some());
    }
    assert_eq!(
        role_of(&pool, switched.crew, switched.local_p.user_id).await,
        Some(TeamRole::Owner)
    );
    assert_eq!(
        role_of(&pool, switched.private, switched.local_p.user_id).await,
        Some(TeamRole::Owner)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_team_where_the_local_user_is_a_member_can_be_deleted(pool: PgPool) {
    let scene = Scene::new(&pool).await;
    let mut tx = pool.begin().await.unwrap();
    let local = users::ensure_local_admin(&mut tx, UserId::generate(&SystemIdGenerator))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    join(&pool, scene.crew, local.id, TeamRole::Member).await;

    let list = scene
        .teams()
        .list_ownerless(&scene.root_p(), page(1, 50))
        .await
        .unwrap();
    assert_eq!(list.total, 1);
    assert!(list.data[0].can_delete);
    scene
        .teams()
        .delete_ownerless(&scene.root_p(), scene.crew, "Crew")
        .await
        .unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn nobody_makes_the_local_user_an_owner(pool: PgPool) {
    let switched = Switched::new(&pool).await;
    let (heir, heir_p) = member(&pool, "heir").await;
    join(&pool, switched.crew, heir.id, TeamRole::Owner).await;

    switched
        .teams()
        .set_member_role(
            &heir_p,
            switched.crew,
            switched.local_p.user_id,
            TeamRole::Member,
        )
        .await
        .unwrap();
    let promote = switched
        .teams()
        .set_member_role(
            &heir_p,
            switched.crew,
            switched.local_p.user_id,
            TeamRole::Owner,
        )
        .await;
    assert!(
        matches!(promote, Err(ServiceError::Validation(_))),
        "{promote:?}"
    );
    assert_eq!(
        role_of(&pool, switched.crew, switched.local_p.user_id).await,
        Some(TeamRole::Member)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_undoes_a_wrong_promotion(pool: PgPool) {
    let scene = Scene::new(&pool).await;
    let (mate, _) = member(&pool, "mate").await;
    join(&pool, scene.crew, mate.id, TeamRole::Member).await;
    let teams = scene.teams();
    let root_p = scene.root_p();
    let heir_p = Principal::from(&scene.heir);
    teams
        .make_owner(&root_p, scene.crew, scene.heir.id)
        .await
        .unwrap();
    teams
        .create_invite(&heir_p, scene.crew, None)
        .await
        .unwrap();
    scene
        .users()
        .update(&root_p, scene.heir.id, &status_patch(UserStatus::Disabled))
        .await
        .unwrap();

    teams
        .remove_owner(&root_p, scene.crew, scene.heir.id)
        .await
        .unwrap();
    assert_eq!(
        role_of(&pool, scene.crew, scene.heir.id).await,
        Some(TeamRole::Member)
    );
    let revoked: Vec<Uuid> =
        sqlx::query_scalar("SELECT actor_id FROM audit_log WHERE kind = 'team_invite_revoked'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(revoked, [scene.root.id.as_uuid()]);
    let changed: Vec<(Uuid, Option<Uuid>, serde_json::Value)> = sqlx::query_as(
        "SELECT actor_id, subject_user_id, details FROM audit_log
         WHERE kind = 'team_role_changed' AND details->>'from' = 'owner'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].0, scene.root.id.as_uuid());
    assert_eq!(changed[0].1, Some(scene.heir.id.as_uuid()));
    assert_eq!(
        changed[0].2,
        serde_json::json!({"from": "owner", "to": "member"})
    );

    teams
        .make_owner(&root_p, scene.crew, mate.id)
        .await
        .unwrap();
    scene
        .users()
        .update(&root_p, scene.heir.id, &status_patch(UserStatus::Active))
        .await
        .unwrap();
    assert_eq!(
        role_of(&pool, scene.crew, scene.heir.id).await,
        Some(TeamRole::Member)
    );
    let list = teams.list_ownerless(&root_p, page(1, 50)).await.unwrap();
    assert_eq!(list.total, 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_demotes_the_last_owner(pool: PgPool) {
    let scene = Scene::new(&pool).await;
    let teams = scene.teams();
    let root_p = scene.root_p();

    teams
        .remove_owner(&root_p, scene.crew, scene.owner.id)
        .await
        .unwrap();
    let list = teams.list_ownerless(&root_p, page(1, 50)).await.unwrap();
    assert_eq!(list.total, 1);
    assert_eq!(list.data[0].team.id, scene.crew);
    assert_eq!(list.data[0].members, [shown(&scene.heir, TeamRole::Member)]);
    assert!(list.data[0].can_delete);
    scene.users().delete(&root_p, scene.owner.id).await.unwrap();
    teams
        .make_owner(&root_p, scene.crew, scene.heir.id)
        .await
        .unwrap();
    let list = teams.list_ownerless(&root_p, page(1, 50)).await.unwrap();
    assert_eq!(list.total, 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn only_an_owner_of_an_ownerless_team_is_demoted(pool: PgPool) {
    let scene = Scene::new(&pool).await;
    let teams = scene.teams();
    let root_p = scene.root_p();
    let unknown_user = UserId::generate(&SystemIdGenerator);
    let unknown_team = TeamId::generate(&SystemIdGenerator);
    let (boss, boss_p) = member(&pool, "boss").await;
    let owned = teams.create(&boss_p, "Owned").await.unwrap().id;
    let before = audit_rows(&pool).await;

    for (team, user) in [
        (scene.crew, scene.heir.id),
        (scene.crew, scene.root.id),
        (scene.crew, unknown_user),
        (unknown_team, scene.heir.id),
    ] {
        let result = teams.remove_owner(&root_p, team, user).await;
        assert!(
            matches!(result, Err(ServiceError::NotFound)),
            "{team:?} {user:?}: {result:?}"
        );
    }
    let result = teams.remove_owner(&root_p, owned, boss.id).await;
    assert!(matches!(result, Err(ServiceError::Conflict)), "{result:?}");
    assert_eq!(audit_rows(&pool).await, before);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_does_not_demote_the_local_user(pool: PgPool) {
    let switched = Switched::new(&pool).await;
    let (_, heir_p) = member(&pool, "heir").await;
    switched
        .teams()
        .redeem_invite(&heir_p, &switched.code)
        .await
        .unwrap();
    let result = switched
        .teams()
        .remove_owner(&switched.root_p, switched.crew, switched.local_p.user_id)
        .await;
    assert!(matches!(result, Err(ServiceError::NotFound)), "{result:?}");
    assert_eq!(
        role_of(&pool, switched.crew, switched.local_p.user_id).await,
        Some(TeamRole::Owner)
    );
    let result = switched
        .teams()
        .remove_owner(&switched.root_p, switched.private, switched.local_p.user_id)
        .await;
    assert!(matches!(result, Err(ServiceError::Conflict)), "{result:?}");
}
