//! API: the HTTP router, handlers and `OpenAPI` description (contract 02, section `axon-api`).
//!
//! Every failure is an `application/problem+json` document ([`ApiError`]). Handlers fail through
//! it and read their input through the wrapped extractors of the `input` module, and a layer
//! makes sure that whatever else fails (an unknown path, a method the route does not take, a
//! panic) answers in the same shape.
//!
//! # Route groups
//!
//! [`router`] serves these groups; each is wrapped as a unit, its 404 included:
//!
//! - `/api/v1`, public: `GET /auth/config`, which needs no credential.
//! - `/api/v1`, authenticated: the rest (`/me`, tokens, users, audit log, teams, invites of a team)
//!   behind authentication for [`RouteGroup::Api`] (`Authorization: Bearer` only).
//! - `/api/v1`, provisioning-gated: the two invite routes (inspect and redeem a code). They sit
//!   behind the same authentication, with the provisioning rate limit outside it.
//! - `/v1`, the gateway: behind authentication for [`RouteGroup::Gateway`] (`Authorization:
//!   Bearer`, else `x-api-key`). It has no routes of its own yet; the front doors of contract 05
//!   mount on [`GatewayAuth`] with their own [`Limits`].
//! - `/health` and `/ready`, the container probes: no credential, no rate limit. `/ready` keeps its
//!   answer for [`READY_TTL`] and runs one check at a time, so a flood of probes takes one pool
//!   connection a second. [`worker_router`] serves the same two paths for the worker.
//! - `/api/openapi.json`, and `/docs` (Swagger UI, signing in with the web client) in
//!   `development` and `qa` only: no credential, under the IP limit.
//!
//! The `OpenAPI` [`document`] is built from the same route builders, so a route cannot be served
//! without being described.
//!
//! # Layers
//!
//! Outermost first, around the whole router (the worker's router has the same stack without CORS
//! and the client address):
//!
//! 1. Request id: keeps a valid `x-request-id` or makes a `UUIDv7`, so every layer below, the
//!    trace span and every problem read an id that was checked; it echoes the id on the response.
//! 2. Security headers (`Cache-Control: no-store`, `X-Content-Type-Options: nosniff`): outside
//!    the normalizer, which renders a response again, so even those carry them.
//! 3. Trace span: records the method, the matched route template (never the URI), the request id,
//!    the status and the latency of the final response, so it sits outside what can change them.
//! 4. CORS (API only): outside the normalizer, which would drop its headers, so a browser can
//!    read the problem of a cross-origin request, its `x-request-id` and its `retry-after`.
//! 5. Problem normalizer: rewrites any 4xx or 5xx that is not a problem into one.
//! 6. Panic catcher: a panic is a 500 `internal`, which the normalizer then gives its request id.
//! 7. Client address (API only): innermost of the shared stack, so every limit and the
//!    authentication gate find it. It is the peer, or, behind `server.trusted_proxies`, the
//!    address `X-Forwarded-For` names.
//!
//! Then, inside each group of routes:
//!
//! 8. IP limit: outside authentication and set after the fallback, so an unauthenticated flood
//!    and the 404 of an unknown path are limited too.
//! 9. [`Limits::API`] (`/api/v1` only): a 30 s timeout (504 `request_timeout`) around a 64 KiB
//!    body limit (413 `payload_too_large`). The timeout wraps authentication, so a sign-in
//!    waiting on the identity provider or the pool is bounded as well.
//! 10. Provisioning limit (invite routes only): outside their authentication, so a request it
//!     admits carries a mark that keeps the sign-in from being charged a second time.
//! 11. Authentication: reads the credential and stores the principal in the request.
//! 12. User limit: inside authentication, because it keys on the principal.
//!
//! # Rate limits
//!
//! [`RateLimiters`] holds three `tower_governor` limiters (period `60 s / per_minute`, burst
//! `burst`; the values are `rate_limit.*` settings). A refusal is 429 `rate_limited` with a
//! `Retry-After`.
//!
//! - `rate_limit.ip`: keyed by client address (an IPv6 client by its `/64`); every request of the
//!   `/api/v1`, `/v1`, `/api/openapi.json` and `/docs` groups.
//! - `rate_limit.provisioning`: keyed by client address like the first; the invite routes, and
//!   the authentication gate when a verified token names a subject that has no user yet. A known
//!   user whose principal merely left the cache is not charged.
//! - `rate_limit.user`: keyed by user id; authenticated requests, after authentication.
//!
//! The server calls [`RateLimiters::retain_recent`] once a minute to forget clients whose quota
//! has replenished.
//!
//! # Features
//!
//! `testkit` adds the `testkit` module, a complete API over a database with a test identity
//! provider and in-process requests, and mounts two plain test routes (`/v1/testkit/whoami`,
//! `/api/v1/testkit/teams/{id}/scope`) that are not in the `OpenAPI` document. Server and CLI
//! builds never enable it.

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
use std::time::Duration;

use axon_auth::RouteGroup;
use axum::Router;
use axum::middleware;
use axum::routing::get;
use sqlx::PgPool;

pub use auth::{
    AXON_OWNER_HEADER, ActiveUser, Auth, GatewayAuth, NeededTeamRole, RequireAdmin, Scope,
    TeamMemberRole, TeamOwner, TeamScope,
};
pub use error::ApiError;
pub use layers::{Limits, RateLimiters};
pub use openapi::document;
pub use state::{ApiParts, READY_TTL, Readiness};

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
    // A route that reads the principal outside authentication, for the test of that fault.
    #[cfg(feature = "testkit")]
    let router = router.merge(testkit::outside_routes());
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

/// The router of the worker listener: `/health`, and `/ready` with the database ping only (kept for
/// `ready_ttl`, as in the API), under the same outer layers as the API but for CORS.
pub fn worker_router(pool: PgPool, ready_ttl: Duration) -> Router {
    let router = Router::new()
        .route("/health", get(routes::health::health))
        .route("/ready", get(routes::health::ready))
        .with_state(Readiness::new(pool, None, None, ready_ttl));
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
