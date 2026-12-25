//! `/api/v1/admin/teams`: the teams without an active owner.

use axon_core::wire::{
    DeleteTeamRequest, MakeTeamOwnerRequest, OwnerlessTeamPage, OwnerlessTeamQuery, Problem,
};
use axon_core::{TeamId, UserId};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;

use crate::auth::RequireAdmin;
use crate::convert::ownerless_team;
use crate::error::ApiError;
use crate::input::{ApiJson, ApiPath, ApiQuery, pagination};
use crate::routes::problems;
use crate::state::ApiState;

/// One page of the teams without an active owner, by name and then by id, each with its owners and
/// active members.
#[utoipa::path(
    get,
    path = "/admin/teams/ownerless",
    tag = "admin",
    security(("oidc" = []), ("bearer" = [])),
    params(OwnerlessTeamQuery),
    responses(
        (status = 200, description = "The page of teams without an active owner. In `oidc` mode a team that the local user of `api_key` mode owns is left out, and not counted in `total`, while it has no active OIDC member.", body = OwnerlessTeamPage),
        (
            status = 400,
            description = "The query string is not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The caller is not an active admin, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The page is out of range.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn list_ownerless_teams(
    State(state): State<ApiState>,
    RequireAdmin(principal): RequireAdmin,
    ApiQuery(query): ApiQuery<OwnerlessTeamQuery>,
) -> Result<Json<OwnerlessTeamPage>, ApiError> {
    let page = pagination(query.page, query.page_size)?;
    let found = state.parts().teams.list_ownerless(&principal, page).await?;
    Ok(Json(OwnerlessTeamPage {
        items: found.data.iter().map(ownerless_team).collect(),
        total: found.total,
        page: page.page,
        page_size: page.page_size,
    }))
}

/// Makes an active member an owner of a team that has no active owner.
#[utoipa::path(
    post,
    path = "/admin/teams/{id}/owners",
    tag = "admin",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = TeamId, Path, description = "The id of the team.")),
    request_body = MakeTeamOwnerRequest,
    responses(
        (status = 204, description = "The user is an owner of the team. The team had no active owner, and the user was already an active member."),
        (
            status = 400,
            description = "The id is not an id, or the body is not JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The caller is not an active admin, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "There is no such team, or the user is not a member.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 409,
            description = "The team has an active owner, or it is owned by the local user of `api_key` mode and has no active member besides it (`conflict`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::TooLarge,
        problems::NotDeclaredJson,
        (
            status = 422,
            description = "The user is not active.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn make_team_owner(
    State(state): State<ApiState>,
    RequireAdmin(principal): RequireAdmin,
    ApiPath(id): ApiPath<TeamId>,
    ApiJson(request): ApiJson<MakeTeamOwnerRequest>,
) -> Result<StatusCode, ApiError> {
    state
        .parts()
        .teams
        .make_owner(&principal, id, request.user_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Makes an owner of a team that has no active owner a member again.
#[utoipa::path(
    delete,
    path = "/admin/teams/{id}/owners/{user_id}",
    tag = "admin",
    security(("oidc" = []), ("bearer" = [])),
    params(
        ("id" = TeamId, Path, description = "The id of the team."),
        ("user_id" = UserId, Path, description = "The id of the user.")
    ),
    responses(
        (status = 204, description = "The user is a member of the team. The team had no active owner, and may now have no owner."),
        (
            status = 400,
            description = "A path value is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The caller is not an active admin, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "There is no such team, or the user is not an owner of it.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 409,
            description = "The team has an active owner, or it is owned by the local user of `api_key` mode and has no active member besides it (`conflict`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn remove_team_owner(
    State(state): State<ApiState>,
    RequireAdmin(principal): RequireAdmin,
    ApiPath((id, user_id)): ApiPath<(TeamId, UserId)>,
) -> Result<StatusCode, ApiError> {
    state
        .parts()
        .teams
        .remove_owner(&principal, id, user_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes a team that has no active owner, with everything it owns, after the caller typed its
/// name.
#[utoipa::path(
    delete,
    path = "/admin/teams/{id}",
    tag = "admin",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = TeamId, Path, description = "The id of the team.")),
    request_body = DeleteTeamRequest,
    responses(
        (status = 204, description = "The team is deleted with everything it owns. The team had no active owner."),
        (
            status = 400,
            description = "The id is not an id, or the body is not JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The caller is not an active admin, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "There is no such team.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 409,
            description = "The team has an active owner, or the local user of `api_key` mode is an owner of it (`conflict`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::TooLarge,
        problems::NotDeclaredJson,
        (
            status = 422,
            description = "The confirmation is not the name of the team.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn delete_ownerless_team(
    State(state): State<ApiState>,
    RequireAdmin(principal): RequireAdmin,
    ApiPath(id): ApiPath<TeamId>,
    ApiJson(request): ApiJson<DeleteTeamRequest>,
) -> Result<StatusCode, ApiError> {
    state
        .parts()
        .teams
        .delete_ownerless(&principal, id, &request.confirm_name)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
