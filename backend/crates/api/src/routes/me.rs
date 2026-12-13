//! `GET /api/v1/me`: the signed-in user with their teams.

use axon_config::AuthMode;
use axon_core::wire::{Me, Problem};
use axum::Json;
use axum::extract::State;

use crate::auth::Auth;
use crate::convert::{membership, user, without_root_slash};
use crate::error::ApiError;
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
