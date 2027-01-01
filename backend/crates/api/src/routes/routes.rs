//! `/api/v1/routes` and `/api/v1/teams/{id}/routes`: the saved routes of an owner and the
//! built-in aliases they do not override.

use axon_core::wire::{CreateRouteRequest, Problem, Route, UpdateRouteRequest};
use axon_core::{OwnerScope, RouteId, TeamId};
use axon_router::RouteStepDraft;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;

use crate::auth::{Scope, TeamMemberRole, TeamOwner, TeamScope};
use crate::convert;
use crate::error::ApiError;
use crate::input::{ApiJson, ApiPath};
use crate::routes::problems;
use crate::state::ApiState;

fn drafts(steps: &[axon_core::wire::RouteStepInput]) -> Vec<RouteStepDraft> {
    steps
        .iter()
        .map(|step| RouteStepDraft {
            provider_id: step.provider_id.clone(),
            model_id: step.model_id.clone(),
            credential_id: step.credential_id,
        })
        .collect()
}

async fn list_routes(state: &ApiState, scope: OwnerScope) -> Result<Json<Vec<Route>>, ApiError> {
    let routes = state.parts().routes.list(scope).await?;
    Ok(Json(routes.iter().map(convert::route).collect()))
}

async fn get_route(
    state: &ApiState,
    scope: OwnerScope,
    route_id: RouteId,
) -> Result<Json<Route>, ApiError> {
    let route = state.parts().routes.get(scope, route_id).await?;
    Ok(Json(convert::route(&route)))
}

async fn create_route(
    state: &ApiState,
    scope: OwnerScope,
    request: CreateRouteRequest,
) -> Result<(StatusCode, Json<Route>), ApiError> {
    let steps = drafts(&request.steps);
    let route = state
        .parts()
        .routes
        .create(scope, &request.alias, &steps)
        .await?;
    Ok((StatusCode::CREATED, Json(convert::route(&route))))
}

async fn update_route(
    state: &ApiState,
    scope: OwnerScope,
    route_id: RouteId,
    request: UpdateRouteRequest,
) -> Result<Json<Route>, ApiError> {
    let steps = request.steps.as_deref().map(drafts);
    let route = state
        .parts()
        .routes
        .update(scope, route_id, request.alias.as_deref(), steps.as_deref())
        .await?;
    Ok(Json(convert::route(&route)))
}

async fn delete_route(
    state: &ApiState,
    scope: OwnerScope,
    route_id: RouteId,
) -> Result<StatusCode, ApiError> {
    state.parts().routes.delete(scope, route_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The routes of the caller: saved routes and the built-in aliases they do not override.
#[utoipa::path(
    get,
    path = "/routes",
    tag = "routes",
    security(("oidc" = []), ("bearer" = [])),
    responses(
        (status = 200, description = "The routes of the caller.", body = Vec<Route>),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The account is pending or disabled, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn list_personal_routes(
    State(state): State<ApiState>,
    Scope(scope): Scope,
) -> Result<Json<Vec<Route>>, ApiError> {
    list_routes(&state, scope).await
}

/// Creates a personal route.
#[utoipa::path(
    post,
    path = "/routes",
    tag = "routes",
    security(("oidc" = []), ("bearer" = [])),
    request_body = CreateRouteRequest,
    responses(
        (status = 201, description = "The new route.", body = Route),
        problems::NotJson,
        problems::Unauthenticated,
        (
            status = 403,
            description = "The account is pending or disabled, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::TooLarge,
        problems::NotDeclaredJson,
        (
            status = 409,
            description = "A route of the caller already has this alias.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The alias, a step or a named key is not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn create_personal_route(
    State(state): State<ApiState>,
    Scope(scope): Scope,
    ApiJson(request): ApiJson<CreateRouteRequest>,
) -> Result<(StatusCode, Json<Route>), ApiError> {
    create_route(&state, scope, request).await
}

/// A personal route of the caller.
#[utoipa::path(
    get,
    path = "/routes/{route_id}",
    tag = "routes",
    security(("oidc" = []), ("bearer" = [])),
    params(("route_id" = RouteId, Path, description = "The id of the route.")),
    responses(
        (status = 200, description = "The route.", body = Route),
        (
            status = 400,
            description = "The id is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The account is pending or disabled, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller has no such route.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn get_personal_route(
    State(state): State<ApiState>,
    Scope(scope): Scope,
    ApiPath(route_id): ApiPath<RouteId>,
) -> Result<Json<Route>, ApiError> {
    get_route(&state, scope, route_id).await
}

/// Changes a personal route; a field left out stays as it is.
#[utoipa::path(
    patch,
    path = "/routes/{route_id}",
    tag = "routes",
    security(("oidc" = []), ("bearer" = [])),
    params(("route_id" = RouteId, Path, description = "The id of the route.")),
    request_body = UpdateRouteRequest,
    responses(
        (status = 200, description = "The changed route.", body = Route),
        problems::NotJson,
        (
            status = 400,
            description = "The id is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The account is pending or disabled, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller has no such route.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::TooLarge,
        problems::NotDeclaredJson,
        (
            status = 409,
            description = "A route of the caller already has this alias.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The patch is empty or a field is not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn update_personal_route(
    State(state): State<ApiState>,
    Scope(scope): Scope,
    ApiPath(route_id): ApiPath<RouteId>,
    ApiJson(request): ApiJson<UpdateRouteRequest>,
) -> Result<Json<Route>, ApiError> {
    update_route(&state, scope, route_id, request).await
}

/// Deletes a personal route.
#[utoipa::path(
    delete,
    path = "/routes/{route_id}",
    tag = "routes",
    security(("oidc" = []), ("bearer" = [])),
    params(("route_id" = RouteId, Path, description = "The id of the route.")),
    responses(
        (status = 204, description = "The route was deleted."),
        (
            status = 400,
            description = "The id is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The account is pending or disabled, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller has no such route.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn delete_personal_route(
    State(state): State<ApiState>,
    Scope(scope): Scope,
    ApiPath(route_id): ApiPath<RouteId>,
) -> Result<StatusCode, ApiError> {
    delete_route(&state, scope, route_id).await
}

/// The routes of a team. Any member may read them.
#[utoipa::path(
    get,
    path = "/teams/{id}/routes",
    tag = "routes",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = TeamId, Path, description = "The id of the team.")),
    responses(
        (status = 200, description = "The routes of the team.", body = Vec<Route>),
        (
            status = 400,
            description = "The id is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 404,
            description = "The caller is not a member of the team, or there is no such team.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn list_team_routes(
    State(state): State<ApiState>,
    team: TeamScope<TeamMemberRole>,
) -> Result<Json<Vec<Route>>, ApiError> {
    list_routes(&state, team.0).await
}

/// Creates a route of a team. Owners only.
#[utoipa::path(
    post,
    path = "/teams/{id}/routes",
    tag = "routes",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = TeamId, Path, description = "The id of the team.")),
    request_body = CreateRouteRequest,
    responses(
        (status = 201, description = "The new route.", body = Route),
        problems::NotJson,
        (
            status = 400,
            description = "The id is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The caller is not an owner, or names a personal-only provider.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, or there is no such team.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::TooLarge,
        problems::NotDeclaredJson,
        (
            status = 409,
            description = "The team already has a route with this alias.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The alias, a step or a named key is not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn create_team_route(
    State(state): State<ApiState>,
    team: TeamScope<TeamOwner>,
    ApiJson(request): ApiJson<CreateRouteRequest>,
) -> Result<(StatusCode, Json<Route>), ApiError> {
    create_route(&state, team.0, request).await
}

/// A route of a team. Any member may read it.
#[utoipa::path(
    get,
    path = "/teams/{id}/routes/{route_id}",
    tag = "routes",
    security(("oidc" = []), ("bearer" = [])),
    params(
        ("id" = TeamId, Path, description = "The id of the team."),
        ("route_id" = RouteId, Path, description = "The id of the route.")
    ),
    responses(
        (status = 200, description = "The route.", body = Route),
        (
            status = 400,
            description = "An id is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 404,
            description = "The caller is not a member of the team, or there is no such route.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn get_team_route(
    State(state): State<ApiState>,
    team: TeamScope<TeamMemberRole>,
    ApiPath((_team, route_id)): ApiPath<(TeamId, RouteId)>,
) -> Result<Json<Route>, ApiError> {
    get_route(&state, team.0, route_id).await
}

/// Changes a route of a team. Owners only.
#[utoipa::path(
    patch,
    path = "/teams/{id}/routes/{route_id}",
    tag = "routes",
    security(("oidc" = []), ("bearer" = [])),
    params(
        ("id" = TeamId, Path, description = "The id of the team."),
        ("route_id" = RouteId, Path, description = "The id of the route.")
    ),
    request_body = UpdateRouteRequest,
    responses(
        (status = 200, description = "The changed route.", body = Route),
        problems::NotJson,
        (
            status = 400,
            description = "An id is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The caller is not an owner, or names a personal-only provider.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, or there is no such route.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::TooLarge,
        problems::NotDeclaredJson,
        (
            status = 409,
            description = "The team already has a route with this alias.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The patch is empty or a field is not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn update_team_route(
    State(state): State<ApiState>,
    team: TeamScope<TeamOwner>,
    ApiPath((_team, route_id)): ApiPath<(TeamId, RouteId)>,
    ApiJson(request): ApiJson<UpdateRouteRequest>,
) -> Result<Json<Route>, ApiError> {
    update_route(&state, team.0, route_id, request).await
}

/// Deletes a route of a team. Owners only.
#[utoipa::path(
    delete,
    path = "/teams/{id}/routes/{route_id}",
    tag = "routes",
    security(("oidc" = []), ("bearer" = [])),
    params(
        ("id" = TeamId, Path, description = "The id of the team."),
        ("route_id" = RouteId, Path, description = "The id of the route.")
    ),
    responses(
        (status = 204, description = "The route was deleted."),
        (
            status = 400,
            description = "An id is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The caller is not an owner.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, or there is no such route.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn delete_team_route(
    State(state): State<ApiState>,
    team: TeamScope<TeamOwner>,
    ApiPath((_team, route_id)): ApiPath<(TeamId, RouteId)>,
) -> Result<StatusCode, ApiError> {
    delete_route(&state, team.0, route_id).await
}
