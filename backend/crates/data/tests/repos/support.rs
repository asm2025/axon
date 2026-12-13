//! What the repository tests share.

use std::error::Error;

use axon_core::{SystemIdGenerator, TeamId, TeamInviteId, UserId, UserRole, UserStatus};
use axon_data::invites::{self, InviteRow, NewInvite};
use axon_data::teams::{self, TeamRow};
use axon_data::users::{self, NewUser, Profile, UserRow};
use sqlx::PgPool;
use time::OffsetDateTime;

/// A user to insert: issuer `https://issuer.test`, subject and display name `name`, email
/// `<name>@example.test`.
pub fn new_user(name: &str, role: UserRole, status: UserStatus) -> NewUser {
    NewUser {
        id: UserId::generate(&SystemIdGenerator),
        issuer: "https://issuer.test".to_owned(),
        subject: name.to_owned(),
        profile: Profile {
            email: Some(format!("{name}@example.test")),
            email_verified: false,
            display_name: name.to_owned(),
        },
        role,
        status,
    }
}

/// Inserts `user` and commits.
pub async fn insert(pool: &PgPool, user: &NewUser) -> UserRow {
    let mut tx = pool.begin().await.unwrap();
    let row = users::insert(&mut tx, user).await.unwrap().unwrap();
    tx.commit().await.unwrap();
    row
}

/// Inserts the user [`new_user`] makes and commits.
pub async fn user(pool: &PgPool, name: &str, role: UserRole, status: UserStatus) -> UserRow {
    insert(pool, &new_user(name, role, status)).await
}

/// Sets the status of the user `id` and commits.
pub async fn set_status(pool: &PgPool, id: UserId, status: UserStatus) -> Option<UserRow> {
    let mut tx = pool.begin().await.unwrap();
    let row = users::set_status(&mut tx, id, status).await.unwrap();
    tx.commit().await.unwrap();
    row
}

/// The local admin of `api_key` mode, committed.
pub async fn local_admin(pool: &PgPool) -> UserRow {
    let mut tx = pool.begin().await.unwrap();
    let row = users::ensure_local_admin(&mut tx, UserId::generate(&SystemIdGenerator))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    row
}

/// Creates a team that `creator` owns and commits.
pub async fn team(pool: &PgPool, name: &str, creator: UserId) -> TeamRow {
    let mut tx = pool.begin().await.unwrap();
    let id = TeamId::generate(&SystemIdGenerator);
    let row = teams::create(&mut tx, id, name, creator).await.unwrap();
    tx.commit().await.unwrap();
    row
}

/// Creates an invite without an email, whose code hash is 32 times `code`, and commits. `creator`
/// must own `team`.
pub async fn invite(
    pool: &PgPool,
    team: TeamId,
    creator: UserId,
    code: u8,
    expires_at: OffsetDateTime,
) -> InviteRow {
    let mut tx = pool.begin().await.unwrap();
    let invite = NewInvite {
        id: TeamInviteId::generate(&SystemIdGenerator),
        team_id: team,
        code_hash: &[code; 32],
        email: None,
        created_by: creator,
        expires_at,
    };
    let row = invites::create(&mut tx, &invite).await.unwrap().unwrap();
    tx.commit().await.unwrap();
    row
}

/// Every text an error gives: its own `Display` and `Debug`, and those of each `source`.
pub fn everything_said(error: &dyn Error) -> Vec<String> {
    let mut said = Vec::new();
    let mut next = Some(error);
    while let Some(error) = next {
        said.push(error.to_string());
        said.push(format!("{error:?}"));
        next = error.source();
    }
    said
}
