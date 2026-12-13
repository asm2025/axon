//! API: the `/api/v1` router, handlers and `OpenAPI` description.
//!
//! Every failure is an `application/problem+json` document ([`ApiError`]). Handlers fail through
//! it and read their input through the wrapped extractors of the `input` module, and a layer
//! makes sure that whatever else fails (an unknown path, a method the route does not take, a
//! panic) answers in the same shape.

mod convert;
mod error;
mod input;
mod routes;
mod state;

use std::any::Any;

use axon_core::wire::ErrorCode;
use axum::Router;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use sqlx::PgPool;
use tower_http::catch_panic::CatchPanicLayer;

pub use error::ApiError;
pub use state::{ApiParts, Readiness};

use state::ApiState;

/// The limiters of the API. Task 5 fills it.
#[derive(Clone, Debug, Default)]
pub struct RateLimiters;

/// The API router and what the server keeps beside it.
pub struct Api {
    pub router: Router,
    pub limiters: RateLimiters,
}

/// Why the router could not be built. The text is fixed.
#[derive(Debug, thiserror::Error)]
pub enum ApiBuildError {
    #[error("a CORS origin is not valid")]
    Cors,
    #[error("a rate limit is not valid")]
    Limiter,
}

/// The router of the API listener.
///
/// # Errors
///
/// [`ApiBuildError`] when a CORS origin or a rate limit cannot be built.
pub fn router(parts: ApiParts) -> Result<Api, ApiBuildError> {
    let (router, _spec) = routes::router().split_for_parts();
    Ok(Api {
        router: finish(router.with_state(ApiState::new(parts))),
        limiters: RateLimiters,
    })
}

/// The router of the worker listener: `/health`, and `/ready` with the database ping only.
pub fn worker_router(pool: PgPool) -> Router {
    let router = Router::new()
        .route("/health", get(routes::health::health))
        .route("/ready", get(routes::health::ready))
        .with_state(Readiness::new(pool, None, None));
    finish(router)
}

/// `router` with the answers for what no route handles and the layers that keep every failure a
/// problem document.
fn finish(router: Router) -> Router {
    router
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(CatchPanicLayer::custom(panicked))
        .layer(middleware::from_fn(error::normalize))
}

/// `router` under the same layers as the real ones, for the tests of the crates above to add routes
/// of their own to.
#[cfg(feature = "testkit")]
#[doc(hidden)]
pub fn with_outer_layers(router: Router) -> Router {
    finish(router)
}

async fn not_found() -> ApiError {
    ApiError::new(ErrorCode::NotFound)
}

async fn method_not_allowed() -> ApiError {
    ApiError::new(ErrorCode::MethodNotAllowed)
}

/// A panic in a handler is a 500. The payload may hold anything a handler formatted, so it is not
/// logged; the panic hook has already reported it.
fn panicked(_panic: Box<dyn Any + Send + 'static>) -> Response {
    tracing::error!("a handler panicked");
    ApiError::new(ErrorCode::Internal).into_response()
}
