//! Authentication, the extractors, `GET /api/v1/auth/config` and `GET /api/v1/me`.

use std::net::IpAddr;

use axon_api::testkit::{TestApp, TestOptions, TestResponse};
use axon_auth::{Principal, Teams};
use axon_config::AuthMode;
use axon_core::{SystemIdGenerator, TeamId, TeamRole, UserId, UserRole, UserStatus};
use axon_data::users::{NewUser, Profile, UserRow};
use axon_data::{LOCAL_ISSUER, LOCAL_SUBJECT, teams, users};
use axum::body::Body;
use axum::http::{HeaderName, HeaderValue, Method, Request};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use axon_auth::testkit::capture_logs;

use crate::support::{
    active_user, call_as, context, gateway_token, limit, row, sign_in, start, team_gateway_token,
    with_headers,
};

const WWW_AUTHENTICATE: &str = r#"Bearer error="invalid_token""#;

pub(crate) fn api_key_options() -> TestOptions {
    TestOptions {
        mode: AuthMode::ApiKey,
        ..TestOptions::default()
    }
}

async fn get(app: &TestApp, path: &str, bearer: Option<&str>) -> TestResponse {
    app.call(Method::GET, path, bearer, None).await
}

async fn call_with(app: &TestApp, path: &str, headers: &[(&str, &str)]) -> TestResponse {
    app.call_from(loopback(), with_headers("GET", path, headers))
        .await
}

pub(crate) fn loopback() -> IpAddr {
    "127.0.0.1".parse().unwrap()
}

fn with_owners(mut request: Request<Body>, owners: &[&[u8]]) -> Request<Body> {
    for owner in owners {
        request.headers_mut().append(
            HeaderName::from_static("x-axon-owner"),
            HeaderValue::from_bytes(owner).unwrap(),
        );
    }
    request
}

fn bearer_request(method: &str, path: &str, bearer: &str, owners: &[&[u8]]) -> Request<Body> {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {bearer}"))
        .body(Body::empty())
        .unwrap();
    with_owners(request, owners)
}

fn whoami_request(credential: &str, as_bearer: bool, owners: &[&[u8]]) -> Request<Body> {
    let builder = Request::builder().method("GET").uri("/v1/testkit/whoami");
    let builder = if as_bearer {
        builder.header("authorization", format!("Bearer {credential}"))
    } else {
        builder.header("x-api-key", credential)
    };
    with_owners(builder.body(Body::empty()).unwrap(), owners)
}

async fn whoami(
    app: &TestApp,
    credential: &str,
    as_bearer: bool,
    owner: Option<&str>,
) -> TestResponse {
    let owners: Vec<&[u8]> = owner.into_iter().map(str::as_bytes).collect();
    app.call_from(loopback(), whoami_request(credential, as_bearer, &owners))
        .await
}

async fn whoami_owners(
    app: &TestApp,
    credential: &str,
    as_bearer: bool,
    owners: &[&[u8]],
) -> TestResponse {
    app.call_from(loopback(), whoami_request(credential, as_bearer, owners))
        .await
}

fn expect_whoami(response: TestResponse, user: &UserRow, owner: &str, personal: bool, what: &str) {
    let TestResponse { status, body, .. } = response;
    assert_eq!(status, 200, "{what}: {body:?}");
    assert_eq!(body["id"], user.id.to_string(), "{what}");
    assert_eq!(body["owner"], owner, "{what}");
    assert_eq!(body["is_personal"], personal, "{what}");
}

async fn make_team(app: &TestApp, owner: &UserRow, name: &str) -> TeamId {
    Teams::new(context(app))
        .create(&Principal::from(owner), name)
        .await
        .unwrap()
        .id
}

async fn add_member(app: &TestApp, team: TeamId, user: UserId, role: TeamRole) {
    let mut tx = app.pool.begin().await.unwrap();
    teams::add_member(&mut tx, team, user, role).await.unwrap();
    tx.commit().await.unwrap();
}

async fn local_row(app: &TestApp) -> UserRow {
    let mut connection = app.pool.acquire().await.unwrap();
    users::find_by_subject(&mut connection, LOCAL_ISSUER, LOCAL_SUBJECT)
        .await
        .unwrap()
        .unwrap()
}

async fn insert_user(pool: &PgPool, name: &str, role: UserRole, status: UserStatus) -> UserRow {
    let new = NewUser {
        id: UserId::generate(&SystemIdGenerator),
        issuer: "https://inserted.test".to_owned(),
        subject: name.to_owned(),
        profile: Profile {
            email: Some(format!("{name}@inserted.test")),
            email_verified: false,
            display_name: name.to_owned(),
        },
        role,
        status,
    };
    let mut tx = pool.begin().await.unwrap();
    let row = users::insert(&mut tx, &new).await.unwrap().unwrap();
    tx.commit().await.unwrap();
    row
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn auth_config_in_each_mode(pool: PgPool) {
    let app = start(pool.clone(), TestOptions::default()).await;
    let answer = get(&app, "/api/v1/auth/config", None).await;

    assert_eq!(answer.status, 200);
    assert_eq!(
        answer.body,
        json!({
            "mode": "oidc",
            "web_url": "https://web.test",
            "oidc": {
                "issuer": app.issuer.issuer(),
                "audiences": ["axon-test"],
                "scopes": ["openid", "profile", "email", "offline_access"],
                "web_client_id": "axon-test-web",
                "app_client_id": "axon-test-app",
                "cli_client_id": "axon-test-cli",
            },
        })
    );

    let app = start(pool, api_key_options()).await;
    let answer = get(&app, "/api/v1/auth/config", None).await;
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body["mode"], "api_key");
    assert!(answer.body["oidc"].is_null());
    assert_eq!(answer.body["web_url"], "https://web.test");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn auth_config_urls_have_no_trailing_slash(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let answer = get(&app, "/api/v1/auth/config", None).await;

    // `Url` writes a host-only URL with a final `/`; the answer does not.
    let web = answer.body["web_url"].as_str().unwrap();
    let issuer = answer.body["oidc"]["issuer"].as_str().unwrap();
    assert_eq!(web, "https://web.test");
    assert!(issuer.starts_with("http://127.0.0.1:"), "{issuer}");
    assert!(!issuer.ends_with('/'), "{issuer}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_new_user_is_pending_and_reaches_only_me(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let token = app
        .token("alice", Some("alice@example.test"), true)
        .unwrap();

    let me = get(&app, "/api/v1/me", Some(&token)).await;
    assert_eq!(me.status, 200, "{:?}", me.body);
    assert_eq!(me.body["user"]["status"], "pending");
    assert_eq!(me.body["user"]["email"], "alice@example.test");
    assert_eq!(me.body["teams"], json!([]));
    assert!(me.body["account_url"].is_null());

    // `TeamScope` wants an active user before it looks at a membership.
    let path = format!("/api/v1/testkit/teams/{}/scope", Uuid::now_v7());
    let scope = get(&app, &path, Some(&token)).await;
    assert_eq!(scope.status, 403);
    assert_eq!(scope.body["code"], "account_pending");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn missing_or_bad_credentials_are_401(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let responses = [
        get(&app, "/api/v1/me", None).await,
        get(&app, "/api/v1/me", Some("garbage")).await,
        app.call_from(
            loopback(),
            with_headers(
                "GET",
                "/api/v1/me",
                &[("authorization", "Basic YWxpY2U6cHc=")],
            ),
        )
        .await,
    ];

    for response in responses {
        assert_eq!(response.status, 401, "{:?}", response.body);
        assert_eq!(response.body["code"], "unauthenticated");
        assert_eq!(
            response.headers["www-authenticate"].to_str().unwrap(),
            WWW_AUTHENTICATE
        );
        // Nothing of the credential comes back.
        assert!(!response.body.to_string().contains("garbage"));
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn x_api_key_is_read_only_on_v1(pool: PgPool) {
    let app = start(pool, api_key_options()).await;
    let key = app.local_key().unwrap();
    let with_key = |path: &str| with_headers("GET", path, &[("x-api-key", key)]);

    let api = app.call_from(loopback(), with_key("/api/v1/me")).await;
    assert_eq!(api.status, 401, "{:?}", api.body);
    assert_eq!(api.body["code"], "unauthenticated");

    let gateway = app
        .call_from(loopback(), with_key("/v1/testkit/whoami"))
        .await;
    assert_eq!(gateway.status, 200, "{:?}", gateway.body);
    assert_eq!(gateway.body["role"], "admin");

    // Whatever `Authorization` holds, the key in `x-api-key` is never read on `/api/v1`.
    let wrong_key = format!("axk_{}", "A".repeat(43));
    for authorization in [
        "Basic YTpi".to_owned(),
        "Bearer   ".to_owned(),
        format!("Bearer {wrong_key}"),
    ] {
        let answer = app
            .call_from(
                loopback(),
                with_headers(
                    "GET",
                    "/api/v1/me",
                    &[("x-api-key", key), ("authorization", &authorization)],
                ),
            )
            .await;
        assert_eq!(answer.status, 401, "{authorization}: {:?}", answer.body);
        assert_eq!(answer.body["code"], "unauthenticated");
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn gateway_tokens_are_refused_on_api_v1(pool: PgPool) {
    let app = start(pool.clone(), TestOptions::default()).await;
    let (alice, _) = active_user(&app, "alice").await;
    let token = gateway_token(&app, &alice).await;

    let answer = get(&app, "/api/v1/me", Some(&token)).await;
    assert_eq!(answer.status, 403);
    assert_eq!(answer.body["code"], "gateway_token_not_allowed");

    // In `api_key` mode the same token, the local admin's, is simply no credential here.
    let app = start(pool, api_key_options()).await;
    let me = get(&app, "/api/v1/me", app.local_key()).await;
    assert_eq!(me.status, 200, "{:?}", me.body);
    let id = me.body["user"]["id"].as_str().unwrap().parse().unwrap();
    let mut connection = app.pool.acquire().await.unwrap();
    let admin = axon_data::users::get(&mut connection, id)
        .await
        .unwrap()
        .unwrap();
    drop(connection);
    let token = gateway_token(&app, &admin).await;
    let answer = get(&app, "/api/v1/me", Some(&token)).await;
    assert_eq!(answer.status, 401, "{:?}", answer.body);
    assert_eq!(answer.body["code"], "unauthenticated");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn gateway_tokens_work_on_v1_from_either_header(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, _) = active_user(&app, "alice").await;
    let token = gateway_token(&app, &alice).await;

    let bearer = get(&app, "/v1/testkit/whoami", Some(&token)).await;
    assert_eq!(bearer.status, 200, "{:?}", bearer.body);
    assert_eq!(bearer.body["id"], alice.id.to_string());

    let key = app
        .call_from(
            loopback(),
            with_headers("GET", "/v1/testkit/whoami", &[("x-api-key", &token)]),
        )
        .await;
    assert_eq!(key.status, 200, "{:?}", key.body);
    assert_eq!(key.body["id"], alice.id.to_string());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn credential_table_through_the_router(pool: PgPool) {
    let mut oidc = start(pool.clone(), TestOptions::default()).await;
    let (alice, jwt) = active_user(&oidc, "alice").await;
    let gateway = gateway_token(&oidc, &alice).await;

    // `oidc` mode: the JWT is accepted on both route groups, the gateway token on `/v1` only.
    for path in ["/api/v1/me", "/v1/testkit/whoami"] {
        let answer = get(&oidc, path, Some(&jwt)).await;
        assert_eq!(answer.status, 200, "jwt on {path}: {:?}", answer.body);
    }
    let jwt_on_v1_key = call_with(&oidc, "/v1/testkit/whoami", &[("x-api-key", &jwt)]).await;
    assert_eq!(jwt_on_v1_key.status, 200, "{:?}", jwt_on_v1_key.body);

    let refused = get(&oidc, "/api/v1/me", Some(&gateway)).await;
    assert_eq!(refused.status, 403, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "gateway_token_not_allowed");
    let bearer = get(&oidc, "/v1/testkit/whoami", Some(&gateway)).await;
    assert_eq!(bearer.status, 200, "{:?}", bearer.body);
    let keyed = call_with(&oidc, "/v1/testkit/whoami", &[("x-api-key", &gateway)]).await;
    assert_eq!(keyed.status, 200, "{:?}", keyed.body);
    // `x-api-key` is never read on `/api/v1`, in `oidc` mode too.
    for token in [&jwt, &gateway] {
        let ignored = call_with(&oidc, "/api/v1/me", &[("x-api-key", token)]).await;
        assert_eq!(ignored.status, 401, "{:?}", ignored.body);
        assert_eq!(ignored.body["code"], "unauthenticated");
    }
    oidc.stop_listener().await;
    drop(oidc);

    let app = start(pool, api_key_options()).await;
    let key = app.local_key().unwrap();
    let local = {
        let mut connection = app.pool.acquire().await.unwrap();
        users::find_by_subject(&mut connection, LOCAL_ISSUER, LOCAL_SUBJECT)
            .await
            .unwrap()
            .unwrap()
    };
    let local_gateway = gateway_token(&app, &local).await;

    // The local key works on both route groups, through either header on `/v1` and only as a
    // bearer on `/api/v1`.
    assert_eq!(get(&app, "/api/v1/me", Some(key)).await.status, 200);
    let refused = call_with(&app, "/api/v1/me", &[("x-api-key", key)]).await;
    assert_eq!(refused.status, 401, "{:?}", refused.body);
    assert_eq!(get(&app, "/v1/testkit/whoami", Some(key)).await.status, 200);
    let keyed = call_with(&app, "/v1/testkit/whoami", &[("x-api-key", key)]).await;
    assert_eq!(keyed.status, 200, "{:?}", keyed.body);

    // Every credential of the earlier `oidc` mode is refused, in both route groups and headers.
    for token in [&jwt, &gateway] {
        for path in ["/api/v1/me", "/v1/testkit/whoami"] {
            let bearer = get(&app, path, Some(token)).await;
            assert_eq!(
                bearer.status, 401,
                "oidc token on {path}: {:?}",
                bearer.body
            );
            assert_eq!(bearer.body["code"], "unauthenticated");
            let keyed = call_with(&app, path, &[("x-api-key", token)]).await;
            assert_eq!(
                keyed.status, 401,
                "oidc token as key on {path}: {:?}",
                keyed.body
            );
        }
    }

    // Only the local user's gateway token works in `api_key` mode, and only on `/v1`.
    let refused = get(&app, "/api/v1/me", Some(&local_gateway)).await;
    assert_eq!(refused.status, 401, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "unauthenticated");
    let bearer = get(&app, "/v1/testkit/whoami", Some(&local_gateway)).await;
    assert_eq!(bearer.status, 200, "{:?}", bearer.body);
    let keyed = call_with(&app, "/v1/testkit/whoami", &[("x-api-key", &local_gateway)]).await;
    assert_eq!(keyed.status, 200, "{:?}", keyed.body);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn extra_spaces_around_a_credential_do_not_change_the_answer(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, _) = active_user(&app, "alice").await;
    let token = gateway_token(&app, &alice).await;

    let exact = get(&app, "/v1/testkit/whoami", Some(&token)).await;
    assert_eq!(exact.status, 200, "{:?}", exact.body);
    let spaced_header = format!("Bearer   {token}  ");
    let spaced = call_with(
        &app,
        "/v1/testkit/whoami",
        &[("authorization", &spaced_header)],
    )
    .await;
    assert_eq!(spaced.status, exact.status);
    assert_eq!(spaced.body, exact.body);

    // The same token on `/api/v1` is the same refusal, before and after the shape check's trim.
    let exact = get(&app, "/api/v1/me", Some(&token)).await;
    assert_eq!(exact.status, 403, "{:?}", exact.body);
    let spaced_api = call_with(&app, "/api/v1/me", &[("authorization", &spaced_header)]).await;
    assert_eq!(spaced_api.status, exact.status);
    assert_eq!(spaced_api.body["code"], exact.body["code"]);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn api_key_mode_end_to_end(pool: PgPool) {
    let app = start(pool, api_key_options()).await;
    let key = app.local_key().unwrap();

    let me = get(&app, "/api/v1/me", Some(key)).await;
    assert_eq!(me.status, 200, "{:?}", me.body);
    assert_eq!(me.body["user"]["role"], "admin");
    assert_eq!(me.body["user"]["status"], "active");
    assert!(me.body["account_url"].is_null());

    // A key of the same length, one character off.
    let mut wrong = key.to_owned();
    let last = wrong.pop().unwrap();
    wrong.push(if last == 'A' { 'B' } else { 'A' });
    let refused = get(&app, "/api/v1/me", Some(&wrong)).await;
    assert_eq!(refused.status, 401);
    assert_eq!(refused.body["code"], "unauthenticated");

    // The test issuer's tokens mean nothing without the identity provider.
    let jwt = app
        .token("alice", Some("alice@example.test"), true)
        .unwrap();
    let refused = get(&app, "/api/v1/me", Some(&jwt)).await;
    assert_eq!(refused.status, 401);
    assert_eq!(refused.body["code"], "unauthenticated");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn pending_users_are_refused_on_v1(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let token = app
        .token("alice", Some("alice@example.test"), true)
        .unwrap();

    let answer = get(&app, "/v1/testkit/whoami", Some(&token)).await;

    assert_eq!(answer.status, 403);
    assert_eq!(answer.body["code"], "account_pending");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn team_scope_needs_membership_and_role(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, alice_token) = active_user(&app, "alice").await;
    let (bob, bob_token) = active_user(&app, "bob").await;
    let team = Teams::new(context(&app))
        .create(&Principal::from(&alice), "Team")
        .await
        .unwrap();
    let path = format!("/api/v1/testkit/teams/{}/scope", team.id);

    // A stranger is told there is no such team, as for a team that does not exist.
    let stranger = get(&app, &path, Some(&bob_token)).await;
    assert_eq!(stranger.status, 404, "{:?}", stranger.body);
    assert_eq!(stranger.body["code"], "not_found");
    let missing = get(
        &app,
        &format!("/api/v1/testkit/teams/{}/scope", Uuid::now_v7()),
        Some(&alice_token),
    )
    .await;
    assert_eq!(missing.status, 404);
    let malformed = get(
        &app,
        "/api/v1/testkit/teams/not-an-id/scope",
        Some(&alice_token),
    )
    .await;
    assert_eq!(malformed.status, 400);

    let mut tx = app.pool.begin().await.unwrap();
    teams::add_member(&mut tx, team.id, bob.id, TeamRole::Member)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let member = get(&app, &path, Some(&bob_token)).await;
    assert_eq!(member.status, 403, "{:?}", member.body);
    assert_eq!(member.body["code"], "forbidden");

    let owner = get(&app, &path, Some(&alice_token)).await;
    assert_eq!(owner.status, 200, "{:?}", owner.body);
    assert_eq!(owner.body["owner"], team.id.to_string());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_user_limit_applies_after_authentication(pool: PgPool) {
    let mut options = TestOptions::default();
    // One request, and one more a minute: nothing replenishes within the test.
    options.rate_limit.user = limit(1, 1);
    let app = start(pool, options).await;
    let alice = app
        .token("alice", Some("alice@example.test"), true)
        .unwrap();
    let bob = app.token("bob", Some("bob@example.test"), true).unwrap();

    assert_eq!(get(&app, "/api/v1/me", Some(&alice)).await.status, 200);
    let limited = get(&app, "/api/v1/me", Some(&alice)).await;
    assert_eq!(limited.status, 429);
    assert_eq!(limited.body["code"], "rate_limited");
    let wait: u64 = limited.headers["retry-after"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&wait), "{wait}");

    // The user is the key, not the address both come from.
    assert_eq!(get(&app, "/api/v1/me", Some(&bob)).await.status, 200);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn sign_ins_are_limited_like_provisioning(pool: PgPool) {
    let mut options = TestOptions::default();
    options.rate_limit.provisioning = limit(1, 1);
    let app = start(pool, options).await;
    let first = app
        .token("alice", Some("alice@example.test"), true)
        .unwrap();
    let second = app.token("bob", Some("bob@example.test"), true).unwrap();

    assert_eq!(get(&app, "/api/v1/me", Some(&first)).await.status, 200);
    let refused = get(&app, "/api/v1/me", Some(&second)).await;

    assert_eq!(refused.status, 429, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "rate_limited");
    let wait: u64 = refused.headers["retry-after"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&wait), "{wait}");
    assert!(row(&app, "bob").await.is_none());
    // The sign-in that was let through is still welcome.
    assert!(row(&app, "alice").await.is_some());
    assert_eq!(get(&app, "/api/v1/me", Some(&first)).await.status, 200);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn known_users_are_not_gated(pool: PgPool) {
    let mut options = TestOptions::default();
    options.rate_limit.provisioning = limit(1, 1);
    let app = start(pool, options).await;
    // Each user signs in once, from an address of its own: one sign-in per address is the quota.
    let mut tokens = Vec::new();
    for (index, name) in ["alice", "bob", "carol"].into_iter().enumerate() {
        let token = app
            .token(name, Some(&format!("{name}@example.test")), true)
            .unwrap();
        let peer: IpAddr = format!("192.0.2.{}", index + 1).parse().unwrap();
        let first = app
            .call_from(
                peer,
                with_headers(
                    "GET",
                    "/api/v1/me",
                    &[("authorization", &format!("Bearer {token}"))],
                ),
            )
            .await;
        assert_eq!(first.status, 200, "{name}: {:?}", first.body);
        tokens.push(token);
    }

    // The process forgets who is signed in (a restart, the `LISTEN` task clearing the cache), and all
    // of them come back through one address, as users behind one NAT do. They are known: none is gated.
    app.cache.clear();
    let shared: IpAddr = "198.51.100.7".parse().unwrap();
    for token in &tokens {
        let answer = app
            .call_from(
                shared,
                with_headers(
                    "GET",
                    "/api/v1/me",
                    &[("authorization", &format!("Bearer {token}"))],
                ),
            )
            .await;
        assert_eq!(answer.status, 200, "{:?}", answer.body);
    }
    // The shared address's quota was never touched: a new subject from it is admitted once.
    let dave = app.token("dave", Some("dave@example.test"), true).unwrap();
    let new = app
        .call_from(
            shared,
            with_headers(
                "GET",
                "/api/v1/me",
                &[("authorization", &format!("Bearer {dave}"))],
            ),
        )
        .await;
    assert_eq!(new.status, 200, "{:?}", new.body);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_active_user_still_signs_in_after_the_cache_is_cleared(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, token) = active_user(&app, "alice").await;
    app.cache.clear();

    let me = get(&app, "/api/v1/me", Some(&token)).await;

    assert_eq!(me.status, 200, "{:?}", me.body);
    assert_eq!(me.body["user"]["id"], alice.id.to_string());
    assert_eq!(me.body["user"]["status"], "active");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn invite_routes_charge_once(pool: PgPool) {
    let mut options = TestOptions::default();
    options.rate_limit.provisioning = limit(1, 1);
    let app = start(pool, options).await;
    let token = app
        .token("alice", Some("alice@example.test"), true)
        .unwrap();

    // A new subject's first request is an invite request: the layer charges the quota once, and
    // the sign-in it admitted is not charged again (which, at a burst of 1, would refuse it).
    let refused = app
        .call(
            Method::POST,
            "/api/v1/invites/inspect",
            Some(&token),
            Some(json!({ "code": "axi_nope" })),
        )
        .await;

    assert_eq!(refused.status, 422, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "invite_invalid");
    assert!(row(&app, "alice").await.is_some());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_personal_scope_is_the_active_users_own(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let pending = app
        .token("pending", Some("pending@example.test"), true)
        .unwrap();
    let (alice, alice_token) = active_user(&app, "alice").await;
    let (bob, bob_token) = active_user(&app, "bob").await;

    let own = get(&app, "/api/v1/testkit/scope", Some(&alice_token)).await;
    assert_eq!(own.status, 200, "{:?}", own.body);
    assert_eq!(own.body["owner"], alice.id.to_string());
    let other = get(&app, "/api/v1/testkit/scope", Some(&bob_token)).await;
    assert_eq!(other.body["owner"], bob.id.to_string());

    // A pending user is let in by authentication, and refused by the extractor.
    let refused = get(&app, "/api/v1/testkit/scope", Some(&pending)).await;
    assert_eq!(refused.status, 403, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "account_pending");

    assert_eq!(get(&app, "/api/v1/testkit/scope", None).await.status, 401);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_route_that_reads_the_principal_outside_authentication_is_a_500(pool: PgPool) {
    let (buffer, _guard) = capture_logs();
    let app = start(pool, TestOptions::default()).await;
    let (_, token) = active_user(&app, "alice").await;

    // Even with a valid credential: nothing authenticated this request, and the fault is the
    // route's, so it fails closed without saying what is wrong.
    let answer = get(&app, "/testkit/outside-authentication", Some(&token)).await;

    assert_eq!(answer.status, 500, "{:?}", answer.body);
    assert_eq!(answer.body["code"], "internal");
    assert!(answer.body.get("detail").is_none(), "{:?}", answer.body);
    let log = buffer.text();
    assert!(
        log.contains("a route reads the principal outside authentication"),
        "{log}"
    );
    assert!(log.contains("ERROR"), "{log}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn choosing_the_owner_table_in_oidc_and_api_key_modes(pool: PgPool) {
    let app = start(pool.clone(), TestOptions::default()).await;
    let (alice, alice_jwt) = active_user(&app, "alice").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;
    let team = make_team(&app, &alice, "Core").await;
    add_member(&app, team, bob.id, TeamRole::Member).await;
    let alice_personal = gateway_token(&app, &alice).await;
    let bob_team = team_gateway_token(&app, &bob, team).await;
    let alice_id = alice.id.to_string();
    let team_id = team.to_string();

    for as_bearer in [true, false] {
        let what = |label: &str| format!("oidc {label} bearer={as_bearer}");
        expect_whoami(
            whoami(&app, &alice_personal, as_bearer, None).await,
            &alice,
            &alice_id,
            true,
            &what("personal token"),
        );
        expect_whoami(
            whoami(&app, &bob_team, as_bearer, None).await,
            &bob,
            &team_id,
            false,
            &what("team token"),
        );
        expect_whoami(
            whoami(&app, &alice_jwt, as_bearer, None).await,
            &alice,
            &alice_id,
            true,
            &what("jwt without header"),
        );
        expect_whoami(
            whoami(&app, &alice_jwt, as_bearer, Some(&alice_id)).await,
            &alice,
            &alice_id,
            true,
            &what("jwt own id"),
        );
        expect_whoami(
            whoami(&app, &alice_jwt, as_bearer, Some(&team_id)).await,
            &alice,
            &team_id,
            false,
            &what("jwt owner team"),
        );
        expect_whoami(
            whoami(&app, &bob_jwt, as_bearer, Some(&team_id)).await,
            &bob,
            &team_id,
            false,
            &what("jwt member team"),
        );
    }

    let app = start(pool, api_key_options()).await;
    let key = app.local_key().unwrap().to_owned();
    let local = local_row(&app).await;
    let local_team = make_team(&app, &local, "Local").await;
    let other = insert_user(&app.pool, "other", UserRole::Member, UserStatus::Active).await;
    let other_team = make_team(&app, &other, "Other").await;
    add_member(&app, other_team, local.id, TeamRole::Member).await;
    let local_personal = gateway_token(&app, &local).await;
    let local_team_token = team_gateway_token(&app, &local, local_team).await;
    let local_id = local.id.to_string();
    let local_team_id = local_team.to_string();
    let other_team_id = other_team.to_string();

    for as_bearer in [true, false] {
        let what = |label: &str| format!("api_key {label} bearer={as_bearer}");
        expect_whoami(
            whoami(&app, &local_personal, as_bearer, None).await,
            &local,
            &local_id,
            true,
            &what("personal token"),
        );
        expect_whoami(
            whoami(&app, &local_team_token, as_bearer, None).await,
            &local,
            &local_team_id,
            false,
            &what("team token"),
        );
        expect_whoami(
            whoami(&app, &key, as_bearer, None).await,
            &local,
            &local_id,
            true,
            &what("local key without header"),
        );
        expect_whoami(
            whoami(&app, &key, as_bearer, Some(&local_id)).await,
            &local,
            &local_id,
            true,
            &what("local key own id"),
        );
        expect_whoami(
            whoami(&app, &key, as_bearer, Some(&local_team_id)).await,
            &local,
            &local_team_id,
            false,
            &what("local key owner team"),
        );
        expect_whoami(
            whoami(&app, &key, as_bearer, Some(&other_team_id)).await,
            &local,
            &other_team_id,
            false,
            &what("local key member team"),
        );
    }
}

fn expect_header_not_allowed(response: TestResponse, what: &str) {
    let TestResponse { status, body, .. } = response;
    assert_eq!(status, 400, "{what}: {body:?}");
    assert_eq!(body["code"], "header_not_allowed", "{what}");
    assert_eq!(body["title"], "Header not allowed", "{what}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn gateway_token_with_x_axon_owner_is_always_header_not_allowed(pool: PgPool) {
    let app = start(pool.clone(), TestOptions::default()).await;
    let (alice, _) = active_user(&app, "alice").await;
    let (bob, _) = active_user(&app, "bob").await;
    let team = make_team(&app, &alice, "Core").await;
    add_member(&app, team, bob.id, TeamRole::Member).await;
    let personal = gateway_token(&app, &alice).await;
    let team_token = team_gateway_token(&app, &bob, team).await;
    let alice_id = alice.id.to_string();
    let bob_id = bob.id.to_string();
    let team_id = team.to_string();
    let malformed: &[u8] = b"not-an-owner";
    let non_utf8: &[u8] = b"\xff\xfe";
    let personal_cases: Vec<(&str, Vec<&[u8]>)> = vec![
        ("own id", vec![alice_id.as_bytes()]),
        ("team id", vec![team_id.as_bytes()]),
        ("empty", vec![b""]),
        ("malformed", vec![malformed]),
        ("non utf8", vec![non_utf8]),
        ("duplicate", vec![alice_id.as_bytes(), alice_id.as_bytes()]),
    ];
    let team_cases: Vec<(&str, Vec<&[u8]>)> = vec![
        ("team id", vec![team_id.as_bytes()]),
        ("own id", vec![bob_id.as_bytes()]),
        ("malformed", vec![malformed]),
        ("non utf8", vec![non_utf8]),
        ("duplicate", vec![team_id.as_bytes(), team_id.as_bytes()]),
    ];
    for as_bearer in [true, false] {
        for (label, owners) in &personal_cases {
            let response = whoami_owners(&app, &personal, as_bearer, owners).await;
            expect_header_not_allowed(
                response,
                &format!("oidc personal {label} bearer={as_bearer}"),
            );
        }
        for (label, owners) in &team_cases {
            let response = whoami_owners(&app, &team_token, as_bearer, owners).await;
            expect_header_not_allowed(response, &format!("oidc team {label} bearer={as_bearer}"));
        }
    }

    let app = start(pool, api_key_options()).await;
    let local = local_row(&app).await;
    let team = make_team(&app, &local, "Local").await;
    let personal = gateway_token(&app, &local).await;
    let team_token = team_gateway_token(&app, &local, team).await;
    let local_id = local.id.to_string();
    let team_id = team.to_string();
    let personal_cases: Vec<(&str, Vec<&[u8]>)> = vec![
        ("own id", vec![local_id.as_bytes()]),
        ("team id", vec![team_id.as_bytes()]),
        ("empty", vec![b""]),
        ("malformed", vec![malformed]),
        ("non utf8", vec![non_utf8]),
        ("duplicate", vec![local_id.as_bytes(), local_id.as_bytes()]),
    ];
    let team_cases: Vec<(&str, Vec<&[u8]>)> = vec![
        ("team id", vec![team_id.as_bytes()]),
        ("own id", vec![local_id.as_bytes()]),
        ("malformed", vec![malformed]),
        ("non utf8", vec![non_utf8]),
        ("duplicate", vec![team_id.as_bytes(), team_id.as_bytes()]),
    ];
    for as_bearer in [true, false] {
        for (label, owners) in &personal_cases {
            let response = whoami_owners(&app, &personal, as_bearer, owners).await;
            expect_header_not_allowed(
                response,
                &format!("api_key personal {label} bearer={as_bearer}"),
            );
        }
        for (label, owners) in &team_cases {
            let response = whoami_owners(&app, &team_token, as_bearer, owners).await;
            expect_header_not_allowed(
                response,
                &format!("api_key team {label} bearer={as_bearer}"),
            );
        }
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn x_axon_owner_enforces_membership_rejects_duplicates_and_is_ignored_on_api_v1(
    pool: PgPool,
) {
    let app = start(pool.clone(), TestOptions::default()).await;
    let (alice, alice_jwt) = active_user(&app, "alice").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;
    let (admin, admin_jwt) = active_user(&app, "root").await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE id = $1")
        .bind(admin.id.as_uuid())
        .execute(&app.pool)
        .await
        .unwrap();
    app.cache.evict(admin.id);
    let owned = make_team(&app, &alice, "Owned").await;
    let bob_team = make_team(&app, &bob, "Bobs").await;
    let alice_id = alice.id.to_string();
    let owned_id = owned.to_string();
    let bob_team_id = bob_team.to_string();
    let random = Uuid::now_v7().to_string();

    for (label, credential, owner) in [
        ("member not in team", bob_jwt.as_str(), owned_id.as_str()),
        ("admin not in team", admin_jwt.as_str(), owned_id.as_str()),
        ("another user's id", bob_jwt.as_str(), alice_id.as_str()),
        ("random uuid", bob_jwt.as_str(), random.as_str()),
    ] {
        let response = whoami(&app, credential, true, Some(owner)).await;
        assert_eq!(response.status, 404, "{label}: {:?}", response.body);
        assert_eq!(response.body["code"], "not_found", "{label}");
    }
    let malformed: &[u8] = b"not-an-owner";
    let non_utf8: &[u8] = b"\xff\xfe";
    for (label, owners) in [
        ("malformed", vec![malformed]),
        ("empty", vec![b""]),
        ("non utf8", vec![non_utf8]),
        ("duplicate", vec![owned_id.as_bytes(), owned_id.as_bytes()]),
    ] {
        let response = whoami_owners(&app, &bob_jwt, true, &owners).await;
        assert_eq!(response.status, 400, "{label}: {:?}", response.body);
        assert_eq!(response.body["code"], "bad_request", "{label}");
    }

    // `/api/v1` ignores the header completely.
    let me_path = "/api/v1/me";
    let scope_path = "/api/v1/testkit/scope";
    let team_path = format!("/api/v1/testkit/teams/{owned}/scope");
    for (label, owners) in [
        ("valid team", vec![owned_id.as_bytes()]),
        ("non-member team", vec![bob_team_id.as_bytes()]),
        ("malformed", vec![malformed]),
    ] {
        let me = app
            .call_from(
                loopback(),
                bearer_request("GET", me_path, &alice_jwt, &owners),
            )
            .await;
        assert_eq!(me.status, 200, "me {label}: {:?}", me.body);
        assert_eq!(me.body["user"]["id"], alice_id, "me {label}");
        let scope = app
            .call_from(
                loopback(),
                bearer_request("GET", scope_path, &alice_jwt, &owners),
            )
            .await;
        assert_eq!(scope.status, 200, "scope {label}: {:?}", scope.body);
        assert_eq!(scope.body["owner"], alice_id, "scope {label}");
        let team_scope = app
            .call_from(
                loopback(),
                bearer_request("GET", &team_path, &alice_jwt, &owners),
            )
            .await;
        assert_eq!(
            team_scope.status, 200,
            "team scope {label}: {:?}",
            team_scope.body
        );
        assert_eq!(team_scope.body["owner"], owned_id, "team scope {label}");
    }

    // The same checks with the local key, which is an admin too.
    let app = start(pool, api_key_options()).await;
    let key = app.local_key().unwrap().to_owned();
    let local = local_row(&app).await;
    let other = insert_user(&app.pool, "other", UserRole::Member, UserStatus::Active).await;
    let other_team = make_team(&app, &other, "Other").await;
    let local_team = make_team(&app, &local, "Local").await;
    let local_id = local.id.to_string();
    let other_team_id = other_team.to_string();
    let other_id = other.id.to_string();
    let random = Uuid::now_v7().to_string();
    for (label, owner) in [
        ("admin not in team", other_team_id.as_str()),
        ("another user's id", other_id.as_str()),
        ("random uuid", random.as_str()),
    ] {
        let response = whoami(&app, &key, true, Some(owner)).await;
        assert_eq!(response.status, 404, "{label}: {:?}", response.body);
        assert_eq!(response.body["code"], "not_found", "{label}");
    }
    let malformed: &[u8] = b"not-an-owner";
    let non_utf8: &[u8] = b"\xff\xfe";
    for (label, owners) in [
        ("malformed", vec![malformed]),
        ("empty", vec![b""]),
        ("non utf8", vec![non_utf8]),
        (
            "duplicate",
            vec![other_team_id.as_bytes(), other_team_id.as_bytes()],
        ),
    ] {
        let response = whoami_owners(&app, &key, true, &owners).await;
        assert_eq!(response.status, 400, "{label}: {:?}", response.body);
        assert_eq!(response.body["code"], "bad_request", "{label}");
    }
    let me_path = "/api/v1/me";
    let scope_path = "/api/v1/testkit/scope";
    let team_path = format!("/api/v1/testkit/teams/{local_team}/scope");
    for (label, owners) in [
        (
            "valid team",
            vec![local_team.to_string().as_bytes().to_vec()],
        ),
        ("non-member team", vec![other_team_id.as_bytes().to_vec()]),
        ("malformed", vec![malformed.to_vec()]),
    ] {
        let refs: Vec<&[u8]> = owners.iter().map(Vec::as_slice).collect();
        let me = app
            .call_from(loopback(), bearer_request("GET", me_path, &key, &refs))
            .await;
        assert_eq!(me.status, 200, "me {label}: {:?}", me.body);
        assert_eq!(me.body["user"]["id"], local_id, "me {label}");
        let scope = app
            .call_from(loopback(), bearer_request("GET", scope_path, &key, &refs))
            .await;
        assert_eq!(scope.status, 200, "scope {label}: {:?}", scope.body);
        assert_eq!(scope.body["owner"], local_id, "scope {label}");
        let team_scope = app
            .call_from(loopback(), bearer_request("GET", &team_path, &key, &refs))
            .await;
        assert_eq!(
            team_scope.status, 200,
            "team scope {label}: {:?}",
            team_scope.body
        );
        assert_eq!(
            team_scope.body["owner"],
            local_team.to_string(),
            "team scope {label}"
        );
    }
    drop((alice, local));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn authentication_is_checked_before_x_axon_owner(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, _) = active_user(&app, "alice").await;
    let owner = alice.id.to_string();
    let malformed: &[u8] = b"not-an-owner";
    let owners_set: [(&str, Vec<&[u8]>); 2] = [
        ("valid id", vec![owner.as_bytes()]),
        ("malformed", vec![malformed]),
    ];
    let unknown = format!("axk_{}", "A".repeat(43));
    for (label, owners) in &owners_set {
        let response = whoami_owners(&app, &unknown, true, owners).await;
        assert_eq!(response.status, 401, "unknown {label}: {:?}", response.body);
        assert_eq!(response.body["code"], "unauthenticated", "unknown {label}");
    }

    let (revoked_user, alice_jwt) = active_user(&app, "alice2").await;
    let _ = revoked_user;
    let created = call_as(
        &app,
        Method::POST,
        "/api/v1/tokens",
        &alice_jwt,
        Some(json!({ "name": "revoked" })),
    )
    .await;
    assert_eq!(created.status, 201, "{:?}", created.body);
    let secret = created.body["secret"].as_str().unwrap().to_owned();
    let id = created.body["token"]["id"].as_str().unwrap().to_owned();
    let revoked = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/tokens/{id}"),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(revoked.status, 204, "{:?}", revoked.body);
    for (label, owners) in &owners_set {
        let response = whoami_owners(&app, &secret, true, owners).await;
        assert_eq!(response.status, 401, "revoked {label}: {:?}", response.body);
        assert_eq!(response.body["code"], "unauthenticated", "revoked {label}");
    }

    let pending = sign_in(&app, "pending").await;
    for (label, owners) in &owners_set {
        let response = whoami_owners(&app, &pending, true, owners).await;
        assert_eq!(response.status, 403, "pending {label}: {:?}", response.body);
        assert_eq!(response.body["code"], "account_pending", "pending {label}");
    }

    let (disabled, disabled_jwt) = active_user(&app, "disabled").await;
    let mut tx = app.pool.begin().await.unwrap();
    users::set_status(&mut tx, disabled.id, UserStatus::Disabled)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    app.cache.evict(disabled.id);
    for (label, owners) in &owners_set {
        let response = whoami_owners(&app, &disabled_jwt, true, owners).await;
        assert_eq!(
            response.status, 403,
            "disabled {label}: {:?}",
            response.body
        );
        assert_eq!(
            response.body["code"], "account_disabled",
            "disabled {label}"
        );
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_malformed_x_axon_owner_is_never_echoed_or_logged(pool: PgPool) {
    let (buffer, _guard) = capture_logs();
    let app = start(pool, TestOptions::default()).await;
    let (alice, alice_jwt) = active_user(&app, "alice").await;
    let gateway = gateway_token(&app, &alice).await;
    let sentinel = "owner-sentinel-secret-value";
    let owners: Vec<&[u8]> = vec![sentinel.as_bytes()];

    let jwt_response = whoami_owners(&app, &alice_jwt, true, &owners).await;
    assert_eq!(jwt_response.status, 400, "{:?}", jwt_response.body);
    assert_eq!(jwt_response.body["code"], "bad_request");
    let gateway_response = whoami_owners(&app, &gateway, true, &owners).await;
    assert_eq!(gateway_response.status, 400, "{:?}", gateway_response.body);
    assert_eq!(gateway_response.body["code"], "header_not_allowed");

    assert!(!jwt_response.body.to_string().contains(sentinel));
    assert!(!gateway_response.body.to_string().contains(sentinel));
    let log = buffer.text();
    assert!(log.contains("/v1/testkit/whoami"), "{log}");
    assert!(!log.contains(sentinel), "{log}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn removed_member_loses_team_token_and_header_access_at_once_and_rejoin_does_not_restore_token(
    pool: PgPool,
) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, alice_jwt) = active_user(&app, "alice").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;
    let team = make_team(&app, &alice, "Core").await;
    add_member(&app, team, bob.id, TeamRole::Member).await;
    let token = team_gateway_token(&app, &bob, team).await;
    let team_id = team.to_string();

    // Both credentials work, and the member's principal is cached.
    expect_whoami(
        whoami(&app, &token, true, None).await,
        &bob,
        &team_id,
        false,
        "team token before removal",
    );
    expect_whoami(
        whoami(&app, &bob_jwt, true, Some(&team_id)).await,
        &bob,
        &team_id,
        false,
        "header before removal",
    );

    let removed = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/teams/{team}/members/{}", bob.id),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(removed.status, 204, "{:?}", removed.body);

    let token_after = whoami(&app, &token, true, None).await;
    assert_eq!(token_after.status, 401, "{:?}", token_after.body);
    assert_eq!(token_after.body["code"], "unauthenticated");
    let header_after = whoami(&app, &bob_jwt, true, Some(&team_id)).await;
    assert_eq!(header_after.status, 404, "{:?}", header_after.body);
    assert_eq!(header_after.body["code"], "not_found");

    let invite = call_as(
        &app,
        Method::POST,
        &format!("/api/v1/teams/{team}/invites"),
        &alice_jwt,
        Some(json!({})),
    )
    .await;
    assert_eq!(invite.status, 201, "{:?}", invite.body);
    let code = invite.body["code"].as_str().unwrap().to_owned();
    let redeemed = call_as(
        &app,
        Method::POST,
        "/api/v1/invites/redeem",
        &bob_jwt,
        Some(json!({ "code": code })),
    )
    .await;
    assert_eq!(redeemed.status, 200, "{:?}", redeemed.body);

    let old_token = whoami(&app, &token, true, None).await;
    assert_eq!(old_token.status, 401, "{:?}", old_token.body);
    assert_eq!(old_token.body["code"], "unauthenticated");
    expect_whoami(
        whoami(&app, &bob_jwt, true, Some(&team_id)).await,
        &bob,
        &team_id,
        false,
        "header after rejoin",
    );
}
