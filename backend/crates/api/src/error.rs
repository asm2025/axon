//! Problem documents (RFC 9457): the one shape every failure of `/api/v1`, `/health` and `/ready`
//! takes, and the layer that guarantees it.
//!
//! An [`ApiError`] holds only fixed text. The cause of a fault stays in the log: a body never
//! quotes a rejected value, a token or a database message.

use std::borrow::Cow;
use std::error::Error as StdError;
use std::sync::Arc;
use std::time::Duration;

use axon_auth::{AuthError, ServiceError};
use axon_core::TeamId;
use axon_core::gateway::MissingCapability;
use axon_core::wire::{ErrorCode, Problem, ProblemAttempt};
use axon_router::{RouteError, RouterError};
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use time::OffsetDateTime;

/// The header that carries the id of a request. The request-id layer sets it on the request before
/// anything below it runs.
pub(crate) const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// The header that tells a client whether it may retry the same request.
const SHOULD_RETRY: HeaderName = HeaderName::from_static("x-should-retry");

const PROBLEM_JSON: &str = "application/problem+json";

/// What a client that got a 401 is told about the scheme it should have used.
const BEARER_CHALLENGE: &str = r#"Bearer error="invalid_token""#;

/// How long a client should wait after a 503 whose cause gives no time of its own: the database or
/// the identity provider is unreachable, or the server is not ready.
pub(crate) const UNAVAILABLE_RETRY: Duration = Duration::from_secs(5);

/// The body of last resort, for a document that cannot be serialized.
const FALLBACK_BODY: &str = r#"{"type":"urn:axon:problem:internal","title":"Internal error","status":500,"code":"internal"}"#;

/// The structured fields of the gateway error codes, boxed so `ApiError` stays small.
#[derive(Clone, Debug, Default)]
struct ProblemExtras {
    capability: Option<String>,
    resets_at: Option<OffsetDateTime>,
    attempts: Option<Vec<ProblemAttempt>>,
    param: Option<String>,
}

/// A failed request. It answers with an `application/problem+json` document.
///
/// The `request_id` of the document is filled in by `normalize`, which knows the request.
#[derive(Clone, Debug)]
pub struct ApiError {
    status: StatusCode,
    code: ErrorCode,
    detail: Option<Cow<'static, str>>,
    teams: Option<Vec<TeamId>>,
    extras: Option<Box<ProblemExtras>>,
    retry_after: Option<Duration>,
    should_retry: Option<bool>,
    /// What went wrong inside, for the log. Never in the body.
    source: Option<Arc<dyn StdError + Send + Sync>>,
}

impl ApiError {
    /// An error with the status and the title of `code`.
    #[must_use]
    pub fn new(code: ErrorCode) -> Self {
        // No path serves `Unknown`, which is never written.
        let code = match code {
            ErrorCode::Unknown => ErrorCode::Internal,
            known => known,
        };
        Self {
            status: describe(code).0,
            code,
            detail: None,
            teams: None,
            extras: None,
            retry_after: None,
            should_retry: None,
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
    pub fn with_detail(mut self, detail: impl Into<Cow<'static, str>>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Adds the missing capability of `capability_unsupported`.
    #[must_use]
    pub fn with_capability(mut self, capability: String) -> Self {
        self.extras_mut().capability = Some(capability);
        self
    }

    /// Adds when a quota resets, and how long a client waits for it.
    #[must_use]
    pub fn with_resets_at(mut self, at: OffsetDateTime, now: OffsetDateTime) -> Self {
        self.extras_mut().resets_at = Some(at);
        let wait = Duration::try_from(at - now)
            .unwrap_or(Duration::ZERO)
            .max(Duration::from_secs(1));
        self.retry_after = Some(wait);
        self
    }

    /// Adds the steps of `no_capable_provider`.
    #[must_use]
    pub fn with_attempts(mut self, attempts: Vec<ProblemAttempt>) -> Self {
        self.extras_mut().attempts = Some(attempts);
        self
    }

    /// Adds the field name of an `unsupported_parameter` or invalid-file error.
    #[must_use]
    pub fn with_param(mut self, param: impl Into<String>) -> Self {
        self.extras_mut().param = Some(param.into());
        self
    }

    fn extras_mut(&mut self) -> &mut ProblemExtras {
        self.extras
            .get_or_insert_with(|| Box::new(ProblemExtras::default()))
    }

    /// Sets the `x-should-retry` header when `false`.
    #[must_use]
    pub const fn with_should_retry(mut self, should_retry: bool) -> Self {
        self.should_retry = Some(should_retry);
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
        let wait = match self.code {
            ErrorCode::RateLimited => self.retry_after.unwrap_or(Duration::from_secs(1)),
            ErrorCode::ServiceUnavailable => self.retry_after.unwrap_or(UNAVAILABLE_RETRY),
            ErrorCode::NoCapableProvider | ErrorCode::QuotaExceeded => self.retry_after?,
            _ => return None,
        };
        let whole = wait.as_secs();
        let ceiling = if wait.subsec_nanos() > 0 {
            whole.saturating_add(1)
        } else {
            whole
        };
        Some(ceiling.max(1))
    }

    fn problem(&self, request_id: Option<&str>) -> Problem {
        Problem {
            kind: format!("urn:axon:problem:{}", code_name(self.code)),
            title: describe(self.code).1.to_owned(),
            status: self.status.as_u16(),
            code: self.code,
            request_id: request_id.map(str::to_owned),
            detail: self.detail.as_deref().map(str::to_owned),
            teams: self.teams.clone(),
            capability: self.extras.as_ref().and_then(|e| e.capability.clone()),
            resets_at: self.extras.as_ref().and_then(|e| e.resets_at),
            attempts: self.extras.as_ref().and_then(|e| e.attempts.clone()),
        }
    }

    /// The format's `error` object for a stream that fails after its first chunk.
    pub(crate) fn error_object(&self, envelope: GatewayEnvelope) -> Value {
        let problem = self.problem(None);
        gateway_error_object(&problem, envelope, self.param())
    }

    /// The document, with `request_id` as the request's and the format's `error` object when the
    /// path is a gateway path.
    fn respond(&self, request_id: Option<&str>, envelope: GatewayEnvelope) -> Response {
        let problem = self.problem(request_id);
        let body = render_problem(&problem, envelope, self.param())
            .unwrap_or_else(|_| FALLBACK_BODY.into());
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
        if self.should_retry == Some(false)
            || matches!(
                self.code,
                ErrorCode::ProviderAuthFailed | ErrorCode::QuotaExceeded
            )
        {
            headers.insert(SHOULD_RETRY, HeaderValue::from_static("false"));
        }
        response
    }

    fn param(&self) -> Option<&str> {
        self.extras.as_ref().and_then(|e| e.param.as_deref())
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
        let mut response = self.respond(None, GatewayEnvelope::Standard);
        // [`normalize`] renders it again with the id of the request.
        response.extensions_mut().insert(self);
        response
    }
}

/// The error-body format of a gateway path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GatewayEnvelope {
    /// The RFC 9457 problem alone: `/api/v1`, `/health`, `/ready` and the docs.
    Standard,
    /// The problem plus an `OpenAI` `error` object: `/v1/chat/completions`, `/v1/responses` and
    /// `/v1/models` without `anthropic-version`.
    OpenAi,
    /// Top-level `type: "error"` and an Anthropic `error` object: `/v1/messages`, and
    /// `/v1/models` with `anthropic-version`.
    Anthropic,
}

/// The envelope that a request to `path` with `headers` expects.
pub(crate) fn envelope_for(path: &str, headers: &HeaderMap) -> GatewayEnvelope {
    if !(path == "/v1" || path.starts_with("/v1/")) {
        return GatewayEnvelope::Standard;
    }
    if path == "/v1/messages" || (path == "/v1/models" && has_anthropic_version(headers)) {
        GatewayEnvelope::Anthropic
    } else {
        GatewayEnvelope::OpenAi
    }
}

/// Whether the request asks for the Anthropic flavor, by its `anthropic-version` header.
pub(crate) fn has_anthropic_version(headers: &HeaderMap) -> bool {
    headers.contains_key("anthropic-version")
}

/// The problem document as bytes, with the `error` object that `envelope` adds.
fn render_problem(
    problem: &Problem,
    envelope: GatewayEnvelope,
    param: Option<&str>,
) -> Result<Vec<u8>, serde_json::Error> {
    if envelope == GatewayEnvelope::Standard {
        return serde_json::to_vec(problem);
    }
    let mut body = serde_json::to_value(problem)?;
    let Some(map) = body.as_object_mut() else {
        return serde_json::to_vec(problem);
    };
    if envelope == GatewayEnvelope::Anthropic {
        map.insert("type".to_owned(), Value::String("error".to_owned()));
    }
    map.insert(
        "error".to_owned(),
        gateway_error_object(problem, envelope, param),
    );
    serde_json::to_vec(&body)
}

fn gateway_error_object(
    problem: &Problem,
    envelope: GatewayEnvelope,
    param: Option<&str>,
) -> Value {
    let status = problem.status;
    let message = gateway_error_message(problem, envelope);
    match envelope {
        GatewayEnvelope::Anthropic => json!({
            "type": anthropic_error_type(problem.code, status),
            "message": message,
        }),
        GatewayEnvelope::OpenAi => json!({
            "message": message,
            "type": openai_error_type(problem.code, status),
            "param": param,
            "code": openai_error_code(problem.code),
        }),
        GatewayEnvelope::Standard => Value::Null,
    }
}

fn gateway_error_message(problem: &Problem, envelope: GatewayEnvelope) -> String {
    let message = problem
        .detail
        .as_deref()
        .filter(|detail| !detail.trim().is_empty())
        .map_or_else(|| problem.title.clone(), str::to_owned);
    if envelope == GatewayEnvelope::Anthropic
        && problem.code == ErrorCode::ContextLengthExceeded
        && !message.starts_with("prompt is too long")
    {
        return format!("prompt is too long: {message}");
    }
    message
}

/// The `OpenAI` `error.type` of `code` and `status`.
const fn openai_error_type(code: ErrorCode, status: u16) -> &'static str {
    match code {
        ErrorCode::ContextLengthExceeded | ErrorCode::ModelNotFound => "invalid_request_error",
        ErrorCode::QuotaExceeded => "insufficient_quota",
        _ => match status {
            401 => "authentication_error",
            403 => "permission_error",
            429 => "rate_limit_error",
            400..=499 => "invalid_request_error",
            _ => "server_error",
        },
    }
}

/// The Anthropic `error.type` of `code` and `status`.
const fn anthropic_error_type(code: ErrorCode, status: u16) -> &'static str {
    match code {
        ErrorCode::ContextLengthExceeded => "invalid_request_error",
        ErrorCode::QuotaExceeded => "rate_limit_error",
        ErrorCode::ModelNotFound => "not_found_error",
        _ => match status {
            401 => "authentication_error",
            403 => "permission_error",
            404 => "not_found_error",
            413 => "request_too_large",
            429 => "rate_limit_error",
            503 => "overloaded_error",
            504 => "timeout_error",
            400..=499 => "invalid_request_error",
            _ => "api_error",
        },
    }
}

/// The `OpenAI` `error.code`: the format's own name where it differs from axon's.
fn openai_error_code(code: ErrorCode) -> String {
    match code {
        ErrorCode::QuotaExceeded => "insufficient_quota".to_owned(),
        _ => code_name(code),
    }
}

/// What a client waits before it retries after a lock kept changing.
const BUSY_RETRY: Duration = Duration::from_secs(1);

impl From<AuthError> for ApiError {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::Unauthenticated(reason) => {
                // The reason is for the log: the client is told the same thing every time.
                tracing::debug!(?reason, "authentication refused");
                Self::new(ErrorCode::Unauthenticated)
            }
            AuthError::GatewayTokenNotAllowed => Self::new(ErrorCode::GatewayTokenNotAllowed),
            AuthError::AccountPending => Self::new(ErrorCode::AccountPending),
            AuthError::AccountDisabled => Self::new(ErrorCode::AccountDisabled),
            AuthError::RateLimited { retry_after } => {
                Self::new(ErrorCode::RateLimited).with_retry_after(retry_after)
            }
            AuthError::Unavailable => {
                Self::new(ErrorCode::ServiceUnavailable).with_retry_after(UNAVAILABLE_RETRY)
            }
            error @ (AuthError::Internal(_) | AuthError::Code(_)) => Self::internal(error),
        }
    }
}

impl From<ServiceError> for ApiError {
    fn from(error: ServiceError) -> Self {
        match error {
            ServiceError::AccountPending => Self::new(ErrorCode::AccountPending),
            ServiceError::AccountDisabled => Self::new(ErrorCode::AccountDisabled),
            ServiceError::Forbidden => Self::new(ErrorCode::Forbidden),
            ServiceError::NotFound => Self::new(ErrorCode::NotFound),
            ServiceError::Conflict => Self::new(ErrorCode::Conflict),
            ServiceError::LastAdmin => Self::new(ErrorCode::LastAdmin),
            ServiceError::LastTeamOwner => Self::new(ErrorCode::LastTeamOwner),
            ServiceError::SoleTeamOwner { teams } => {
                Self::new(ErrorCode::SoleTeamOwner).with_teams(teams)
            }
            ServiceError::TokenLimitReached => Self::new(ErrorCode::TokenLimitReached),
            ServiceError::Validation(text) => {
                Self::new(ErrorCode::ValidationFailed).with_detail(text)
            }
            ServiceError::InviteInvalid => Self::new(ErrorCode::InviteInvalid),
            ServiceError::Busy => {
                Self::new(ErrorCode::ServiceUnavailable).with_retry_after(BUSY_RETRY)
            }
            ServiceError::Unavailable => {
                Self::new(ErrorCode::ServiceUnavailable).with_retry_after(UNAVAILABLE_RETRY)
            }
            error @ (ServiceError::Internal(_) | ServiceError::Code(_)) => Self::internal(error),
        }
    }
}

impl From<RouterError> for ApiError {
    fn from(error: RouterError) -> Self {
        match error {
            RouterError::AccountPending => Self::new(ErrorCode::AccountPending),
            RouterError::AccountDisabled => Self::new(ErrorCode::AccountDisabled),
            RouterError::Forbidden => Self::new(ErrorCode::Forbidden),
            RouterError::NotFound => Self::new(ErrorCode::NotFound),
            RouterError::Conflict => Self::new(ErrorCode::Conflict),
            RouterError::Validation(text) => {
                Self::new(ErrorCode::ValidationFailed).with_detail(text)
            }
            RouterError::Busy => {
                Self::new(ErrorCode::ServiceUnavailable).with_retry_after(BUSY_RETRY)
            }
            RouterError::Unavailable => {
                Self::new(ErrorCode::ServiceUnavailable).with_retry_after(UNAVAILABLE_RETRY)
            }
            RouterError::ProviderAuthFailed => Self::new(ErrorCode::ProviderAuthFailed),
            RouterError::ProviderFailed => Self::new(ErrorCode::ProviderFailed),
            RouterError::ProviderTimeout => Self::new(ErrorCode::ProviderTimeout),
            RouterError::RateLimited { retry_after } => {
                let error = Self::new(ErrorCode::RateLimited);
                match retry_after {
                    Some(wait) => error.with_retry_after(wait),
                    None => error,
                }
            }
            error @ RouterError::Internal(_) => Self::internal(error),
        }
    }
}

/// The Codex hint for a hosted tool that the model or provider does not take.
const WEB_SEARCH_HINT: &str = "The model or provider does not support the hosted tool 'web_search'. In Codex, set web_search = \"disabled\" to turn it off.";

/// The fixed detail of an invalid `reasoning_effort`, naming the levels and never the value.
const INVALID_EFFORT_DETAIL: &str = "reasoning_effort must be one of none, minimal, low, medium, high, xhigh, max, or a level defined on the key";

/// The detail of an answer that the router would not read whole.
const ANSWER_TOO_LARGE_DETAIL: &str = "the provider answer exceeded the size limit";

impl From<RouteError> for ApiError {
    fn from(error: RouteError) -> Self {
        match error {
            RouteError::ModelNotFound => Self::new(ErrorCode::ModelNotFound),
            RouteError::Forbidden => Self::new(ErrorCode::Forbidden),
            RouteError::ProviderAuthFailed => Self::new(ErrorCode::ProviderAuthFailed),
            RouteError::ProviderFailed => Self::new(ErrorCode::ProviderFailed),
            RouteError::ProviderTimeout => Self::new(ErrorCode::ProviderTimeout),
            RouteError::ContextLengthExceeded => Self::new(ErrorCode::ContextLengthExceeded),
            RouteError::AnswerTooLarge => Self::new(ErrorCode::ProviderFailed)
                .with_detail(ANSWER_TOO_LARGE_DETAIL)
                .with_should_retry(false),
            RouteError::Unavailable => {
                Self::new(ErrorCode::ServiceUnavailable).with_retry_after(UNAVAILABLE_RETRY)
            }
            RouteError::CapabilityUnsupported { capability } => {
                let name = capability.as_str().to_owned();
                let error = Self::new(ErrorCode::CapabilityUnsupported).with_capability(name);
                match capability {
                    MissingCapability::HostedTool(tool) if tool == "web_search" => {
                        error.with_detail(WEB_SEARCH_HINT)
                    }
                    _ => error,
                }
            }
            RouteError::NoCapableProvider {
                attempts,
                retry_after,
                should_retry,
            } => {
                let attempts = attempts
                    .into_iter()
                    .map(|attempt| ProblemAttempt {
                        provider_id: attempt.provider_id,
                        model_id: attempt.model_id,
                        tried: attempt.tried,
                        reason: attempt.reason.as_str().to_owned(),
                    })
                    .collect();
                let mut error = Self::new(ErrorCode::NoCapableProvider).with_attempts(attempts);
                if let Some(wait) = retry_after {
                    error = error.with_retry_after(wait);
                }
                if !should_retry {
                    error = error.with_should_retry(false);
                }
                error
            }
            RouteError::RateLimited { retry_after } => {
                let error = Self::new(ErrorCode::RateLimited);
                match retry_after {
                    Some(wait) => error.with_retry_after(wait),
                    None => error,
                }
            }
            RouteError::InvalidEffort => Self::new(ErrorCode::ValidationFailed)
                .with_param("reasoning_effort")
                .with_detail(INVALID_EFFORT_DETAIL),
            RouteError::ProviderRejected { message } => {
                let error = Self::new(ErrorCode::ProviderRejected);
                let cleaned = sanitize_provider_message(message.as_str());
                if cleaned.trim().is_empty() {
                    error
                } else {
                    error.with_detail(cleaned)
                }
            }
            RouteError::Internal(source) => {
                let mut error = Self::new(ErrorCode::Internal);
                error.source = Some(Arc::from(source));
                error
            }
        }
    }
}

/// How long a provider's rejected message may be, in bytes, before `...` replaces its end.
const MAX_PROVIDER_MESSAGE_BYTES: usize = 512;
/// What replaces secret-looking text in a provider's rejected message.
const REDACTED: &str = "[REDACTED]";

/// Cleans a provider's rejected message for the client: control characters become spaces,
/// secret-looking text is replaced with `[REDACTED]`, and the result is cut on a character
/// boundary to [`MAX_PROVIDER_MESSAGE_BYTES`] bytes plus `...` when it was longer.
pub(crate) fn sanitize_provider_message(message: &str) -> String {
    let cleaned: String = message
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let redacted = redact_secrets(&cleaned);
    truncate_message(redacted)
}

/// Replaces the secret-looking runs of `text` with [`REDACTED`].
fn redact_secrets(text: &str) -> String {
    const PREFIXES: [&str; 3] = ["axk_", "sk-", "gsk_"];
    const ASSIGNMENTS: [&str; 3] = ["api_key=", "key=", "token="];
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < text.len() {
        let rest = &text[index..];
        let previous = text[..index].chars().next_back();
        let boundary = previous.is_none_or(|prev| !(prev.is_ascii_alphanumeric() || prev == '_'));
        if boundary {
            if starts_with_word(rest, "bearer") {
                let after = &rest["bearer".len()..];
                let spaces = after.len() - after.trim_start().len();
                let (open, value_len) = secret_value(&after[spaces..]);
                if spaces > 0 && value_len > 0 {
                    let start = "bearer".len() + spaces + open;
                    out.push_str(&rest[..start]);
                    out.push_str(REDACTED);
                    index += start + value_len;
                    continue;
                }
            }
            if let Some(prefix) = PREFIXES.iter().find(|prefix| rest.starts_with(**prefix)) {
                let run = secret_run_len(&rest[prefix.len()..]);
                if run > 0 {
                    out.push_str(REDACTED);
                    index += prefix.len() + run;
                    continue;
                }
            }
        }
        // A longer name that ends in one of these counts too, such as `access_token=`.
        if (boundary || previous == Some('_'))
            && let Some(name) = ASSIGNMENTS.iter().find(|name| starts_with_ci(rest, name))
        {
            let (open, value_len) = secret_value(&rest[name.len()..]);
            if value_len > 0 {
                let start = name.len() + open;
                out.push_str(&rest[..start]);
                out.push_str(REDACTED);
                index += start + value_len;
                continue;
            }
        }
        let character = rest.chars().next().unwrap_or(char::REPLACEMENT_CHARACTER);
        out.push(character);
        index += character.len_utf8();
    }
    out
}

fn starts_with_ci(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len()
        && text.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// `text` starts with the word `word`, whatever its case, not followed by a letter or digit.
fn starts_with_word(text: &str, word: &str) -> bool {
    if !starts_with_ci(text, word) {
        return false;
    }
    text[word.len()..]
        .chars()
        .next()
        .is_none_or(|next| !(next.is_ascii_alphanumeric() || next == '_'))
}

/// The byte length of the identifier-like run at the start of `text`, or zero.
fn secret_run_len(text: &str) -> usize {
    text.char_indices()
        .find(|(_, character)| {
            !(character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.'))
        })
        .map_or(text.len(), |(index, _)| index)
}

/// The value at the start of `text`, after `name=` or `Bearer `: the byte length of the quote that
/// opens it, if any, and of the value itself. A quoted value ends at the same quote, or with the
/// text; its quotes may be escaped, as in JSON inside a message. Any other value ends at a
/// delimiter.
fn secret_value(text: &str) -> (usize, usize) {
    let escapes = text.len() - text.trim_start_matches('\\').len();
    let opening = text[escapes..].chars().next();
    let Some(quote) = opening.filter(|character| matches!(character, '"' | '\'')) else {
        let length = text
            .find(|character: char| {
                character.is_whitespace()
                    || matches!(character, '&' | ';' | ',' | ')' | ']' | '"' | '\'')
            })
            .unwrap_or(text.len());
        return (0, length);
    };
    let open = escapes + quote.len_utf8();
    let value = &text[open..];
    let mut after_backslash = false;
    let length = value
        .find(|character: char| {
            let closes = character == quote && (escapes > 0 || !after_backslash);
            after_backslash = character == '\\' && !after_backslash;
            closes
        })
        .unwrap_or(value.len());
    (open, length)
}

fn truncate_message(text: String) -> String {
    if text.len() <= MAX_PROVIDER_MESSAGE_BYTES {
        return text;
    }
    let mut end = MAX_PROVIDER_MESSAGE_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut cut = text[..end].to_owned();
    cut.push_str("...");
    cut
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
pub(crate) fn code_name(code: ErrorCode) -> String {
    serde_json::to_value(code)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "internal".to_owned())
}

/// The status and the fixed English title of `code`: the one table of what each code answers.
const fn describe(code: ErrorCode) -> (StatusCode, &'static str) {
    use StatusCode as S;
    match code {
        ErrorCode::BadRequest => (S::BAD_REQUEST, "Bad request"),
        ErrorCode::HeaderNotAllowed => (S::BAD_REQUEST, "Header not allowed"),
        ErrorCode::Unauthenticated => (S::UNAUTHORIZED, "Unauthenticated"),
        ErrorCode::AccountPending => (S::FORBIDDEN, "Account pending approval"),
        ErrorCode::AccountDisabled => (S::FORBIDDEN, "Account disabled"),
        ErrorCode::Forbidden => (S::FORBIDDEN, "Forbidden"),
        ErrorCode::GatewayTokenNotAllowed => (S::FORBIDDEN, "Gateway tokens are not accepted here"),
        ErrorCode::NotFound => (S::NOT_FOUND, "Not found"),
        ErrorCode::MethodNotAllowed => (S::METHOD_NOT_ALLOWED, "Method not allowed"),
        ErrorCode::Conflict => (S::CONFLICT, "Conflict"),
        ErrorCode::LastAdmin => (S::CONFLICT, "The deployment must keep an active admin"),
        ErrorCode::LastTeamOwner => (S::CONFLICT, "The team must keep an active owner"),
        ErrorCode::SoleTeamOwner => (S::CONFLICT, "A team would have no active owner"),
        ErrorCode::TokenLimitReached => (S::CONFLICT, "Too many gateway tokens"),
        ErrorCode::PayloadTooLarge => (S::PAYLOAD_TOO_LARGE, "Payload too large"),
        ErrorCode::UnsupportedMediaType => (S::UNSUPPORTED_MEDIA_TYPE, "Unsupported media type"),
        ErrorCode::ValidationFailed => (S::UNPROCESSABLE_ENTITY, "Validation failed"),
        ErrorCode::InviteInvalid => (S::UNPROCESSABLE_ENTITY, "Invalid invite"),
        ErrorCode::RateLimited => (S::TOO_MANY_REQUESTS, "Too many requests"),
        ErrorCode::ServiceUnavailable => (S::SERVICE_UNAVAILABLE, "Service unavailable"),
        ErrorCode::RequestTimeout => (S::GATEWAY_TIMEOUT, "Request timeout"),
        ErrorCode::ProviderAuthFailed => (S::BAD_GATEWAY, "Provider authentication failed"),
        ErrorCode::ProviderFailed => (S::BAD_GATEWAY, "Provider request failed"),
        ErrorCode::ProviderTimeout => (S::GATEWAY_TIMEOUT, "Provider timeout"),
        ErrorCode::UnsupportedParameter => (S::BAD_REQUEST, "Unsupported parameter"),
        ErrorCode::ContextLengthExceeded => (S::BAD_REQUEST, "Context length exceeded"),
        ErrorCode::ProviderRejected => (S::BAD_REQUEST, "Provider rejected the request"),
        ErrorCode::ModelNotFound => (S::NOT_FOUND, "Model not found"),
        ErrorCode::CapabilityUnsupported => (S::UNPROCESSABLE_ENTITY, "Capability unsupported"),
        ErrorCode::QuotaExceeded => (S::TOO_MANY_REQUESTS, "Quota exceeded"),
        ErrorCode::NoCapableProvider => (S::SERVICE_UNAVAILABLE, "No capable provider"),
        ErrorCode::Internal | ErrorCode::Unknown => (S::INTERNAL_SERVER_ERROR, "Internal error"),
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
    let envelope = envelope_for(request.uri().path(), request.headers());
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
    let mut rewritten = error.respond(request_id, envelope);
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
    use axon_auth::Unauthenticated;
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
    async fn router_errors_have_their_status_and_code() {
        check(RouterError::AccountPending, 403, "account_pending", None).await;
        check(RouterError::AccountDisabled, 403, "account_disabled", None).await;
        check(RouterError::Forbidden, 403, "forbidden", None).await;
        check(RouterError::NotFound, 404, "not_found", None).await;
        check(RouterError::Conflict, 409, "conflict", None).await;
        check(RouterError::Busy, 503, "service_unavailable", Some("1")).await;
        check(
            RouterError::Unavailable,
            503,
            "service_unavailable",
            Some("5"),
        )
        .await;
        check(
            RouterError::Internal(Box::new(DataError::NoDatabaseName)),
            500,
            "internal",
            None,
        )
        .await;
        check(
            RouterError::ProviderAuthFailed,
            502,
            "provider_auth_failed",
            None,
        )
        .await;
        check(RouterError::ProviderFailed, 502, "provider_failed", None).await;
        check(RouterError::ProviderTimeout, 504, "provider_timeout", None).await;
        check(
            RouterError::RateLimited {
                retry_after: Some(Duration::from_secs(9)),
            },
            429,
            "rate_limited",
            Some("9"),
        )
        .await;
        check(
            RouterError::RateLimited { retry_after: None },
            429,
            "rate_limited",
            Some("1"),
        )
        .await;

        let (status, _, body) = seen(RouterError::Validation("a fixed reason")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["code"], "validation_failed");
        assert_eq!(body["detail"], "a fixed reason");
    }

    #[tokio::test]
    async fn provider_error_codes_have_their_status_and_code() {
        for (code, status, name, should_retry) in [
            (
                ErrorCode::ProviderAuthFailed,
                502,
                "provider_auth_failed",
                Some("false"),
            ),
            (ErrorCode::ProviderFailed, 502, "provider_failed", None),
            (ErrorCode::ProviderTimeout, 504, "provider_timeout", None),
        ] {
            let (got, headers, body) = seen(ApiError::new(code)).await;
            assert_eq!(got.as_u16(), status, "{name}");
            assert_eq!(body["code"], name);
            assert_eq!(
                headers
                    .get(SHOULD_RETRY)
                    .map(|value| value.to_str().unwrap()),
                should_retry,
                "{name}"
            );
            // `normalize` renders the error again and keeps the header.
            let (headers, body) = call(failing(ApiError::new(code)), Some("req-1")).await;
            assert_eq!(body["code"], name);
            assert_eq!(body["request_id"], "req-1");
            assert_eq!(
                headers
                    .get(SHOULD_RETRY)
                    .map(|value| value.to_str().unwrap()),
                should_retry,
                "{name}"
            );
        }
    }

    #[tokio::test]
    async fn gateway_error_codes_carry_retry_headers_as_specified() {
        let (_, headers, body) =
            seen(ApiError::new(ErrorCode::NoCapableProvider).with_should_retry(false)).await;
        assert_eq!(body["code"], "no_capable_provider");
        assert!(headers.get(header::RETRY_AFTER).is_none());
        assert_eq!(headers[SHOULD_RETRY], "false");

        let (_, headers, _) = seen(
            ApiError::new(ErrorCode::NoCapableProvider).with_retry_after(Duration::from_secs(3)),
        )
        .await;
        assert_eq!(headers[header::RETRY_AFTER], "3");
        assert!(headers.get(SHOULD_RETRY).is_none());

        let now = OffsetDateTime::UNIX_EPOCH;
        let (_, headers, body) = seen(
            ApiError::new(ErrorCode::QuotaExceeded)
                .with_resets_at(now + time::Duration::seconds(90), now),
        )
        .await;
        assert_eq!(headers[header::RETRY_AFTER], "90");
        assert_eq!(headers[SHOULD_RETRY], "false");
        assert_eq!(body["resets_at"], "1970-01-01T00:01:30Z");

        let (_, headers, _) = seen(ApiError::new(ErrorCode::QuotaExceeded)).await;
        assert!(headers.get(header::RETRY_AFTER).is_none());
        assert_eq!(headers[SHOULD_RETRY], "false");
    }

    #[tokio::test]
    async fn header_not_allowed_is_400() {
        check(
            ApiError::new(ErrorCode::HeaderNotAllowed),
            400,
            "header_not_allowed",
            None,
        )
        .await;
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
    async fn service_unavailable_errors_say_nothing_but_the_request_id() {
        for error in [
            ApiError::from(ServiceError::Unavailable),
            ApiError::from(ServiceError::Busy),
            ApiError::from(AuthError::Unavailable),
        ] {
            let (headers, body) = call(failing(error), Some("req-1")).await;

            assert_eq!(headers[header::CONTENT_TYPE], PROBLEM_JSON);
            let mut keys: Vec<_> = body.as_object().unwrap().keys().cloned().collect();
            keys.sort();
            assert_eq!(keys, ["code", "request_id", "status", "title", "type"]);
            assert_eq!(body["request_id"], "req-1");
            assert_eq!(body["code"], "service_unavailable");
            assert_eq!(body["status"], 503);
        }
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

    /// The `OpenAI` and Anthropic `error.type` of every code that axon has.
    const ERROR_TYPES: [(ErrorCode, &str, &str); 31] = [
        (
            ErrorCode::BadRequest,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::HeaderNotAllowed,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::Unauthenticated,
            "authentication_error",
            "authentication_error",
        ),
        (
            ErrorCode::AccountPending,
            "permission_error",
            "permission_error",
        ),
        (
            ErrorCode::AccountDisabled,
            "permission_error",
            "permission_error",
        ),
        (ErrorCode::Forbidden, "permission_error", "permission_error"),
        (
            ErrorCode::GatewayTokenNotAllowed,
            "permission_error",
            "permission_error",
        ),
        (
            ErrorCode::NotFound,
            "invalid_request_error",
            "not_found_error",
        ),
        (
            ErrorCode::MethodNotAllowed,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::Conflict,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::LastAdmin,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::LastTeamOwner,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::SoleTeamOwner,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::TokenLimitReached,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::PayloadTooLarge,
            "invalid_request_error",
            "request_too_large",
        ),
        (
            ErrorCode::UnsupportedMediaType,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::ValidationFailed,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::InviteInvalid,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::RateLimited,
            "rate_limit_error",
            "rate_limit_error",
        ),
        (ErrorCode::Internal, "server_error", "api_error"),
        (
            ErrorCode::ServiceUnavailable,
            "server_error",
            "overloaded_error",
        ),
        (ErrorCode::RequestTimeout, "server_error", "timeout_error"),
        (ErrorCode::ProviderAuthFailed, "server_error", "api_error"),
        (ErrorCode::ProviderFailed, "server_error", "api_error"),
        (ErrorCode::ProviderTimeout, "server_error", "timeout_error"),
        (
            ErrorCode::UnsupportedParameter,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::ContextLengthExceeded,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::ProviderRejected,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::ModelNotFound,
            "invalid_request_error",
            "not_found_error",
        ),
        (
            ErrorCode::CapabilityUnsupported,
            "invalid_request_error",
            "invalid_request_error",
        ),
        (
            ErrorCode::QuotaExceeded,
            "insufficient_quota",
            "rate_limit_error",
        ),
    ];

    #[test]
    fn error_types_follow_the_table() {
        for (code, openai, anthropic) in ERROR_TYPES {
            let (status, _) = describe(code);
            assert_eq!(openai_error_type(code, status.as_u16()), openai, "{code:?}");
            assert_eq!(
                anthropic_error_type(code, status.as_u16()),
                anthropic,
                "{code:?}"
            );
        }
        // NoCapableProvider is 503, like ServiceUnavailable.
        let (status, _) = describe(ErrorCode::NoCapableProvider);
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            openai_error_type(ErrorCode::NoCapableProvider, status.as_u16()),
            "server_error"
        );
        assert_eq!(
            anthropic_error_type(ErrorCode::NoCapableProvider, status.as_u16()),
            "overloaded_error"
        );
    }

    #[test]
    fn envelopes_follow_the_gateway_path() {
        let plain = HeaderMap::new();
        let mut anthropic = HeaderMap::new();
        anthropic.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
        assert_eq!(envelope_for("/v1", &plain), GatewayEnvelope::OpenAi);
        assert_eq!(
            envelope_for("/v1/chat/completions", &plain),
            GatewayEnvelope::OpenAi
        );
        assert_eq!(envelope_for("/v10/x", &plain), GatewayEnvelope::Standard);
        assert_eq!(
            envelope_for("/api/v1/models", &plain),
            GatewayEnvelope::Standard
        );
        assert_eq!(envelope_for("/health", &plain), GatewayEnvelope::Standard);
        assert_eq!(envelope_for("/v1/models", &plain), GatewayEnvelope::OpenAi);
        assert_eq!(
            envelope_for("/v1/models", &anthropic),
            GatewayEnvelope::Anthropic
        );
        assert_eq!(
            envelope_for("/v1/messages", &plain),
            GatewayEnvelope::Anthropic
        );
    }

    #[tokio::test]
    async fn gateway_paths_get_an_error_object_and_others_do_not() {
        let error = ApiError::new(ErrorCode::NotFound);
        let first = error.clone();
        let second = error.clone();
        let router = Router::new()
            .route("/v1", get(move || std::future::ready(first.clone())))
            .route("/v1/x", get(move || std::future::ready(second.clone())))
            .route("/v10/x", get(move || std::future::ready(error.clone())))
            .layer(middleware::from_fn(normalize));
        for (path, has_error) in [("/v1", true), ("/v1/x", true), ("/v10/x", false)] {
            let response = router
                .clone()
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(body.get("error").is_some(), has_error, "{path}: {body}");
            assert_eq!(body["code"], "not_found", "{path}");
        }
    }
}
