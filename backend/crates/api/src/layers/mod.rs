//! The layers around the routes: request ids, the trace span, the problem normalizer, the panic
//! catcher, the security headers, CORS, the client address, the rate limits and the limits.
//!
//! Outermost first, `common_layers` is: the request id (sanitized and set on the request, echoed on
//! the response), the security headers, the trace span, the normalizer, the panic catcher. The headers sit
//! outside the normalizer because it renders a failed response again, and a response it renders
//! has to carry them too. The same goes for CORS, which only the API has: `outer_layers` puts it
//! right outside the normalizer (inside the trace span and the headers), so a browser can read
//! the problem of a failed cross-origin request and its `x-request-id` and `retry-after`.
//!
//! The rate limits are applied to groups of routes by whoever builds the group, inside the
//! normalizer: a `429` is an [`ApiError`], so the normalizer gives it its request id, and CORS and
//! the security headers, which are outside it, reach it. `outer_layers` sets the client address
//! innermost, for the whole API router, so every limit and the authentication gate find it.

use std::any::Any;
use std::sync::Arc;
use std::time::Duration;

use axon_config::Settings;
use axon_core::wire::ErrorCode;
use axum::Router;
use axum::extract::{DefaultBodyLimit, MatchedPath, Request};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use ipnet::IpNet;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;
use tracing::Span;
use uuid::Uuid;

use crate::ApiBuildError;
use crate::error::{ApiError, REQUEST_ID, normalize};

pub(crate) mod client_ip;
pub mod concurrency;
pub(crate) mod rate_limit;

pub use concurrency::{CallGuard, ConcurrencyTracker};
pub use rate_limit::RateLimiters;

/// The longest request id a client may send.
const MAX_REQUEST_ID_LEN: usize = 64;

/// How long a browser may cache a preflight answer.
const CORS_MAX_AGE: Duration = Duration::from_secs(600);

/// What a trace span calls a request that matched no route.
const UNMATCHED: &str = "unmatched";

/// How long a request may take and how much body it may bring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// A request that takes longer is answered 504 `request_timeout`.
    pub request_timeout: Duration,
    /// A body longer than this is refused with 413 `payload_too_large`.
    pub body_limit: usize,
}

impl Limits {
    /// The limits of `/api/v1`.
    pub const API: Self = Self {
        request_timeout: Duration::from_secs(30),
        body_limit: 65_536,
    };
}

/// `router` under `limits`. Apply it after the authentication `route_layer`, so the timeout wraps
/// it.
pub(crate) fn apply_limits<S>(router: Router<S>, limits: Limits) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    router
        .layer(DefaultBodyLimit::max(limits.body_limit))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::GATEWAY_TIMEOUT,
            limits.request_timeout,
        ))
}

/// The layers every router has, with the answers for what no route handles.
pub(crate) fn common_layers(router: Router) -> Router {
    stack(router, None)
}

/// What only the API router has.
struct ApiOnly {
    cors: CorsLayer,
    trusted_proxies: Arc<[IpNet]>,
}

/// [`common_layers`], CORS just outside the normalizer for the origins of `settings`, and the
/// client address (see [`ClientIp`]) innermost, resolved behind `server.trusted_proxies`.
///
/// # Errors
///
/// [`ApiBuildError::Cors`] when an origin cannot be a header value.
pub(crate) fn outer_layers(router: Router, settings: &Settings) -> Result<Router, ApiBuildError> {
    Ok(stack(
        router,
        Some(ApiOnly {
            cors: cors(settings)?,
            trusted_proxies: settings.server.trusted_proxies.clone().into(),
        }),
    ))
}

fn stack(router: Router, api: Option<ApiOnly>) -> Router {
    let router = router
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed);
    let (router, cors) = match api {
        Some(api) => (
            router.layer(middleware::from_fn_with_state(
                api.trusted_proxies,
                client_ip::resolve_layer,
            )),
            Some(api.cors),
        ),
        None => (router, None),
    };
    let router = router
        .layer(CatchPanicLayer::custom(panicked))
        .layer(middleware::from_fn(normalize));
    // Outside the normalizer, which renders a failed response again and would drop the CORS headers.
    let router = match cors {
        Some(cors) => router.layer(cors),
        None => router,
    };
    router
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(make_span)
                .on_request(())
                .on_response(record_response)
                .on_failure(()),
        )
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(middleware::from_fn(request_id))
}

fn cors(settings: &Settings) -> Result<CorsLayer, ApiBuildError> {
    let origins = settings
        .cors_origins()
        .iter()
        .map(|origin| HeaderValue::from_str(origin))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| ApiBuildError::Cors)?;
    Ok(CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([Method::GET, Method::POST, Method::PATCH, Method::DELETE])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            HeaderName::from_static("x-api-key"),
            crate::AXON_OWNER_HEADER,
            HeaderName::from_static("x-axon-conversation"),
            REQUEST_ID,
        ])
        .expose_headers([
            REQUEST_ID,
            header::RETRY_AFTER,
            HeaderName::from_static("x-gateway-provider"),
            HeaderName::from_static("x-gateway-model"),
            HeaderName::from_static("x-gateway-attempts"),
            HeaderName::from_static("x-gateway-dropped-params"),
            HeaderName::from_static("x-axon-message"),
            HeaderName::from_static("x-should-retry"),
        ])
        .max_age(CORS_MAX_AGE))
}

/// Keeps an incoming `x-request-id` of 1 to 64 characters from `[A-Za-z0-9._-]`, replaces any other
/// (or none) with a new `UUIDv7`, and echoes the result on the response. Everything below reads the
/// id from the request header, so it never sees one that was not checked.
async fn request_id(mut request: Request, next: Next) -> Response {
    let id = request
        .headers()
        .get(&REQUEST_ID)
        .filter(|value| is_valid_request_id(value.as_bytes()))
        .cloned()
        .unwrap_or_else(new_request_id);
    request.headers_mut().insert(REQUEST_ID, id.clone());
    let mut response = next.run(request).await;
    response.headers_mut().insert(REQUEST_ID, id);
    response
}

fn is_valid_request_id(id: &[u8]) -> bool {
    (1..=MAX_REQUEST_ID_LEN).contains(&id.len())
        && id
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn new_request_id() -> HeaderValue {
    // A hyphenated UUID is always a valid header value; the fallback is never used.
    HeaderValue::from_str(&Uuid::now_v7().to_string())
        .unwrap_or_else(|_| HeaderValue::from_static("request-id-unavailable"))
}

/// The span of a request: its method, the matched route template (never the URI, whose query may
/// hold a token), its request id, and, once it is answered, the status and the latency. Headers
/// and bodies are never recorded.
fn make_span<B>(request: &Request<B>) -> Span {
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map_or(UNMATCHED, MatchedPath::as_str);
    let request_id = request
        .headers()
        .get(&REQUEST_ID)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    tracing::info_span!(
        "request",
        method = %request.method(),
        route,
        request_id,
        status = tracing::field::Empty,
        latency_ms = tracing::field::Empty,
    )
}

fn record_response<B>(response: &Response<B>, latency: Duration, span: &Span) {
    span.record("status", response.status().as_u16());
    span.record(
        "latency_ms",
        u64::try_from(latency.as_millis()).unwrap_or(u64::MAX),
    );
    tracing::info!("request finished");
}

pub(crate) async fn not_found() -> ApiError {
    ApiError::new(ErrorCode::NotFound)
}

async fn method_not_allowed() -> ApiError {
    ApiError::new(ErrorCode::MethodNotAllowed)
}

/// A panic in a handler is a 500. The payload may hold anything a handler formatted, so it is not
/// logged here, and the server's panic hook (`axon_server::install_panic_hook`) logs the location of
/// the panic and never the payload. The line carries the request id through the trace span, which is
/// outside the panic catcher.
fn panicked(_panic: Box<dyn Any + Send + 'static>) -> Response {
    tracing::error!("a handler panicked");
    ApiError::new(ErrorCode::Internal).into_response()
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::routing::{get, post};
    use http_body_util::BodyExt as _;
    use serde_json::Value;
    use tower::ServiceExt as _;

    use super::*;
    use crate::input::ApiJson;

    const LIMITS: Limits = Limits {
        request_timeout: Duration::from_millis(50),
        body_limit: 16,
    };

    async fn slow() -> &'static str {
        tokio::time::sleep(Duration::from_millis(200)).await;
        "late"
    }

    async fn echo(ApiJson(value): ApiJson<Value>) -> axum::Json<Value> {
        axum::Json(value)
    }

    fn limited() -> Router {
        common_layers(apply_limits(
            Router::new()
                .route("/slow", get(slow))
                .route("/echo", post(echo)),
            LIMITS,
        ))
    }

    async fn answer(request: Request<Body>) -> (StatusCode, Value) {
        let response = limited().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    #[test]
    fn the_api_limits_are_fixed() {
        assert_eq!(Limits::API.request_timeout, Duration::from_secs(30));
        assert_eq!(Limits::API.body_limit, 65_536);
    }

    #[tokio::test]
    async fn slow_requests_get_504() {
        let (status, body) = answer(Request::get("/slow").body(Body::empty()).unwrap()).await;

        assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
        assert_eq!(body["code"], "request_timeout");
        assert_eq!(body["status"], 504);
        assert!(body["request_id"].is_string());
    }

    #[tokio::test]
    async fn large_bodies_get_413() {
        let post = |body: &'static str| {
            Request::post("/echo")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap()
        };

        let (status, body) = answer(post(r#"{"a":"123456789"}"#)).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(body["code"], "payload_too_large");

        // At the limit, it goes through.
        let (status, body) = answer(post(r#"{"a":"12345"}"#)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["a"], "12345");
    }
}
