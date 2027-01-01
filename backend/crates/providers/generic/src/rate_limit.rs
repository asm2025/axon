//! Rate-limit headers of the generic presets.

use axon_core::gateway::ReasoningEffort;
use axon_http::header::HeaderMap;
use axon_router::RateLimitWindow;
use axon_router::openai_chat::parse_reset;
use time::OffsetDateTime;

fn header<'a>(headers: &'a HeaderMap, names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .find_map(|name| headers.get(*name).and_then(|value| value.to_str().ok()))
}

/// Reads the standard, Mistral and Cerebras rate-limit headers.
#[must_use]
pub fn from_headers(headers: &HeaderMap, now: OffsetDateTime) -> Option<RateLimitWindow> {
    let remaining_requests = header(
        headers,
        &[
            "x-ratelimit-remaining-requests",
            "x-ratelimit-remaining-req-minute",
            "x-ratelimit-remaining-requests-day",
        ],
    )
    .and_then(|value| value.trim().parse().ok());
    let remaining_tokens = header(
        headers,
        &[
            "x-ratelimit-remaining-tokens",
            "x-ratelimit-remaining-tokens-minute",
        ],
    )
    .and_then(|value| value.trim().parse().ok());
    let reset_requests_at = header(
        headers,
        &[
            "x-ratelimit-reset-requests",
            "x-ratelimit-reset-requests-day",
        ],
    )
    .and_then(|value| parse_reset(value, now));
    let reset_tokens_at = header(
        headers,
        &[
            "x-ratelimit-reset-tokens",
            "x-ratelimit-reset-tokens-minute",
        ],
    )
    .and_then(|value| parse_reset(value, now));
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

/// The identity mapping of reasoning effort levels.
#[must_use]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the profile function type returns Option"
)]
pub fn identity_effort(level: ReasoningEffort) -> Option<&'static str> {
    Some(level.as_str())
}
