//! The teams repository.

use std::pin::pin;
use std::time::Duration;

use axon_core::{SystemIdGenerator, TeamId, TeamRole, UserId, UserRole, UserStatus};
use axon_data::teams::{self, MemberRow, Membership, TeamRow};
use axon_data::users::{self, UserRow};
use axon_data::{TOMBSTONE_USER_ID, invites};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::time::timeout;

use crate::support;

fn now() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap()
}

fn expiry() -> OffsetDateTime {
    now() + Duration::from_hours(7 * 24)
}

async fn active(pool: &PgPool, name: &str) -> UserRow {
    support::user(pool, name, UserRole::Member, UserStatus::Active).await
}

async fn role(pool: &PgPool, team: TeamId, user: UserId) -> Option<TeamRole> {
    let mut connection = pool.acquire().await.unwrap();
    teams::member_role(&mut connection, team, user)
        .await
        .unwrap()
}

async fn memberships(pool: &PgPool, user: UserId) -> Vec<Membership> {
    let mut connection = pool.acquire().await.unwrap();
    teams::memberships(&mut connection, user).await.unwrap()
}

async fn add(pool: &PgPool, team: TeamId, user: UserId, role: TeamRole) -> bool {
    let mut connection = pool.acquire().await.unwrap();
    teams::add_member(&mut connection, team, user, role)
        .await
        .unwrap()
}

async fn remove(pool: &PgPool, team: TeamId, user: UserId) -> bool {
    let mut connection = pool.acquire().await.unwrap();
    teams::remove_member(&mut connection, team, user)
        .await
        .unwrap()
}

async fn owners(pool: &PgPool, team: TeamId) -> i64 {
    let mut connection = pool.acquire().await.unwrap();
    teams::count_owners(&mut connection, team).await.unwrap()
}

async fn delete(pool: &PgPool, team: TeamId) -> bool {
    let mut tx = pool.begin().await.unwrap();
    let deleted = teams::delete(&mut tx, team).await.unwrap();
    tx.commit().await.unwrap();
    deleted
}

/// Redeems `invite` for `user` and adds the membership, as joining a team does.
async fn join(pool: &PgPool, invite: &invites::InviteRow, user: UserId, at: OffsetDateTime) {
    let mut tx = pool.begin().await.unwrap();
    assert!(invites::redeem(&mut tx, invite.id, user, at).await.unwrap());
    assert!(
        teams::add_member(&mut tx, invite.team_id, user, TeamRole::Member)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
}

fn member(user: &UserRow, role: TeamRole, joined_at: OffsetDateTime) -> MemberRow {
    MemberRow {
        user_id: user.id,
        display_name: user.display_name.clone(),
        email: user.email.clone(),
        status: user.status,
        role,
        joined_at,
    }
}

fn membership(team: &TeamRow, role: TeamRole) -> Membership {
    Membership {
        team: team.clone(),
        role,
        invited_by: None,
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn create_makes_the_creator_owner(pool: PgPool) {
    let ada = active(&pool, "ada").await;

    let zeta = support::team(&pool, "Zeta", ada.id).await;
    let first = support::team(&pool, "Alpha", ada.id).await;
    let second = support::team(&pool, "Alpha", ada.id).await;

    assert_eq!(zeta.name, "Zeta");
    assert_eq!(zeta.created_at, zeta.updated_at);
    assert_eq!(role(&pool, zeta.id, ada.id).await, Some(TeamRole::Owner));
    // By name, then by id.
    assert_eq!(
        memberships(&pool, ada.id).await,
        [
            membership(&first, TeamRole::Owner),
            membership(&second, TeamRole::Owner),
            membership(&zeta, TeamRole::Owner),
        ]
    );
    let kind: String = sqlx::query_scalar("SELECT kind FROM owners WHERE id = $1")
        .bind(zeta.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(kind, "team");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn rename_get_and_delete_cascade(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let bob = active(&pool, "bob").await;
    let team = support::team(&pool, "Before", ada.id).await;
    assert!(add(&pool, team.id, bob.id, TeamRole::Member).await);
    support::invite(&pool, team.id, ada.id, 1, expiry()).await;
    let missing = TeamId::generate(&SystemIdGenerator);
    let mut connection = pool.acquire().await.unwrap();

    assert_eq!(
        teams::get(&mut connection, team.id).await.unwrap(),
        Some(team.clone())
    );
    let renamed = teams::rename(&mut connection, team.id, "After")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(renamed.name, "After");
    assert_eq!(renamed.created_at, team.created_at);
    assert!(renamed.updated_at > team.updated_at);
    assert_eq!(
        teams::get(&mut connection, team.id).await.unwrap(),
        Some(renamed)
    );
    assert_eq!(teams::get(&mut connection, missing).await.unwrap(), None);
    assert_eq!(
        teams::rename(&mut connection, missing, "After")
            .await
            .unwrap(),
        None
    );

    assert!(delete(&pool, team.id).await);

    let left: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT
             (SELECT count(*) FROM teams),
             (SELECT count(*) FROM owners WHERE kind = 'team'),
             (SELECT count(*) FROM team_members),
             (SELECT count(*) FROM team_invites)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, (0, 0, 0, 0), "teams, owners, members, invites");
    for user in [&ada, &bob] {
        assert!(
            users::get(&mut connection, user.id)
                .await
                .unwrap()
                .is_some()
        );
    }
    assert!(!delete(&pool, team.id).await);
    // A user's `owners` row is not a team's.
    assert!(!delete(&pool, TeamId::from_uuid(ada.id.as_uuid())).await);
    assert!(users::get(&mut connection, ada.id).await.unwrap().is_some());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn member_changes(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let bob = active(&pool, "bob").await;
    let team = support::team(&pool, "Team", ada.id).await;
    let other = support::team(&pool, "Other", ada.id).await;
    let updated_at = || async {
        sqlx::query_scalar::<_, OffsetDateTime>(
            "SELECT updated_at FROM team_members WHERE team_id = $1 AND user_id = $2",
        )
        .bind(team.id.as_uuid())
        .bind(bob.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let mut connection = pool.acquire().await.unwrap();

    assert!(add(&pool, team.id, bob.id, TeamRole::Member).await);
    assert!(!add(&pool, team.id, bob.id, TeamRole::Owner).await);
    assert_eq!(role(&pool, team.id, bob.id).await, Some(TeamRole::Member));
    assert_eq!(owners(&pool, team.id).await, 1);
    let added = updated_at().await;

    assert!(
        teams::set_member_role(&mut connection, team.id, bob.id, TeamRole::Owner)
            .await
            .unwrap()
    );
    assert_eq!(role(&pool, team.id, bob.id).await, Some(TeamRole::Owner));
    assert!(updated_at().await > added);
    assert_eq!(owners(&pool, team.id).await, 2);
    assert_eq!(owners(&pool, other.id).await, 1);

    assert!(remove(&pool, team.id, bob.id).await);
    assert_eq!(role(&pool, team.id, bob.id).await, None);
    assert_eq!(owners(&pool, team.id).await, 1);
    assert!(!remove(&pool, team.id, bob.id).await);
    assert!(
        !teams::set_member_role(&mut connection, team.id, bob.id, TeamRole::Owner)
            .await
            .unwrap()
    );
    assert_eq!(role(&pool, team.id, ada.id).await, Some(TeamRole::Owner));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn members_carry_user_fields_in_join_order(pool: PgPool) {
    // The ids ascend in this order, and the first three join in the reverse of it.
    let ada = active(&pool, "ada").await;
    let mut pending = support::new_user("bob", UserRole::Member, UserStatus::Pending);
    pending.email = None;
    let bob = support::insert(&pool, &pending).await;
    let cat = active(&pool, "cat").await;
    let dan = active(&pool, "dan").await;
    let eve = active(&pool, "eve").await;
    let team = support::team(&pool, "Team", cat.id).await;
    assert!(add(&pool, team.id, bob.id, TeamRole::Member).await);
    assert!(add(&pool, team.id, ada.id, TeamRole::Owner).await);
    // In one transaction, so with one `joined_at`.
    let mut tx = pool.begin().await.unwrap();
    for user in [eve.id, dan.id] {
        assert!(
            teams::add_member(&mut tx, team.id, user, TeamRole::Member)
                .await
                .unwrap()
        );
    }
    tx.commit().await.unwrap();
    let mut connection = pool.acquire().await.unwrap();

    let members = teams::members(&mut connection, team.id).await.unwrap();

    let joined = |index: usize| members[index].joined_at;
    assert_eq!(
        members,
        [
            member(&cat, TeamRole::Owner, team.created_at),
            member(&bob, TeamRole::Member, joined(1)),
            member(&ada, TeamRole::Owner, joined(2)),
            member(&dan, TeamRole::Member, joined(3)),
            member(&eve, TeamRole::Member, joined(3)),
        ]
    );
    assert!(joined(0) < joined(1) && joined(1) < joined(2) && joined(2) < joined(3));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn memberships_name_the_inviter(pool: PgPool) {
    let alice = active(&pool, "alice").await;
    let bob = active(&pool, "bob").await;
    let cat = active(&pool, "cat").await;
    let team = support::team(&pool, "Team", alice.id).await;
    let invited = |by: UserId| Membership {
        invited_by: Some(by),
        ..membership(&team, TeamRole::Member)
    };

    let first = support::invite(&pool, team.id, alice.id, 1, expiry()).await;
    join(&pool, &first, cat.id, now()).await;
    assert_eq!(memberships(&pool, cat.id).await, [invited(alice.id)]);
    // Who redeemed nothing for the team names nobody.
    assert_eq!(
        memberships(&pool, alice.id).await,
        [membership(&team, TeamRole::Owner)]
    );

    assert!(remove(&pool, team.id, cat.id).await);
    assert_eq!(memberships(&pool, cat.id).await, []);
    let second = support::invite(&pool, team.id, bob.id, 2, expiry()).await;
    join(&pool, &second, cat.id, now() + Duration::from_secs(60)).await;
    assert_eq!(memberships(&pool, cat.id).await, [invited(bob.id)]);

    let mut tx = pool.begin().await.unwrap();
    assert!(users::delete(&mut tx, bob.id).await.unwrap());
    tx.commit().await.unwrap();
    assert_eq!(
        memberships(&pool, cat.id).await,
        [invited(TOMBSTONE_USER_ID)]
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn sole_owned_by_lists_only_sole_ownership(pool: PgPool) {
    let bob = active(&pool, "bob").await;
    let carol = active(&pool, "carol").await;
    let a = support::team(&pool, "A", bob.id).await;
    let b = support::team(&pool, "B", bob.id).await;
    let c = support::team(&pool, "C", carol.id).await;
    assert!(add(&pool, a.id, carol.id, TeamRole::Member).await);
    assert!(add(&pool, b.id, carol.id, TeamRole::Owner).await);
    assert!(add(&pool, c.id, bob.id, TeamRole::Member).await);
    let mut connection = pool.acquire().await.unwrap();

    assert_eq!(
        teams::sole_owned_by(&mut connection, bob.id).await.unwrap(),
        [a.id]
    );
    assert_eq!(
        teams::sole_owned_by(&mut connection, carol.id)
            .await
            .unwrap(),
        [c.id]
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn lock_returns_false_for_a_missing_team(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let team = support::team(&pool, "Team", ada.id).await;
    let mut tx = pool.begin().await.unwrap();

    let missing = TeamId::generate(&SystemIdGenerator);

    assert!(!teams::lock(&mut tx, missing).await.unwrap());
    assert!(teams::lock(&mut tx, team.id).await.unwrap());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn lock_serializes_transactions(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let team = support::team(&pool, "Team", ada.id).await;
    let mut first = pool.begin().await.unwrap();
    assert!(teams::lock(&mut first, team.id).await.unwrap());
    let mut second = pool.begin().await.unwrap();
    let mut waiting = pin!(teams::lock(&mut second, team.id));

    let early = timeout(Duration::from_millis(200), &mut waiting).await;
    assert!(early.is_err(), "the second lock did not wait");

    first.commit().await.unwrap();
    let locked = timeout(Duration::from_secs(5), waiting).await.unwrap();
    assert!(locked.unwrap());
}
