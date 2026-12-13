//! API: the `/api/v1` router, handlers and `OpenAPI` description.
//!
//! Every failure is an `application/problem+json` document ([`ApiError`]). Handlers fail through
//! it and read their input through the wrapped extractors of the `input` module, and a layer
//! makes sure that whatever else fails (an unknown path, a method the route does not take, a
//! panic) answers in the same shape.

mod auth;
mod convert;
mod error;
mod input;
mod layers;
mod routes;
mod state;
#[cfg(feature = "testkit")]
pub mod testkit;

use std::sync::Arc;

use axon_auth::RouteGroup;
use axum::Router;
use axum::middleware;
use axum::routing::get;
use sqlx::PgPool;

pub use auth::{
    ActiveUser, Auth, GatewayAuth, NeededTeamRole, RequireAdmin, Scope, TeamMemberRole, TeamOwner,
    TeamScope,
};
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
    let state = ApiState::new(parts, limiters.clone());
    let (probes, _spec) = routes::probes().split_for_parts();
    // `/health` and `/ready` are for container probes and are not limited. The IP limit wraps each
    // group, its 404 included.
    let router = probes
        .nest("/api/v1", api_group(&state))
        .nest("/v1", gateway_group(&state));
    Ok(Api {
        router: layers::outer_layers(router.with_state(state), &settings)?,
        limiters,
    })
}

/// `/api/v1`: the public routes, and the others behind authentication, under the limits of the
/// group. Outermost is the IP limit, outside authentication and after the fallback is set, so the
/// 404 of an unknown path is limited too.
fn api_group(state: &ApiState) -> Router<ApiState> {
    let (public, _spec) = routes::public().split_for_parts();
    let (authenticated, _spec) = routes::authenticated().split_for_parts();
    #[cfg(feature = "testkit")]
    let authenticated = authenticated.merge(testkit::api_routes());
    let group = public
        .merge(behind_authentication(authenticated, RouteGroup::Api, state))
        .fallback(layers::not_found);
    layers::apply_limits(group, Limits::API).layer(state.limiters().ip_layer())
}

/// `/v1`: the gateway routes, behind authentication for the gateway group. The front doors of
/// contract 05 bring their own limits.
fn gateway_group(state: &ApiState) -> Router<ApiState> {
    let routes = Router::new();
    #[cfg(feature = "testkit")]
    let routes = routes.merge(testkit::gateway_routes());
    behind_authentication(routes, RouteGroup::Gateway, state)
        .fallback(layers::not_found)
        .layer(state.limiters().ip_layer())
}

/// `routes` behind the authentication of `group`, with the user rate limit inside it (it keys on
/// the principal that authentication stores). Only a request that matches a route is authenticated.
fn behind_authentication(
    routes: Router<ApiState>,
    group: RouteGroup,
    state: &ApiState,
) -> Router<ApiState> {
    routes
        .route_layer(state.limiters().user_layer())
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            move |state, request, next| auth::authenticate(group, state, request, next),
        ))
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
