//! The team invites repository.

use std::pin::pin;
use std::time::Duration;

use axon_core::{SystemIdGenerator, TeamId, TeamInviteId, TeamRole, UserId, UserRole, UserStatus};
use axon_data::invites::{self, InviteRow, NewInvite, OpenInvite};
use axon_data::teams::{self, TeamRow};
use axon_data::users::UserRow;
use sqlx::{PgPool, PgTransaction};
use time::OffsetDateTime;
use tokio::time::timeout;
use uuid::Uuid;

use crate::support;

const SECOND: Duration = Duration::from_secs(1);

fn now() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap()
}

fn expiry() -> OffsetDateTime {
    now() + Duration::from_hours(7 * 24)
}

async fn active(pool: &PgPool, name: &str) -> UserRow {
    support::user(pool, name, UserRole::Member, UserStatus::Active).await
}

/// A user and the team it owns.
async fn owned_team(pool: &PgPool) -> (UserRow, TeamRow) {
    let alice = active(pool, "alice").await;
    let team = support::team(pool, "Team", alice.id).await;
    (alice, team)
}

async fn find(pool: &PgPool, code: u8, at: OffsetDateTime) -> Option<OpenInvite> {
    let mut connection = pool.acquire().await.unwrap();
    invites::find_open_by_hash(&mut connection, &[code; 32], at)
        .await
        .unwrap()
}

async fn list_open(pool: &PgPool, team: TeamId, at: OffsetDateTime) -> Vec<InviteRow> {
    let mut connection = pool.acquire().await.unwrap();
    invites::list_open(&mut connection, team, at).await.unwrap()
}

async fn redeem(pool: &PgPool, id: TeamInviteId, user: UserId, at: OffsetDateTime) -> bool {
    let mut tx = pool.begin().await.unwrap();
    let redeemed = invites::redeem(&mut tx, id, user, at).await.unwrap();
    tx.commit().await.unwrap();
    redeemed
}

async fn revoke(pool: &PgPool, team: TeamId, id: TeamInviteId) -> bool {
    let mut connection = pool.acquire().await.unwrap();
    invites::revoke(&mut connection, team, id, now())
        .await
        .unwrap()
}

async fn add_member(pool: &PgPool, team: TeamId, user: UserId, role: TeamRole) {
    let mut connection = pool.acquire().await.unwrap();
    let added = teams::add_member(&mut connection, team, user, role).await;
    assert!(added.unwrap());
}

/// An invite of `creator` into `team`, open for a week.
fn new_invite(team: TeamId, creator: UserId) -> NewInvite<'static> {
    NewInvite {
        id: TeamInviteId::generate(&SystemIdGenerator),
        team_id: team,
        code_hash: &[9; 32],
        email: None,
        created_by: creator,
        expires_at: expiry(),
    }
}

/// What `revoke_open_by_creator` revoked, in id order.
async fn revoke_by_creator(
    pool: &PgPool,
    creator: UserId,
    team: Option<TeamId>,
) -> Vec<(TeamInviteId, TeamId)> {
    let mut connection = pool.acquire().await.unwrap();
    let mut revoked = invites::revoke_open_by_creator(&mut connection, creator, team, now())
        .await
        .unwrap();
    revoked.sort_by_key(|(id, _)| id.as_uuid());
    revoked
}

/// Who redeemed the invite and when, and when it was revoked.
async fn fate(
    pool: &PgPool,
    id: TeamInviteId,
) -> (Option<Uuid>, Option<OffsetDateTime>, Option<OffsetDateTime>) {
    sqlx::query_as("SELECT redeemed_by, redeemed_at, revoked_at FROM team_invites WHERE id = $1")
        .bind(id.as_uuid())
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn create_and_find_open_by_hash(pool: PgPool) {
    let (alice, team) = owned_team(&pool).await;
    let new = NewInvite {
        id: TeamInviteId::generate(&SystemIdGenerator),
        team_id: team.id,
        code_hash: &[1; 32],
        email: Some("bob@example.test".to_owned()),
        created_by: alice.id,
        expires_at: expiry(),
    };
    let mut tx = pool.begin().await.unwrap();

    let row = invites::create(&mut tx, &new).await.unwrap().unwrap();
    tx.commit().await.unwrap();

    assert_eq!(
        row,
        InviteRow {
            id: new.id,
            team_id: team.id,
            email: new.email.clone(),
            created_by: alice.id,
            expires_at: expiry(),
            redeemed_by: None,
            redeemed_at: None,
            revoked_at: None,
            created_at: row.created_at,
        }
    );
    let open = OpenInvite {
        invite: row,
        team_name: "Team".to_owned(),
    };
    assert_eq!(find(&pool, 1, now()).await, Some(open.clone()));
    assert_eq!(find(&pool, 1, expiry() - SECOND).await, Some(open));
    assert_eq!(find(&pool, 2, now()).await, None);
    assert_eq!(find(&pool, 1, expiry()).await, None);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn redeem_is_single_use(pool: PgPool) {
    let (alice, team) = owned_team(&pool).await;
    let bob = active(&pool, "bob").await;
    let cat = active(&pool, "cat").await;
    let used = support::invite(&pool, team.id, alice.id, 1, expiry()).await;
    let revoked = support::invite(&pool, team.id, alice.id, 2, expiry()).await;
    let expired = support::invite(&pool, team.id, alice.id, 3, now()).await;

    assert!(redeem(&pool, used.id, bob.id, now()).await);
    assert!(!redeem(&pool, used.id, cat.id, now() + SECOND).await);
    assert_eq!(find(&pool, 1, now()).await, None);
    assert_eq!(
        fate(&pool, used.id).await,
        (Some(bob.id.as_uuid()), Some(now()), None)
    );

    assert!(revoke(&pool, team.id, revoked.id).await);
    assert!(!redeem(&pool, revoked.id, cat.id, now()).await);
    assert!(!redeem(&pool, expired.id, cat.id, now()).await);
    assert_eq!(fate(&pool, revoked.id).await, (None, None, Some(now())));
    assert_eq!(fate(&pool, expired.id).await, (None, None, None));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn concurrent_redeems_have_one_winner(pool: PgPool) {
    let (alice, team) = owned_team(&pool).await;
    let bob = active(&pool, "bob").await;
    let cat = active(&pool, "cat").await;
    let invite = support::invite(&pool, team.id, alice.id, 1, expiry()).await;
    let mut first = pool.begin().await.unwrap();
    let mut second = pool.begin().await.unwrap();
    assert!(
        invites::redeem(&mut first, invite.id, bob.id, now())
            .await
            .unwrap()
    );

    {
        let mut waiting = pin!(invites::redeem(&mut second, invite.id, cat.id, now()));
        let early = timeout(Duration::from_millis(200), &mut waiting).await;
        assert!(early.is_err(), "the second redeem did not wait");

        first.commit().await.unwrap();
        let won = timeout(Duration::from_secs(5), waiting).await.unwrap();
        assert!(!won.unwrap());
    }
    second.commit().await.unwrap();

    assert_eq!(
        fate(&pool, invite.id).await,
        (Some(bob.id.as_uuid()), Some(now()), None)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn revoke_only_touches_that_team(pool: PgPool) {
    let (alice, team) = owned_team(&pool).await;
    let other = support::team(&pool, "Other", alice.id).await;
    let invite = support::invite(&pool, team.id, alice.id, 1, expiry()).await;
    let expired = support::invite(&pool, team.id, alice.id, 2, now()).await;

    assert!(!revoke(&pool, other.id, invite.id).await);
    assert!(find(&pool, 1, now()).await.is_some());

    assert!(revoke(&pool, team.id, invite.id).await);
    assert_eq!(find(&pool, 1, now()).await, None);
    assert_eq!(fate(&pool, invite.id).await, (None, None, Some(now())));
    assert!(!revoke(&pool, team.id, invite.id).await);
    assert!(!revoke(&pool, team.id, expired.id).await);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn revoke_open_by_creator_per_team_and_everywhere(pool: PgPool) {
    let (alice, team) = owned_team(&pool).await;
    let other = support::team(&pool, "Other", alice.id).await;
    let bob = active(&pool, "bob").await;
    add_member(&pool, team.id, bob.id, TeamRole::Owner).await;
    let here = support::invite(&pool, team.id, alice.id, 1, expiry()).await;
    let used = support::invite(&pool, team.id, alice.id, 2, expiry()).await;
    let there = support::invite(&pool, other.id, alice.id, 3, expiry()).await;
    let expired = support::invite(&pool, team.id, alice.id, 4, now()).await;
    let bobs = support::invite(&pool, team.id, bob.id, 5, expiry()).await;
    assert!(redeem(&pool, used.id, bob.id, now()).await);

    assert_eq!(
        revoke_by_creator(&pool, alice.id, Some(team.id)).await,
        [(here.id, team.id)]
    );
    assert_eq!(fate(&pool, there.id).await, (None, None, None));

    assert_eq!(
        revoke_by_creator(&pool, alice.id, None).await,
        [(there.id, other.id)]
    );
    assert_eq!(revoke_by_creator(&pool, alice.id, None).await, []);
    assert_eq!(fate(&pool, here.id).await, (None, None, Some(now())));
    assert_eq!(fate(&pool, there.id).await, (None, None, Some(now())));
    assert_eq!(fate(&pool, used.id).await.2, None);
    assert_eq!(fate(&pool, expired.id).await, (None, None, None));
    assert_eq!(fate(&pool, bobs.id).await, (None, None, None));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn list_open_hides_used_revoked_and_expired(pool: PgPool) {
    let (alice, team) = owned_team(&pool).await;
    let other = support::team(&pool, "Other", alice.id).await;
    let bob = active(&pool, "bob").await;
    let older = support::invite(&pool, team.id, alice.id, 1, expiry()).await;
    let used = support::invite(&pool, team.id, alice.id, 2, expiry()).await;
    let revoked = support::invite(&pool, team.id, alice.id, 3, expiry()).await;
    support::invite(&pool, team.id, alice.id, 4, now()).await;
    let newer = support::invite(&pool, team.id, alice.id, 5, expiry()).await;
    support::invite(&pool, other.id, alice.id, 6, expiry()).await;
    assert!(redeem(&pool, used.id, bob.id, now()).await);
    assert!(revoke(&pool, team.id, revoked.id).await);

    // Newest first.
    assert_eq!(list_open(&pool, team.id, now()).await, [newer, older]);
    assert_eq!(list_open(&pool, team.id, expiry()).await, []);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn deleting_a_team_waits_for_a_redeem_under_way(pool: PgPool) {
    let (alice, team) = owned_team(&pool).await;
    let bob = active(&pool, "bob").await;
    let invite = support::invite(&pool, team.id, alice.id, 1, expiry()).await;
    let mut joining = pool.begin().await.unwrap();
    assert!(
        invites::redeem(&mut joining, invite.id, bob.id, now())
            .await
            .unwrap()
    );
    let mut deleting = pool.begin().await.unwrap();

    {
        let mut waiting = pin!(teams::delete(&mut deleting, team.id));
        let early = timeout(Duration::from_millis(200), &mut waiting).await;
        assert!(early.is_err(), "the delete did not wait");

        // With the invite locked before the team, this is where the two deadlock.
        let added = teams::add_member(&mut joining, team.id, bob.id, TeamRole::Member).await;
        assert!(added.unwrap());
        joining.commit().await.unwrap();
        let deleted = timeout(Duration::from_secs(5), waiting).await.unwrap();
        assert!(deleted.unwrap());
    }
    deleting.commit().await.unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn only_an_owner_of_the_team_creates_an_invite(pool: PgPool) {
    let (alice, team) = owned_team(&pool).await;
    let bob = active(&pool, "bob").await;
    let cat = active(&pool, "cat").await;
    add_member(&pool, team.id, bob.id, TeamRole::Member).await;
    let missing = TeamId::generate(&SystemIdGenerator);
    let mut tx = pool.begin().await.unwrap();

    for invite in [
        new_invite(team.id, bob.id),
        new_invite(team.id, cat.id),
        new_invite(missing, alice.id),
    ] {
        assert_eq!(invites::create(&mut tx, &invite).await.unwrap(), None);
    }
    tx.commit().await.unwrap();

    assert_eq!(list_open(&pool, team.id, now()).await, []);
}

/// The demotion of an owner, under way in `demoting`.
async fn demote(demoting: &mut PgTransaction<'_>, team: TeamId, user: UserId) {
    let demoted = teams::set_member_role(demoting, team, user, TeamRole::Member).await;
    assert!(demoted.unwrap());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_invite_waits_for_a_demotion_under_the_team_lock(pool: PgPool) {
    let (alice, team) = owned_team(&pool).await;
    let mut demoting = pool.begin().await.unwrap();
    assert!(teams::lock(&mut demoting, team.id).await.unwrap());
    let mut creating = pool.begin().await.unwrap();
    let invite = new_invite(team.id, alice.id);
    let mut waiting = pin!(invites::create(&mut creating, &invite));

    let early = timeout(Duration::from_millis(200), &mut waiting).await;
    assert!(early.is_err(), "the invite did not wait");

    // The invite waits for the team holding nothing of it, so this does not deadlock.
    demote(&mut demoting, team.id, alice.id).await;
    demoting.commit().await.unwrap();
    let refused = timeout(Duration::from_secs(5), waiting).await.unwrap();
    assert_eq!(refused.unwrap(), None);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_invite_waits_for_a_demotion_without_the_team_lock(pool: PgPool) {
    let (alice, team) = owned_team(&pool).await;
    let mut demoting = pool.begin().await.unwrap();
    demote(&mut demoting, team.id, alice.id).await;
    let mut creating = pool.begin().await.unwrap();
    let invite = new_invite(team.id, alice.id);
    let mut waiting = pin!(invites::create(&mut creating, &invite));

    // It waits for the membership itself.
    let early = timeout(Duration::from_millis(200), &mut waiting).await;
    assert!(early.is_err(), "the invite did not wait");

    demoting.commit().await.unwrap();
    let refused = timeout(Duration::from_secs(5), waiting).await.unwrap();
    assert_eq!(refused.unwrap(), None);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_demotion_waits_for_an_invite_under_way_and_then_sees_it(pool: PgPool) {
    let (alice, team) = owned_team(&pool).await;
    let mut creating = pool.begin().await.unwrap();
    let invite = new_invite(team.id, alice.id);
    assert!(
        invites::create(&mut creating, &invite)
            .await
            .unwrap()
            .is_some()
    );
    let mut demoting = pool.begin().await.unwrap();

    {
        let mut waiting = pin!(teams::lock(&mut demoting, team.id));
        let early = timeout(Duration::from_millis(200), &mut waiting).await;
        assert!(early.is_err(), "the demotion did not wait");

        creating.commit().await.unwrap();
        let locked = timeout(Duration::from_secs(5), waiting).await.unwrap();
        assert!(locked.unwrap());
    }

    let revoked =
        invites::revoke_open_by_creator(&mut demoting, alice.id, Some(team.id), now()).await;
    assert_eq!(revoked.unwrap(), [(invite.id, team.id)]);
}
