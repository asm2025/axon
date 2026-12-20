//! Sessions against the in-process router and the test issuer: refresh and rotation, the local
//! key, the mode switch, and the authorization code flow with PKCE.

use std::collections::BTreeMap;
use std::sync::Arc;

use axon_api::testkit::{AuthMode, LOCAL_KEY, TestOptions};
use axon_client::{ClientError, ClientKind, MemoryStore, OidcClient, Session, TokenStore};
use axon_core::ManualClock;
use axon_core::wire::{ErrorCode, UserRole, UserStatus};
use axon_http::{StatusCode, Url};
use secrecy::SecretString;
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::support::{api_key_session, prepare_sign_in, serve, signed_in};

/// The lifetime of an access token `TestIssuer` mints, in seconds. The issuer's own constant
/// (`LIFETIME` in `axon-auth`'s testkit) is not public.
const TOKEN_LIFETIME_SECS: i64 = 300;
/// A time one second past the token's expiry, when the session must refresh.
const PAST_EXPIRY_SECS: i64 = TOKEN_LIFETIME_SECS + 1;

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn an_expired_session_refreshes_against_the_server(pool: PgPool) {
    let served = serve(pool, TestOptions::default()).await;
    let session = signed_in(&served, "alice", None).await;
    let clock = ManualClock::new(OffsetDateTime::now_utc());
    let session = session.with_clock(Arc::new(clock.clone()));
    clock.advance(time::Duration::seconds(PAST_EXPIRY_SECS));

    let me = session.me().await.unwrap();

    assert_eq!(me.user.display_name, "alice");
    assert_eq!(served.app.issuer.refresh_tokens_accepted().len(), 1);
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn two_sessions_rotate_once_against_the_issuer(pool: PgPool) {
    let served = serve(pool, TestOptions::default()).await;
    let signed = signed_in(&served, "alice", None).await;
    let store = signed.store().clone();
    let clock = ManualClock::new(OffsetDateTime::now_utc());
    clock.advance(time::Duration::seconds(PAST_EXPIRY_SECS));
    let first = Session::new(served.client.clone(), store.clone(), ClientKind::Cli)
        .with_clock(Arc::new(clock.clone()));
    let second =
        Session::new(served.client.clone(), store, ClientKind::Cli).with_clock(Arc::new(clock));

    let (first_me, second_me) = tokio::join!(first.me(), second.me());

    first_me.unwrap();
    second_me.unwrap();
    assert_eq!(served.app.issuer.refresh_tokens_accepted().len(), 1);
    assert_eq!(served.app.issuer.refresh_reuse_attempts(), 0);
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn api_key_mode_uses_the_local_key(pool: PgPool) {
    let served = serve(
        pool.clone(),
        TestOptions {
            mode: AuthMode::ApiKey,
            ..TestOptions::default()
        },
    )
    .await;
    let session = api_key_session(&served).await;

    let me = session.me().await.unwrap();
    assert_eq!(me.user.display_name, "Local admin");
    assert_eq!(me.user.role, UserRole::Admin);
    assert_eq!(me.user.status, UserStatus::Active);

    let wrong = format!("{}x", &LOCAL_KEY[..LOCAL_KEY.len() - 1]);
    assert_eq!(wrong.len(), LOCAL_KEY.len());
    assert_ne!(wrong, LOCAL_KEY);
    let rejected = Session::new(
        served.client.clone(),
        MemoryStore::default(),
        ClientKind::Cli,
    );
    rejected
        .sign_in_with_api_key(SecretString::from(wrong))
        .await
        .unwrap();
    let error = rejected.me().await.unwrap_err();
    let ClientError::Api(api) = &error else {
        panic!("expected an API error, got {error:?}");
    };
    assert_eq!(api.status, StatusCode::UNAUTHORIZED);
    assert_eq!(api.problem.code, ErrorCode::Unauthenticated);

    // In oidc mode the server refuses the local key with 403 gateway_token_not_allowed, which the
    // session turns into NotSignedIn and clears the store.
    let served = serve(pool, TestOptions::default()).await;
    let session = Session::new(
        served.client.clone(),
        MemoryStore::default(),
        ClientKind::Cli,
    );
    session
        .sign_in_with_api_key(SecretString::from(LOCAL_KEY))
        .await
        .unwrap();
    let error = session.me().await.unwrap_err();
    assert!(matches!(error, ClientError::NotSignedIn), "{error:?}");
    assert!(session.store().load().await.unwrap().is_none());
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn pkce_sign_in_reaches_me(pool: PgPool) {
    let served = serve(pool, TestOptions::default()).await;
    prepare_sign_in(&served, "pat", None);
    let oidc = OidcClient::discover(&served.client, ClientKind::App)
        .await
        .unwrap();
    let redirect = Url::parse("http://127.0.0.1:43210/auth/callback").unwrap();
    let start = oidc.pkce(&redirect).unwrap();
    let params: BTreeMap<String, String> = start
        .url
        .query_pairs()
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect();
    assert_eq!(params["code_challenge_method"], "S256");
    let code = served.app.issuer.authorization_code(
        "pat",
        "axon-test-app",
        redirect.as_str(),
        &params["code_challenge"],
    );
    let tokens = start
        .pending
        .exchange(&code, &params["state"])
        .await
        .unwrap();
    let session = Session::new(
        served.client.clone(),
        MemoryStore::default(),
        ClientKind::App,
    );
    session.sign_in_with_tokens(tokens).await.unwrap();

    let me = session.me().await.unwrap();

    assert_eq!(me.user.display_name, "pat");
    assert_eq!(me.user.status, UserStatus::Pending);
}
