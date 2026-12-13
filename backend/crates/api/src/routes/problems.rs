//! Problem answers that many routes share, for their `#[utoipa::path]` lists. Each type only
//! describes a response in the `OpenAPI` document; no handler returns one.

#![expect(
    dead_code,
    reason = "these types describe responses and are never built"
)]

use axon_core::wire::Problem;
use utoipa::IntoResponses;

/// 400: The body is not JSON.
#[derive(IntoResponses)]
#[response(
    status = 400,
    description = "The body is not JSON.",
    content_type = "application/problem+json"
)]
pub(crate) struct NotJson(Problem);

/// 401: The credential is missing or not valid.
#[derive(IntoResponses)]
#[response(
    status = 401,
    description = "The credential is missing or not valid.",
    content_type = "application/problem+json"
)]
pub(crate) struct Unauthenticated(Problem);

/// 413: The body is too large.
#[derive(IntoResponses)]
#[response(
    status = 413,
    description = "The body is too large.",
    content_type = "application/problem+json"
)]
pub(crate) struct TooLarge(Problem);

/// 415: The body is not declared as JSON.
#[derive(IntoResponses)]
#[response(
    status = 415,
    description = "The body is not declared as JSON.",
    content_type = "application/problem+json"
)]
pub(crate) struct NotDeclaredJson(Problem);

/// 429: Too many requests; try again after `Retry-After`.
#[derive(IntoResponses)]
#[response(
    status = 429,
    description = "Too many requests; try again after `Retry-After`.",
    content_type = "application/problem+json"
)]
pub(crate) struct RateLimited(Problem);

/// 503: The service is unavailable; try again after `Retry-After`.
#[derive(IntoResponses)]
#[response(
    status = 503,
    description = "The service is unavailable; try again after `Retry-After`.",
    content_type = "application/problem+json"
)]
pub(crate) struct Unavailable(Problem);
