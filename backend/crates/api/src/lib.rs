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
mod openapi;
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
pub use openapi::document;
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
        .nest("/v1", gateway_group(&state))
        .merge(docs_group(&state));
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
    let (invites, _spec) = routes::provisioning().split_for_parts();
    // The provisioning limit wraps the invite routes' authentication (`route_layer` added last is
    // outermost), so the request it admits carries the mark that keeps the sign-in from being
    // charged a second time.
    let invites = behind_authentication(invites, RouteGroup::Api, state)
        .route_layer(state.limiters().provisioning_layer());
    let group = public
        .merge(behind_authentication(authenticated, RouteGroup::Api, state))
        .merge(invites)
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

/// `/api/openapi.json` and, outside `production`, `/docs`: no authentication, under the IP limit.
fn docs_group(state: &ApiState) -> Router<ApiState> {
    openapi::routes(state).layer(state.limiters().ip_layer())
}

/// `routes` behind the authentication of `group`, with the user rate limit inside it (it keys on
/// the principal that authentication stores). Only a request that matches a route is authenticated.
/// A group without routes (`/v1` in a build without the test routes) is returned as it is.
fn behind_authentication(
    routes: Router<ApiState>,
    group: RouteGroup,
    state: &ApiState,
) -> Router<ApiState> {
    if_routes(routes, |routes| {
        routes
            .route_layer(state.limiters().user_layer())
            .route_layer(middleware::from_fn_with_state(
                state.clone(),
                move |state, request, next| auth::authenticate(group, state, request, next),
            ))
    })
}

/// `wrap(routes)`, unless `routes` has none: axum panics when `route_layer` is called on a router
/// without routes, and a group that is still empty (the gateway routes come with contract 05) must
/// build all the same.
fn if_routes<S>(routes: Router<S>, wrap: impl FnOnce(Router<S>) -> Router<S>) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    if routes.has_routes() {
        wrap(routes)
    } else {
        routes
    }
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

#[cfg(test)]
mod tests {
    use axum::routing::get;
    use tower::ServiceExt as _;

    use super::*;

    async fn ok() -> &'static str {
        "ok"
    }

    /// The layer that `behind_authentication` adds panics on a router without routes, so a group
    /// that has none must skip it, whichever features the crate is built with.
    #[tokio::test]
    async fn a_group_without_routes_builds() {
        let wrap = |router: Router<()>| router.route_layer(middleware::from_fn(layer_noop));

        let empty = if_routes(Router::<()>::new(), wrap).fallback(layers::not_found);
        let answer = empty
            .oneshot(
                axum::http::Request::get("/x")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(answer.status(), 404);

        // With a route, the layer is applied.
        let routed = if_routes(Router::<()>::new().route("/x", get(ok)), wrap);
        let answer = routed
            .oneshot(
                axum::http::Request::get("/x")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(answer.headers()["x-wrapped"], "yes");
    }

    async fn layer_noop(
        request: axum::extract::Request,
        next: axum::middleware::Next,
    ) -> axum::response::Response {
        let mut response = next.run(request).await;
        response
            .headers_mut()
            .insert("x-wrapped", axum::http::HeaderValue::from_static("yes"));
        response
    }
}
