//! Authentication, the extractors, `GET /api/v1/auth/config` and `GET /api/v1/me`.

use std::net::IpAddr;

use axon_api::testkit::{TestApp, TestOptions, TestResponse};
use axon_auth::{Principal, Teams};
use axon_config::AuthMode;
use axon_core::TeamRole;
use axon_data::{LOCAL_ISSUER, LOCAL_SUBJECT, teams, users};
use axum::http::Method;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use axon_auth::testkit::capture_logs;

use crate::support::{active_user, context, gateway_token, limit, row, start, with_headers};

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
