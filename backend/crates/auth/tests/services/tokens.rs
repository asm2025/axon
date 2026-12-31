//! Gateway tokens: the service, and how `Authenticator` takes them. The deployments here are in
//! `oidc` mode on `https://issuer.test`, the issuer of `support::user`'s rows: with the test
//! issuer's URL, every token of a fixture user would be of another mode.

use std::sync::Arc;
use std::time::Duration;

use axon_auth::codes::{GATEWAY_TOKEN_PREFIX, has_gateway_shape, hash_secret};
use axon_auth::testkit::{LOCAL_KEY, TestIssuer, bridge_log_records, capture_logs, t0};
use axon_auth::{
    AuthError, MAX_LIVE_TOKENS, Principal, RouteGroup, ServiceError, Teams, Tokens,
    Unauthenticated, spawn_listener,
};
use axon_core::{GatewayTokenId, OwnerScope, TeamId, TeamRole, UserId, UserRole, UserStatus};
use axon_data::user_changes::UserChanges;
use axon_data::users::{self, NewUser, Profile, UserRow};
use secrecy::{ExposeSecret as _, SecretString};
use serde_json::json;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use time::OffsetDateTime;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

use crate::support::{self, Started, start_api_key, start_oidc, start_oidc_on};

fn expose(secret: &SecretString) -> &str {
    secret.expose_secret()
}

fn refused(result: &Result<Principal, AuthError>, why: Unauthenticated) -> bool {
    matches!(result, Err(AuthError::Unauthenticated(reason)) if *reason == why)
}

async fn member(pool: &PgPool, name: &str, status: UserStatus) -> (UserRow, Principal) {
    let user = support::user(pool, name, UserRole::Member, status).await;
    let principal = Principal::from(&user);
    (user, principal)
}

async fn set_status(pool: &PgPool, id: UserId, status: UserStatus) {
    let mut tx = pool.begin().await.unwrap();
    users::set_status(&mut tx, id, status)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
}

async fn token_rows(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM gateway_tokens")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn created_once_and_only_the_hash_stored(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let (_, principal) = member(&pool, "alice", UserStatus::Active).await;
    let tokens = Tokens::new(started.ctx.clone());

    let created = tokens.create(&principal, "ci", None, None).await.unwrap();

    let token = expose(&created.token);
    assert!(has_gateway_shape(token));
    assert_eq!(created.row.prefix, token[..12]);
    let stored: Vec<u8> = sqlx::query_scalar("SELECT hash FROM gateway_tokens WHERE id = $1")
        .bind(created.row.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stored, hash_secret(token).unwrap());
    // No column of the row, and nothing the audit log keeps, holds the token. The prefix is in the
    // row, so the search does look at it.
    let row: String = sqlx::query_scalar("SELECT row_to_json(t)::text FROM gateway_tokens t")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(row.contains(&created.row.prefix), "{row}");
    assert!(!row.contains(token), "{row}");
    let audit: String =
        sqlx::query_scalar("SELECT string_agg(row_to_json(a)::text, ' ') FROM audit_log a")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(audit.contains("gateway_token_created"), "{audit}");
    assert!(!audit.contains(token), "{audit}");
    // `TokenRow` has no hash field, which is what keeps a list from showing one (a type-level
    // fact, checked by the compiler where the fields are named below).
    let listed = tokens.list(&principal).await.unwrap();
    assert_eq!(listed.len(), 1);
    let axon_data::tokens::TokenRow {
        id,
        user_id,
        name,
        prefix,
        ..
    } = &listed[0];
    assert_eq!(*id, created.row.id);
    assert_eq!(*user_id, principal.user_id);
    assert_eq!(name, "ci");
    assert_eq!(prefix, &created.row.prefix);
    assert!(format!("{created:?}").contains("[REDACTED]"));
    assert!(!format!("{created:?}").contains(token));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn refused_on_api_accepted_on_gateway(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let (_, principal) = member(&pool, "alice", UserStatus::Active).await;
    let created = Tokens::new(started.ctx.clone())
        .create(&principal, "ci", None, None)
        .await
        .unwrap();
    let token = expose(&created.token);

    let on_api = started.call(token, RouteGroup::Api).await;
    let on_gateway = started.call(token, RouteGroup::Gateway).await.unwrap();

    assert!(
        matches!(on_api, Err(AuthError::GatewayTokenNotAllowed)),
        "{on_api:?}"
    );
    assert_eq!(on_gateway, principal);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn revoked_and_expired_tokens_fail_at_once(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let (_, principal) = member(&pool, "alice", UserStatus::Active).await;
    let tokens = Tokens::new(started.ctx.clone());
    let revoked = tokens
        .create(&principal, "revoked", None, None)
        .await
        .unwrap();
    let expiring = tokens
        .create(
            &principal,
            "expiring",
            None,
            Some(t0() + time::Duration::minutes(1)),
        )
        .await
        .unwrap();
    let (revoked_token, expiring_token) = (expose(&revoked.token), expose(&expiring.token));
    assert!(
        started
            .call(revoked_token, RouteGroup::Gateway)
            .await
            .is_ok()
    );
    assert!(
        started
            .call(expiring_token, RouteGroup::Gateway)
            .await
            .is_ok()
    );

    tokens.revoke(&principal, revoked.row.id).await.unwrap();
    let after_revoke = started.call(revoked_token, RouteGroup::Gateway).await;
    started
        .clock
        .advance(time::Duration::minutes(1) - time::Duration::SECOND);
    let almost = started.call(expiring_token, RouteGroup::Gateway).await;
    started.clock.advance(time::Duration::SECOND);
    let at_expiry = started.call(expiring_token, RouteGroup::Gateway).await;

    assert!(
        refused(&after_revoke, Unauthenticated::UnknownToken),
        "{after_revoke:?}"
    );
    assert!(almost.is_ok(), "{almost:?}");
    assert!(
        refused(&at_expiry, Unauthenticated::UnknownToken),
        "{at_expiry:?}"
    );
    // Revoking twice, or someone else's token, finds nothing.
    let again = tokens.revoke(&principal, revoked.row.id).await;
    assert!(matches!(again, Err(ServiceError::NotFound)), "{again:?}");
    let (_, other) = member(&pool, "bob", UserStatus::Active).await;
    let theirs = tokens.revoke(&other, expiring.row.id).await;
    assert!(matches!(theirs, Err(ServiceError::NotFound)), "{theirs:?}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_disabled_owner_fails_at_once(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let (user, principal) = member(&pool, "alice", UserStatus::Active).await;
    let token = Tokens::new(started.ctx.clone())
        .create(&principal, "ci", None, None)
        .await
        .unwrap()
        .token;
    let token = expose(&token);
    let listener = spawn_listener(
        UserChanges::listen(&pool).await.unwrap(),
        Arc::clone(&started.cache),
    );
    // The owner is cached, so that only the listener can make the next call see the change.
    assert!(started.call(token, RouteGroup::Gateway).await.is_ok());
    assert_eq!(started.cache.len(), 1);

    set_status(&pool, user.id, UserStatus::Disabled).await;

    let outcome = timeout(Duration::from_secs(5), async {
        loop {
            if let Err(error) = started.call(token, RouteGroup::Gateway).await {
                return error;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the token still worked after 5 s");
    assert!(matches!(outcome, AuthError::AccountDisabled), "{outcome:?}");
    listener.stop().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_oidc_users_token_is_refused_in_api_key_mode(pool: PgPool) {
    let oidc = start_oidc(&pool).await;
    let (_, principal) = member(&pool, "alice", UserStatus::Active).await;
    let token = Tokens::new(oidc.ctx.clone())
        .create(&principal, "ci", None, None)
        .await
        .unwrap()
        .token;
    assert!(oidc.call(expose(&token), RouteGroup::Gateway).await.is_ok());

    let api_key = start_api_key(&pool).await;
    let refusal = api_key.call(expose(&token), RouteGroup::Gateway).await;

    assert!(refused(&refusal, Unauthenticated::WrongMode), "{refusal:?}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_local_users_token_is_refused_in_oidc_mode(pool: PgPool) {
    // The local user exists once an `api_key` deployment has started on this database.
    let api_key = start_api_key(&pool).await;
    let local = api_key.call(LOCAL_KEY, RouteGroup::Api).await.unwrap();
    let token = support::grant_token(&pool, local.user_id).await;
    assert!(
        api_key
            .call(expose(&token), RouteGroup::Gateway)
            .await
            .is_ok()
    );

    let oidc = start_oidc(&pool).await;
    let refusal = oidc.call(expose(&token), RouteGroup::Gateway).await;

    assert!(refused(&refusal, Unauthenticated::WrongMode), "{refusal:?}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_disabled_or_pending_owners_token_is_not_touched(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let (_, pending) = member(&pool, "pending", UserStatus::Pending).await;
    let (_, disabled) = member(&pool, "disabled", UserStatus::Disabled).await;
    let (_, active) = member(&pool, "active", UserStatus::Active).await;
    let pending_token = support::grant_token(&pool, pending.user_id).await;
    let disabled_token = support::grant_token(&pool, disabled.user_id).await;
    let active_token = support::grant_token(&pool, active.user_id).await;

    let pending_result = started
        .call(expose(&pending_token), RouteGroup::Gateway)
        .await;
    let disabled_result = started
        .call(expose(&disabled_token), RouteGroup::Gateway)
        .await;
    let active_result = started
        .call(expose(&active_token), RouteGroup::Gateway)
        .await;

    assert!(matches!(pending_result, Err(AuthError::AccountPending)));
    assert!(matches!(disabled_result, Err(AuthError::AccountDisabled)));
    assert!(active_result.is_ok());
    let used: Vec<(String, Option<OffsetDateTime>)> = sqlx::query_as(
        "SELECT u.subject, t.last_used_at FROM gateway_tokens t
         JOIN users u ON u.id = t.user_id ORDER BY u.subject",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    // The use of the active owner's token is recorded, so that this check can fail.
    assert_eq!(
        used,
        [
            ("active".to_owned(), Some(t0())),
            ("disabled".to_owned(), None),
            ("pending".to_owned(), None),
        ]
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_cap_is_fifty(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let (_, principal) = member(&pool, "alice", UserStatus::Active).await;
    let tokens = Tokens::new(started.ctx.clone());
    assert_eq!(MAX_LIVE_TOKENS, 50);
    let mut first = None;
    for number in 0..50 {
        let created = tokens
            .create(&principal, &format!("token {number}"), None, None)
            .await
            .unwrap();
        first.get_or_insert(created.row.id);
    }

    let over = tokens.create(&principal, "one too many", None, None).await;
    assert!(
        matches!(over, Err(ServiceError::TokenLimitReached)),
        "{over:?}"
    );
    assert_eq!(token_rows(&pool).await, 50);

    tokens.revoke(&principal, first.unwrap()).await.unwrap();
    tokens
        .create(&principal, "after a revoke", None, None)
        .await
        .unwrap();
    assert_eq!(tokens.list(&principal).await.unwrap().len(), 50);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn pending_users_cannot_create(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let tokens = Tokens::new(started.ctx.clone());
    let (_, pending) = member(&pool, "pending", UserStatus::Pending).await;
    let (_, disabled) = member(&pool, "disabled", UserStatus::Disabled).await;
    let id = GatewayTokenId::generate(&axon_core::SystemIdGenerator);

    let create = tokens.create(&pending, "ci", None, None).await;
    assert!(
        matches!(create, Err(ServiceError::AccountPending)),
        "{create:?}"
    );
    let list = tokens.list(&pending).await;
    assert!(
        matches!(list, Err(ServiceError::AccountPending)),
        "{list:?}"
    );
    let revoke = tokens.revoke(&pending, id).await;
    assert!(
        matches!(revoke, Err(ServiceError::AccountPending)),
        "{revoke:?}"
    );
    let create = tokens.create(&disabled, "ci", None, None).await;
    assert!(
        matches!(create, Err(ServiceError::AccountDisabled)),
        "{create:?}"
    );
    assert_eq!(token_rows(&pool).await, 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_deleted_caller_cannot_create(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let (user, principal) = member(&pool, "alice", UserStatus::Active).await;
    let mut tx = pool.begin().await.unwrap();
    users::delete(&mut tx, user.id, t0())
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();

    let result = Tokens::new(started.ctx.clone())
        .create(&principal, "ci", None, None)
        .await;

    assert!(matches!(result, Err(ServiceError::NotFound)), "{result:?}");
    assert_eq!(token_rows(&pool).await, 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn names_and_expiry_are_validated(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let (_, principal) = member(&pool, "alice", UserStatus::Active).await;
    let tokens = Tokens::new(started.ctx.clone());
    let future = Some(t0() + time::Duration::DAY);

    for (name, expires_at) in [
        ("", future),
        ("   ", future),
        (&"x".repeat(101), future),
        ("tab\there", future),
        ("line\nbreak", future),
        ("ok", Some(t0())),
        ("ok", Some(t0() - time::Duration::SECOND)),
    ] {
        let result = tokens.create(&principal, name, None, expires_at).await;
        assert!(
            matches!(result, Err(ServiceError::Validation(_))),
            "{name:?} {expires_at:?}: {result:?}"
        );
    }
    assert_eq!(token_rows(&pool).await, 0);

    let created = tokens
        .create(&principal, "  team ci  ", None, future)
        .await
        .unwrap();
    assert_eq!(created.row.name, "team ci");
    assert_eq!(created.row.expires_at, future);
    let stored: String = sqlx::query_scalar("SELECT name FROM gateway_tokens")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stored, "team ci");
    // A hundred characters, counted as characters, fit.
    tokens
        .create(&principal, &"é".repeat(100), None, None)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn last_used_at_is_written_at_most_once_a_minute(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let (_, principal) = member(&pool, "alice", UserStatus::Active).await;
    let created = Tokens::new(started.ctx.clone())
        .create(&principal, "ci", None, None)
        .await
        .unwrap();
    let token = expose(&created.token);
    assert_eq!(support::last_used(&pool, created.row.id).await, None);

    started.call(token, RouteGroup::Gateway).await.unwrap();
    assert_eq!(support::last_used(&pool, created.row.id).await, Some(t0()));

    started.clock.advance(time::Duration::seconds(59));
    started.call(token, RouteGroup::Gateway).await.unwrap();
    assert_eq!(support::last_used(&pool, created.row.id).await, Some(t0()));

    started.clock.advance(time::Duration::seconds(2));
    started.call(token, RouteGroup::Gateway).await.unwrap();
    let later = t0() + time::Duration::seconds(61);
    assert_eq!(support::last_used(&pool, created.row.id).await, Some(later));
}

/// What no credential of a request may leave behind: a panic, a query, a distinction between kinds
/// of nonsense.
fn malformed() -> Vec<String> {
    vec![
        String::new(),
        "axk_".to_owned(),
        format!("axk_{}", "a".repeat(200)),
        // The right length, but not base62.
        format!("axk_{}", "-".repeat(43)),
        "a.b.c".to_owned(),
        "x".repeat(8 * 1024),
        "pässwörd \u{1F600} 密码".to_owned(),
        format!("{GATEWAY_TOKEN_PREFIX}\u{1F600}"),
    ]
}

/// What `credential` is refused with.
fn expected(mode: &str, group: RouteGroup, credential: &str) -> Result<(), Unauthenticated> {
    let gateway_like = credential.starts_with(GATEWAY_TOKEN_PREFIX);
    match (mode, group, gateway_like) {
        ("oidc", RouteGroup::Api, true) => Ok(()),
        ("api_key", RouteGroup::Api, _) => Err(Unauthenticated::WrongKey),
        ("api_key", RouteGroup::Gateway, false) => Err(Unauthenticated::WrongMode),
        _ => Err(Unauthenticated::Malformed),
    }
}

async fn assert_one_answer(oidc: &Started, api_key: &Started, when: &str) {
    for credential in malformed() {
        for group in [RouteGroup::Api, RouteGroup::Gateway] {
            for (mode, started) in [("oidc", oidc), ("api_key", api_key)] {
                let result = started.call(&credential, group).await;
                let shown: String = credential.chars().take(8).collect();
                match expected(mode, group, &credential) {
                    Ok(()) => assert!(
                        matches!(result, Err(AuthError::GatewayTokenNotAllowed)),
                        "{when} {mode} {group:?} {shown:?}: {result:?}"
                    ),
                    Err(why) => assert!(
                        refused(&result, why),
                        "{when} {mode} {group:?} {shown:?}: {result:?}"
                    ),
                }
            }
        }
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn malformed_credentials_get_one_answer(pool: PgPool) {
    let oidc = start_oidc(&pool).await;
    let api_key = start_api_key(&pool).await;
    let users_before: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();

    assert_one_answer(&oidc, &api_key, "open pool").await;
    // Nothing of the above needs the database: with it gone, the answers are the same.
    pool.close().await;
    assert_one_answer(&oidc, &api_key, "closed pool").await;

    // The closed pool is a real one: a credential that does need a query cannot be answered.
    let shaped = format!("{GATEWAY_TOKEN_PREFIX}{}", "a".repeat(43));
    let result = oidc.call(&shaped, RouteGroup::Gateway).await;
    assert!(
        matches!(result, Err(AuthError::Unavailable | AuthError::Internal(_))),
        "{result:?}"
    );
    let pool = sqlx::postgres::PgPoolOptions::new()
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let users_after: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(users_after, users_before);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_well_shaped_unknown_token_is_unknown(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let shaped = format!("{GATEWAY_TOKEN_PREFIX}{}", "a".repeat(43));

    let result = started.call(&shaped, RouteGroup::Gateway).await;

    assert!(
        refused(&result, Unauthenticated::UnknownToken),
        "{result:?}"
    );
}

/// A user of the test issuer, stored directly.
async fn issuer_user(pool: &PgPool, issuer: &TestIssuer, subject: &str) -> UserRow {
    let new = NewUser {
        id: UserId::generate(&axon_core::SystemIdGenerator),
        issuer: issuer.issuer(),
        subject: subject.to_owned(),
        profile: Profile {
            email: Some(format!("{subject}@example.test")),
            email_verified: true,
            display_name: subject.to_owned(),
        },
        role: UserRole::Member,
        status: UserStatus::Active,
    };
    let mut tx = pool.begin().await.unwrap();
    let row = users::insert(&mut tx, &new).await.unwrap().unwrap();
    tx.commit().await.unwrap();
    row
}

/// Every piece of `secret` a log line could carry: the whole of it, and each part of a JWT.
fn pieces(secret: &str) -> Vec<&str> {
    let mut pieces = vec![secret];
    if let Some(body) = secret.strip_prefix(GATEWAY_TOKEN_PREFIX) {
        pieces.push(body);
    } else if secret.matches('.').count() == 2 {
        // The header is the same for every token of a key, the claims and the signature are not.
        pieces.extend(secret.split('.').skip(1));
    }
    pieces
}

fn assert_no_secret(output: &str, secrets: &[(&str, String)]) {
    for (what, secret) in secrets {
        for piece in pieces(secret) {
            assert_ne!(piece, "");
            assert!(!output.contains(piece), "the logs show the {what}");
        }
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn logs_never_show_credentials(pool: PgPool) {
    bridge_log_records();
    let (logs, _guard) = capture_logs();
    let issuer = TestIssuer::start().await.unwrap();
    let mut secrets: Vec<(&str, String)> = Vec::new();

    // `oidc` mode: a bad JWT, a bad gateway token, a good one, a made one.
    let oidc = start_oidc_on(&pool, &issuer).await;
    let alice = issuer_user(&pool, &issuer, "alice").await;
    let good = support::grant_token(&pool, alice.id).await;
    let good = expose(&good).to_owned();
    let bad_jwt = {
        let jwt = issuer.token("alice").sign().unwrap();
        let (rest, last) = jwt.split_at(jwt.len() - 1);
        format!("{rest}{}", if last == "A" { "Q" } else { "A" })
    };
    let bad_token = format!(
        "{GATEWAY_TOKEN_PREFIX}{}",
        "Zz9".repeat(15)[..43].to_owned()
    );
    assert!(has_gateway_shape(&bad_token));
    secrets.push(("bad JWT", bad_jwt.clone()));
    secrets.push(("bad gateway token", bad_token.clone()));
    secrets.push(("good gateway token", good.clone()));
    for group in [RouteGroup::Api, RouteGroup::Gateway] {
        assert!(oidc.call(&bad_jwt, group).await.is_err());
        assert!(oidc.call(&bad_token, group).await.is_err());
    }
    assert!(oidc.call(&good, RouteGroup::Gateway).await.is_ok());
    let principal = Principal::from(&alice);
    let created = Tokens::new(oidc.ctx.clone())
        .create(&principal, "ci", None, None)
        .await
        .unwrap();
    let made = expose(&created.token).to_owned();
    assert!(oidc.call(&made, RouteGroup::Gateway).await.is_ok());
    secrets.push(("created gateway token", made));
    // A first sign-in whose token lacks `email`: userinfo is asked, with the access token.
    issuer.set_userinfo("bob", json!({ "sub": "bob", "email": "bob@example.test" }));
    let access_token = issuer.token("bob").sign().unwrap();
    let signed_in = oidc.call(&access_token, RouteGroup::Api).await.unwrap();
    assert_eq!(signed_in.subject, "bob");
    assert_eq!(issuer.userinfo_requests(), 1);
    secrets.push(("access token", access_token));

    // `api_key` mode: its start, the key on both groups, a wrong key of the same length.
    let api_key = start_api_key(&pool).await;
    // Alphanumeric, like the key: a wrong key of the right shape, which the gateway routes take for
    // a gateway token nobody has, not for a malformed one.
    let mut wrong = LOCAL_KEY.to_owned();
    let last = wrong.pop().unwrap();
    wrong.push(if last == 'x' { 'y' } else { 'x' });
    assert!(has_gateway_shape(&wrong));
    for group in [RouteGroup::Api, RouteGroup::Gateway] {
        assert!(api_key.call(LOCAL_KEY, group).await.is_ok());
        assert!(api_key.call(&wrong, group).await.is_err());
    }
    secrets.push(("local key", LOCAL_KEY.to_owned()));
    secrets.push(("wrong key", wrong));

    let output = logs.text();
    // The capture sees what the code does at `trace` level, and what the HTTP stack and the
    // database layer do: were it deaf, the checks below would pass for nothing.
    for expected in ["authenticate", "sqlx::query", "userinfo", "hyper_util"] {
        assert!(output.contains(expected), "the capture lacks {expected:?}");
    }
    assert_no_secret(&output, &secrets);
    // And the check itself can fail: a logged secret is found.
    tracing::trace!(secret = %secrets[0].1, "a mistake");
    let mistaken = logs.text();
    assert!(mistaken.contains(&secrets[0].1));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_user_disabled_while_a_token_is_made_is_refused(pool: PgPool) {
    let started = start_oidc(&pool).await;
    // The service gets a pool of its own, so that the call can hold a connection while it waits.
    let mut ctx = started.ctx.clone();
    ctx.pool = PgPoolOptions::new()
        .max_connections(8)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let tokens = Arc::new(Tokens::new(ctx));
    let (alice, principal) = member(&pool, "alice", UserStatus::Active).await;

    // A transaction disables the user and stays open, holding their row.
    let mut holder = pool.begin().await.unwrap();
    users::set_status(&mut holder, alice.id, UserStatus::Disabled)
        .await
        .unwrap()
        .unwrap();
    let call = {
        let (tokens, p) = (tokens.clone(), principal.clone());
        tokio::spawn(async move { tokens.create(&p, "ci", None, None).await.map(|_| ()) })
    };
    timeout(Duration::from_secs(20), async {
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_stat_activity
                 WHERE datname = current_database() AND state = 'active'
                   AND wait_event_type = 'Lock'",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            if waiting == 1 {
                return;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the call does not wait for the row");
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
    assert_eq!(token_rows(&pool).await, 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn team_token_creation_requires_active_membership_and_shares_cap(pool: PgPool) {
    let started = start_oidc(&pool).await;
    let tokens = Tokens::new(started.ctx.clone());
    let teams = Teams::new(started.ctx.clone());
    let (_, alice) = member(&pool, "alice", UserStatus::Active).await;
    let (bob_row, bob) = member(&pool, "bob", UserStatus::Active).await;
    let (carol_row, carol) = member(&pool, "carol", UserStatus::Active).await;
    let team = teams.create(&alice, "Platform").await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(
        axon_data::teams::add_member(&mut tx, team.id, bob_row.id, TeamRole::Member)
            .await
            .unwrap()
    );
    assert!(
        axon_data::teams::add_member(&mut tx, team.id, carol_row.id, TeamRole::Owner)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();

    let owner_token = tokens
        .create(&carol, "owner-ci", Some(team.id), None)
        .await
        .unwrap();
    assert_eq!(owner_token.row.team_id, Some(team.id));
    assert_eq!(owner_token.row.team_name.as_deref(), Some("Platform"));
    let created = tokens
        .create(&bob, "ci", Some(team.id), None)
        .await
        .unwrap();
    assert_eq!(created.row.team_id, Some(team.id));
    assert_eq!(created.row.team_name.as_deref(), Some("Platform"));
    let audit: (Uuid, Option<Uuid>, Option<Uuid>, Option<Uuid>) = sqlx::query_as(
        "SELECT actor_id, subject_user_id, subject_team_id, subject_id
         FROM audit_log WHERE kind = 'gateway_token_created' AND subject_id = $1",
    )
    .bind(created.row.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        audit,
        (
            bob.user_id.as_uuid(),
            Some(bob.user_id.as_uuid()),
            Some(team.id.as_uuid()),
            Some(created.row.id.as_uuid())
        )
    );

    let auth = started
        .call_auth(expose(&created.token), RouteGroup::Gateway)
        .await
        .unwrap();
    assert_eq!(auth.principal, bob);
    #[expect(
        clippy::disallowed_methods,
        reason = "tests build the expected team scope"
    )]
    let expected = OwnerScope::team(bob.actor(), team.id);
    assert_eq!(auth.token_scope, Some(expected));

    let personal = tokens.create(&bob, "personal", None, None).await.unwrap();
    let auth = started
        .call_auth(expose(&personal.token), RouteGroup::Gateway)
        .await
        .unwrap();
    assert_eq!(auth.principal, bob);
    assert_eq!(auth.token_scope, Some(OwnerScope::personal(bob.actor())));

    let issuer = TestIssuer::start().await.unwrap();
    let oidc = start_oidc_on(&pool, &issuer).await;
    let jwt = issuer.token("jwt-user").sign().unwrap();
    let signed = oidc.call_auth(&jwt, RouteGroup::Api).await.unwrap();
    assert_eq!(signed.token_scope, None);
    let api_key = start_api_key(&pool).await;
    let local = api_key.call_auth(LOCAL_KEY, RouteGroup::Api).await.unwrap();
    assert_eq!(local.token_scope, None);

    let (_, outsider) = member(&pool, "outsider", UserStatus::Active).await;
    let refused = tokens.create(&outsider, "ci", Some(team.id), None).await;
    assert!(
        matches!(refused, Err(ServiceError::NotFound)),
        "{refused:?}"
    );
    let missing = TeamId::generate(&axon_core::SystemIdGenerator);
    let refused = tokens.create(&bob, "ci", Some(missing), None).await;
    assert!(
        matches!(refused, Err(ServiceError::NotFound)),
        "{refused:?}"
    );
    let (_, pending) = member(&pool, "pending", UserStatus::Pending).await;
    let refused = tokens.create(&pending, "ci", Some(team.id), None).await;
    assert!(
        matches!(refused, Err(ServiceError::AccountPending)),
        "{refused:?}"
    );
    let (_, disabled) = member(&pool, "disabled", UserStatus::Disabled).await;
    let refused = tokens.create(&disabled, "ci", Some(team.id), None).await;
    assert!(
        matches!(refused, Err(ServiceError::AccountDisabled)),
        "{refused:?}"
    );

    // A principal cached as active, whose user is disabled in the database.
    let (dormant_row, dormant) = member(&pool, "dormant", UserStatus::Active).await;
    let mut tx = pool.begin().await.unwrap();
    axon_data::teams::add_member(&mut tx, team.id, dormant_row.id, TeamRole::Member)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let other_team = teams.create(&alice, "Other").await.unwrap();
    set_status(&pool, dormant_row.id, UserStatus::Disabled).await;
    let refused = tokens.create(&dormant, "ci", Some(team.id), None).await;
    assert!(
        matches!(refused, Err(ServiceError::AccountDisabled)),
        "{refused:?}"
    );
    let left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM gateway_tokens WHERE team_id = $1 AND user_id = $2",
    )
    .bind(team.id.as_uuid())
    .bind(dormant_row.id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
    let refused = tokens
        .create(&dormant, "ci", Some(other_team.id), None)
        .await;
    assert!(
        matches!(refused, Err(ServiceError::NotFound)),
        "{refused:?}"
    );
    let refused = tokens.create(&dormant, "ci", Some(missing), None).await;
    assert!(
        matches!(refused, Err(ServiceError::NotFound)),
        "{refused:?}"
    );

    // Personal and team tokens share the cap.
    let (capper_row, capper) = member(&pool, "capper", UserStatus::Active).await;
    let mut tx = pool.begin().await.unwrap();
    axon_data::teams::add_member(&mut tx, team.id, capper_row.id, TeamRole::Member)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    for number in 0..49 {
        tokens
            .create(&capper, &format!("personal {number}"), None, None)
            .await
            .unwrap();
    }
    tokens
        .create(&capper, "team", Some(team.id), None)
        .await
        .unwrap();
    let over = tokens
        .create(&capper, "team over", Some(team.id), None)
        .await;
    assert!(
        matches!(over, Err(ServiceError::TokenLimitReached)),
        "{over:?}"
    );

    // A team owner's list holds only their own tokens.
    let listed = tokens.list(&alice).await.unwrap();
    assert!(listed.iter().all(|row| row.user_id == alice.user_id));
    assert!(listed.iter().all(|row| row.id != created.row.id));
}
