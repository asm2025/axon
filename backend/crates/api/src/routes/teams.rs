//! `/api/v1/teams`: the teams of the signed-in user, their members and their invites. The `Teams`
//! service checks membership and role itself (a non-member gets 404, a member without the role
//! 403), so these routes use no `TeamScope`.

use axon_core::wire::{
    CreateInviteRequest, CreateTeamRequest, CreatedInvite, DeleteTeamRequest, Invite, Problem,
    RenameTeamRequest, Secret, SetMemberRoleRequest, Team, TeamDetail, TeamMembership,
};
use axon_core::{TeamId, TeamInviteId, UserId};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use secrecy::ExposeSecret as _;

use crate::auth::ActiveUser;
use crate::convert::{invite, known, membership, team, team_detail};
use crate::error::ApiError;
use crate::input::{ApiJson, ApiPath};
use crate::state::ApiState;

/// The teams of the signed-in user, by name, with their role in each.
#[utoipa::path(
    get,
    path = "/teams",
    tag = "teams",
    security(("oidc" = []), ("bearer" = [])),
    responses(
        (status = 200, description = "The teams of the user.", body = Vec<TeamMembership>),
        (
            status = 401,
            description = "The credential is missing or not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 403,
            description = "The account is pending or disabled, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 429,
            description = "Too many requests; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 503,
            description = "The service is unavailable; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn list_teams(
    State(state): State<ApiState>,
    ActiveUser(principal): ActiveUser,
) -> Result<Json<Vec<TeamMembership>>, ApiError> {
    let teams = state.parts().teams.list(&principal).await?;
    Ok(Json(teams.iter().map(membership).collect()))
}

/// Makes a team. The caller is its owner.
#[utoipa::path(
    post,
    path = "/teams",
    tag = "teams",
    security(("oidc" = []), ("bearer" = [])),
    request_body = CreateTeamRequest,
    responses(
        (status = 201, description = "The new team.", body = Team),
        (
            status = 400,
            description = "The body is not JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 401,
            description = "The credential is missing or not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 403,
            description = "The account is pending or disabled, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The account is gone.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 413,
            description = "The body is too large.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 415,
            description = "The body is not declared as JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The name is not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 429,
            description = "Too many requests; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 503,
            description = "The service is unavailable; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn create_team(
    State(state): State<ApiState>,
    ActiveUser(principal): ActiveUser,
    ApiJson(request): ApiJson<CreateTeamRequest>,
) -> Result<(StatusCode, Json<Team>), ApiError> {
    let row = state
        .parts()
        .teams
        .create(&principal, &request.name)
        .await?;
    Ok((StatusCode::CREATED, Json(team(&row))))
}

/// A team with its members. Any member may read it.
#[utoipa::path(
    get,
    path = "/teams/{id}",
    tag = "teams",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = TeamId, Path, description = "The id of the team.")),
    responses(
        (status = 200, description = "The team and its members.", body = TeamDetail),
        (
            status = 400,
            description = "A path value is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 401,
            description = "The credential is missing or not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 403,
            description = "The account is pending or disabled, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, or there is no such team.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 429,
            description = "Too many requests; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 503,
            description = "The service is unavailable; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn get_team(
    State(state): State<ApiState>,
    ActiveUser(principal): ActiveUser,
    ApiPath(id): ApiPath<TeamId>,
) -> Result<Json<TeamDetail>, ApiError> {
    let detail = state.parts().teams.get(&principal, id).await?;
    Ok(Json(team_detail(&detail)))
}

/// Renames a team. Owners only.
#[utoipa::path(
    patch,
    path = "/teams/{id}",
    tag = "teams",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = TeamId, Path, description = "The id of the team.")),
    request_body = RenameTeamRequest,
    responses(
        (status = 200, description = "The team with its new name.", body = Team),
        (
            status = 400,
            description = "The body is not JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 401,
            description = "The credential is missing or not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 403,
            description = "The account is pending or disabled, the credential is a gateway token, or the caller is a member but not an owner of the team (`forbidden`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, or there is no such team.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 413,
            description = "The body is too large.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 415,
            description = "The body is not declared as JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The name is not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 429,
            description = "Too many requests; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 503,
            description = "The service is unavailable; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn rename_team(
    State(state): State<ApiState>,
    ActiveUser(principal): ActiveUser,
    ApiPath(id): ApiPath<TeamId>,
    ApiJson(request): ApiJson<RenameTeamRequest>,
) -> Result<Json<Team>, ApiError> {
    let row = state
        .parts()
        .teams
        .rename(&principal, id, &request.name)
        .await?;
    Ok(Json(team(&row)))
}

/// Deletes a team with everything it owns, after the caller typed its name. Owners only.
#[utoipa::path(
    delete,
    path = "/teams/{id}",
    tag = "teams",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = TeamId, Path, description = "The id of the team.")),
    request_body = DeleteTeamRequest,
    responses(
        (status = 204, description = "The team is deleted."),
        (
            status = 400,
            description = "The body is not JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 401,
            description = "The credential is missing or not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 403,
            description = "The account is pending or disabled, the credential is a gateway token, or the caller is a member but not an owner of the team (`forbidden`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, or there is no such team.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 413,
            description = "The body is too large.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 415,
            description = "The body is not declared as JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The confirmation is not the name of the team.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 429,
            description = "Too many requests; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 503,
            description = "The service is unavailable; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn delete_team(
    State(state): State<ApiState>,
    ActiveUser(principal): ActiveUser,
    ApiPath(id): ApiPath<TeamId>,
    ApiJson(request): ApiJson<DeleteTeamRequest>,
) -> Result<StatusCode, ApiError> {
    state
        .parts()
        .teams
        .delete(&principal, id, &request.confirm_name)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The open invites of a team, the newest first, without their codes. Owners only.
#[utoipa::path(
    get,
    path = "/teams/{id}/invites",
    tag = "teams",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = TeamId, Path, description = "The id of the team.")),
    responses(
        (status = 200, description = "The open invites.", body = Vec<Invite>),
        (
            status = 400,
            description = "A path value is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 401,
            description = "The credential is missing or not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 403,
            description = "The account is pending or disabled, the credential is a gateway token, or the caller is a member but not an owner of the team (`forbidden`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, or there is no such team.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 429,
            description = "Too many requests; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 503,
            description = "The service is unavailable; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn list_invites(
    State(state): State<ApiState>,
    ActiveUser(principal): ActiveUser,
    ApiPath(id): ApiPath<TeamId>,
) -> Result<Json<Vec<Invite>>, ApiError> {
    let rows = state.parts().teams.list_invites(&principal, id).await?;
    Ok(Json(rows.iter().map(invite).collect()))
}

/// Makes an invite into a team. Its code is in this answer only. Owners only.
#[utoipa::path(
    post,
    path = "/teams/{id}/invites",
    tag = "teams",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = TeamId, Path, description = "The id of the team.")),
    request_body = CreateInviteRequest,
    responses(
        (status = 201, description = "The invite and its code, which is shown once.", body = CreatedInvite),
        (
            status = 400,
            description = "The body is not JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 401,
            description = "The credential is missing or not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 403,
            description = "The account is pending or disabled, the credential is a gateway token, or the caller is a member but not an owner of the team (`forbidden`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, or there is no such team.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 413,
            description = "The body is too large.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 415,
            description = "The body is not declared as JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The email is not an address.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 429,
            description = "Too many requests; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 503,
            description = "The service is unavailable; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn create_invite(
    State(state): State<ApiState>,
    ActiveUser(principal): ActiveUser,
    ApiPath(id): ApiPath<TeamId>,
    ApiJson(request): ApiJson<CreateInviteRequest>,
) -> Result<(StatusCode, Json<CreatedInvite>), ApiError> {
    let created = state
        .parts()
        .teams
        .create_invite(&principal, id, request.email.as_deref())
        .await?;
    let body = CreatedInvite {
        invite: invite(&created.invite),
        code: Secret::new(created.code.expose_secret().to_owned()),
    };
    Ok((StatusCode::CREATED, Json(body)))
}

/// Revokes an open invite of a team. Owners only.
#[utoipa::path(
    delete,
    path = "/teams/{id}/invites/{invite_id}",
    tag = "teams",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = TeamId, Path, description = "The id of the team."), ("invite_id" = TeamInviteId, Path, description = "The id of the invite.")),
    responses(
        (status = 204, description = "The invite is revoked."),
        (
            status = 400,
            description = "A path value is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 401,
            description = "The credential is missing or not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 403,
            description = "The account is pending or disabled, the credential is a gateway token, or the caller is a member but not an owner of the team (`forbidden`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, or the team has no such open invite.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 429,
            description = "Too many requests; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 503,
            description = "The service is unavailable; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn revoke_invite(
    State(state): State<ApiState>,
    ActiveUser(principal): ActiveUser,
    ApiPath((id, invite_id)): ApiPath<(TeamId, TeamInviteId)>,
) -> Result<StatusCode, ApiError> {
    state
        .parts()
        .teams
        .revoke_invite(&principal, id, invite_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Gives a member of a team another role. Owners only.
#[utoipa::path(
    patch,
    path = "/teams/{id}/members/{user_id}",
    tag = "teams",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = TeamId, Path, description = "The id of the team."), ("user_id" = UserId, Path, description = "The id of the user.")),
    request_body = SetMemberRoleRequest,
    responses(
        (status = 204, description = "The member has the role."),
        (
            status = 400,
            description = "The body is not JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 401,
            description = "The credential is missing or not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 403,
            description = "The account is pending or disabled, the credential is a gateway token, or the caller is a member but not an owner of the team (`forbidden`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, or the user is not a member.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 409,
            description = "The only owner would become a member (`last_team_owner`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 413,
            description = "The body is too large.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 415,
            description = "The body is not declared as JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The role is not known, or a user who awaits approval would become an owner.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 429,
            description = "Too many requests; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 503,
            description = "The service is unavailable; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn set_member_role(
    State(state): State<ApiState>,
    ActiveUser(principal): ActiveUser,
    ApiPath((id, user_id)): ApiPath<(TeamId, UserId)>,
    ApiJson(request): ApiJson<SetMemberRoleRequest>,
) -> Result<StatusCode, ApiError> {
    let role = known(request.role)?;
    state
        .parts()
        .teams
        .set_member_role(&principal, id, user_id, role)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Removes a member from a team: a member may remove themselves (leave), an owner may remove anyone.
#[utoipa::path(
    delete,
    path = "/teams/{id}/members/{user_id}",
    tag = "teams",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = TeamId, Path, description = "The id of the team."), ("user_id" = UserId, Path, description = "The id of the user.")),
    responses(
        (status = 204, description = "The member is removed."),
        (
            status = 400,
            description = "A path value is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 401,
            description = "The credential is missing or not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 403,
            description = "The account is pending or disabled, the credential is a gateway token, or the caller is not an owner and removes someone else (`forbidden`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, or the user is not a member.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 409,
            description = "The only owner would leave or be removed (`last_team_owner`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 429,
            description = "Too many requests; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 503,
            description = "The service is unavailable; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn remove_member(
    State(state): State<ApiState>,
    ActiveUser(principal): ActiveUser,
    ApiPath((id, user_id)): ApiPath<(TeamId, UserId)>,
) -> Result<StatusCode, ApiError> {
    state
        .parts()
        .teams
        .remove_member(&principal, id, user_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
