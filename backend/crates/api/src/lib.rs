//! API: the `/api/v1` router, handlers and `OpenAPI` description.
//!
//! Every failure is an `application/problem+json` document ([`ApiError`]). Handlers fail through
//! it and read their input through the wrapped extractors of the `input` module, and a layer
//! makes sure that whatever else fails (an unknown path, a method the route does not take, a
//! panic) answers in the same shape.

mod convert;
mod error;
mod input;
mod layers;
mod routes;
mod state;

use std::sync::Arc;

use axum::Router;
use axum::routing::get;
use sqlx::PgPool;

pub use error::ApiError;
pub use layers::{Limits, RateLimiters};
pub use state::{ApiParts, Readiness};

use state::ApiState;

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
    let settings = Arc::clone(&parts.settings);
    let limiters = RateLimiters::new(&settings.rate_limit)?;
    let (router, _spec) = routes::router().split_for_parts();
    // `/health` and `/ready` are for container probes and are not limited. The IP limit wraps the
    // group, its 404 included.
    let router = router.nest(
        "/api/v1",
        Router::new()
            .fallback(layers::not_found)
            .layer(limiters.ip_layer()),
    );
    Ok(Api {
        router: layers::outer_layers(router.with_state(ApiState::new(parts)), &settings)?,
        limiters,
    })
}

/// The router of the worker listener: `/health`, and `/ready` with the database ping only, under
/// the same outer layers as the API but for CORS.
pub fn worker_router(pool: PgPool) -> Router {
    let router = Router::new()
        .route("/health", get(routes::health::health))
        .route("/ready", get(routes::health::ready))
        .with_state(Readiness::new(pool, None, None));
    layers::common_layers(router)
}

/// `router` under the same layers as the real ones, for the tests of the crates above to add routes
/// of their own to.
#[cfg(feature = "testkit")]
#[doc(hidden)]
pub fn with_outer_layers(router: Router) -> Router {
    layers::common_layers(router)
}
