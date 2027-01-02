//! The layers around the routes: request ids, security headers, CORS and the log.
//!
//! The limits (504 and 413) are tested next to `apply_limits`, which is crate-private.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use axon_api::testkit::TestOptions;
use axon_api::{router, worker_router};
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request};
use axum::routing::get as route;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use axon_auth::testkit::capture_logs;

use crate::support::{
    Answer, active_user, gateway_token, get, parts, send, settings, start, unreachable_pool,
    with_headers,
};

const PROBLEM_JSON: &str = "application/problem+json";

async fn api() -> Router {
    router(parts(unreachable_pool(), true).await)
        .unwrap()
        .router
}

/// A request with the given headers.
fn with(method: &str, uri: &str, headers: &[(&str, &str)]) -> Request<Body> {
    let mut request = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        request = request.header(*name, value.as_bytes());
    }
    request.body(Body::empty()).unwrap()
}

/// The `x-request-id` of an answer, which must be there.
fn id_of(answer: &Answer) -> &str {
    answer.header("x-request-id").unwrap()
}

fn is_uuid_v7(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|uuid| uuid.get_version_num() == 7)
}

#[tokio::test]
async fn request_ids_are_kept_or_made() {
    let app = api().await;

    let answer = send(&app, with("GET", "/health", &[("x-request-id", "abc-123")])).await;
    assert_eq!(id_of(&answer), "abc-123");

    let answer = send(&app, with("GET", "/health", &[])).await;
    assert!(is_uuid_v7(id_of(&answer)), "{}", id_of(&answer));

    // The problem of a 404 carries the id of the header.
    let answer = send(
        &app,
        with("GET", "/api/v1/nope", &[("x-request-id", "Req_1.a-b")]),
    )
    .await;
    assert_eq!(answer.status, 404);
    assert_eq!(id_of(&answer), "Req_1.a-b");
    assert_eq!(answer.json()["request_id"], "Req_1.a-b");

    let answer = send(&app, with("GET", "/api/v1/nope", &[])).await;
    assert_eq!(answer.json()["request_id"], id_of(&answer));
}

#[tokio::test]
async fn invalid_request_ids_are_replaced() {
    let app = api().await;
    let too_long = "a".repeat(65);

    for sent in [too_long.as_str(), "has space", "ü", "a/b", ""] {
        let answer = send(&app, with("GET", "/nope", &[("x-request-id", sent)])).await;
        let id = id_of(&answer);
        assert_ne!(id, sent, "{sent:?}");
        assert!(is_uuid_v7(id), "{sent:?} became {id}");
        assert_eq!(answer.json()["request_id"], id, "{sent:?}");
    }

    // 64 characters is the longest id that is kept.
    let longest = "a".repeat(64);
    let answer = send(&app, with("GET", "/health", &[("x-request-id", &longest)])).await;
    assert_eq!(id_of(&answer), longest);
}

#[tokio::test]
async fn api_responses_are_nosniff_and_no_store() {
    let app = api().await;

    for (uri, status) in [("/health", 200), ("/api/v1/nope", 404)] {
        let answer = send(&app, get(uri)).await;
        assert_eq!(answer.status, status, "{uri}");
        assert_eq!(
            answer.header("x-content-type-options"),
            Some("nosniff"),
            "{uri}"
        );
        assert_eq!(answer.header("cache-control"), Some("no-store"), "{uri}");
    }
    let answer = send(&app, get("/api/v1/nope")).await;
    assert_eq!(answer.header("content-type"), Some(PROBLEM_JSON));
}

#[tokio::test]
async fn security_headers_and_ids_are_on_every_kind_of_answer() {
    async fn public() -> ([(&'static str, &'static str); 1], &'static str) {
        ([("cache-control", "public, max-age=60")], "cached")
    }
    let app = axon_api::testkit::with_outer_layers(
        Router::new()
            .route("/boom", route(boom))
            .route("/public", route(public)),
    );

    // A handler cannot make its answer cacheable.
    let answer = send(&app, get("/public")).await;
    assert_eq!(answer.status, 200);
    assert_eq!(answer.header("cache-control"), Some("no-store"));

    // A panic's 500, a 405 and the worker's 404 are rendered again by the normalizer.
    let worker = worker_router(unreachable_pool(), Duration::ZERO);
    for (router, method, uri, status) in [
        (&app, "GET", "/boom", 500),
        (&app, "POST", "/public", 405),
        (&worker, "GET", "/nope", 404),
    ] {
        let answer = send(router, with(method, uri, &[])).await;
        assert_eq!(answer.status, status, "{uri}");
        assert_eq!(
            answer.header("x-content-type-options"),
            Some("nosniff"),
            "{uri}"
        );
        assert_eq!(answer.header("cache-control"), Some("no-store"), "{uri}");
        assert_eq!(answer.json()["request_id"], id_of(&answer), "{uri}");
    }
}

#[tokio::test]
async fn worker_answers_problems_too() {
    let worker = worker_router(unreachable_pool(), Duration::ZERO);

    let answer = send(&worker, with("GET", "/ready", &[])).await;
    assert_eq!(answer.status, 503);
    assert_eq!(answer.header("content-type"), Some(PROBLEM_JSON));
    assert_eq!(answer.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(answer.json()["request_id"], id_of(&answer));

    let answer = send(&worker, with("GET", "/nope", &[])).await;
    assert_eq!(answer.status, 404);
    assert_eq!(answer.header("content-type"), Some(PROBLEM_JSON));
    assert_eq!(answer.json()["code"], "not_found");
    assert_eq!(answer.json()["request_id"], id_of(&answer));
}

fn web_origin() -> String {
    settings()
        .server
        .web_url
        .unwrap()
        .origin()
        .ascii_serialization()
}

#[tokio::test]
async fn cors_allows_the_web_origin_without_credentials() {
    let app = api().await;
    let origin = web_origin();
    let preflight = with(
        "OPTIONS",
        "/health",
        &[
            ("origin", &origin),
            ("access-control-request-method", "GET"),
            ("access-control-request-headers", "authorization,x-api-key"),
        ],
    );
    let answer = send(&app, preflight).await;

    assert!(answer.status.is_success(), "{}", answer.status);
    assert_eq!(
        answer.header("access-control-allow-origin"),
        Some(origin.as_str())
    );
    assert_eq!(answer.header("access-control-allow-credentials"), None);
    assert_eq!(answer.header("access-control-max-age"), Some("600"));
    let methods = answer.header("access-control-allow-methods").unwrap();
    for method in ["GET", "POST", "PATCH", "DELETE"] {
        assert!(methods.contains(method), "{methods}");
    }
    let headers = answer.header("access-control-allow-headers").unwrap();
    for name in [
        "authorization",
        "content-type",
        "x-api-key",
        "x-axon-owner",
        "x-axon-conversation",
        "x-request-id",
    ] {
        assert!(headers.contains(name), "{headers}");
    }

    // A simple request exposes the headers a script may read.
    let answer = send(&app, with("GET", "/health", &[("origin", &origin)])).await;
    assert_eq!(
        answer.header("access-control-allow-origin"),
        Some(origin.as_str())
    );
    assert_eq!(answer.header("access-control-allow-credentials"), None);
    let exposed = answer.header("access-control-expose-headers").unwrap();
    for name in [
        "x-request-id",
        "retry-after",
        "x-gateway-provider",
        "x-gateway-model",
        "x-gateway-attempts",
        "x-gateway-dropped-params",
        "x-axon-message",
        "x-should-retry",
    ] {
        assert!(exposed.contains(name), "{name} missing from {exposed}");
    }
}

#[tokio::test]
async fn cors_headers_are_on_problems_too() {
    let app = api().await;
    let origin = web_origin();

    let answer = send(&app, with("GET", "/api/v1/nope", &[("origin", &origin)])).await;
    assert_eq!(answer.status, 404);
    assert_eq!(answer.header("content-type"), Some(PROBLEM_JSON));
    assert_eq!(
        answer.header("access-control-allow-origin"),
        Some(origin.as_str())
    );
    let exposed = answer.header("access-control-expose-headers").unwrap();
    assert!(
        exposed.contains("x-request-id") && exposed.contains("retry-after"),
        "{exposed}"
    );
    // Still the outer layers' own.
    assert_eq!(answer.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(answer.json()["request_id"], id_of(&answer));

    // The 503 of `/ready` is a problem a script has to read `retry-after` from.
    let answer = send(&app, with("GET", "/ready", &[("origin", &origin)])).await;
    assert_eq!(answer.status, 503);
    assert_eq!(
        answer.header("access-control-allow-origin"),
        Some(origin.as_str())
    );
    assert_eq!(answer.header("retry-after"), Some("5"));
}

#[tokio::test]
async fn cors_refuses_other_origins() {
    let app = api().await;
    for origin in ["https://evil.test", "*", "null"] {
        let preflight = with(
            "OPTIONS",
            "/health",
            &[("origin", origin), ("access-control-request-method", "GET")],
        );
        let answer = send(&app, preflight).await;
        assert_eq!(
            answer.header("access-control-allow-origin"),
            None,
            "{origin}"
        );

        let answer = send(&app, with("GET", "/health", &[("origin", origin)])).await;
        assert_eq!(
            answer.header("access-control-allow-origin"),
            None,
            "{origin}"
        );
    }
}

#[tokio::test]
async fn cors_allows_each_configured_origin_and_nothing_else() {
    let mut parts = parts(unreachable_pool(), true).await;
    let mut configured = (*parts.settings).clone();
    configured.server.cors.allowed_origins = vec![
        "https://one.test".to_owned(),
        "https://two.test:8443".to_owned(),
    ];
    parts.settings = Arc::new(configured);
    let app = router(parts).unwrap().router;

    for origin in ["https://one.test", "https://two.test:8443"] {
        let preflight = with(
            "OPTIONS",
            "/health",
            &[("origin", origin), ("access-control-request-method", "GET")],
        );
        let answer = send(&app, preflight).await;
        assert_eq!(
            answer.header("access-control-allow-origin"),
            Some(origin),
            "{origin}"
        );
        let answer = send(&app, with("GET", "/health", &[("origin", origin)])).await;
        assert_eq!(
            answer.header("access-control-allow-origin"),
            Some(origin),
            "{origin}"
        );
    }
    for origin in ["https://web.test", "https://evil.test", "*", "null"] {
        let answer = send(&app, with("GET", "/health", &[("origin", origin)])).await;
        assert_eq!(
            answer.header("access-control-allow-origin"),
            None,
            "{origin}"
        );
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_api_body_limit_is_413_with_the_problem_headers(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, jwt) = active_user(&app, "alice").await;
    let large = json!({ "name": "x".repeat(70_000) });

    let answer = app
        .call(Method::POST, "/api/v1/tokens", Some(&jwt), Some(large))
        .await;

    assert_eq!(answer.status, 413, "{:?}", answer.body);
    assert_eq!(answer.body["code"], "payload_too_large");
    assert_eq!(
        answer.headers["content-type"].to_str().unwrap(),
        PROBLEM_JSON
    );
    assert_eq!(
        answer.headers["x-content-type-options"].to_str().unwrap(),
        "nosniff"
    );
    assert_eq!(
        answer.headers["cache-control"].to_str().unwrap(),
        "no-store"
    );
}

async fn unauthenticated() -> axon_api::ApiError {
    axon_api::ApiError::new(axon_core::wire::ErrorCode::Unauthenticated)
}

#[tokio::test]
async fn logs_never_hold_credentials() {
    let (buffer, _guard) = capture_logs();
    // The layers alone, around a stand-in route that answers 401. The real authentication is
    // under the same test in `real_authentication_never_logs_credentials`.
    let app = axon_api::testkit::with_outer_layers(
        Router::new().route("/api/v1/me", route(unauthenticated)),
    );
    let (s1, s2, s3) = ("s1-bearer-secret", "s2-api-key-secret", "s3-query-secret");

    for (uri, id) in [
        (format!("/api/v1/me?access_token={s3}"), "id-matched"),
        (format!("/api/v1/nope?access_token={s3}"), "id-unmatched"),
    ] {
        let request = with(
            "GET",
            &uri,
            &[
                ("authorization", &format!("Bearer {s1}")),
                ("x-api-key", s2),
                ("x-request-id", id),
            ],
        );
        let answer = send(&app, request).await;
        assert!(
            answer.status == 401 || answer.status == 404,
            "{}",
            answer.status
        );
    }

    let log = buffer.text();
    for expected in [
        "/api/v1/me",
        "unmatched",
        "id-matched",
        "id-unmatched",
        "status=401",
        "status=404",
        "latency_ms=",
    ] {
        assert!(log.contains(expected), "{expected} is missing from:\n{log}");
    }
    for forbidden in [s1, s2, s3, "/api/v1/nope", "access_token"] {
        assert!(!log.contains(forbidden), "{forbidden} is in:\n{log}");
    }
}

/// `jwt` with the signature of another token: a well formed JWT that no key of the issuer signed.
fn with_bad_signature(jwt: &str, other: &str) -> String {
    let (signed, _) = jwt.rsplit_once('.').unwrap();
    let (_, signature) = other.rsplit_once('.').unwrap();
    format!("{signed}.{signature}")
}

/// A request of the test below: the uri, what it is, its credential headers, the status it must get
/// and the request id it carries.
type Case<'a> = (&'a str, &'a str, Vec<(&'a str, String)>, u16, &'a str);

/// The real authentication path, on the routes that sit behind it: whatever the credential is (a
/// forged access token, a gateway secret nobody holds, a query parameter, or a valid one of either
/// kind), the secret reaches neither the log nor the body of an answer, and the route template and
/// the request id do reach the log.
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn real_authentication_never_logs_credentials(pool: PgPool) {
    let (buffer, _guard) = capture_logs();
    let app = start(pool, TestOptions::default()).await;
    let (user, jwt) = active_user(&app, "alice").await;
    let other = app.token("bob", None, false).unwrap();
    let forged = with_bad_signature(&jwt, &other);
    let gateway = gateway_token(&app, &user).await;
    let unknown_key = "axk_s5-unknown-gateway-secret";
    let query = "s6-query-secret";

    let bearer = |token: &str| format!("Bearer {token}");
    let valid_me = format!("/api/v1/me?access_token={query}");
    let cases: [Case; 6] = [
        (
            "/api/v1/me",
            "forged",
            vec![("authorization", bearer(&forged))],
            401,
            "id-forged",
        ),
        (
            "/v1/testkit/whoami",
            "unknown key",
            vec![("x-api-key", unknown_key.to_owned())],
            401,
            "id-unknown-key",
        ),
        (
            &format!("/api/v1/me?access_token={query}"),
            "query only",
            vec![],
            401,
            "id-query",
        ),
        (
            &valid_me,
            "valid access token and a query",
            vec![("authorization", bearer(&jwt))],
            200,
            "id-valid-jwt",
        ),
        (
            "/v1/testkit/whoami",
            "valid gateway token in x-api-key",
            vec![("x-api-key", gateway.clone())],
            200,
            "id-valid-key",
        ),
        (
            "/v1/testkit/whoami",
            "valid gateway token as bearer",
            vec![("authorization", bearer(&gateway))],
            200,
            "id-valid-bearer",
        ),
    ];

    let mut bodies = String::new();
    for (uri, what, headers, status, id) in cases {
        let mut pairs: Vec<(&str, &str)> = headers
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        pairs.push(("x-request-id", id));
        let answer = app
            .call_from(
                IpAddr::from([127, 0, 0, 1]),
                with_headers("GET", uri, &pairs),
            )
            .await;
        assert_eq!(answer.status, status, "{what}: {:?}", answer.body);
        bodies.push_str(&answer.body.to_string());
    }

    let log = buffer.text();
    for expected in [
        "/api/v1/me",
        "/v1/testkit/whoami",
        "id-forged",
        "id-unknown-key",
        "id-query",
        "id-valid-jwt",
        "id-valid-key",
        "id-valid-bearer",
        "status=401",
        "status=200",
    ] {
        assert!(log.contains(expected), "{expected} is missing from:\n{log}");
    }
    let mut secrets = vec![
        forged.as_str(),
        jwt.as_str(),
        gateway.as_str(),
        unknown_key,
        query,
        "access_token",
    ];
    // The parts of a JWT would give it away as well, the signature above all.
    secrets.extend(jwt.split('.'));
    secrets.extend(forged.rsplit('.').next());
    for secret in secrets {
        assert!(!log.contains(secret), "{secret} is in the log:\n{log}");
        assert!(!bodies.contains(secret), "{secret} is in an answer");
    }
}

async fn boom() -> &'static str {
    std::panic::resume_unwind(Box::new("secret-panic-payload"))
}

#[tokio::test]
async fn a_panic_is_logged_with_the_request_id_and_not_its_payload() {
    let (buffer, _guard) = capture_logs();
    let app = axon_api::testkit::with_outer_layers(Router::new().route("/boom", route(boom)));
    let answer = send(&app, with("GET", "/boom", &[("x-request-id", "id-panic")])).await;

    assert_eq!(answer.status, 500);
    assert_eq!(answer.json()["request_id"], "id-panic");
    let log = buffer.text();
    let line = log
        .lines()
        .find(|line| line.contains("a handler panicked"))
        .unwrap_or_else(|| panic!("no panic line in:\n{log}"));
    assert!(line.contains("id-panic"), "{line}");
    assert!(!log.contains("secret-panic-payload"), "{log}");
}

fn probe() {
    tracing::info!("callsite-probe");
}

/// A callsite that a thread without a subscriber reaches first is still logged to a capture on
/// another thread (see `ALWAYS_REGISTERED` in `axon_http::testkit`): run alone, this fails
/// without it.
#[test]
fn a_capture_hears_a_callsite_that_a_thread_without_a_subscriber_reached_first() {
    let (buffer, _guard) = capture_logs();

    std::thread::spawn(probe).join().unwrap();
    probe();

    assert!(
        buffer.text().contains("callsite-probe"),
        "{}",
        buffer.text()
    );
}
