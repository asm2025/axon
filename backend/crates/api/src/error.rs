//! Problem documents (RFC 9457): the one shape every failure of `/api/v1`, `/health` and `/ready`
//! takes, and the layer that guarantees it.
//!
//! An [`ApiError`] holds only fixed text. The cause of a fault stays in the log: a body never
//! quotes a rejected value, a token or a database message.

use std::error::Error as StdError;
use std::sync::Arc;
use std::time::Duration;

use axon_core::TeamId;
use axon_core::wire::{ErrorCode, Problem};
use axum::extract::Request;
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// The header that carries the id of a request. The request-id layer sets it on the request before
/// anything below it runs.
pub(crate) const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

const PROBLEM_JSON: &str = "application/problem+json";

/// What a client that got a 401 is told about the scheme it should have used.
const BEARER_CHALLENGE: &str = r#"Bearer error="invalid_token""#;

/// The body of last resort, for a document that cannot be serialized.
const FALLBACK_BODY: &str = r#"{"type":"urn:axon:problem:internal","title":"Internal error","status":500,"code":"internal"}"#;

/// A failed request. It answers with an `application/problem+json` document.
///
/// The `request_id` of the document is filled in by [`normalize`], which knows the request.
#[derive(Clone, Debug)]
pub struct ApiError {
    status: StatusCode,
    code: ErrorCode,
    detail: Option<&'static str>,
    teams: Option<Vec<TeamId>>,
    retry_after: Option<Duration>,
    /// What went wrong inside, for the log. Never in the body.
    source: Option<Arc<dyn StdError + Send + Sync>>,
}

impl ApiError {
    /// An error with the status and the title of `code`.
    #[must_use]
    pub fn new(code: ErrorCode) -> Self {
        let (status, code) = match code {
            ErrorCode::BadRequest => (StatusCode::BAD_REQUEST, code),
            ErrorCode::Unauthenticated => (StatusCode::UNAUTHORIZED, code),
            ErrorCode::AccountPending
            | ErrorCode::AccountDisabled
            | ErrorCode::Forbidden
            | ErrorCode::GatewayTokenNotAllowed => (StatusCode::FORBIDDEN, code),
            ErrorCode::NotFound => (StatusCode::NOT_FOUND, code),
            ErrorCode::MethodNotAllowed => (StatusCode::METHOD_NOT_ALLOWED, code),
            ErrorCode::Conflict
            | ErrorCode::LastAdmin
            | ErrorCode::LastTeamOwner
            | ErrorCode::SoleTeamOwner
            | ErrorCode::TokenLimitReached => (StatusCode::CONFLICT, code),
            ErrorCode::PayloadTooLarge => (StatusCode::PAYLOAD_TOO_LARGE, code),
            ErrorCode::UnsupportedMediaType => (StatusCode::UNSUPPORTED_MEDIA_TYPE, code),
            ErrorCode::ValidationFailed | ErrorCode::InviteInvalid => {
                (StatusCode::UNPROCESSABLE_ENTITY, code)
            }
            ErrorCode::RateLimited => (StatusCode::TOO_MANY_REQUESTS, code),
            ErrorCode::ServiceUnavailable => (StatusCode::SERVICE_UNAVAILABLE, code),
            ErrorCode::RequestTimeout => (StatusCode::GATEWAY_TIMEOUT, code),
            // No path serves `Unknown`, which is never written.
            ErrorCode::Internal | ErrorCode::Unknown => {
                (StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::Internal)
            }
        };
        Self {
            status,
            code,
            detail: None,
            teams: None,
            retry_after: None,
            source: None,
        }
    }

    /// The error that stands for a bare `status`: what the normalizer and the extractors' rejections
    /// become. A 408 is a 504 `request_timeout`; any other 4xx without a code of its own is a 400
    /// `bad_request`, any other 5xx a 500 `internal`.
    pub(crate) fn from_status(status: StatusCode) -> Self {
        Self::new(match status.as_u16() {
            401 => ErrorCode::Unauthenticated,
            403 => ErrorCode::Forbidden,
            404 => ErrorCode::NotFound,
            405 => ErrorCode::MethodNotAllowed,
            408 | 504 => ErrorCode::RequestTimeout,
            409 => ErrorCode::Conflict,
            413 => ErrorCode::PayloadTooLarge,
            415 => ErrorCode::UnsupportedMediaType,
            422 => ErrorCode::ValidationFailed,
            429 => ErrorCode::RateLimited,
            503 => ErrorCode::ServiceUnavailable,
            // 400 itself, and every 4xx without a code of its own.
            400..=499 => ErrorCode::BadRequest,
            _ => ErrorCode::Internal,
        })
    }

    /// A 500 whose `source` is logged with the request id and never shown.
    pub(crate) fn internal(source: impl StdError + Send + Sync + 'static) -> Self {
        let mut error = Self::new(ErrorCode::Internal);
        error.source = Some(Arc::new(source));
        error
    }

    /// Adds the fixed text of a validation error.
    #[must_use]
    pub(crate) const fn with_detail(mut self, detail: &'static str) -> Self {
        self.detail = Some(detail);
        self
    }

    /// Adds the teams of `sole_team_owner`.
    #[must_use]
    pub(crate) fn with_teams(mut self, teams: Vec<TeamId>) -> Self {
        self.teams = Some(teams);
        self
    }

    /// Sets how long a client should wait before it tries again (429 and 503).
    #[must_use]
    pub(crate) const fn with_retry_after(mut self, wait: Duration) -> Self {
        self.retry_after = Some(wait);
        self
    }

    /// The HTTP status.
    #[must_use]
    pub const fn status(&self) -> StatusCode {
        self.status
    }

    /// The machine-readable code.
    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        self.code
    }

    /// The `Retry-After` of this error, in whole seconds, at least 1.
    fn retry_after_seconds(&self) -> Option<u64> {
        let default = match self.status {
            StatusCode::TOO_MANY_REQUESTS => Duration::from_secs(1),
            StatusCode::SERVICE_UNAVAILABLE => Duration::from_secs(5),
            _ => return None,
        };
        let wait = self.retry_after.unwrap_or(default);
        let whole = wait.as_secs();
        let ceiling = if wait.subsec_nanos() > 0 {
            whole.saturating_add(1)
        } else {
            whole
        };
        Some(ceiling.max(1))
    }

    /// The document, with `request_id` as the request's.
    fn respond(&self, request_id: Option<&str>) -> Response {
        let problem = Problem {
            kind: format!("urn:axon:problem:{}", code_name(self.code)),
            title: title(self.code).to_owned(),
            status: self.status.as_u16(),
            code: self.code,
            request_id: request_id.map(str::to_owned),
            detail: self.detail.map(str::to_owned),
            teams: self.teams.clone(),
        };
        let body = serde_json::to_vec(&problem).unwrap_or_else(|_| FALLBACK_BODY.into());
        let mut response = (
            self.status,
            [(header::CONTENT_TYPE, HeaderValue::from_static(PROBLEM_JSON))],
            body,
        )
            .into_response();
        let headers = response.headers_mut();
        if self.status == StatusCode::UNAUTHORIZED {
            headers.insert(
                header::WWW_AUTHENTICATE,
                HeaderValue::from_static(BEARER_CHALLENGE),
            );
        }
        if let Some(seconds) = self.retry_after_seconds() {
            headers.insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
    }

    /// Logs the cause of a fault, with the request it belongs to.
    fn log(&self, request_id: Option<&str>) {
        if let Some(source) = &self.source {
            tracing::error!(
                request_id,
                error = %chain(source.as_ref()),
                "the request failed"
            );
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = self.respond(None);
        // [`normalize`] renders it again with the id of the request.
        response.extensions_mut().insert(self);
        response
    }
}

/// `error` and its sources, outermost first.
fn chain(error: &(dyn StdError + 'static)) -> String {
    let mut text = error.to_string();
    let mut next = error.source();
    while let Some(source) = next {
        text.push_str(": ");
        text.push_str(&source.to_string());
        next = source.source();
    }
    text
}

/// The `snake_case` spelling of `code`, as it is on the wire.
fn code_name(code: ErrorCode) -> String {
    serde_json::to_value(code)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "internal".to_owned())
}

/// The fixed English title of `code`.
const fn title(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::BadRequest => "Bad request",
        ErrorCode::Unauthenticated => "Unauthenticated",
        ErrorCode::AccountPending => "Account pending approval",
        ErrorCode::AccountDisabled => "Account disabled",
        ErrorCode::Forbidden => "Forbidden",
        ErrorCode::GatewayTokenNotAllowed => "Gateway tokens are not accepted here",
        ErrorCode::NotFound => "Not found",
        ErrorCode::MethodNotAllowed => "Method not allowed",
        ErrorCode::Conflict => "Conflict",
        ErrorCode::LastAdmin => "The deployment must keep an active admin",
        ErrorCode::LastTeamOwner => "The team must keep an owner",
        ErrorCode::SoleTeamOwner => "The user is the only owner of a team",
        ErrorCode::TokenLimitReached => "Too many gateway tokens",
        ErrorCode::PayloadTooLarge => "Payload too large",
        ErrorCode::UnsupportedMediaType => "Unsupported media type",
        ErrorCode::ValidationFailed => "Validation failed",
        ErrorCode::InviteInvalid => "Invalid invite",
        ErrorCode::RateLimited => "Too many requests",
        ErrorCode::ServiceUnavailable => "Service unavailable",
        ErrorCode::RequestTimeout => "Request timeout",
        ErrorCode::Internal | ErrorCode::Unknown => "Internal error",
    }
}

/// Makes every failed response a problem document with the id of its request.
///
/// A response from an [`ApiError`] is rendered again with the `x-request-id` of the request, and its
/// cause, if it has one, is logged. Any other 4xx or 5xx whose content type is not
/// `application/problem+json` (a router's own 405, a layer's 413 or 504) becomes the problem of its
/// status, keeping its `Allow` and `Retry-After` headers.
pub(crate) async fn normalize(request: Request, next: Next) -> Response {
    let request_id = request
        .headers()
        .get(&REQUEST_ID)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let request_id = request_id.as_deref();
    let response = next.run(request).await;

    let status = response.status();
    let error = if let Some(error) = response.extensions().get::<ApiError>() {
        error.clone()
    } else if (status.is_client_error() || status.is_server_error()) && !is_problem(&response) {
        let mut error = ApiError::from_status(status);
        error.retry_after = response
            .headers()
            .get(header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|text| text.parse().ok())
            .map(Duration::from_secs);
        error
    } else {
        return response;
    };

    error.log(request_id);
    let mut rewritten = error.respond(request_id);
    if let Some(allow) = response.headers().get(header::ALLOW) {
        rewritten.headers_mut().insert(header::ALLOW, allow.clone());
    }
    rewritten
}

fn is_problem(response: &Response) -> bool {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with(PROBLEM_JSON))
}

#[cfg(test)]
mod tests {
    use axon_auth::{AuthError, ServiceError, Unauthenticated};
    use axon_core::TeamId;
    use axon_data::DataError;
    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::middleware;
    use axum::routing::get;
    use serde_json::Value;
    use tower::ServiceExt as _;

    use super::*;

    /// What a client sees of `error`: status, headers and the document.
    async fn seen(error: impl Into<ApiError>) -> (StatusCode, axum::http::HeaderMap, Value) {
        let response = error.into().into_response();
        let (parts, body) = response.into_parts();
        let bytes = to_bytes(body, usize::MAX).await.unwrap();
        (
            parts.status,
            parts.headers,
            serde_json::from_slice(&bytes).unwrap(),
        )
    }

    async fn check(error: impl Into<ApiError>, status: u16, code: &str, retry_after: Option<&str>) {
        let (got, headers, body) = seen(error).await;
        assert_eq!(got.as_u16(), status, "{code}");
        assert_eq!(body["code"], code);
        assert_eq!(body["status"], status);
        assert_eq!(body["type"], format!("urn:axon:problem:{code}"));
        assert_eq!(headers[header::CONTENT_TYPE], PROBLEM_JSON);
        assert_eq!(
            headers
                .get(header::RETRY_AFTER)
                .map(|value| value.to_str().unwrap()),
            retry_after,
            "{code}"
        );
        assert_eq!(
            headers
                .get(header::WWW_AUTHENTICATE)
                .map(|value| value.to_str().unwrap()),
            (status == 401).then_some(BEARER_CHALLENGE),
            "{code}"
        );
    }

    #[tokio::test]
    async fn service_errors_have_their_status_and_code() {
        check(ServiceError::AccountPending, 403, "account_pending", None).await;
        check(ServiceError::AccountDisabled, 403, "account_disabled", None).await;
        check(ServiceError::Forbidden, 403, "forbidden", None).await;
        check(ServiceError::NotFound, 404, "not_found", None).await;
        check(ServiceError::Conflict, 409, "conflict", None).await;
        check(ServiceError::LastAdmin, 409, "last_admin", None).await;
        check(ServiceError::LastTeamOwner, 409, "last_team_owner", None).await;
        check(
            ServiceError::TokenLimitReached,
            409,
            "token_limit_reached",
            None,
        )
        .await;
        check(ServiceError::InviteInvalid, 422, "invite_invalid", None).await;
        check(ServiceError::Busy, 503, "service_unavailable", Some("1")).await;
        check(
            ServiceError::Unavailable,
            503,
            "service_unavailable",
            Some("5"),
        )
        .await;
        check(
            ServiceError::Internal(DataError::NoDatabaseName),
            500,
            "internal",
            None,
        )
        .await;

        let team = TeamId::from_uuid(uuid::Uuid::from_u128(7));
        let (status, _, body) = seen(ServiceError::SoleTeamOwner { teams: vec![team] }).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code"], "sole_team_owner");
        assert_eq!(body["teams"], serde_json::json!([team]));

        let (status, _, body) = seen(ServiceError::Validation("the name is empty")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["code"], "validation_failed");
        assert_eq!(body["detail"], "the name is empty");
    }

    #[tokio::test]
    async fn auth_errors_have_their_status_and_code() {
        check(
            AuthError::Unauthenticated(Unauthenticated::Expired),
            401,
            "unauthenticated",
            None,
        )
        .await;
        check(
            AuthError::GatewayTokenNotAllowed,
            403,
            "gateway_token_not_allowed",
            None,
        )
        .await;
        check(AuthError::AccountPending, 403, "account_pending", None).await;
        check(AuthError::AccountDisabled, 403, "account_disabled", None).await;
        check(
            AuthError::Unavailable,
            503,
            "service_unavailable",
            Some("5"),
        )
        .await;
        check(
            AuthError::Internal(DataError::NoDatabaseName),
            500,
            "internal",
            None,
        )
        .await;
        for (wait, seconds) in [
            (Duration::from_millis(1), "1"),
            (Duration::ZERO, "1"),
            (Duration::from_secs(7), "7"),
            (Duration::from_millis(7_001), "8"),
        ] {
            check(
                AuthError::RateLimited { retry_after: wait },
                429,
                "rate_limited",
                Some(seconds),
            )
            .await;
        }
    }

    /// A router that fails with `error` on `/`, under the normalizer.
    fn failing(error: ApiError) -> Router {
        Router::new()
            .route("/", get(move || std::future::ready(error.clone())))
            .layer(middleware::from_fn(normalize))
    }

    async fn call(router: Router, request_id: Option<&str>) -> (axum::http::HeaderMap, Value) {
        let mut request = Request::get("/");
        if let Some(id) = request_id {
            request = request.header("x-request-id", id);
        }
        let response = router
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let (parts, body) = response.into_parts();
        let bytes = to_bytes(body, usize::MAX).await.unwrap();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (parts.headers, body)
    }

    #[tokio::test]
    async fn internal_errors_say_nothing_but_the_request_id() {
        let error = ApiError::from(ServiceError::Internal(DataError::NoDatabaseName));
        let (headers, body) = call(failing(error), Some("req-1")).await;

        assert_eq!(headers[header::CONTENT_TYPE], PROBLEM_JSON);
        let mut keys: Vec<_> = body.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["code", "request_id", "status", "title", "type"]);
        assert_eq!(body["request_id"], "req-1");
        assert_eq!(body["code"], "internal");
        assert_eq!(body["status"], 500);
    }

    #[tokio::test]
    async fn a_problem_without_a_request_id_omits_the_field() {
        let (_, body) = call(failing(ApiError::new(ErrorCode::NotFound)), None).await;

        assert_eq!(body["code"], "not_found");
        assert!(body.get("request_id").is_none());
    }

    #[tokio::test]
    async fn bare_error_statuses_become_problems() {
        for (status, expected, code, retry_after) in [
            (StatusCode::REQUEST_TIMEOUT, 504, "request_timeout", None),
            (StatusCode::GATEWAY_TIMEOUT, 504, "request_timeout", None),
            (
                StatusCode::PAYLOAD_TOO_LARGE,
                413,
                "payload_too_large",
                None,
            ),
            (StatusCode::IM_A_TEAPOT, 400, "bad_request", None),
            (StatusCode::BAD_GATEWAY, 500, "internal", None),
            (
                StatusCode::TOO_MANY_REQUESTS,
                429,
                "rate_limited",
                Some("1"),
            ),
            (
                StatusCode::SERVICE_UNAVAILABLE,
                503,
                "service_unavailable",
                Some("5"),
            ),
            (StatusCode::UNAUTHORIZED, 401, "unauthenticated", None),
        ] {
            let router = Router::new()
                .route("/", get(move || std::future::ready(status)))
                .layer(middleware::from_fn(normalize));
            let (headers, body) = call(router, Some("abc")).await;

            assert_eq!(headers[header::CONTENT_TYPE], PROBLEM_JSON, "{status}");
            assert_eq!(body["status"], expected, "{status}");
            assert_eq!(body["code"], code, "{status}");
            assert_eq!(body["request_id"], "abc", "{status}");
            assert_eq!(
                headers
                    .get(header::RETRY_AFTER)
                    .map(|value| value.to_str().unwrap()),
                retry_after,
                "{status}"
            );
            assert_eq!(
                headers
                    .get(header::WWW_AUTHENTICATE)
                    .map(|value| value.to_str().unwrap()),
                (expected == 401).then_some(BEARER_CHALLENGE),
                "{status}"
            );
        }
    }

    #[tokio::test]
    async fn a_bare_status_keeps_its_own_retry_after() {
        let router = Router::new()
            .route(
                "/",
                get(|| {
                    std::future::ready((StatusCode::SERVICE_UNAVAILABLE, [("retry-after", "7")]))
                }),
            )
            .layer(middleware::from_fn(normalize));
        let (headers, body) = call(router, None).await;

        assert_eq!(body["code"], "service_unavailable");
        assert_eq!(headers[header::RETRY_AFTER], "7");
    }

    #[tokio::test]
    async fn a_response_that_is_not_an_error_passes() {
        let router = Router::new()
            .route("/", get(|| async { "fine" }))
            .layer(middleware::from_fn(normalize));
        let response = router
            .oneshot(Request::get("/").body(Body::empty()).unwrap())
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(to_bytes(response.into_body(), 16).await.unwrap(), "fine");
    }
}
