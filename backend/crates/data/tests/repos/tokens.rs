//! The gateway tokens repository.

use std::pin::pin;
use std::time::Duration;

use axon_core::{GatewayTokenId, SystemIdGenerator, UserId, UserRole, UserStatus};
use axon_data::tokens::{self, LiveToken, NewToken, TokenRow};
use axon_data::users::{self, UserRow};
use axon_data::{DataError, LOCAL_ISSUER};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::time::timeout;

use crate::support;

const SECOND: Duration = Duration::from_secs(1);
const PREFIX: &str = "axon_1234567";

fn now() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap()
}

fn id() -> GatewayTokenId {
    GatewayTokenId::generate(&SystemIdGenerator)
}

async fn active(pool: &PgPool, name: &str) -> UserRow {
    support::user(pool, name, UserRole::Member, UserStatus::Active).await
}

/// A token of `user` named `token`, whose hash is 32 times `hash[0]`.
fn new_token(user: UserId, hash: &[u8; 32], expires_at: Option<OffsetDateTime>) -> NewToken<'_> {
    NewToken {
        id: id(),
        user_id: user,
        name: "token",
        prefix: PREFIX,
        hash,
        expires_at,
    }
}

/// `insert_capped` in a transaction of its own, committed.
async fn try_insert(
    pool: &PgPool,
    token: &NewToken<'_>,
    cap: i64,
    at: OffsetDateTime,
) -> Result<Option<TokenRow>, DataError> {
    let mut tx = pool.begin().await.unwrap();
    let row = tokens::insert_capped(&mut tx, token, cap, at).await?;
    tx.commit().await.unwrap();
    Ok(row)
}

/// Inserts a token of `user`, far below any cap.
async fn insert(
    pool: &PgPool,
    user: UserId,
    hash: u8,
    expires_at: Option<OffsetDateTime>,
) -> TokenRow {
    let hash = [hash; 32];
    try_insert(pool, &new_token(user, &hash, expires_at), 1000, now())
        .await
        .unwrap()
        .unwrap()
}

async fn list(pool: &PgPool, user: UserId) -> Vec<TokenRow> {
    let mut connection = pool.acquire().await.unwrap();
    tokens::list_for_user(&mut connection, user).await.unwrap()
}

async fn revoke(pool: &PgPool, user: UserId, id: GatewayTokenId) -> bool {
    let mut connection = pool.acquire().await.unwrap();
    tokens::revoke(&mut connection, user, id, now())
        .await
        .unwrap()
}

async fn find(pool: &PgPool, hash: u8, at: OffsetDateTime) -> Option<LiveToken> {
    let mut connection = pool.acquire().await.unwrap();
    tokens::find_live_by_hash(&mut connection, &[hash; 32], at)
        .await
        .unwrap()
}

async fn touch(pool: &PgPool, id: GatewayTokenId, at: OffsetDateTime) -> bool {
    let mut connection = pool.acquire().await.unwrap();
    tokens::touch(&mut connection, id, at).await.unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn insert_list_and_revoke(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let bob = active(&pool, "bob").await;
    let new = new_token(ada.id, &[1; 32], None);

    let row = try_insert(&pool, &new, 50, now()).await.unwrap().unwrap();

    // The literal is exhaustive: a row has no hash.
    assert_eq!(
        row,
        TokenRow {
            id: new.id,
            user_id: ada.id,
            name: "token".to_owned(),
            prefix: PREFIX.to_owned(),
            expires_at: None,
            last_used_at: None,
            revoked_at: None,
            created_at: row.created_at,
        }
    );
    // An expired token stays listed, and the newest comes first.
    let expired = insert(&pool, ada.id, 2, Some(now() - SECOND)).await;
    insert(&pool, bob.id, 3, None).await;
    assert_eq!(list(&pool, ada.id).await, [expired.clone(), row.clone()]);

    assert!(!revoke(&pool, bob.id, row.id).await);
    assert_eq!(list(&pool, ada.id).await.len(), 2);
    assert!(revoke(&pool, ada.id, row.id).await);
    assert!(!revoke(&pool, ada.id, row.id).await);
    assert_eq!(list(&pool, ada.id).await, [expired]);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn find_live_by_hash_honors_revocation_and_expiry(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let local = support::local_admin(&pool).await;
    let lasting = insert(&pool, ada.id, 1, None).await;
    let expiring = insert(&pool, local.id, 2, Some(now())).await;
    let live = LiveToken {
        id: lasting.id,
        user_id: ada.id,
        owner_issuer: ada.issuer.clone(),
    };

    assert_eq!(find(&pool, 1, now()).await, Some(live));
    assert_eq!(find(&pool, 3, now()).await, None);
    assert!(revoke(&pool, ada.id, lasting.id).await);
    assert_eq!(find(&pool, 1, now()).await, None);

    assert_eq!(find(&pool, 2, now()).await, None);
    assert_eq!(
        find(&pool, 2, now() - SECOND).await,
        Some(LiveToken {
            id: expiring.id,
            user_id: local.id,
            owner_issuer: LOCAL_ISSUER.to_owned(),
        })
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn cap_counts_only_live_tokens(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let bob = active(&pool, "bob").await;
    let first = insert(&pool, ada.id, 1, None).await;
    insert(&pool, ada.id, 2, Some(now() + 10 * SECOND)).await;
    insert(&pool, ada.id, 3, None).await;
    let fourth = new_token(ada.id, &[4; 32], None);

    assert_eq!(try_insert(&pool, &fourth, 3, now()).await.unwrap(), None);
    assert_eq!(list(&pool, ada.id).await.len(), 3);
    // Another user's cap is its own.
    let other = new_token(bob.id, &[5; 32], None);
    assert!(try_insert(&pool, &other, 3, now()).await.unwrap().is_some());

    assert!(revoke(&pool, ada.id, first.id).await);
    assert!(
        try_insert(&pool, &fourth, 3, now())
            .await
            .unwrap()
            .is_some()
    );

    let fifth = new_token(ada.id, &[6; 32], None);
    assert_eq!(try_insert(&pool, &fifth, 3, now()).await.unwrap(), None);
    let later = now() + 10 * SECOND;
    assert!(try_insert(&pool, &fifth, 3, later).await.unwrap().is_some());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn cap_holds_under_concurrent_inserts(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    for hash in 0..49 {
        insert(&pool, ada.id, hash, None).await;
    }
    let one = new_token(ada.id, &[100; 32], None);
    let other = new_token(ada.id, &[101; 32], None);
    let mut first = pool.begin().await.unwrap();
    let mut second = pool.begin().await.unwrap();
    let inserted = tokens::insert_capped(&mut first, &one, 50, now())
        .await
        .unwrap();
    assert!(inserted.is_some());

    {
        let mut waiting = pin!(tokens::insert_capped(&mut second, &other, 50, now()));
        let early = timeout(Duration::from_millis(200), &mut waiting).await;
        assert!(early.is_err(), "the second insert did not wait");

        first.commit().await.unwrap();
        let refused = timeout(Duration::from_secs(5), waiting).await.unwrap();
        assert_eq!(refused.unwrap(), None);
    }
    second.commit().await.unwrap();

    assert_eq!(list(&pool, ada.id).await.len(), 50);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn touch_writes_at_most_once_a_minute(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let token = insert(&pool, ada.id, 1, None).await;

    assert!(touch(&pool, token.id, now()).await);
    assert!(!touch(&pool, token.id, now() + 59 * SECOND).await);
    assert!(!touch(&pool, token.id, now() + 60 * SECOND).await);
    assert_eq!(list(&pool, ada.id).await[0].last_used_at, Some(now()));
    assert!(touch(&pool, token.id, now() + 61 * SECOND).await);
    assert_eq!(
        list(&pool, ada.id).await[0].last_used_at,
        Some(now() + 61 * SECOND)
    );
    assert!(!touch(&pool, id(), now()).await);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn deleting_the_user_deletes_the_tokens(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let bob = active(&pool, "bob").await;
    insert(&pool, ada.id, 1, None).await;
    let kept = insert(&pool, bob.id, 2, None).await;
    let mut tx = pool.begin().await.unwrap();

    assert!(users::delete(&mut tx, ada.id).await.unwrap());
    tx.commit().await.unwrap();

    assert_eq!(list(&pool, ada.id).await, []);
    assert_eq!(find(&pool, 1, now()).await, None);
    assert_eq!(list(&pool, bob.id).await, [kept]);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn errors_never_show_row_values(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let hash = [0xab; 32];
    let name = "leaked-name-".repeat(9)[..101].to_owned();
    let too_long = NewToken {
        name: &name,
        ..new_token(ada.id, &hash, None)
    };
    let refused_row = try_insert(&pool, &too_long, 50, now()).await.unwrap_err();

    insert(&pool, ada.id, 0xab, None).await;
    let reused = new_token(ada.id, &hash, None);
    let refused_key = try_insert(&pool, &reused, 50, now()).await.unwrap_err();

    for (error, code, constraint) in [
        (refused_row, "23514", "gateway_tokens_name_check"),
        (refused_key, "23505", "gateway_tokens_hash_key"),
    ] {
        assert_eq!(error.to_string(), "database query failed");
        let said = support::everything_said(&error);
        for expected in [code, constraint] {
            assert!(said.iter().any(|text| text.contains(expected)), "{said:?}");
        }
        // Postgres cuts a long field of a failing row short, so only the start of each value is
        // looked for: the hash as `\x` and lowercase hex, without the `\x` that `Debug` escapes.
        assert!(
            said.iter().all(|text| !text.contains("abababab")),
            "an error quotes the hash"
        );
        assert!(
            said.iter().all(|text| !text.contains("leaked-name")),
            "an error quotes the name"
        );
    }
}
