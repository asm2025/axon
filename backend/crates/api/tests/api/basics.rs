//! `/health`, `/ready`, the fallback, the 405 answer and the panic catcher.

use axon_api::testkit::TestOptions;
use axon_api::{ApiParts, router, worker_router};
use axum::Router;
use axum::routing::get as route;
use serde_json::json;
use sqlx::PgPool;

use crate::support::{get, parts, request, send, start, unreachable_pool};

const PROBLEM_JSON: &str = "application/problem+json";

async fn api(pool: PgPool, keys_loaded: bool) -> Router {
    let parts: ApiParts = parts(pool, keys_loaded).await;
    router(parts).unwrap().router
}

#[tokio::test]
async fn health_answers_ok() {
    // `/health` never looks at the database: not even an unreachable one makes it fail.
    let app = api(unreachable_pool(), false).await;
    let answer = send(&app, get("/health")).await;

    assert_eq!(answer.status, 200);
    assert_eq!(answer.json(), json!({ "status": "ok" }));
}

#[tokio::test]
async fn ready_is_503_while_the_database_is_down() {
    let app = api(unreachable_pool(), true).await;
    let answer = send(&app, get("/ready")).await;

    assert_eq!(answer.status, 503);
    assert_eq!(answer.header("retry-after"), Some("5"));
    assert_eq!(answer.header("content-type"), Some(PROBLEM_JSON));
    let problem = answer.json();
    assert_eq!(problem["code"], "service_unavailable");
    assert_eq!(problem["request_id"], "test-request");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn ready_is_503_until_the_keys_load(pool: PgPool) {
    let app = api(pool, false).await;
    let answer = send(&app, get("/ready")).await;

    assert_eq!(answer.status, 503);
    assert_eq!(answer.header("retry-after"), Some("5"));
    assert_eq!(answer.json()["code"], "service_unavailable");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn ready_is_ok_when_everything_is_up(pool: PgPool) {
    let app = api(pool.clone(), true).await;
    let answer = send(&app, get("/ready")).await;
    assert_eq!(answer.status, 200);
    assert_eq!(answer.json(), json!({ "status": "ok" }));

    // The worker asks the database only.
    let worker = worker_router(pool);
    let answer = send(&worker, get("/ready")).await;
    assert_eq!(answer.status, 200);
    assert_eq!(answer.json(), json!({ "status": "ok" }));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn ready_is_503_once_the_user_change_listener_has_stopped(pool: PgPool) {
    let mut app = start(pool, TestOptions::default()).await;
    let ready = app
        .call(axum::http::Method::GET, "/ready", None, None)
        .await;
    assert_eq!(ready.status, 200, "{:?}", ready.body);

    app.stop_listener().await;

    let answer = app
        .call(axum::http::Method::GET, "/ready", None, None)
        .await;
    assert_eq!(answer.status, 503, "{:?}", answer.body);
    assert_eq!(
        answer
            .headers
            .get("retry-after")
            .map(|v| v.to_str().unwrap()),
        Some("5")
    );
    assert_eq!(answer.body["code"], "service_unavailable");
}

#[tokio::test]
async fn the_worker_is_not_ready_without_its_database() {
    let worker = worker_router(unreachable_pool());

    assert_eq!(send(&worker, get("/health")).await.status, 200);
    let answer = send(&worker, get("/ready")).await;
    assert_eq!(answer.status, 503);
    assert_eq!(answer.header("retry-after"), Some("5"));
    assert_eq!(answer.header("content-type"), Some(PROBLEM_JSON));
}

#[tokio::test]
async fn unknown_paths_and_methods_are_problems() {
    let app = api(unreachable_pool(), true).await;

    let answer = send(&app, get("/api/v1/nope")).await;
    assert_eq!(answer.status, 404);
    assert_eq!(answer.header("content-type"), Some(PROBLEM_JSON));
    assert_eq!(answer.json()["code"], "not_found");
    assert_eq!(answer.json()["request_id"], "test-request");

    let answer = send(&app, request("PUT", "/health")).await;
    assert_eq!(answer.status, 405);
    assert_eq!(answer.header("content-type"), Some(PROBLEM_JSON));
    assert_eq!(answer.json()["code"], "method_not_allowed");
    assert!(
        answer
            .header("allow")
            .is_some_and(|allow| allow.contains("GET"))
    );
}

async fn boom() -> &'static str {
    std::panic::resume_unwind(Box::new("boom"))
}

#[tokio::test]
async fn panics_become_internal() {
    let app = axon_api::testkit::with_outer_layers(Router::new().route("/boom", route(boom)));
    let answer = send(&app, get("/boom")).await;

    assert_eq!(answer.status, 500);
    assert_eq!(answer.header("content-type"), Some(PROBLEM_JSON));
    let problem = answer.json();
    assert_eq!(problem["code"], "internal");
    assert_eq!(problem["request_id"], "test-request");
    assert!(!String::from_utf8_lossy(&answer.body).contains("boom"));
}
