//! The teams repository.

use std::pin::pin;
use std::time::Duration;

use axon_core::{SystemIdGenerator, TeamId, TeamRole, UserId, UserRole, UserStatus};
use axon_data::teams::{self, MemberRow, Membership, OwnerlessMember, OwnerlessTeam, TeamRow};
use axon_data::users::{self, UserRow};
use axon_data::{Pagination, ResultSet, TOMBSTONE_USER_ID, invites};
use sqlx::{Acquire as _, PgPool, PgTransaction};
use time::OffsetDateTime;
use tokio::time::timeout;
use uuid::Uuid;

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
    sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM team_members WHERE team_id = $1 AND role = 'owner'",
    )
    .bind(team.as_uuid())
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn active_owner(pool: &PgPool, team: TeamId, besides: UserId, include_local: bool) -> bool {
    let mut connection = pool.acquire().await.unwrap();
    teams::has_active_owner(&mut connection, team, besides, include_local)
        .await
        .unwrap()
}

async fn is_ownerless(pool: &PgPool, team: TeamId, include_local: bool) -> bool {
    let mut connection = pool.acquire().await.unwrap();
    teams::is_ownerless(&mut connection, team, include_local)
        .await
        .unwrap()
}

async fn owned_by_local(pool: &PgPool, team: TeamId) -> bool {
    let mut connection = pool.acquire().await.unwrap();
    teams::owned_by_local_user(&mut connection, team)
        .await
        .unwrap()
}

async fn returns_to_local(pool: &PgPool, team: TeamId, leaver: UserId) -> bool {
    let mut connection = pool.acquire().await.unwrap();
    teams::returns_to_local_user(&mut connection, team, leaver)
        .await
        .unwrap()
}

async fn sole(pool: &PgPool, user: UserId, include_local: bool) -> Vec<TeamId> {
    let mut connection = pool.acquire().await.unwrap();
    teams::sole_owned_by(&mut connection, user, include_local)
        .await
        .unwrap()
}

async fn ownerless(
    pool: &PgPool,
    page: u64,
    page_size: u64,
    include_local: bool,
) -> ResultSet<OwnerlessTeam> {
    let mut connection = pool.acquire().await.unwrap();
    teams::list_ownerless(
        &mut connection,
        Pagination { page, page_size },
        include_local,
    )
    .await
    .unwrap()
}

fn names(set: &ResultSet<OwnerlessTeam>) -> Vec<&str> {
    set.data
        .iter()
        .map(|ownerless| ownerless.team.name.as_str())
        .collect()
}

fn shown(user: &UserRow, role: TeamRole) -> OwnerlessMember {
    OwnerlessMember {
        user_id: user.id,
        display_name: user.display_name.clone(),
        email: user.email.clone(),
        role,
    }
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
    pending.profile.email = None;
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
    assert!(add(&pool, team.id, bob.id, TeamRole::Owner).await);
    let second = support::invite(&pool, team.id, bob.id, 2, expiry()).await;
    join(&pool, &second, cat.id, now() + Duration::from_secs(60)).await;
    assert_eq!(memberships(&pool, cat.id).await, [invited(bob.id)]);

    let mut tx = pool.begin().await.unwrap();
    assert!(
        users::delete(&mut tx, bob.id, now())
            .await
            .unwrap()
            .is_some()
    );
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
    // Bob's second sole team, made later and ordered first by its id.
    let d = TeamId::from_uuid(Uuid::from_u128(1));
    let mut tx = pool.begin().await.unwrap();
    teams::create(&mut tx, d, "D", bob.id).await.unwrap();
    tx.commit().await.unwrap();
    let mut connection = pool.acquire().await.unwrap();

    assert_eq!(
        teams::sole_owned_by(&mut connection, bob.id, false)
            .await
            .unwrap(),
        [d, a.id]
    );
    assert_eq!(
        teams::sole_owned_by(&mut connection, carol.id, false)
            .await
            .unwrap(),
        [c.id]
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_disabled_owner_does_not_count(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let bob = active(&pool, "bob").await;
    let cy = active(&pool, "cy").await;
    let team = support::team(&pool, "Team", ada.id).await;
    assert!(add(&pool, team.id, bob.id, TeamRole::Owner).await);
    assert!(add(&pool, team.id, cy.id, TeamRole::Member).await);
    assert!(active_owner(&pool, team.id, ada.id, false).await);
    assert_eq!(sole(&pool, ada.id, false).await, []);

    support::set_status(&pool, bob.id, UserStatus::Disabled).await;
    assert!(!is_ownerless(&pool, team.id, false).await);
    assert!(active_owner(&pool, team.id, bob.id, false).await);
    assert!(!active_owner(&pool, team.id, ada.id, false).await);
    assert_eq!(sole(&pool, ada.id, false).await, [team.id]);
    assert_eq!(sole(&pool, bob.id, false).await, []);

    // With no active owner left, each disabled owner holds the team; an active member does not.
    support::set_status(&pool, ada.id, UserStatus::Disabled).await;
    assert!(is_ownerless(&pool, team.id, false).await);
    assert_eq!(sole(&pool, ada.id, false).await, [team.id]);
    assert_eq!(sole(&pool, bob.id, false).await, [team.id]);
    assert_eq!(sole(&pool, cy.id, false).await, []);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn list_ownerless_shows_owners_and_active_members(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let bob = active(&pool, "bob").await;
    let team_beta = support::team(&pool, "Beta", ada.id).await;
    let alpha = support::team(&pool, "Alpha", ada.id).await;
    let _gamma = support::team(&pool, "Gamma", bob.id).await;
    let pending = support::user(&pool, "pending", UserRole::Member, UserStatus::Pending).await;
    let disabled = support::user(&pool, "disabled", UserRole::Member, UserStatus::Disabled).await;
    let local = support::local_admin(&pool).await;
    for user in [&bob, &pending, &disabled, &local] {
        assert!(add(&pool, alpha.id, user.id, TeamRole::Member).await);
    }
    support::set_status(&pool, ada.id, UserStatus::Disabled).await;

    let all = ownerless(&pool, 1, 50, false).await;
    assert_eq!(all.total, 2);
    assert_eq!(names(&all), ["Alpha", "Beta"]); // by name, then by id
    assert_eq!(
        all.data[0].members,
        [shown(&ada, TeamRole::Owner), shown(&bob, TeamRole::Member)]
    );
    assert_eq!(all.data[1].members, [shown(&ada, TeamRole::Owner)]);
    assert!(all.data[0].can_delete);
    assert!(all.data[1].can_delete);
    assert_eq!(
        all.data.iter().map(|team| team.team.id).collect::<Vec<_>>(),
        [alpha.id, team_beta.id]
    );

    let second = ownerless(&pool, 2, 1, false).await;
    assert_eq!((second.total, names(&second)), (2, vec!["Beta"]));

    let mut connection = pool.acquire().await.unwrap();
    assert!(matches!(
        teams::list_ownerless(
            &mut connection,
            Pagination {
                page: 1,
                page_size: 0
            },
            false
        )
        .await,
        Err(axon_data::DataError::InvalidPagination)
    ));
    drop(connection);

    support::set_status(&pool, ada.id, UserStatus::Active).await;
    let none = ownerless(&pool, 1, 50, false).await;
    assert_eq!(none.total, 0);
    assert_eq!(none.data, []);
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

/// What deleting a user does first: takes the locks, then asks which teams it alone owns.
async fn sole_owner_check(tx: &mut PgTransaction<'_>, user: UserId) -> Vec<TeamId> {
    teams::lock_for_member(tx, user).await.unwrap();
    teams::sole_owned_by(tx, user, false).await.unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn lock_for_member_locks_every_team_of_the_user(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let bob = active(&pool, "bob").await;
    let first = support::team(&pool, "First", ada.id).await;
    let second = support::team(&pool, "Second", bob.id).await;
    let other = support::team(&pool, "Other", bob.id).await;
    assert!(add(&pool, second.id, ada.id, TeamRole::Member).await);
    let mut holder = pool.begin().await.unwrap();

    let locked = teams::lock_for_member(&mut holder, ada.id).await.unwrap();

    assert_eq!(locked, [first.id, second.id]);
    let mut free = pool.begin().await.unwrap();
    let unlocked = timeout(Duration::from_secs(5), teams::lock(&mut free, other.id)).await;
    assert!(unlocked.unwrap().unwrap());
    for team in [first.id, second.id] {
        let mut waiting = pool.begin().await.unwrap();
        let early = timeout(Duration::from_millis(200), teams::lock(&mut waiting, team)).await;
        assert!(early.is_err(), "a team of the user is not locked");
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn lock_for_member_returns_a_team_joined_while_it_waits(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let bob = active(&pool, "bob").await;
    // The team joined has the higher id, so that the order of the list shows.
    let first = support::team(&pool, "First", ada.id).await;
    let joined = support::team(&pool, "Joined", bob.id).await;
    let mut joining = pool.begin().await.unwrap();
    let added = teams::add_member(&mut joining, joined.id, ada.id, TeamRole::Member).await;
    assert!(added.unwrap());
    let mut holder = pool.begin().await.unwrap();

    let locked = {
        let mut waiting = pin!(teams::lock_for_member(&mut holder, ada.id));
        let early = timeout(Duration::from_millis(200), &mut waiting).await;
        assert!(early.is_err(), "the lock did not wait for the join");
        joining.commit().await.unwrap();
        let locked = timeout(Duration::from_secs(5), waiting).await.unwrap();
        locked.unwrap()
    };

    assert_eq!(locked, [first.id, joined.id]);
    let mut other = pool.begin().await.unwrap();
    let early = timeout(
        Duration::from_millis(200),
        teams::lock(&mut other, joined.id),
    )
    .await;
    assert!(early.is_err(), "the team joined is not locked");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_holder_of_a_team_joined_meanwhile_writes_the_user_without_deadlock(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let bob = active(&pool, "bob").await;
    let first = support::team(&pool, "First", ada.id).await;
    let joined = support::team(&pool, "Joined", bob.id).await;
    let mut joining = pool.begin().await.unwrap();
    let added = teams::add_member(&mut joining, joined.id, ada.id, TeamRole::Member).await;
    assert!(added.unwrap());
    let mut deleting = pool.begin().await.unwrap();
    let mut waiting = pin!(teams::lock_for_member(&mut deleting, ada.id));
    let early = timeout(Duration::from_millis(200), &mut waiting).await;
    assert!(early.is_err(), "the lock did not wait for the join");

    // `waiting` is not polled for now: it gets the user row, and asks for nothing more.
    joining.commit().await.unwrap();
    let mut holder = pool.begin().await.unwrap();
    assert!(teams::lock(&mut holder, joined.id).await.unwrap());
    let holding = async {
        let written = users::set_status(&mut holder, ada.id, UserStatus::Disabled).await;
        holder.commit().await.unwrap();
        written
    };
    let both = async { tokio::join!(holding, waiting) };
    let (written, locked) = timeout(Duration::from_secs(10), both).await.unwrap();

    assert!(written.unwrap().is_some());
    assert_eq!(locked.unwrap(), [first.id, joined.id]);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_user_under_lock_for_member_starts_no_team(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let mut deleting = pool.begin().await.unwrap();
    assert_eq!(sole_owner_check(&mut deleting, ada.id).await, []);
    let mut creating = pool.begin().await.unwrap();
    let id = TeamId::generate(&SystemIdGenerator);
    let mut waiting = pin!(teams::create(&mut creating, id, "Late", ada.id));

    let early = timeout(Duration::from_millis(200), &mut waiting).await;
    assert!(early.is_err(), "the team was made under the check");

    let deleted = users::delete(&mut deleting, ada.id, now()).await;
    assert!(deleted.unwrap().is_some());
    deleting.commit().await.unwrap();
    let refused = timeout(Duration::from_secs(5), waiting).await.unwrap();
    assert!(refused.is_err(), "a deleted user owns a team");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_co_owner_leaving_during_a_deletion_waits_and_counts_again(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let bob = active(&pool, "bob").await;
    let team = support::team(&pool, "Team", ada.id).await;
    assert!(add(&pool, team.id, bob.id, TeamRole::Owner).await);
    let mut deleting = pool.begin().await.unwrap();
    assert_eq!(sole_owner_check(&mut deleting, ada.id).await, []);
    let mut leaving = pool.begin().await.unwrap();

    {
        let mut waiting = pin!(teams::lock(&mut leaving, team.id));
        let early = timeout(Duration::from_millis(200), &mut waiting).await;
        assert!(early.is_err(), "the leaver did not wait");

        let deleted = users::delete(&mut deleting, ada.id, now()).await;
        assert!(deleted.unwrap().is_some());
        deleting.commit().await.unwrap();
        let locked = timeout(Duration::from_secs(5), waiting).await.unwrap();
        assert!(locked.unwrap());
    }

    // Bob is the only owner left, so leaving is refused.
    assert!(
        !teams::has_active_owner(&mut leaving, team.id, bob.id, false)
            .await
            .unwrap()
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_deletion_during_a_co_owner_leaving_waits_and_sees_it(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let bob = active(&pool, "bob").await;
    let team = support::team(&pool, "Team", ada.id).await;
    assert!(add(&pool, team.id, bob.id, TeamRole::Owner).await);
    let mut leaving = pool.begin().await.unwrap();
    assert!(teams::lock(&mut leaving, team.id).await.unwrap());
    assert!(
        teams::has_active_owner(&mut leaving, team.id, bob.id, false)
            .await
            .unwrap()
    );
    assert!(
        teams::remove_member(&mut leaving, team.id, bob.id)
            .await
            .unwrap()
    );
    let mut deleting = pool.begin().await.unwrap();
    let mut waiting = pin!(sole_owner_check(&mut deleting, ada.id));

    let early = timeout(Duration::from_millis(200), &mut waiting).await;
    assert!(early.is_err(), "the deletion did not wait");

    leaving.commit().await.unwrap();
    let sole = timeout(Duration::from_secs(5), waiting).await.unwrap();
    assert_eq!(sole, [team.id]);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn deleting_a_user_locks_the_teams_before_the_user(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let team = support::team(&pool, "Team", ada.id).await;
    let mut holder = pool.begin().await.unwrap();
    assert!(teams::lock(&mut holder, team.id).await.unwrap());
    let mut deleting = pool.begin().await.unwrap();

    {
        let mut waiting = pin!(users::delete(&mut deleting, ada.id, now()));
        let early = timeout(Duration::from_millis(200), &mut waiting).await;
        assert!(early.is_err(), "the delete did not wait for the team");

        // The holder of the team may still write the user's row, which would deadlock otherwise.
        let written = users::set_status(&mut holder, ada.id, UserStatus::Disabled).await;
        assert!(written.unwrap().is_some());
        holder.commit().await.unwrap();
        let deleted = timeout(Duration::from_secs(5), waiting).await.unwrap();
        assert!(deleted.unwrap().is_some());
    }
    deleting.commit().await.unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_local_user_counts_only_when_included(pool: PgPool) {
    let local = support::local_admin(&pool).await;
    let ada = active(&pool, "ada").await;
    let shared = support::team(&pool, "Shared", local.id).await;
    let private = support::team(&pool, "Private", local.id).await;
    assert!(add(&pool, shared.id, ada.id, TeamRole::Member).await);

    // (team, include_local, ownerless)
    for (team, include_local, expected) in [
        (shared.id, false, true),
        (shared.id, true, false),
        (private.id, false, false),
        (private.id, true, false),
    ] {
        assert_eq!(
            is_ownerless(&pool, team, include_local).await,
            expected,
            "{team:?} {include_local}"
        );
    }
    let listed = ownerless(&pool, 1, 50, false).await;
    assert_eq!((listed.total, names(&listed)), (1, vec!["Shared"]));
    assert_eq!(listed.data[0].members, [shown(&ada, TeamRole::Member)]);
    assert!(!listed.data[0].can_delete);
    assert_eq!(ownerless(&pool, 1, 50, true).await.total, 0);

    let both = support::team(&pool, "Both", ada.id).await;
    assert!(add(&pool, both.id, local.id, TeamRole::Owner).await);
    assert!(!active_owner(&pool, both.id, ada.id, false).await);
    assert!(active_owner(&pool, both.id, ada.id, true).await);

    // Ada is the only active OIDC member, so without her the team goes back to the local user.
    assert!(returns_to_local(&pool, both.id, ada.id).await);
    assert_eq!(sole(&pool, ada.id, false).await, []);
    let bob = active(&pool, "bob").await;
    assert!(add(&pool, both.id, bob.id, TeamRole::Member).await);
    assert!(!returns_to_local(&pool, both.id, ada.id).await);
    assert_eq!(sole(&pool, ada.id, false).await, [both.id]);
    assert_eq!(sole(&pool, ada.id, true).await, []);

    // The local user never leaves a team to itself.
    assert!(!returns_to_local(&pool, private.id, local.id).await);
    assert!(owned_by_local(&pool, both.id).await);
    let own = support::team(&pool, "Own", ada.id).await;
    assert!(add(&pool, own.id, local.id, TeamRole::Member).await);
    assert!(!owned_by_local(&pool, own.id).await);
    assert!(!returns_to_local(&pool, own.id, ada.id).await);
}

/// Locks the row `id` of `table` in `tx` without waiting. `false` when another transaction holds it.
async fn lock_now(tx: &mut PgTransaction<'_>, table: &str, id: Uuid) -> bool {
    let mut attempt = tx.begin().await.unwrap();
    let locked = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM {table} WHERE id = $1 FOR UPDATE NOWAIT"
    )))
    .bind(id)
    .execute(&mut *attempt)
    .await
    .is_ok();
    if locked {
        attempt.commit().await.unwrap();
    } else {
        attempt.rollback().await.unwrap();
    }
    locked
}

/// Two provider keys of `team` that `creator` made, the lower id first. The one with the higher id
/// is stored first and has the provider that sorts first, so only a lock in id order takes the lower
/// one before it.
async fn two_keys(pool: &PgPool, team: TeamId, creator: UserId) -> [Uuid; 2] {
    sqlx::query(
        "INSERT INTO providers (id, enabled, experimental)
         VALUES ('a', true, false), ('z', true, false)",
    )
    .execute(pool)
    .await
    .unwrap();
    let (low, high) = (Uuid::from_u128(1), Uuid::from_u128(2));
    for (id, provider) in [(high, "a"), (low, "z")] {
        sqlx::query(
            "INSERT INTO provider_credentials
                 (id, owner_id, provider_id, label, status, created_by, updated_by)
             VALUES ($1, $2, $3, 'Key', 'unchecked', $4, $4)",
        )
        .bind(id)
        .bind(team.as_uuid())
        .bind(provider)
        .bind(creator.as_uuid())
        .execute(pool)
        .await
        .unwrap();
    }
    [low, high]
}

/// Two invites into `team` that `creator` made, the lower id first and stored last.
async fn two_invites(pool: &PgPool, team: TeamId, creator: UserId) -> [Uuid; 2] {
    let (low, high) = (Uuid::from_u128(1), Uuid::from_u128(2));
    for (code, id) in [(2, high), (1, low)] {
        let invite = support::invite(pool, team, creator, code, expiry()).await;
        sqlx::query("UPDATE team_invites SET id = $2 WHERE id = $1")
            .bind(invite.id.as_uuid())
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
    }
    [low, high]
}

/// Two routes of `team` that `creator` made, the lower id first and stored last.
async fn two_routes(pool: &PgPool, team: TeamId, creator: UserId) -> [Uuid; 2] {
    let (low, high) = (Uuid::from_u128(1), Uuid::from_u128(2));
    for (alias, id) in [("later", high), ("first", low)] {
        sqlx::query(
            "INSERT INTO routes (id, owner_id, alias, created_by, updated_by)
             VALUES ($1, $2, $3, $4, $4)",
        )
        .bind(id)
        .bind(team.as_uuid())
        .bind(alias)
        .bind(creator.as_uuid())
        .execute(pool)
        .await
        .unwrap();
    }
    [low, high]
}

/// A deletion of a team and one of a user who has left it share no team or user lock, so both must
/// take the invites, then the provider keys, then the routes in id order, or they deadlock.
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn deletions_lock_invites_keys_and_routes_in_id_order(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let bob = active(&pool, "bob").await;
    let team = support::team(&pool, "Team", ada.id).await;
    assert!(add(&pool, team.id, bob.id, TeamRole::Owner).await);
    let invites = two_invites(&pool, team.id, ada.id).await;
    let keys = two_keys(&pool, team.id, ada.id).await;
    let routes = two_routes(&pool, team.id, ada.id).await;
    assert!(remove(&pool, team.id, ada.id).await);
    let steps = [
        ("team_invites", invites[0]),
        ("team_invites", invites[1]),
        ("provider_credentials", keys[0]),
        ("provider_credentials", keys[1]),
        ("routes", routes[0]),
        ("routes", routes[1]),
    ];

    for deletes_team in [true, false] {
        // While a holder has step `held`, the deletion waits there and holds no later step.
        for held in 0..steps.len() {
            let mut holder = pool.begin().await.unwrap();
            let (table, id) = steps[held];
            assert!(lock_now(&mut holder, table, id).await);
            let mut deleting = pool.begin().await.unwrap();
            {
                let mut waiting = pin!(async {
                    if deletes_team {
                        teams::delete(&mut deleting, team.id).await.map(|_| ())
                    } else {
                        users::delete(&mut deleting, ada.id, now())
                            .await
                            .map(|_| ())
                    }
                });
                let early = timeout(Duration::from_millis(200), &mut waiting).await;
                assert!(
                    early.is_err(),
                    "team {deletes_team}: no wait at {table} {id}"
                );
                for (table, id) in &steps[held + 1..] {
                    assert!(
                        lock_now(&mut holder, table, *id).await,
                        "team {deletes_team}: held {table} {id} while waiting at step {held}"
                    );
                }
                holder.rollback().await.unwrap();
                timeout(Duration::from_secs(5), waiting)
                    .await
                    .unwrap()
                    .unwrap();
            }
            deleting.rollback().await.unwrap();
        }
    }
}
