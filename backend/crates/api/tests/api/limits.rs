//! The IP rate limit and the client address it keys on. The user and provisioning limits are
//! tested next to their layers and, end to end, with the routes that use them.

use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::sync::Arc;

use axon_api::router;
use axon_api::testkit::TestOptions;
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::Request;

use sqlx::PgPool;

use crate::support::{Answer, limit, parts, send, settings, start, unreachable_pool};

const PROBLEM_JSON: &str = "application/problem+json";

/// The API with `rate_limit.ip` at `burst` requests and one more a minute (so no request of a test
/// sees the quota replenish), and `trusted` as `server.trusted_proxies`.
async fn app(burst: u32, trusted: &[&str]) -> Router {
    let mut parts = parts(unreachable_pool(), true).await;
    let mut settings = (*parts.settings).clone();
    settings.rate_limit.ip.burst = NonZeroU32::new(burst).unwrap();
    settings.rate_limit.ip.per_minute = NonZeroU32::MIN;
    settings.server.trusted_proxies = trusted.iter().map(|net| net.parse().unwrap()).collect();
    parts.settings = Arc::new(settings);
    router(parts).unwrap().router
}

/// A `GET` of `uri` from the connection `peer`, with the given headers.
fn from(peer: &str, uri: &str, headers: &[(&str, &str)]) -> Request<Body> {
    let mut request = Request::builder().uri(uri);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let mut request = request.body(Body::empty()).unwrap();
    let peer = SocketAddr::new(peer.parse().unwrap(), 40_000);
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

/// A route of the limited group, which holds no route yet: its 404 is what counts.
const LIMITED: &str = "/api/v1/anything";

fn assert_limited(answer: &Answer) {
    assert_eq!(answer.status, 429);
    assert_eq!(answer.header("content-type"), Some(PROBLEM_JSON));
    let problem = answer.json();
    assert_eq!(problem["code"], "rate_limited");
    assert_eq!(problem["status"], 429);
    assert_eq!(
        problem["request_id"],
        answer.header("x-request-id").unwrap()
    );
    let wait: u64 = answer.header("retry-after").unwrap().parse().unwrap();
    assert!((1..=60).contains(&wait), "{wait}");
}

#[tokio::test]
async fn forged_forwarded_for_is_ignored() {
    let app = app(1, &[]).await;

    let first = send(
        &app,
        from("192.0.2.1", LIMITED, &[("x-forwarded-for", "203.0.113.9")]),
    )
    .await;
    assert_eq!(first.status, 404);

    // The peer is not a trusted proxy: the header does not give it another quota.
    let second = send(
        &app,
        from("192.0.2.1", LIMITED, &[("x-forwarded-for", "203.0.113.10")]),
    )
    .await;
    assert_limited(&second);

    // Another peer has a quota of its own.
    let other = send(&app, from("192.0.2.2", LIMITED, &[])).await;
    assert_eq!(other.status, 404);
}

#[tokio::test]
async fn a_refused_request_keeps_the_headers_a_browser_needs() {
    let app = app(1, &[]).await;
    let origin = settings()
        .server
        .web_url
        .unwrap()
        .origin()
        .ascii_serialization();
    let headers = [("origin", origin.as_str()), ("x-request-id", "limit-1")];

    assert_eq!(
        send(&app, from("192.0.2.1", LIMITED, &headers))
            .await
            .status,
        404
    );
    let answer = send(&app, from("192.0.2.1", LIMITED, &headers)).await;

    assert_limited(&answer);
    assert_eq!(answer.header("x-request-id"), Some("limit-1"));
    assert_eq!(
        answer.header("access-control-allow-origin"),
        Some(origin.as_str())
    );
    let exposed = answer.header("access-control-expose-headers").unwrap();
    assert!(exposed.contains("retry-after"), "{exposed}");
    assert_eq!(answer.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(answer.header("cache-control"), Some("no-store"));
}

#[tokio::test]
async fn health_is_not_rate_limited() {
    let app = app(1, &[]).await;

    for _ in 0..5 {
        let answer = send(&app, from("192.0.2.1", "/health", &[])).await;
        assert_eq!(answer.status, 200);
    }

    // The probes took nothing from the client's quota.
    let answer = send(&app, from("192.0.2.1", LIMITED, &[])).await;
    assert_eq!(answer.status, 404);
    let answer = send(&app, from("192.0.2.1", LIMITED, &[])).await;
    assert_limited(&answer);
}

#[tokio::test]
async fn a_preflight_is_not_limited() {
    let app = app(1, &[]).await;
    let origin = settings()
        .server
        .web_url
        .unwrap()
        .origin()
        .ascii_serialization();

    for _ in 0..3 {
        let mut request = from(
            "192.0.2.1",
            LIMITED,
            &[
                ("origin", origin.as_str()),
                ("access-control-request-method", "GET"),
            ],
        );
        *request.method_mut() = axum::http::Method::OPTIONS;
        let answer = send(&app, request).await;
        assert!(answer.status.is_success(), "{}", answer.status);
    }
    assert_eq!(
        send(&app, from("192.0.2.1", LIMITED, &[])).await.status,
        404
    );
}

#[tokio::test]
async fn a_trusted_proxy_forwards_the_client() {
    let app = app(1, &["10.0.0.0/8"]).await;
    let via = |client: &'static str| from("10.0.0.1", LIMITED, &[("x-forwarded-for", client)]);

    assert_eq!(send(&app, via("203.0.113.9")).await.status, 404);
    // Another client behind the same proxy.
    assert_eq!(send(&app, via("203.0.113.10")).await.status, 404);
    // The first one again.
    assert_limited(&send(&app, via("203.0.113.9")).await);
    // A client that forges a first hop is counted by the address the proxy appended.
    assert_limited(&send(&app, via("198.51.100.1, 203.0.113.9")).await);
}

#[tokio::test]
async fn an_ipv6_client_is_limited_by_its_64() {
    let app = app(1, &[]).await;

    assert_eq!(
        send(&app, from("2001:db8:1:2::1", LIMITED, &[]))
            .await
            .status,
        404
    );
    assert_limited(&send(&app, from("2001:db8:1:2:ffff::9", LIMITED, &[])).await);
    assert_eq!(
        send(&app, from("2001:db8:1:3::1", LIMITED, &[]))
            .await
            .status,
        404
    );
}

/// A credential of the shape of a gateway token: `axk_` and 43 characters.
const GATEWAY_SHAPED: &str = "axk_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn ip_limit_applies_before_credentials(pool: PgPool) {
    let mut options = TestOptions::default();
    options.rate_limit.ip = limit(1, 1);
    let app = start(pool, options).await;
    // `close` marks the pool closed when it is called; awaiting it would wait for the connection
    // that the `LISTEN` task holds. So the future is dropped, and the database is out of reach.
    drop(app.pool.close());
    let request = || {
        from(
            "192.0.2.1",
            "/v1/testkit/whoami",
            &[("authorization", &format!("Bearer {GATEWAY_SHAPED}"))],
        )
    };

    // The first request is let through by the IP limit, reads its credential and reaches the database.
    let first = send(&app.router, request()).await;
    assert_eq!(first.status, 503, "{:?}", first.json());
    assert!(first.header("retry-after").is_some());

    // The next is refused by the limit alone: no credential is read, no database is asked.
    let second = send(&app.router, request()).await;
    assert_limited(&second);
}
