//! The team service: teams, members, roles and invites. The deployments are in `oidc` mode on
//! `https://issuer.test`, the issuer of `support::user`'s rows.

use std::time::Duration;

use axon_auth::codes::{INVITE_CODE_PREFIX, generate_gateway_token, generate_invite_code};
use axon_auth::testkit::t0;
use axon_auth::{INVITE_LIFETIME, Principal, ServiceError, Teams, Tokens, UserPatch, Users};
use axon_core::{SystemIdGenerator, TeamId, TeamInviteId, TeamRole, UserId, UserRole, UserStatus};
use axon_data::audit::AuditEvent;
use axon_data::invites::InviteRow;
use axon_data::teams;
use axon_data::users::{self, UserRow};
use secrecy::{ExposeSecret as _, SecretString};
use sqlx::PgPool;
use time::Duration as TimeDuration;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

use crate::support::{self, Started, start_oidc};

/// An audit row's actor, subject user, subject team and subject id.
type AuditRow = (Uuid, Option<Uuid>, Option<Uuid>, Option<Uuid>);

async fn make(pool: &PgPool, name: &str, status: UserStatus) -> (UserRow, Principal) {
    let row = support::user(pool, name, UserRole::Member, status).await;
    let principal = Principal::from(&row);
    (row, principal)
}

/// An active member of the deployment.
async fn member(pool: &PgPool, name: &str) -> (UserRow, Principal) {
    make(pool, name, UserStatus::Active).await
}

/// `principal`, with the email it has verified, in its stored row as in the copy.
async fn verified(pool: &PgPool, mut principal: Principal) -> Principal {
    principal.email_verified = true;
    store_email(pool, &principal, principal.email.as_deref(), true).await;
    principal
}

/// Sets the stored email of the user of `principal`, leaving the principal as it was.
async fn store_email(pool: &PgPool, principal: &Principal, email: Option<&str>, verified: bool) {
    sqlx::query("UPDATE users SET email = $2, email_verified = $3 WHERE id = $1")
        .bind(principal.user_id.as_uuid())
        .bind(email)
        .bind(verified)
        .execute(pool)
        .await
        .unwrap();
}

async fn service(pool: &PgPool) -> (Started, Teams) {
    let started = start_oidc(pool).await;
    let teams = Teams::new(started.ctx.clone());
    (started, teams)
}

/// Makes `user` a member of `team` without an invite.
async fn join(pool: &PgPool, team: TeamId, user: UserId, role: TeamRole) {
    let mut conn = pool.acquire().await.unwrap();
    assert!(
        teams::add_member(&mut conn, team, user, role)
            .await
            .unwrap()
    );
}

async fn fetch_user(pool: &PgPool, id: UserId) -> UserRow {
    let mut conn = pool.acquire().await.unwrap();
    users::get(&mut conn, id).await.unwrap().unwrap()
}

async fn role_of(pool: &PgPool, team: TeamId, user: UserId) -> Option<TeamRole> {
    let mut conn = pool.acquire().await.unwrap();
    teams::member_role(&mut conn, team, user).await.unwrap()
}

async fn owner_count(pool: &PgPool, team: TeamId) -> i64 {
    sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM team_members WHERE team_id = $1 AND role = 'owner'",
    )
    .bind(team.as_uuid())
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn disable(pool: &PgPool, id: UserId) {
    let mut tx = pool.begin().await.unwrap();
    users::set_status(&mut tx, id, UserStatus::Disabled)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
}

/// What the team service made of a team named `name`, owned by `owner`.
async fn new_team(teams: &Teams, owner: &Principal, name: &str) -> TeamId {
    teams.create(owner, name).await.unwrap().id
}

/// A code and its invite.
async fn invite(teams: &Teams, owner: &Principal, team: TeamId) -> (SecretString, InviteRow) {
    let created = teams.create_invite(owner, team, None).await.unwrap();
    (created.code, created.invite)
}

/// The kind of every audit event, sorted.
async fn kinds(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar("SELECT kind FROM audit_log ORDER BY kind")
        .fetch_all(pool)
        .await
        .unwrap()
}

async fn audit_rows(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM audit_log")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// How many events of `kind` are about `team`.
async fn events_on(pool: &PgPool, team: TeamId, kind: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE kind = $1 AND subject_team_id = $2")
        .bind(kind)
        .bind(team.as_uuid())
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn open_invites(teams: &Teams, owner: &Principal, team: TeamId) -> Vec<TeamInviteId> {
    let mut ids: Vec<_> = teams
        .list_invites(owner, team)
        .await
        .unwrap()
        .into_iter()
        .map(|invite| invite.id)
        .collect();
    ids.sort();
    ids
}

fn is_validation<T: std::fmt::Debug>(result: &Result<T, ServiceError>) -> bool {
    matches!(result, Err(ServiceError::Validation(_)))
}

/// Makes `user` a member of `team` again, without an invite.
async fn readd(pool: &PgPool, team: TeamId, user: UserId) {
    let mut tx = pool.begin().await.unwrap();
    axon_data::teams::add_member(&mut tx, team, user, TeamRole::Member)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn create_list_get_rename_delete(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (alice, p) = member(&pool, "alice").await;

    let created = teams.create(&p, "  Crew  ").await.unwrap();
    assert_eq!(created.name, "Crew");
    let team = created.id;

    let listed = teams.list(&p).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].team, created);
    assert_eq!(listed[0].role, TeamRole::Owner);
    let detail = teams.get(&p, team).await.unwrap();
    assert_eq!(detail.team, created);
    assert_eq!(detail.role, TeamRole::Owner);
    assert_eq!(detail.members.len(), 1);
    assert_eq!(detail.members[0].user_id, alice.id);
    assert_eq!(detail.members[0].role, TeamRole::Owner);

    let renamed = teams.rename(&p, team, " Crew 2 ").await.unwrap();
    assert_eq!(renamed.id, team);
    assert_eq!(renamed.name, "Crew 2");
    assert_eq!(teams.get(&p, team).await.unwrap().team.name, "Crew 2");

    // The confirmation is the stored name, exactly: the old name, another case and padding are not.
    for wrong in ["Crew", "crew 2", " Crew 2", "Crew 2 ", ""] {
        let result = teams.delete(&p, team, wrong).await;
        assert!(is_validation(&result), "{wrong:?}: {result:?}");
    }
    assert!(teams.get(&p, team).await.is_ok());
    teams.delete(&p, team, "Crew 2").await.unwrap();

    assert!(matches!(
        teams.get(&p, team).await,
        Err(ServiceError::NotFound)
    ));
    assert_eq!(teams.list(&p).await.unwrap().len(), 0);
    assert_eq!(
        kinds(&pool).await,
        ["team_created", "team_deleted", "team_renamed"]
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn names_are_validated(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (_, p) = member(&pool, "alice").await;
    let team = new_team(&teams, &p, "Crew").await;
    let before = audit_rows(&pool).await;

    for bad in ["", "   ", "a\nb", &"x".repeat(101)] {
        assert!(is_validation(&teams.create(&p, bad).await), "{bad:?}");
        assert!(is_validation(&teams.rename(&p, team, bad).await), "{bad:?}");
    }

    assert_eq!(teams.get(&p, team).await.unwrap().team.name, "Crew");
    assert_eq!(audit_rows(&pool).await, before);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn owner_guards(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (alice, owner) = member(&pool, "alice").await;
    let (bob, bob_p) = member(&pool, "bob").await;
    let (_, carol_p) = member(&pool, "carol").await;
    let team = new_team(&teams, &owner, "Crew").await;
    join(&pool, team, bob.id, TeamRole::Member).await;
    let (_, open) = invite(&teams, &owner, team).await;
    let other = new_team(&teams, &owner, "Other").await;
    let missing = TeamId::generate(&SystemIdGenerator);
    let before = audit_rows(&pool).await;

    // A member: allowed to look, not to change.
    assert!(teams.get(&bob_p, team).await.is_ok());
    assert!(matches!(
        teams.rename(&bob_p, team, "Mine").await,
        Err(ServiceError::Forbidden)
    ));
    assert!(matches!(
        teams.delete(&bob_p, team, "Crew").await,
        Err(ServiceError::Forbidden)
    ));
    assert!(matches!(
        teams.list_invites(&bob_p, team).await,
        Err(ServiceError::Forbidden)
    ));
    assert!(matches!(
        teams.create_invite(&bob_p, team, None).await,
        Err(ServiceError::Forbidden)
    ));
    assert!(matches!(
        teams.revoke_invite(&bob_p, team, open.id).await,
        Err(ServiceError::Forbidden)
    ));
    assert!(matches!(
        teams
            .set_member_role(&bob_p, team, bob.id, TeamRole::Owner)
            .await,
        Err(ServiceError::Forbidden)
    ));
    assert!(matches!(
        teams
            .set_member_role(&bob_p, team, alice.id, TeamRole::Member)
            .await,
        Err(ServiceError::Forbidden)
    ));
    assert!(matches!(
        teams.remove_member(&bob_p, team, alice.id).await,
        Err(ServiceError::Forbidden)
    ));

    // Someone outside the team, and a team that is not there, look alike.
    for team in [team, missing] {
        assert!(matches!(
            teams.get(&carol_p, team).await,
            Err(ServiceError::NotFound)
        ));
        assert!(matches!(
            teams.rename(&carol_p, team, "Mine").await,
            Err(ServiceError::NotFound)
        ));
        assert!(matches!(
            teams.delete(&carol_p, team, "Crew").await,
            Err(ServiceError::NotFound)
        ));
        assert!(matches!(
            teams.list_invites(&carol_p, team).await,
            Err(ServiceError::NotFound)
        ));
        assert!(matches!(
            teams.create_invite(&carol_p, team, None).await,
            Err(ServiceError::NotFound)
        ));
        assert!(matches!(
            teams.revoke_invite(&carol_p, team, open.id).await,
            Err(ServiceError::NotFound)
        ));
        assert!(matches!(
            teams
                .set_member_role(&carol_p, team, bob.id, TeamRole::Owner)
                .await,
            Err(ServiceError::NotFound)
        ));
        assert!(matches!(
            teams.remove_member(&carol_p, team, bob.id).await,
            Err(ServiceError::NotFound)
        ));
        assert!(matches!(
            teams.remove_member(&carol_p, team, carol_p.user_id).await,
            Err(ServiceError::NotFound)
        ));
    }
    // An owner of another team has no more right here, and an owner of both cannot reach a member
    // of one through the other team's id.
    assert!(matches!(
        teams.revoke_invite(&owner, other, open.id).await,
        Err(ServiceError::NotFound)
    ));
    assert!(matches!(
        teams
            .set_member_role(&owner, other, bob.id, TeamRole::Owner)
            .await,
        Err(ServiceError::NotFound)
    ));
    assert!(matches!(
        teams.remove_member(&owner, other, bob.id).await,
        Err(ServiceError::NotFound)
    ));

    assert_eq!(audit_rows(&pool).await, before);
    let detail = teams.get(&owner, team).await.unwrap();
    assert_eq!(detail.team.name, "Crew");
    assert_eq!(detail.members.len(), 2);
    assert_eq!(open_invites(&teams, &owner, team).await, [open.id]);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_demoted_owner_is_refused_after_the_lock(pool: PgPool) {
    let started = start_oidc(&pool).await;
    // The service gets a pool of its own, wide enough for every call to hold a connection while it
    // waits; the test's pool serves the lock holder and the questions.
    let teams = wide_teams(&pool, &started).await;
    let (a, a_p) = member(&pool, "a").await;
    let (b, b_p) = member(&pool, "b").await;
    let (m, _) = member(&pool, "m").await;
    let team = new_team(&teams, &a_p, "Crew").await;
    join(&pool, team, b.id, TeamRole::Owner).await;
    join(&pool, team, m.id, TeamRole::Member).await;
    let (_, open) = invite(&teams, &b_p, team).await;
    let audit_before = audit_rows(&pool).await;

    // A transaction takes the team lock and demotes A, and stays open.
    let mut holder = pool.begin().await.unwrap();
    assert!(teams::lock(&mut holder, team).await.unwrap());
    assert!(
        teams::set_member_role(&mut holder, team, a.id, TeamRole::Member)
            .await
            .unwrap()
    );

    // Meanwhile A, who is still an owner as far as any committed row says, tries every change.
    let mut calls = Vec::new();
    {
        let (teams, p) = (teams.clone(), a_p.clone());
        calls.push(tokio::spawn(
            async move { teams.delete(&p, team, "Crew").await },
        ));
    }
    {
        let (teams, p) = (teams.clone(), a_p.clone());
        calls.push(tokio::spawn(async move {
            teams.rename(&p, team, "Hijacked").await.map(|_| ())
        }));
    }
    {
        let (teams, p, invite) = (teams.clone(), a_p.clone(), open.id);
        calls.push(tokio::spawn(async move {
            teams.revoke_invite(&p, team, invite).await
        }));
    }
    {
        let (teams, p, user) = (teams.clone(), a_p.clone(), m.id);
        calls.push(tokio::spawn(async move {
            teams.set_member_role(&p, team, user, TeamRole::Owner).await
        }));
    }
    {
        let (teams, p, user) = (teams.clone(), a_p.clone(), m.id);
        calls.push(tokio::spawn(async move {
            teams.remove_member(&p, team, user).await
        }));
    }

    // Every call is waiting for the lock: the database says so, and none has answered.
    let waiting = timeout(Duration::from_secs(20), async {
        loop {
            if support::lock_waiters(&pool).await == 5 {
                return;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(waiting.is_ok(), "the calls do not wait for the lock");
    assert!(calls.iter().all(|call| !call.is_finished()));

    holder.commit().await.unwrap();

    for call in calls {
        let result = timeout(Duration::from_secs(20), call)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(result, Err(ServiceError::Forbidden)), "{result:?}");
    }
    // Nothing they asked for happened.
    let detail = teams.get(&b_p, team).await.unwrap();
    assert_eq!(detail.team.name, "Crew");
    let roles: Vec<_> = detail
        .members
        .iter()
        .map(|member| (member.user_id, member.role))
        .collect();
    assert_eq!(roles.len(), 3);
    assert!(roles.contains(&(a.id, TeamRole::Member)));
    assert!(roles.contains(&(b.id, TeamRole::Owner)));
    assert!(roles.contains(&(m.id, TeamRole::Member)));
    assert_eq!(open_invites(&teams, &b_p, team).await, [open.id]);
    assert_eq!(audit_rows(&pool).await, audit_before);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_disabled_user_is_refused_after_the_lock(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let teams = wide_teams(&pool, &started).await;
    let (a, a_p) = member(&pool, "a").await;
    let team = new_team(&teams, &a_p, "Crew").await;
    let audit_before = audit_rows(&pool).await;

    // A transaction takes the team lock and disables A, and stays open.
    let mut holder = pool.begin().await.unwrap();
    assert!(teams::lock(&mut holder, team).await.unwrap());
    users::set_status(&mut holder, a.id, UserStatus::Disabled)
        .await
        .unwrap()
        .unwrap();
    // A is the sole owner of the team, and still an active user as far as the cached principal
    // says.
    let call = {
        let (teams, p) = (teams.clone(), a_p.clone());
        tokio::spawn(async move { teams.rename(&p, team, "Hijacked").await.map(|_| ()) })
    };
    let waiting = timeout(Duration::from_secs(20), async {
        loop {
            if support::lock_waiters(&pool).await == 1 {
                return;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(waiting.is_ok(), "the call does not wait for the lock");
    assert!(!call.is_finished());

    holder.commit().await.unwrap();

    let result = timeout(Duration::from_secs(20), call)
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(result, Err(ServiceError::AccountDisabled)),
        "{result:?}"
    );
    let mut conn = pool.acquire().await.unwrap();
    let row = teams::get(&mut conn, team).await.unwrap().unwrap();
    assert_eq!(row.name, "Crew");
    assert_eq!(audit_rows(&pool).await, audit_before);
}

/// A team service on a pool of its own, wide enough for every call to hold a connection while it
/// waits; the test's pool serves the lock holder and the questions.
async fn wide_teams(pool: &PgPool, started: &Started) -> std::sync::Arc<Teams> {
    std::sync::Arc::new(Teams::new(support::wide_context(pool, started).await))
}

async fn invite_rows(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM team_invites")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_disabled_owner_makes_no_invite(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let teams = wide_teams(&pool, &started).await;
    let (a, a_p) = member(&pool, "a").await;
    let team = new_team(&teams, &a_p, "Crew").await;
    let audit_before = audit_rows(&pool).await;

    // A transaction takes the team lock and disables A, and stays open: the invite insert waits
    // for the team.
    let mut holder = pool.begin().await.unwrap();
    assert!(teams::lock(&mut holder, team).await.unwrap());
    users::set_status(&mut holder, a.id, UserStatus::Disabled)
        .await
        .unwrap()
        .unwrap();
    let call = {
        let (teams, p) = (teams.clone(), a_p.clone());
        tokio::spawn(async move { teams.create_invite(&p, team, None).await.map(|_| ()) })
    };
    support::wait_for_lock_waiters(&pool, 1).await;
    assert!(!call.is_finished());

    holder.commit().await.unwrap();

    let result = timeout(Duration::from_secs(20), call)
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(result, Err(ServiceError::AccountDisabled)),
        "{result:?}"
    );
    assert_eq!(invite_rows(&pool).await, 0);
    assert_eq!(audit_rows(&pool).await, audit_before);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_disabled_user_does_not_join_by_invite(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let teams = wide_teams(&pool, &started).await;
    let (_, owner_p) = member(&pool, "owner").await;
    let (joiner, joiner_p) = member(&pool, "joiner").await;
    let team = new_team(&teams, &owner_p, "Crew").await;
    let (code, row) = invite(&teams, &owner_p, team).await;
    let audit_before = audit_rows(&pool).await;

    let mut holder = pool.begin().await.unwrap();
    assert!(teams::lock(&mut holder, team).await.unwrap());
    users::set_status(&mut holder, joiner.id, UserStatus::Disabled)
        .await
        .unwrap()
        .unwrap();
    let call = {
        let code = SecretString::from(code.expose_secret());
        let (teams, p) = (teams.clone(), joiner_p.clone());
        tokio::spawn(async move { teams.redeem_invite(&p, &code).await.map(|_| ()) })
    };
    support::wait_for_lock_waiters(&pool, 1).await;
    assert!(!call.is_finished());

    holder.commit().await.unwrap();

    let result = timeout(Duration::from_secs(20), call)
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(result, Err(ServiceError::AccountDisabled)),
        "{result:?}"
    );
    let mut conn = pool.acquire().await.unwrap();
    assert_eq!(
        teams::member_role(&mut conn, team, joiner.id)
            .await
            .unwrap(),
        None
    );
    assert_eq!(open_invites(&teams, &owner_p, team).await, [row.id]);
    assert_eq!(audit_rows(&pool).await, audit_before);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_stale_principal_creates_no_team(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (user, p) = member(&pool, "stale").await;
    let mut tx = pool.begin().await.unwrap();
    users::set_status(&mut tx, user.id, UserStatus::Disabled)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();

    // The principal still says active; the row, read inside the transaction, does not.
    let result = teams.create(&p, "Crew").await;

    assert!(
        matches!(result, Err(ServiceError::AccountDisabled)),
        "{result:?}"
    );
    let teams_made: i64 = sqlx::query_scalar("SELECT count(*) FROM teams")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(teams_made, 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn invites_expire_and_are_single_use(pool: PgPool) {
    let (started, teams) = service(&pool).await;
    let (_, owner) = member(&pool, "alice").await;
    let (_, bob) = member(&pool, "bob").await;
    let (_, carol) = member(&pool, "carol").await;
    let (_, dave) = member(&pool, "dave").await;
    let (_, erin) = member(&pool, "erin").await;
    let team = new_team(&teams, &owner, "Crew").await;
    let (first, first_row) = invite(&teams, &owner, team).await;
    let (second, _) = invite(&teams, &owner, team).await;
    let (revoked, revoked_row) = invite(&teams, &owner, team).await;
    assert_eq!(first_row.expires_at, t0() + INVITE_LIFETIME);
    teams
        .revoke_invite(&owner, team, revoked_row.id)
        .await
        .unwrap();

    started
        .clock
        .set(first_row.expires_at - TimeDuration::seconds(1));
    let joined = teams.redeem_invite(&bob, &first).await.unwrap();
    assert_eq!(joined.team.id, team);
    assert_eq!(joined.team.name, "Crew");
    assert_eq!(joined.role, TeamRole::Member);
    assert_eq!(joined.invited_by, Some(owner.user_id));
    assert_eq!(
        role_of(&pool, team, bob.user_id).await,
        Some(TeamRole::Member)
    );

    // The same code again, whoever asks.
    assert!(matches!(
        teams.redeem_invite(&carol, &first).await,
        Err(ServiceError::InviteInvalid)
    ));
    assert!(matches!(
        teams.inspect_invite(&carol, &first).await,
        Err(ServiceError::InviteInvalid)
    ));
    // A revoked code.
    assert!(matches!(
        teams.redeem_invite(&dave, &revoked).await,
        Err(ServiceError::InviteInvalid)
    ));
    // An invite is open until `expires_at`, and not at it.
    started.clock.set(first_row.expires_at);
    assert!(matches!(
        teams.inspect_invite(&erin, &second).await,
        Err(ServiceError::InviteInvalid)
    ));
    assert!(matches!(
        teams.redeem_invite(&erin, &second).await,
        Err(ServiceError::InviteInvalid)
    ));

    for user in [&carol, &dave, &erin] {
        assert_eq!(role_of(&pool, team, user.user_id).await, None);
    }
    assert_eq!(
        kinds(&pool).await,
        [
            "team_created",
            "team_invite_created",
            "team_invite_created",
            "team_invite_created",
            "team_invite_revoked",
            "team_member_joined",
        ]
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn concurrent_redeems_have_one_winner(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (_, owner) = member(&pool, "alice").await;
    let (bob, bob_p) = member(&pool, "bob").await;
    let (carol, carol_p) = member(&pool, "carol").await;
    let team = new_team(&teams, &owner, "Crew").await;
    let (code, _) = invite(&teams, &owner, team).await;

    let (first, second) = tokio::join!(
        teams.redeem_invite(&bob_p, &code),
        teams.redeem_invite(&carol_p, &code),
    );

    let results = [first, second];
    let joined = results.iter().filter(|result| result.is_ok()).count();
    let invalid = results
        .iter()
        .filter(|result| matches!(result, Err(ServiceError::InviteInvalid)))
        .count();
    assert_eq!((joined, invalid), (1, 1), "{results:?}");
    assert_eq!(open_invites(&teams, &owner, team).await, []);
    let roles = [
        role_of(&pool, team, bob.id).await,
        role_of(&pool, team, carol.id).await,
    ];
    assert_eq!(
        roles
            .iter()
            .filter(|role| **role == Some(TeamRole::Member))
            .count(),
        1
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn two_owners_demoting_or_leaving_leave_one_owner(pool: PgPool) {
    let (_, teams) = service(&pool).await;

    for round in 0..4 {
        let (a, a_p) = member(&pool, &format!("da{round}")).await;
        let (b, b_p) = member(&pool, &format!("db{round}")).await;
        let team = new_team(&teams, &a_p, "Demote").await;
        join(&pool, team, b.id, TeamRole::Owner).await;
        let (first, second) = tokio::join!(
            teams.set_member_role(&a_p, team, a.id, TeamRole::Member),
            teams.set_member_role(&b_p, team, b.id, TeamRole::Member),
        );
        let ok = u8::from(first.is_ok()) + u8::from(second.is_ok());
        let last = u8::from(matches!(first, Err(ServiceError::LastTeamOwner)))
            + u8::from(matches!(second, Err(ServiceError::LastTeamOwner)));
        assert_eq!(
            (ok, last),
            (1, 1),
            "demote round {round}: {first:?} {second:?}"
        );
        assert_eq!(owner_count(&pool, team).await, 1);
    }

    for round in 0..4 {
        let (a, a_p) = member(&pool, &format!("la{round}")).await;
        let (b, b_p) = member(&pool, &format!("lb{round}")).await;
        let team = new_team(&teams, &a_p, "Leave").await;
        join(&pool, team, b.id, TeamRole::Owner).await;
        let (first, second) = tokio::join!(
            teams.remove_member(&a_p, team, a.id),
            teams.remove_member(&b_p, team, b.id),
        );
        let ok = u8::from(first.is_ok()) + u8::from(second.is_ok());
        let last = u8::from(matches!(first, Err(ServiceError::LastTeamOwner)))
            + u8::from(matches!(second, Err(ServiceError::LastTeamOwner)));
        assert_eq!(
            (ok, last),
            (1, 1),
            "leave round {round}: {first:?} {second:?}"
        );
        assert_eq!(owner_count(&pool, team).await, 1);
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn email_restriction(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (_, owner) = member(&pool, "alice").await;
    let (_, bob) = member(&pool, "bob").await;
    let (_, carol) = member(&pool, "carol").await;
    let team = new_team(&teams, &owner, "Crew").await;

    for bad in ["", "bob", "@example.test", "bob@", "a@b@c"] {
        let result = teams.create_invite(&owner, team, Some(bad)).await;
        assert!(is_validation(&result), "{bad:?}: {result:?}");
    }
    // Someone who is no member learns nothing from the shape of the request: not found, whatever
    // the email.
    for email in [None, Some(""), Some("bob"), Some("bob@example.test")] {
        let result = teams.create_invite(&carol, team, email).await;
        assert!(
            matches!(result, Err(ServiceError::NotFound)),
            "{email:?}: {result:?}"
        );
    }
    let created = teams
        .create_invite(&owner, team, Some("  Bob@Example.TEST "))
        .await
        .unwrap();
    assert_eq!(created.invite.email.as_deref(), Some("Bob@Example.TEST"));
    let code = created.code;

    // Not verified: refused, by inspection and redemption alike, and the code stays open.
    assert!(!bob.email_verified);
    assert!(matches!(
        teams.inspect_invite(&bob, &code).await,
        Err(ServiceError::InviteInvalid)
    ));
    assert!(matches!(
        teams.redeem_invite(&bob, &code).await,
        Err(ServiceError::InviteInvalid)
    ));
    // Verified, but another address, or none.
    let other = verified(&pool, carol.clone()).await;
    let mut nameless = verified(&pool, carol).await;
    nameless.email = None;
    for refused in [&other, &nameless] {
        assert!(matches!(
            teams.inspect_invite(refused, &code).await,
            Err(ServiceError::InviteInvalid)
        ));
        assert!(matches!(
            teams.redeem_invite(refused, &code).await,
            Err(ServiceError::InviteInvalid)
        ));
    }
    assert_eq!(open_invites(&teams, &owner, team).await.len(), 1);
    assert_eq!(kinds(&pool).await.len(), 2);

    // Verified, whatever the case of the address.
    let bob = verified(&pool, bob).await;
    let preview = teams.inspect_invite(&bob, &code).await.unwrap();
    assert_eq!(preview.team_id, team);
    let joined = teams.redeem_invite(&bob, &code).await.unwrap();
    assert_eq!(joined.team.id, team);
    assert_eq!(open_invites(&teams, &owner, team).await.len(), 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn redemption_checks_the_stored_email(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (_, owner) = member(&pool, "alice").await;
    let (_, bob) = member(&pool, "bob").await;
    let team = new_team(&teams, &owner, "Crew").await;
    let code = teams
        .create_invite(&owner, team, Some("bob@example.test"))
        .await
        .unwrap()
        .code;
    // A cached copy that still has the address verified, while the stored row has lost it: first
    // another address, then the same one unverified.
    let bob = verified(&pool, bob).await;
    for (email, verified) in [
        (Some("bob@elsewhere.test"), true),
        (Some("bob@example.test"), false),
    ] {
        store_email(&pool, &bob, email, verified).await;

        // The preview reads the copy alone; joining reads the row.
        teams.inspect_invite(&bob, &code).await.unwrap();
        assert!(
            matches!(
                teams.redeem_invite(&bob, &code).await,
                Err(ServiceError::InviteInvalid)
            ),
            "{email:?} {verified}"
        );
        assert_eq!(role_of(&pool, team, bob.user_id).await, None);
        assert_eq!(open_invites(&teams, &owner, team).await.len(), 1);
        assert_eq!(events_on(&pool, team, "team_member_joined").await, 0);
    }

    store_email(&pool, &bob, Some("Bob@Example.TEST"), true).await;
    teams.redeem_invite(&bob, &code).await.unwrap();
    assert_eq!(
        role_of(&pool, team, bob.user_id).await,
        Some(TeamRole::Member)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn redeeming_as_a_member_is_a_conflict_and_keeps_the_code(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (_, owner) = member(&pool, "alice").await;
    let (bob, bob_p) = member(&pool, "bob").await;
    let (_, carol) = member(&pool, "carol").await;
    let team = new_team(&teams, &owner, "Crew").await;
    join(&pool, team, bob.id, TeamRole::Member).await;
    let (code, row) = invite(&teams, &owner, team).await;
    let before = kinds(&pool).await;

    // An owner and a member both.
    for member in [&owner, &bob_p] {
        let result = teams.redeem_invite(member, &code).await;
        assert!(matches!(result, Err(ServiceError::Conflict)), "{result:?}");
    }

    assert_eq!(open_invites(&teams, &owner, team).await, [row.id]);
    assert_eq!(kinds(&pool).await, before);
    assert_eq!(role_of(&pool, team, bob.id).await, Some(TeamRole::Member));
    // And the code still works for someone else.
    teams.redeem_invite(&carol, &code).await.unwrap();
    assert_eq!(open_invites(&teams, &owner, team).await.len(), 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_pending_redeemer_joins_but_stays_pending(pool: PgPool) {
    let (started, teams) = service(&pool).await;
    let (_, owner) = member(&pool, "alice").await;
    let (_, admin) = {
        let row = support::user(&pool, "root", UserRole::Admin, UserStatus::Active).await;
        let principal = Principal::from(&row);
        (row, principal)
    };
    let (pat, pending) = make(&pool, "pat", UserStatus::Pending).await;
    let team = new_team(&teams, &owner, "Crew").await;
    let (code, row) = invite(&teams, &owner, team).await;

    // A pending user may look at the invite, and join.
    assert_eq!(
        teams.inspect_invite(&pending, &code).await.unwrap().team_id,
        team
    );
    let joined = teams.redeem_invite(&pending, &code).await.unwrap();
    assert_eq!(joined.team.id, team);
    assert_eq!(joined.role, TeamRole::Member);
    assert_eq!(role_of(&pool, team, pat.id).await, Some(TeamRole::Member));
    assert_eq!(fetch_user(&pool, pat.id).await.status, UserStatus::Pending);
    assert_eq!(row.team_id, team);

    // Every other method refuses a pending account, joined or not.
    let other = TeamId::generate(&SystemIdGenerator);
    for team in [team, other] {
        assert!(matches!(
            teams.list(&pending).await,
            Err(ServiceError::AccountPending)
        ));
        assert!(matches!(
            teams.create(&pending, "Mine").await,
            Err(ServiceError::AccountPending)
        ));
        assert!(matches!(
            teams.get(&pending, team).await,
            Err(ServiceError::AccountPending)
        ));
        assert!(matches!(
            teams.rename(&pending, team, "Mine").await,
            Err(ServiceError::AccountPending)
        ));
        assert!(matches!(
            teams.delete(&pending, team, "Crew").await,
            Err(ServiceError::AccountPending)
        ));
        assert!(matches!(
            teams.list_invites(&pending, team).await,
            Err(ServiceError::AccountPending)
        ));
        assert!(matches!(
            teams.create_invite(&pending, team, None).await,
            Err(ServiceError::AccountPending)
        ));
        assert!(matches!(
            teams.revoke_invite(&pending, team, row.id).await,
            Err(ServiceError::AccountPending)
        ));
        assert!(matches!(
            teams
                .set_member_role(&pending, team, pat.id, TeamRole::Member)
                .await,
            Err(ServiceError::AccountPending)
        ));
        assert!(matches!(
            teams.remove_member(&pending, team, pat.id).await,
            Err(ServiceError::AccountPending)
        ));
    }

    // Not an owner while pending.
    let result = teams
        .set_member_role(&owner, team, pat.id, TeamRole::Owner)
        .await;
    assert!(is_validation(&result), "{result:?}");
    assert_eq!(role_of(&pool, team, pat.id).await, Some(TeamRole::Member));

    // Once an admin approves them, the team is there already.
    let users = Users::new(started.ctx.clone());
    users
        .update(
            &admin,
            pat.id,
            &UserPatch {
                role: None,
                status: Some(UserStatus::Active),
            },
        )
        .await
        .unwrap();
    let approved = Principal::from(&fetch_user(&pool, pat.id).await);
    let detail = teams.get(&approved, team).await.unwrap();
    assert_eq!(detail.role, TeamRole::Member);
    teams
        .set_member_role(&owner, team, pat.id, TeamRole::Owner)
        .await
        .unwrap();
    assert_eq!(role_of(&pool, team, pat.id).await, Some(TeamRole::Owner));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_disabled_redeemer_is_refused(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (_, owner) = member(&pool, "alice").await;
    let (dis, disabled) = make(&pool, "dina", UserStatus::Disabled).await;
    let team = new_team(&teams, &owner, "Crew").await;
    let (code, row) = invite(&teams, &owner, team).await;
    let malformed = SecretString::from("nonsense");

    for code in [&code, &malformed] {
        assert!(matches!(
            teams.redeem_invite(&disabled, code).await,
            Err(ServiceError::AccountDisabled)
        ));
        assert!(matches!(
            teams.inspect_invite(&disabled, code).await,
            Err(ServiceError::AccountDisabled)
        ));
    }
    assert!(matches!(
        teams.list(&disabled).await,
        Err(ServiceError::AccountDisabled)
    ));

    assert_eq!(role_of(&pool, team, dis.id).await, None);
    assert_eq!(open_invites(&teams, &owner, team).await, [row.id]);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_last_owner_stays(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (alice, a_p) = member(&pool, "alice").await;
    let (bob, b_p) = member(&pool, "bob").await;
    let team = new_team(&teams, &a_p, "Crew").await;
    join(&pool, team, bob.id, TeamRole::Member).await;
    let before = audit_rows(&pool).await;

    let demote = teams
        .set_member_role(&a_p, team, alice.id, TeamRole::Member)
        .await;
    assert!(
        matches!(demote, Err(ServiceError::LastTeamOwner)),
        "{demote:?}"
    );
    let leave = teams.remove_member(&a_p, team, alice.id).await;
    assert!(
        matches!(leave, Err(ServiceError::LastTeamOwner)),
        "{leave:?}"
    );
    assert_eq!(role_of(&pool, team, alice.id).await, Some(TeamRole::Owner));
    assert_eq!(audit_rows(&pool).await, before);

    // With two owners either may go, and the one left stays.
    teams
        .set_member_role(&a_p, team, bob.id, TeamRole::Owner)
        .await
        .unwrap();
    teams
        .set_member_role(&b_p, team, alice.id, TeamRole::Member)
        .await
        .unwrap();
    let removed = teams.remove_member(&b_p, team, bob.id).await;
    assert!(
        matches!(removed, Err(ServiceError::LastTeamOwner)),
        "{removed:?}"
    );
    let demoted = teams
        .set_member_role(&b_p, team, bob.id, TeamRole::Member)
        .await;
    assert!(
        matches!(demoted, Err(ServiceError::LastTeamOwner)),
        "{demoted:?}"
    );
    assert_eq!(role_of(&pool, team, bob.id).await, Some(TeamRole::Owner));
    // Alice is only a member now, and may leave.
    teams.remove_member(&a_p, team, alice.id).await.unwrap();
    assert_eq!(role_of(&pool, team, alice.id).await, None);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn roles_and_removals_are_recorded(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (_, a_p) = member(&pool, "alice").await;
    let (bob, _) = member(&pool, "bob").await;
    let (carol, c_p) = member(&pool, "carol").await;
    let (dave, _) = member(&pool, "dave").await;
    let team = new_team(&teams, &a_p, "Crew").await;
    for user in [&bob, &carol, &dave] {
        join(&pool, team, user.id, TeamRole::Member).await;
    }

    teams
        .set_member_role(&a_p, team, bob.id, TeamRole::Owner)
        .await
        .unwrap();
    assert_eq!(events_on(&pool, team, "team_role_changed").await, 1);
    // The role they have already: no change, no event.
    teams
        .set_member_role(&a_p, team, bob.id, TeamRole::Owner)
        .await
        .unwrap();
    teams
        .set_member_role(&a_p, team, carol.id, TeamRole::Member)
        .await
        .unwrap();
    assert_eq!(events_on(&pool, team, "team_role_changed").await, 1);
    let details: (String, Uuid) = sqlx::query_as(
        "SELECT details::text, subject_user_id FROM audit_log WHERE kind = 'team_role_changed'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(details.1, bob.id.as_uuid());
    assert!(
        details.0.contains("member") && details.0.contains("owner"),
        "{}",
        details.0
    );
    // Not a member.
    let stranger = UserId::generate(&SystemIdGenerator);
    assert!(matches!(
        teams
            .set_member_role(&a_p, team, stranger, TeamRole::Owner)
            .await,
        Err(ServiceError::NotFound)
    ));
    assert!(matches!(
        teams.remove_member(&a_p, team, stranger).await,
        Err(ServiceError::NotFound)
    ));

    teams.remove_member(&a_p, team, dave.id).await.unwrap();
    teams.remove_member(&c_p, team, carol.id).await.unwrap();
    assert_eq!(events_on(&pool, team, "team_member_removed").await, 1);
    assert_eq!(events_on(&pool, team, "team_member_left").await, 1);
    let removed: (Uuid, Uuid) = sqlx::query_as(
        "SELECT actor_id, subject_user_id FROM audit_log WHERE kind = 'team_member_removed'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(removed, (a_p.user_id.as_uuid(), dave.id.as_uuid()));
    let left: (Uuid, Uuid) = sqlx::query_as(
        "SELECT actor_id, subject_user_id FROM audit_log WHERE kind = 'team_member_left'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, (carol.id.as_uuid(), carol.id.as_uuid()));
    assert_eq!(role_of(&pool, team, dave.id).await, None);
    assert_eq!(role_of(&pool, team, carol.id).await, None);
}

#[derive(Clone, Copy, Debug)]
enum Departure {
    Leaves,
    Removed,
    Demoted,
    Deleted,
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn invites_of_a_departing_owner_are_revoked(pool: PgPool) {
    let (started, teams) = service(&pool).await;
    let (_, admin) = {
        let row = support::user(&pool, "root", UserRole::Admin, UserStatus::Active).await;
        let principal = Principal::from(&row);
        (row, principal)
    };
    let users = Users::new(started.ctx.clone());

    for (n, how) in [
        Departure::Leaves,
        Departure::Removed,
        Departure::Demoted,
        Departure::Deleted,
    ]
    .into_iter()
    .enumerate()
    {
        let (a, a_p) = member(&pool, &format!("a{n}")).await;
        let (b, b_p) = member(&pool, &format!("b{n}")).await;
        let team = new_team(&teams, &a_p, "Crew").await;
        join(&pool, team, b.id, TeamRole::Owner).await;
        // Another team of the same two owners.
        let elsewhere = new_team(&teams, &a_p, "Elsewhere").await;
        join(&pool, elsewhere, b.id, TeamRole::Owner).await;
        let mine = [
            invite(&teams, &a_p, team).await.1.id,
            invite(&teams, &a_p, team).await.1.id,
        ];
        let theirs = invite(&teams, &b_p, team).await.1.id;
        let other = invite(&teams, &a_p, elsewhere).await.1.id;
        assert_eq!(open_invites(&teams, &b_p, team).await.len(), 3);

        match how {
            Departure::Leaves => teams.remove_member(&a_p, team, a.id).await.unwrap(),
            Departure::Removed => teams.remove_member(&b_p, team, a.id).await.unwrap(),
            Departure::Demoted => teams
                .set_member_role(&b_p, team, a.id, TeamRole::Member)
                .await
                .unwrap(),
            Departure::Deleted => users.delete(&admin, a.id).await.unwrap(),
        }

        assert_eq!(
            open_invites(&teams, &b_p, team).await,
            [theirs],
            "{how:?}: only the other owner's invite stays open"
        );
        assert_eq!(
            events_on(&pool, team, "team_invite_revoked").await,
            2,
            "{how:?}"
        );
        let revoked: Vec<Uuid> = sqlx::query_scalar(
            "SELECT subject_id FROM audit_log
             WHERE kind = 'team_invite_revoked' AND subject_team_id = $1 ORDER BY subject_id",
        )
        .bind(team.as_uuid())
        .fetch_all(&pool)
        .await
        .unwrap();
        let mut expected: Vec<Uuid> = mine.iter().map(|id| id.as_uuid()).collect();
        expected.sort();
        assert_eq!(revoked, expected, "{how:?}");
        // The invite into the other team: a deleted user's go too, the rest of the leavers' stay.
        let elsewhere_open = open_invites(&teams, &b_p, elsewhere).await;
        match how {
            Departure::Deleted => assert!(elsewhere_open.is_empty(), "{how:?}"),
            _ => assert_eq!(elsewhere_open, [other], "{how:?}"),
        }
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn inspect_names_the_team(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (_, owner) = member(&pool, "alice").await;
    let (_, bob) = member(&pool, "bob").await;
    let team = new_team(&teams, &owner, "Crew").await;
    let (code, row) = invite(&teams, &owner, team).await;

    for _ in 0..2 {
        let preview = teams.inspect_invite(&bob, &code).await.unwrap();
        assert_eq!(preview.team_id, team);
        assert_eq!(preview.team_name, "Crew");
        assert_eq!(preview.expires_at, row.expires_at);
        assert_eq!(preview.expires_at, t0() + INVITE_LIFETIME);
    }
    // Looking joins no one and uses nothing up.
    assert_eq!(role_of(&pool, team, bob.user_id).await, None);
    assert_eq!(open_invites(&teams, &owner, team).await, [row.id]);
    teams.redeem_invite(&bob, &code).await.unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn malformed_codes_are_invalid(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (_, owner) = member(&pool, "alice").await;
    let (_, bob) = member(&pool, "bob").await;
    let team = new_team(&teams, &owner, "Crew").await;
    let (real, _) = invite(&teams, &owner, team).await;
    let real_body = real
        .expose_secret()
        .strip_prefix(INVITE_CODE_PREFIX)
        .unwrap();
    let gateway = generate_gateway_token().unwrap().token;
    let body = "a".repeat(32);
    let cases = [
        String::new(),
        format!("{INVITE_CODE_PREFIX}{body}"),
        format!("{INVITE_CODE_PREFIX}{body}ab"),
        format!("{INVITE_CODE_PREFIX}{}-", &real_body[..32]),
        format!("{} ", real.expose_secret()),
        real.expose_secret().to_lowercase().replace("axi_", "AXI_"),
        real_body.to_owned(),
        gateway.expose_secret().to_owned(),
        format!("axk_{real_body}"),
    ];

    for text in cases {
        let code = SecretString::from(text.clone());
        assert!(matches!(
            teams.inspect_invite(&bob, &code).await,
            Err(ServiceError::InviteInvalid)
        ));
        assert!(matches!(
            teams.redeem_invite(&bob, &code).await,
            Err(ServiceError::InviteInvalid)
        ));
    }
    assert_eq!(role_of(&pool, team, bob.user_id).await, None);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_malformed_code_is_refused_before_any_query(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (_, bob) = member(&pool, "bob").await;
    let shaped = generate_invite_code().unwrap().0;
    pool.close().await;

    // With the pool closed, a query would be `Unavailable`.
    let malformed = SecretString::from(format!("{INVITE_CODE_PREFIX}{}", "a".repeat(32)));
    for code in [SecretString::from(""), malformed] {
        assert!(matches!(
            teams.inspect_invite(&bob, &code).await,
            Err(ServiceError::InviteInvalid)
        ));
        assert!(matches!(
            teams.redeem_invite(&bob, &code).await,
            Err(ServiceError::InviteInvalid)
        ));
    }
    assert!(matches!(
        teams.inspect_invite(&bob, &shaped).await,
        Err(ServiceError::Unavailable)
    ));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_invite_into_a_deleted_team_is_not_found(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (_, owner) = member(&pool, "alice").await;
    let (_, bob) = member(&pool, "bob").await;
    let team = new_team(&teams, &owner, "Crew").await;
    let (code, _) = invite(&teams, &owner, team).await;
    teams.delete(&owner, team, "Crew").await.unwrap();

    assert!(matches!(
        teams.create_invite(&owner, team, None).await,
        Err(ServiceError::NotFound)
    ));
    // Its invites went with it.
    assert!(matches!(
        teams.redeem_invite(&bob, &code).await,
        Err(ServiceError::InviteInvalid)
    ));
    let invites: i64 = sqlx::query_scalar("SELECT count(*) FROM team_invites")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(invites, 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_deleted_user_with_a_cached_principal_is_not_found(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (_, owner) = member(&pool, "alice").await;
    let (ghost, ghost_p) = member(&pool, "ghost").await;
    let team = new_team(&teams, &owner, "Crew").await;
    let (code, row) = invite(&teams, &owner, team).await;
    sqlx::query("DELETE FROM owners WHERE id = $1")
        .bind(ghost.id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

    assert!(matches!(
        teams.create(&ghost_p, "Mine").await,
        Err(ServiceError::NotFound)
    ));
    assert!(matches!(
        teams.redeem_invite(&ghost_p, &code).await,
        Err(ServiceError::NotFound)
    ));
    assert!(matches!(
        teams.create_invite(&ghost_p, team, None).await,
        Err(ServiceError::NotFound)
    ));
    assert_eq!(open_invites(&teams, &owner, team).await, [row.id]);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_disabled_owner_does_not_keep_a_team(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (alice, a_p) = member(&pool, "alice").await;
    let (bob, _) = member(&pool, "bob").await;
    let team = new_team(&teams, &a_p, "Crew").await;
    join(&pool, team, bob.id, TeamRole::Owner).await;
    disable(&pool, bob.id).await;
    let before = audit_rows(&pool).await;

    let leave = teams.remove_member(&a_p, team, alice.id).await;
    assert!(
        matches!(leave, Err(ServiceError::LastTeamOwner)),
        "{leave:?}"
    );
    let demote = teams
        .set_member_role(&a_p, team, alice.id, TeamRole::Member)
        .await;
    assert!(
        matches!(demote, Err(ServiceError::LastTeamOwner)),
        "{demote:?}"
    );
    assert_eq!(audit_rows(&pool).await, before);

    // Alice may demote the disabled owner, may not promote them again, and may remove them.
    teams
        .set_member_role(&a_p, team, bob.id, TeamRole::Member)
        .await
        .unwrap();
    let promote = teams
        .set_member_role(&a_p, team, bob.id, TeamRole::Owner)
        .await;
    assert!(is_validation(&promote), "{promote:?}");
    teams.remove_member(&a_p, team, bob.id).await.unwrap();
    assert_eq!(role_of(&pool, team, bob.id).await, None);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_owner_removes_a_disabled_co_owner(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (_, a_p) = member(&pool, "alice").await;
    let (bob, _) = member(&pool, "bob").await;
    let team = new_team(&teams, &a_p, "Crew").await;
    join(&pool, team, bob.id, TeamRole::Owner).await;
    disable(&pool, bob.id).await;

    teams.remove_member(&a_p, team, bob.id).await.unwrap();
    assert_eq!(role_of(&pool, team, bob.id).await, None);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn leaving_or_removal_revokes_only_live_team_tokens_with_right_actor(pool: PgPool) {
    let (started, teams) = service(&pool).await;
    let tokens = Tokens::new(started.ctx.clone());
    let (_, alice) = member(&pool, "alice").await;
    let (bob, bob_p) = member(&pool, "bob").await;
    let team = new_team(&teams, &alice, "Crew").await;
    let other = new_team(&teams, &alice, "Other").await;
    join(&pool, team, bob.id, TeamRole::Member).await;
    join(&pool, other, bob.id, TeamRole::Member).await;
    let live = tokens
        .create(&bob_p, "live", Some(team), None)
        .await
        .unwrap();
    let expired = tokens
        .create(
            &bob_p,
            "expired",
            Some(team),
            Some(t0() + TimeDuration::DAY),
        )
        .await
        .unwrap();
    sqlx::query("UPDATE gateway_tokens SET expires_at = $2 WHERE id = $1")
        .bind(expired.row.id.as_uuid())
        .bind(t0() - TimeDuration::SECOND)
        .execute(&pool)
        .await
        .unwrap();
    let already_revoked = tokens
        .create(&bob_p, "revoked", Some(team), None)
        .await
        .unwrap();
    sqlx::query("UPDATE gateway_tokens SET revoked_at = $2 WHERE id = $1")
        .bind(already_revoked.row.id.as_uuid())
        .bind(t0())
        .execute(&pool)
        .await
        .unwrap();
    let other_token = tokens
        .create(&bob_p, "other", Some(other), None)
        .await
        .unwrap();
    let personal = tokens.create(&bob_p, "personal", None, None).await.unwrap();

    teams.remove_member(&bob_p, team, bob.id).await.unwrap();

    let left_team: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM gateway_tokens WHERE team_id = $1 AND user_id = $2",
    )
    .bind(team.as_uuid())
    .bind(bob.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left_team, 0);
    let survivors: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM gateway_tokens WHERE user_id = $1")
            .bind(bob.id.as_uuid())
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(survivors.len(), 2, "{survivors:?}");
    assert!(survivors.contains(&other_token.row.id.as_uuid()));
    assert!(survivors.contains(&personal.row.id.as_uuid()));
    let events: Vec<AuditRow> = sqlx::query_as(
        "SELECT actor_id, subject_user_id, subject_team_id, subject_id
         FROM audit_log WHERE kind = 'gateway_token_revoked' AND subject_team_id = $1",
    )
    .bind(team.as_uuid())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        events,
        vec![(
            bob.id.as_uuid(),
            Some(bob.id.as_uuid()),
            Some(team.as_uuid()),
            Some(live.row.id.as_uuid())
        )]
    );

    // Rejoining does not restore the deleted tokens.
    readd(&pool, team, bob.id).await;
    let left_team: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM gateway_tokens WHERE team_id = $1 AND user_id = $2",
    )
    .bind(team.as_uuid())
    .bind(bob.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left_team, 0);

    // An owner removes a member.
    let (carol, carol_p) = member(&pool, "carol").await;
    let second = new_team(&teams, &alice, "Second").await;
    join(&pool, second, carol.id, TeamRole::Member).await;
    let carol_live = tokens
        .create(&carol_p, "live", Some(second), None)
        .await
        .unwrap();
    teams.remove_member(&alice, second, carol.id).await.unwrap();
    let events: Vec<AuditRow> = sqlx::query_as(
        "SELECT actor_id, subject_user_id, subject_team_id, subject_id
         FROM audit_log WHERE kind = 'gateway_token_revoked' AND subject_team_id = $1",
    )
    .bind(second.as_uuid())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        events,
        vec![(
            alice.user_id.as_uuid(),
            Some(carol.id.as_uuid()),
            Some(second.as_uuid()),
            Some(carol_live.row.id.as_uuid())
        )]
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn deleting_team_or_user_deletes_team_tokens_without_per_token_audit_events(pool: PgPool) {
    let (started, teams) = service(&pool).await;
    let tokens = Tokens::new(started.ctx.clone());
    let (_, alice) = member(&pool, "alice").await;
    let (bob, bob_p) = member(&pool, "bob").await;
    let crew = new_team(&teams, &alice, "Crew").await;
    join(&pool, crew, bob.id, TeamRole::Member).await;
    let team_token = tokens
        .create(&bob_p, "team", Some(crew), None)
        .await
        .unwrap();
    let personal = tokens.create(&bob_p, "personal", None, None).await.unwrap();

    teams.delete(&alice, crew, "Crew").await.unwrap();

    let rows: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM gateway_tokens WHERE user_id = $1")
        .bind(bob.id.as_uuid())
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(rows, vec![personal.row.id.as_uuid()]);
    assert!(!rows.contains(&team_token.row.id.as_uuid()));
    let deleted: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE kind = 'team_deleted' AND subject_team_id = $1",
    )
    .bind(crew.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(deleted, 1);
    let revoked: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE kind = 'gateway_token_revoked'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(revoked, 0);

    let admin_row = support::user(&pool, "root", UserRole::Admin, UserStatus::Active).await;
    let admin = Principal::from(&admin_row);
    let users = Users::new(started.ctx.clone());
    let (dave, dave_p) = member(&pool, "dave").await;
    let second = new_team(&teams, &alice, "Second").await;
    join(&pool, second, dave.id, TeamRole::Member).await;
    tokens
        .create(&dave_p, "team", Some(second), None)
        .await
        .unwrap();
    tokens
        .create(&dave_p, "personal", None, None)
        .await
        .unwrap();

    users.delete(&admin, dave.id).await.unwrap();

    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM gateway_tokens WHERE user_id = $1")
        .bind(dave.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let deleted: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE kind = 'user_deleted' AND subject_user_id = $1",
    )
    .bind(dave.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(deleted, 1);
    let revoked: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE kind = 'gateway_token_revoked'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(revoked, 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn concurrent_team_token_create_and_remove_member_leaves_no_orphan_token_or_missing_event(
    pool: PgPool,
) {
    let started = start_oidc(&pool).await;
    let teams = wide_teams(&pool, &started).await;
    let tokens = std::sync::Arc::new(Tokens::new(support::wide_context(&pool, &started).await));
    let (_, alice) = member(&pool, "alice").await;
    let (bob, bob_p) = member(&pool, "bob").await;
    let team = new_team(&teams, &alice, "Crew").await;
    join(&pool, team, bob.id, TeamRole::Member).await;

    // (a) The removal takes the lock first.
    let mut holder = pool.begin().await.unwrap();
    assert!(teams::lock(&mut holder, team).await.unwrap());
    let removal = {
        let (teams, p) = (teams.clone(), alice.clone());
        tokio::spawn(async move { teams.remove_member(&p, team, bob.id).await })
    };
    support::wait_for_lock_waiters(&pool, 1).await;
    let creation = {
        let (tokens, p) = (tokens.clone(), bob_p.clone());
        tokio::spawn(async move { tokens.create(&p, "ci", Some(team), None).await.map(|_| ()) })
    };
    support::wait_for_lock_waiters(&pool, 2).await;
    holder.rollback().await.unwrap();
    let removed = timeout(Duration::from_secs(20), removal)
        .await
        .unwrap()
        .unwrap();
    assert!(removed.is_ok(), "{removed:?}");
    let created = timeout(Duration::from_secs(20), creation)
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(created, Err(ServiceError::NotFound)),
        "{created:?}"
    );
    let left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM gateway_tokens WHERE team_id = $1 AND user_id = $2",
    )
    .bind(team.as_uuid())
    .bind(bob.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
    let created_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE kind = 'gateway_token_created' AND subject_team_id = $1",
    )
    .bind(team.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(created_events, 0);

    // (b) The creation takes the lock first.
    readd(&pool, team, bob.id).await;
    let mut holder = pool.begin().await.unwrap();
    assert!(teams::lock(&mut holder, team).await.unwrap());
    let creation = {
        let (tokens, p) = (tokens.clone(), bob_p.clone());
        tokio::spawn(async move {
            tokens
                .create(&p, "ci", Some(team), None)
                .await
                .map(|created| created.row.id)
        })
    };
    support::wait_for_lock_waiters(&pool, 1).await;
    let removal = {
        let (teams, p) = (teams.clone(), alice.clone());
        tokio::spawn(async move { teams.remove_member(&p, team, bob.id).await })
    };
    support::wait_for_lock_waiters(&pool, 2).await;
    holder.rollback().await.unwrap();
    let created = timeout(Duration::from_secs(20), creation)
        .await
        .unwrap()
        .unwrap();
    let created = created.unwrap();
    let removed = timeout(Duration::from_secs(20), removal)
        .await
        .unwrap()
        .unwrap();
    assert!(removed.is_ok(), "{removed:?}");
    let left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM gateway_tokens WHERE team_id = $1 AND user_id = $2",
    )
    .bind(team.as_uuid())
    .bind(bob.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
    let events: Vec<String> =
        sqlx::query_scalar("SELECT kind FROM audit_log WHERE subject_id = $1 ORDER BY kind")
            .bind(created.as_uuid())
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(events, ["gateway_token_created", "gateway_token_revoked"]);

    // (c) Race the two calls head to head many times.
    for iteration in 0..20 {
        readd(&pool, team, bob.id).await;
        let creation = {
            let (tokens, p) = (tokens.clone(), bob_p.clone());
            let name = format!("iter-{iteration}");
            tokio::spawn(async move {
                tokens
                    .create(&p, &name, Some(team), None)
                    .await
                    .map(|created| created.row.id)
            })
        };
        let removal = {
            let (teams, p) = (teams.clone(), alice.clone());
            tokio::spawn(async move { teams.remove_member(&p, team, bob.id).await })
        };
        let (created, removed) = tokio::join!(
            async {
                timeout(Duration::from_secs(20), creation)
                    .await
                    .unwrap()
                    .unwrap()
            },
            async {
                timeout(Duration::from_secs(20), removal)
                    .await
                    .unwrap()
                    .unwrap()
            }
        );
        assert!(removed.is_ok(), "iteration {iteration}: {removed:?}");
        match created {
            Ok(_) | Err(ServiceError::NotFound) => {}
            other => panic!("iteration {iteration}: {other:?}"),
        }
        let left: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM gateway_tokens WHERE team_id = $1 AND user_id = $2",
        )
        .bind(team.as_uuid())
        .bind(bob.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(left, 0, "iteration {iteration}");
        let orphans: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM audit_log c
             WHERE c.kind = 'gateway_token_created'
                 AND c.subject_team_id = $1 AND c.subject_user_id = $2
                 AND NOT EXISTS (
                     SELECT 1 FROM audit_log r
                     WHERE r.kind = 'gateway_token_revoked' AND r.subject_id = c.subject_id
                 )",
        )
        .bind(team.as_uuid())
        .bind(bob.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(orphans, 0, "iteration {iteration}");
        let created_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM audit_log
             WHERE kind = 'gateway_token_created' AND subject_team_id = $1 AND subject_user_id = $2",
        )
        .bind(team.as_uuid())
        .bind(bob.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
        let revoked_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM audit_log
             WHERE kind = 'gateway_token_revoked' AND subject_team_id = $1 AND subject_user_id = $2",
        )
        .bind(team.as_uuid())
        .bind(bob.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(created_count, revoked_count, "iteration {iteration}");
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn revoking_a_token_during_a_removal_records_one_event(pool: PgPool) {
    let (started, teams) = service(&pool).await;
    let tokens = Tokens::new(started.ctx.clone());
    let (_, alice) = member(&pool, "alice").await;
    let (bob, bob_p) = member(&pool, "bob").await;
    let team = new_team(&teams, &alice, "Crew").await;
    join(&pool, team, bob.id, TeamRole::Member).await;
    let created = tokens
        .create(&bob_p, "live", Some(team), None)
        .await
        .unwrap();

    // A transaction revokes the token and records the event, and stays open.
    let mut revoking = pool.begin().await.unwrap();
    let revoked = axon_data::tokens::revoke(&mut revoking, bob.id, created.row.id, t0())
        .await
        .unwrap();
    assert!(revoked.is_some());
    let event = AuditEvent::GatewayTokenRevoked {
        actor: bob.id,
        user: bob.id,
        team: Some(team),
        token: created.row.id,
    };
    started
        .ctx
        .audit
        .record(&mut revoking, &event)
        .await
        .unwrap();
    let wide = wide_teams(&pool, &started).await;
    let removal = {
        let (teams, p) = (wide.clone(), alice.clone());
        tokio::spawn(async move { teams.remove_member(&p, team, bob.id).await })
    };
    support::wait_for_lock_waiters(&pool, 1).await;

    revoking.commit().await.unwrap();

    let removed = timeout(Duration::from_secs(20), removal)
        .await
        .unwrap()
        .unwrap();
    assert!(removed.is_ok(), "{removed:?}");
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM gateway_tokens WHERE id = $1")
        .bind(created.row.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE kind = 'gateway_token_revoked' AND subject_id = $1",
    )
    .bind(created.row.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(events, 1);
}
