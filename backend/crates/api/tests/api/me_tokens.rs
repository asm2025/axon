//! `DELETE /api/v1/me` and the gateway-token routes.

use axon_api::testkit::{TestApp, TestOptions, TestResponse};
use axon_config::AuthMode;
use axon_core::Clock as _;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};

use crate::support::{active_user, sign_in, start};

async fn send(
    app: &TestApp,
    method: Method,
    path: &str,
    bearer: &str,
    body: Option<Value>,
) -> TestResponse {
    app.call(method, path, Some(bearer), body).await
}

async fn create(app: &TestApp, jwt: &str, body: Value) -> TestResponse {
    send(app, Method::POST, "/api/v1/tokens", jwt, Some(body)).await
}

fn at(time: OffsetDateTime) -> String {
    time.format(&Rfc3339).unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn tokens_are_shown_once_and_listed_without_secret(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, jwt) = active_user(&app, "alice").await;

    let created = create(&app, &jwt, json!({ "name": "  laptop  " })).await;

    assert_eq!(created.status, 201, "{:?}", created.body);
    let secret = created.body["secret"].as_str().unwrap().to_owned();
    assert_eq!(secret.len(), 47);
    assert!(secret.starts_with("axk_"), "{}", secret.len());
    assert_eq!(created.body["token"]["name"], "laptop");
    assert_eq!(created.body["token"]["prefix"], &secret[..12]);

    let listed = send(&app, Method::GET, "/api/v1/tokens", &jwt, None).await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    let tokens = listed.body.as_array().unwrap();
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0]["id"], created.body["token"]["id"]);
    assert_eq!(tokens[0]["prefix"], &secret[..12]);
    assert!(
        !listed.body.to_string().contains(&secret),
        "the list holds the secret"
    );
    assert!(tokens[0].get("secret").is_none() && tokens[0].get("hash").is_none());

    let stored: Vec<u8> = sqlx::query_scalar("SELECT hash FROM gateway_tokens")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(stored.len(), 32);
    assert_ne!(stored, secret.as_bytes());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn token_cap_is_409(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, jwt) = active_user(&app, "alice").await;

    for index in 0..50 {
        let created = create(&app, &jwt, json!({ "name": format!("token {index}") })).await;
        assert_eq!(created.status, 201, "{index}: {:?}", created.body);
    }
    let refused = create(&app, &jwt, json!({ "name": "one too many" })).await;

    assert_eq!(refused.status, 409);
    assert_eq!(refused.body["code"], "token_limit_reached");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn revoked_and_expired_tokens_fail_at_once(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, jwt) = active_user(&app, "alice").await;

    let revoked = create(&app, &jwt, json!({ "name": "revoked" })).await;
    let secret = revoked.body["secret"].as_str().unwrap().to_owned();
    let id = revoked.body["token"]["id"].as_str().unwrap().to_owned();
    let whoami = |token: String| {
        let app = &app;
        async move {
            app.call(Method::GET, "/v1/testkit/whoami", Some(&token), None)
                .await
        }
    };
    assert_eq!(whoami(secret.clone()).await.status, 200);

    let path = format!("/api/v1/tokens/{id}");
    assert_eq!(
        send(&app, Method::DELETE, &path, &jwt, None).await.status,
        204
    );
    // The token is looked up in the database on every request, so there is nothing to wait for.
    let refused = whoami(secret).await;
    assert_eq!(refused.status, 401, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "unauthenticated");
    // A revoked token is gone from the list, and revoking it again finds nothing.
    let listed = send(&app, Method::GET, "/api/v1/tokens", &jwt, None).await;
    assert_eq!(listed.body, json!([]));
    let again = send(&app, Method::DELETE, &path, &jwt, None).await;
    assert_eq!(again.status, 404);
    assert_eq!(again.body["code"], "not_found");

    let expiring = create(
        &app,
        &jwt,
        json!({ "name": "short", "expires_at": at(app.clock.now() + Duration::minutes(1)) }),
    )
    .await;
    assert_eq!(expiring.status, 201, "{:?}", expiring.body);
    let secret = expiring.body["secret"].as_str().unwrap().to_owned();
    assert_eq!(whoami(secret.clone()).await.status, 200);

    app.clock.advance(Duration::minutes(2));

    assert_eq!(whoami(secret).await.status, 401);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_past_expiry_is_422(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, jwt) = active_user(&app, "alice").await;

    let refused = create(
        &app,
        &jwt,
        json!({ "name": "late", "expires_at": at(app.clock.now() - Duration::minutes(1)) }),
    )
    .await;

    assert_eq!(refused.status, 422, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "validation_failed");
    let listed = send(&app, Method::GET, "/api/v1/tokens", &jwt, None).await;
    assert_eq!(listed.body, json!([]));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn token_routes_refuse_a_pending_user_and_a_bad_id(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let jwt = sign_in(&app, "alice").await;

    let listed = send(&app, Method::GET, "/api/v1/tokens", &jwt, None).await;
    assert_eq!(listed.status, 403);
    assert_eq!(listed.body["code"], "account_pending");
    let created = create(&app, &jwt, json!({ "name": "early" })).await;
    assert_eq!(created.status, 403);
    assert_eq!(created.body["code"], "account_pending");

    let (_, jwt) = active_user(&app, "bob").await;
    let bad = send(&app, Method::DELETE, "/api/v1/tokens/not-an-id", &jwt, None).await;
    assert_eq!(bad.status, 400);
    assert_eq!(bad.body["code"], "bad_request");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn delete_me_requires_the_display_name(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, jwt) = active_user(&app, "alice").await;

    let wrong = send(
        &app,
        Method::DELETE,
        "/api/v1/me",
        &jwt,
        Some(json!({ "confirm_display_name": "Alice" })),
    )
    .await;
    assert_eq!(wrong.status, 422, "{:?}", wrong.body);
    assert_eq!(wrong.body["code"], "validation_failed");
    // The refused text is not echoed.
    assert!(
        !wrong.body.to_string().contains("Alice"),
        "{:?}",
        wrong.body
    );

    let deleted = send(
        &app,
        Method::DELETE,
        "/api/v1/me",
        &jwt,
        Some(json!({ "confirm_display_name": alice.display_name })),
    )
    .await;
    assert_eq!(deleted.status, 204, "{:?}", deleted.body);

    // The deleted principal leaves the cache through `LISTEN`; the same JWT then signs in again as
    // a new, pending user.
    let again = app
        .call_until(StatusCode::OK, Method::GET, "/api/v1/me", Some(&jwt), None)
        .await;
    assert_eq!(again.status, 200, "{:?}", again.body);
    assert_eq!(again.body["user"]["status"], "pending");
    assert_ne!(again.body["user"]["id"], json!(alice.id));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn delete_me_is_refused_in_api_key_mode(pool: PgPool) {
    let app = start(
        pool,
        TestOptions {
            mode: AuthMode::ApiKey,
            ..TestOptions::default()
        },
    )
    .await;
    let key = app.local_key().unwrap().to_owned();
    let me = send(&app, Method::GET, "/api/v1/me", &key, None).await;
    let name = me.body["user"]["display_name"].as_str().unwrap().to_owned();

    let refused = send(
        &app,
        Method::DELETE,
        "/api/v1/me",
        &key,
        Some(json!({ "confirm_display_name": name })),
    )
    .await;

    assert_eq!(refused.status, 403, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "forbidden");
    let still = send(&app, Method::GET, "/api/v1/me", &key, None).await;
    assert_eq!(still.status, 200);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn delete_me_is_refused_for_a_pending_user(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let jwt = sign_in(&app, "alice").await;

    let refused = send(
        &app,
        Method::DELETE,
        "/api/v1/me",
        &jwt,
        Some(json!({ "confirm_display_name": "alice" })),
    )
    .await;

    assert_eq!(refused.status, 403, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "account_pending");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_sole_team_owner_cannot_delete_themselves(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, jwt) = active_user(&app, "alice").await;
    let team = send(
        &app,
        Method::POST,
        "/api/v1/teams",
        &jwt,
        Some(json!({ "name": "Core" })),
    )
    .await;
    assert_eq!(team.status, 201, "{:?}", team.body);

    let refused = send(
        &app,
        Method::DELETE,
        "/api/v1/me",
        &jwt,
        Some(json!({ "confirm_display_name": alice.display_name })),
    )
    .await;

    assert_eq!(refused.status, 409, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "sole_team_owner");
    assert_eq!(refused.body["teams"], json!([team.body["id"]]));
}
