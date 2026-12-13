//! The layers around the routes: request ids, security headers, CORS and the log.
//!
//! The limits (504 and 413) are tested next to `apply_limits`, which is crate-private.

use std::io;
use std::sync::{Arc, Mutex};

use axon_api::{router, worker_router};
use axum::Router;
use axum::body::Body;
use axum::http::Request;
use axum::routing::get as route;
use tracing::Level;
use uuid::Uuid;

use crate::support::{Answer, get, parts, send, settings, unreachable_pool};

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
    let worker = worker_router(unreachable_pool());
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
    let worker = worker_router(unreachable_pool());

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
    for name in ["authorization", "content-type", "x-api-key", "x-request-id"] {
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
    assert!(
        exposed.contains("x-request-id") && exposed.contains("retry-after"),
        "{exposed}"
    );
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
    let preflight = with(
        "OPTIONS",
        "/health",
        &[
            ("origin", "https://evil.test"),
            ("access-control-request-method", "GET"),
        ],
    );
    let answer = send(&app, preflight).await;
    assert_eq!(answer.header("access-control-allow-origin"), None);

    let answer = send(
        &app,
        with("GET", "/health", &[("origin", "https://evil.test")]),
    )
    .await;
    assert_eq!(answer.header("access-control-allow-origin"), None);
}

/// A `tracing` writer into memory.
#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Buffer {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl io::Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Installs a subscriber at `TRACE` for the current thread, until the guard drops.
fn capture() -> (Buffer, tracing::subscriber::DefaultGuard) {
    let buffer = Buffer::default();
    let writer = buffer.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    (buffer, tracing::subscriber::set_default(subscriber))
}

async fn unauthenticated() -> axon_api::ApiError {
    axon_api::ApiError::new(axon_core::wire::ErrorCode::Unauthenticated)
}

#[tokio::test]
async fn logs_never_hold_credentials() {
    let (buffer, _guard) = capture();
    // `/me` and the authentication come with a later task: a stand-in route that answers 401.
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
    for expected in ["/api/v1/me", "unmatched", "id-matched", "id-unmatched"] {
        assert!(log.contains(expected), "{expected} is missing from:\n{log}");
    }
    for forbidden in [s1, s2, s3, "/api/v1/nope", "access_token"] {
        assert!(!log.contains(forbidden), "{forbidden} is in:\n{log}");
    }
}

async fn boom() -> &'static str {
    std::panic::resume_unwind(Box::new("secret-panic-payload"))
}

#[tokio::test]
async fn a_panic_is_logged_with_the_request_id_and_not_its_payload() {
    let (buffer, _guard) = capture();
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
