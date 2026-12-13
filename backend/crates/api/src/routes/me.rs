//! `GET` and `DELETE /api/v1/me`: the signed-in user with their teams, and the deletion of the account.

use axon_config::AuthMode;
use axon_core::wire::{DeleteMeRequest, Me, Problem};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;

use crate::auth::{ActiveUser, Auth};
use crate::convert::{membership, user, without_root_slash};
use crate::error::ApiError;
use crate::input::ApiJson;
use crate::state::ApiState;

/// The signed-in user, whatever their status (a pending user may read this and use an invite),
/// their teams, and, in `oidc` mode, where they manage their account at the identity provider.
#[utoipa::path(
    get,
    path = "/me",
    tag = "me",
    security(("oidc" = []), ("bearer" = [])),
    responses(
        (status = 200, description = "The signed-in user.", body = Me),
        (
            status = 401,
            description = "The credential is missing or not valid.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 403,
            description = "The account is disabled, or the credential is a gateway token.",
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
pub(crate) async fn me(
    State(state): State<ApiState>,
    Auth(principal): Auth,
) -> Result<Json<Me>, ApiError> {
    let parts = state.parts();
    let found = parts.users.me(&principal).await?;
    let account_url = match parts.settings.auth.mode {
        AuthMode::Oidc => parts
            .settings
            .auth
            .oidc
            .account_url
            .as_ref()
            .map(without_root_slash),
        AuthMode::ApiKey => None,
    };
    Ok(Json(Me {
        user: user(&found.user),
        teams: found.teams.iter().map(membership).collect(),
        account_url,
    }))
}

/// Deletes the account of the signed-in user, after they typed their display name. Not available
/// in `api_key` mode, whose one user is the local admin.
#[utoipa::path(
    delete,
    path = "/me",
    tag = "me",
    security(("oidc" = []), ("bearer" = [])),
    request_body = DeleteMeRequest,
    responses(
        (status = 204, description = "The account is deleted."),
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
            description = "The account is pending or disabled, the credential is a gateway token, or the server runs in `api_key` mode.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The account is gone already.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 409,
            description = "The user is the last admin (`last_admin`) or the only owner of a team (`sole_team_owner`, with the `teams`).",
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
            description = "The display name does not match the stored one.",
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
            description = "The service is unavailable or busy; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn delete_me(
    State(state): State<ApiState>,
    ActiveUser(principal): ActiveUser,
    ApiJson(request): ApiJson<DeleteMeRequest>,
) -> Result<StatusCode, ApiError> {
    state
        .parts()
        .users
        .delete_me(&principal, &request.confirm_display_name)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
