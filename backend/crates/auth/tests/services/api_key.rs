//! `api_key` mode: the local key, the local user, and who else gets in.

use axon_auth::testkit::{LOCAL_KEY, TestIssuer, auth_settings};
use std::sync::Arc;

use axon_auth::{
    AuthError, Authenticator, Principal, PrincipalCache, RouteGroup, Teams, Tokens, Unauthenticated,
};
use axon_config::AuthMode;
use axon_core::{OwnerScope, TeamId, UserRole, UserStatus};
use axon_data::users::{self, UserRow};
use axon_data::{LOCAL_ISSUER, LOCAL_SUBJECT};
use secrecy::SecretString;
use sqlx::PgPool;

use crate::support::{self, start_api_key};

fn refused(result: &Result<axon_auth::Principal, AuthError>, why: Unauthenticated) -> bool {
    matches!(result, Err(AuthError::Unauthenticated(reason)) if *reason == why)
}

async fn local_user(pool: &PgPool) -> UserRow {
    let mut conn = pool.acquire().await.unwrap();
    users::find_by_subject(&mut conn, LOCAL_ISSUER, LOCAL_SUBJECT)
        .await
        .unwrap()
        .unwrap()
}

async fn user_count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_local_key_works_on_both_groups(pool: PgPool) {
    let started = start_api_key(&pool).await;
    let local = local_user(&pool).await;

    for group in [RouteGroup::Api, RouteGroup::Gateway] {
        let principal = started.call(LOCAL_KEY, group).await.unwrap();

        assert_eq!(principal.user_id, local.id, "{group:?}");
        assert_eq!(principal.role, UserRole::Admin);
        assert_eq!(principal.status, UserStatus::Active);
        assert_eq!(principal.issuer, LOCAL_ISSUER);
        assert_eq!(principal.subject, LOCAL_SUBJECT);
    }
    // The second call was answered from the cache.
    assert_eq!(started.cache.len(), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_wrong_key_of_the_same_length_is_refused(pool: PgPool) {
    let started = start_api_key(&pool).await;
    let mut wrong = LOCAL_KEY.to_owned();
    let last = wrong.pop().unwrap();
    wrong.push(if last == 'x' { 'y' } else { 'x' });
    assert_eq!(wrong.len(), LOCAL_KEY.len());

    let refusal = started.call(&wrong, RouteGroup::Api).await;
    assert!(refused(&refusal, Unauthenticated::WrongKey), "{refusal:?}");
    // On the gateway routes it is a gateway token that no one has.
    let refusal = started.call(&wrong, RouteGroup::Gateway).await;
    assert!(
        matches!(refusal, Err(AuthError::Unauthenticated(_))),
        "{refusal:?}"
    );
    // A key that differs in length only is a plain mismatch too.
    for other in [
        &LOCAL_KEY[..LOCAL_KEY.len() - 1],
        &format!("{LOCAL_KEY}0"),
        "",
    ] {
        let refusal = started.call(other, RouteGroup::Api).await;
        assert!(refused(&refusal, Unauthenticated::WrongKey), "{other:?}");
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn start_needs_a_gateway_shaped_key(pool: PgPool) {
    for key in [
        None,
        Some(""),
        Some("axk_"),
        Some("axk_short"),
        Some("not a key at all"),
    ] {
        let mut settings = auth_settings("https://issuer.test", AuthMode::ApiKey).unwrap();
        settings.api_key = key.map(SecretString::from);
        let ctx = support::context(&pool, settings);
        let cache = Arc::new(PrincipalCache::new(
            ctx.settings.principal_cache_ttl,
            Arc::clone(&ctx.clock),
        ));

        let started = Authenticator::start(ctx, cache, None).await;

        assert!(
            matches!(started, Err(AuthError::Unavailable)),
            "{key:?}: {:?}",
            started.err()
        );
    }
    // Nothing was provisioned by the refused starts.
    assert_eq!(user_count(&pool).await, 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn oidc_tokens_are_refused(pool: PgPool) {
    let started = start_api_key(&pool).await;
    let issuer = TestIssuer::start().await.unwrap();
    let jwt = issuer.token("alice").sign().unwrap();
    let before = user_count(&pool).await;

    let on_api = started.call(&jwt, RouteGroup::Api).await;
    let on_gateway = started.call(&jwt, RouteGroup::Gateway).await;

    assert!(refused(&on_api, Unauthenticated::WrongKey), "{on_api:?}");
    assert!(
        refused(&on_gateway, Unauthenticated::WrongMode),
        "{on_gateway:?}"
    );
    assert_eq!(user_count(&pool).await, before);
    assert!(started.cache.is_empty());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn only_the_local_users_gateway_tokens_work(pool: PgPool) {
    let started = start_api_key(&pool).await;
    let local = local_user(&pool).await;
    let other = support::user(&pool, "alice", UserRole::Member, UserStatus::Active).await;
    let local_token = support::grant_token(&pool, local.id).await;
    let other_token = support::grant_token(&pool, other.id).await;
    let (local_token, other_token) = (secrecy_str(&local_token), secrecy_str(&other_token));

    let principal = started
        .call(&local_token, RouteGroup::Gateway)
        .await
        .unwrap();
    assert_eq!(principal.user_id, local.id);
    let refusal = started.call(&other_token, RouteGroup::Gateway).await;
    assert!(refused(&refusal, Unauthenticated::WrongMode), "{refusal:?}");
    // On the `/api/v1` routes only the key itself is accepted.
    let refusal = started.call(&local_token, RouteGroup::Api).await;
    assert!(refused(&refusal, Unauthenticated::WrongKey), "{refusal:?}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn start_restores_the_local_admin(pool: PgPool) {
    let first = start_api_key(&pool).await;
    let local = local_user(&pool).await;
    let mut tx = pool.begin().await.unwrap();
    users::set_status(&mut tx, local.id, UserStatus::Disabled)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(local_user(&pool).await.status, UserStatus::Disabled);
    // Not cached yet, so the next request reads the disabled user.
    first.cache.clear();
    let refusal = first.call(LOCAL_KEY, RouteGroup::Api).await;
    assert!(
        matches!(refusal, Err(AuthError::AccountDisabled)),
        "{refusal:?}"
    );

    let cache = Arc::new(PrincipalCache::new(
        first.ctx.settings.principal_cache_ttl,
        Arc::clone(&first.ctx.clock),
    ));
    let second = Authenticator::start(first.ctx.clone(), cache, None)
        .await
        .unwrap();

    let restored = local_user(&pool).await;
    assert_eq!(restored.id, local.id);
    assert_eq!(restored.status, UserStatus::Active);
    assert_eq!(restored.role, UserRole::Admin);
    let principal = second
        .authenticate(&support::credential(LOCAL_KEY), RouteGroup::Gateway)
        .await
        .unwrap()
        .principal;
    assert_eq!(principal.user_id, local.id);
}

fn secrecy_str(secret: &secrecy::SecretString) -> String {
    use secrecy::ExposeSecret as _;
    secret.expose_secret().to_owned()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn api_key_mode_local_user_team_token_scopes_to_team_and_fails_in_oidc_mode(pool: PgPool) {
    let started = start_api_key(&pool).await;
    let local_row = local_user(&pool).await;
    let local = Principal::from(&local_row);
    let teams = Teams::new(started.ctx.clone());
    let tokens = Tokens::new(started.ctx.clone());
    let team: TeamId = teams.create(&local, "Local team").await.unwrap().id;
    let created = tokens.create(&local, "ci", Some(team), None).await.unwrap();
    let secret = secrecy_str(&created.token);

    let auth = started
        .call_auth(&secret, RouteGroup::Gateway)
        .await
        .unwrap();
    assert_eq!(auth.principal, local);
    #[expect(
        clippy::disallowed_methods,
        reason = "tests build the expected team scope"
    )]
    let expected = OwnerScope::team(local.actor(), team);
    assert_eq!(auth.token_scope, Some(expected));

    let oidc = support::start_oidc(&pool).await;
    let refusal = oidc.call(&secret, RouteGroup::Gateway).await;
    assert!(refused(&refusal, Unauthenticated::WrongMode), "{refusal:?}");
}
