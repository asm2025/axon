//! `/health`, `/ready`, the fallback, the 405 answer and the panic catcher.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axon_api::testkit::TestOptions;
use axon_api::{ApiParts, router, worker_router};
use axum::Router;
use axum::routing::get as route;
use serde_json::json;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tokio::task::JoinSet;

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
    let worker = worker_router(pool, Duration::ZERO);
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

/// A pool over the database of `pool` that counts what is taken from it: a connection it opens, and
/// an idle one it hands out again. Every acquire is one or the other.
fn counted(pool: &PgPool) -> (PgPool, Arc<AtomicUsize>) {
    let acquires = Arc::new(AtomicUsize::new(0));
    let opened = Arc::clone(&acquires);
    let reused = Arc::clone(&acquires);
    let counted = PgPoolOptions::new()
        .max_connections(5)
        .after_connect(move |_, _| {
            let opened = Arc::clone(&opened);
            Box::pin(async move {
                opened.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
        })
        .before_acquire(move |_, _| {
            let reused = Arc::clone(&reused);
            Box::pin(async move {
                reused.fetch_add(1, Ordering::SeqCst);
                Ok(true)
            })
        })
        .connect_lazy_with((*pool.connect_options()).clone());
    (counted, acquires)
}

/// Sends `count` concurrent `GET /ready` to `router`, and returns the statuses.
async fn flood(router: &Router, count: usize) -> Vec<u16> {
    let mut probes = JoinSet::new();
    for _ in 0..count {
        let router = router.clone();
        probes.spawn(async move { send(&router, get("/ready")).await.status.as_u16() });
    }
    let mut statuses = Vec::new();
    while let Some(status) = probes.join_next().await {
        statuses.push(status.unwrap());
    }
    statuses
}

/// The cache lives a very long time here: a flood is over long before it ends, whatever the load.
const LONG: Duration = Duration::from_secs(3600);

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_flood_of_ready_probes_takes_one_connection(pool: PgPool) {
    let (counted, acquires) = counted(&pool);
    let mut parts = parts(counted, true).await;
    parts.ready_ttl = LONG;
    let app = router(parts).unwrap().router;
    acquires.store(0, Ordering::SeqCst);

    let statuses = flood(&app, 32).await;

    assert_eq!(statuses, vec![200; 32]);
    assert_eq!(acquires.load(Ordering::SeqCst), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_flood_of_probes_of_a_process_that_is_not_ready_takes_one_connection(pool: PgPool) {
    let (counted, acquires) = counted(&pool);
    // The keys are not loaded: the answer is 503, and it is kept as well.
    let mut parts = parts(counted, false).await;
    parts.ready_ttl = LONG;
    let app = router(parts).unwrap().router;
    acquires.store(0, Ordering::SeqCst);

    let statuses = flood(&app, 32).await;

    assert_eq!(statuses, vec![503; 32]);
    assert_eq!(acquires.load(Ordering::SeqCst), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_flood_of_worker_probes_takes_one_connection(pool: PgPool) {
    let (counted, acquires) = counted(&pool);
    let worker = worker_router(counted, LONG);

    let statuses = flood(&worker, 32).await;

    assert_eq!(statuses, vec![200; 32]);
    assert_eq!(acquires.load(Ordering::SeqCst), 1);
}

/// With a zero lifetime nothing is kept: every probe checks. It also shows that the counter of the
/// tests above counts what it should.
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_answer_that_is_not_kept_is_checked_again(pool: PgPool) {
    let (counted, acquires) = counted(&pool);
    let worker = worker_router(counted, Duration::ZERO);

    for _ in 0..3 {
        assert_eq!(send(&worker, get("/ready")).await.status, 200);
    }

    assert_eq!(acquires.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn the_worker_is_not_ready_without_its_database() {
    let worker = worker_router(unreachable_pool(), Duration::ZERO);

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
