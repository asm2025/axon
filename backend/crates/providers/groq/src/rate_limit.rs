//! Groq's rate-limit headers.

use axon_http::header::HeaderMap;
use axon_router::RateLimitWindow;
use axon_router::openai_chat::parse_reset;
use time::OffsetDateTime;

/// Reads Groq's rate-limit headers, with compound reset durations such as `2m59.56s`.
#[must_use]
pub fn from_headers(headers: &HeaderMap, now: OffsetDateTime) -> Option<RateLimitWindow> {
    let value = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let remaining_requests =
        value("x-ratelimit-remaining-requests").and_then(|v| v.trim().parse().ok());
    let remaining_tokens =
        value("x-ratelimit-remaining-tokens").and_then(|v| v.trim().parse().ok());
    let reset_requests_at = value("x-ratelimit-reset-requests").and_then(|v| parse_reset(v, now));
    let reset_tokens_at = value("x-ratelimit-reset-tokens").and_then(|v| parse_reset(v, now));
    let window = RateLimitWindow {
        remaining_requests,
        remaining_tokens,
        reset_requests_at,
        reset_tokens_at,
    };
    (remaining_requests.is_some()
        || remaining_tokens.is_some()
        || reset_requests_at.is_some()
        || reset_tokens_at.is_some())
    .then_some(window)
}

/// The wait in a `Retry-After` header, if it is a number of seconds.
#[must_use]
pub fn retry_after(headers: &HeaderMap) -> Option<std::time::Duration> {
    let text = headers.get("retry-after")?.to_str().ok()?.trim();
    let seconds: f64 = text.parse().ok()?;
    (seconds.is_finite() && seconds >= 0.0).then(|| std::time::Duration::from_secs_f64(seconds))
}
