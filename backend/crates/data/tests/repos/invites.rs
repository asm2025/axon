//! The team invites repository.

use std::pin::pin;
use std::time::Duration;

use axon_core::{SystemIdGenerator, TeamId, TeamInviteId, UserId, UserRole, UserStatus};
use axon_data::invites::{self, InviteRow, NewInvite, OpenInvite};
use axon_data::teams::TeamRow;
use axon_data::users::UserRow;
use sqlx::PgPool;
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
    let mut connection = pool.acquire().await.unwrap();

    let row = invites::create(&mut connection, &new).await.unwrap();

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
