//! `/api/v1/models` and the per-key model routes: the catalog, Ollama, and a key's models.

use axon_core::wire::{Model, Problem};
use axon_core::{OwnerScope, ProviderCredentialId, TeamId};
use axum::Json;
use axum::extract::State;

use crate::auth::{Scope, TeamMemberRole, TeamScope};
use crate::convert;
use crate::error::ApiError;
use crate::input::ApiPath;
use crate::routes::problems;
use crate::state::ApiState;

/// The models of the catalog and of Ollama, when it is registered and enabled.
#[utoipa::path(
    get,
    path = "/models",
    tag = "models",
    security(("oidc" = []), ("bearer" = [])),
    responses(
        (status = 200, description = "The catalog models.", body = Vec<Model>),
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
pub(crate) async fn list_models(
    State(state): State<ApiState>,
    Scope(_scope): Scope,
) -> Result<Json<Vec<Model>>, ApiError> {
    let models = state.parts().models.list_catalog().await?;
    Ok(Json(models.iter().map(convert::model).collect()))
}

async fn list_key_models(
    state: &ApiState,
    scope: OwnerScope,
    key_id: ProviderCredentialId,
) -> Result<Json<Vec<Model>>, ApiError> {
    let models = state.parts().models.list_for_key(scope, key_id).await?;
    Ok(Json(models.iter().map(convert::model).collect()))
}

/// The models a personal provider key can reach.
#[utoipa::path(
    get,
    path = "/keys/{key_id}/models",
    tag = "models",
    security(("oidc" = []), ("bearer" = [])),
    params(("key_id" = ProviderCredentialId, Path, description = "The id of the key.")),
    responses(
        (status = 200, description = "The models the key can reach.", body = Vec<Model>),
        (
            status = 400,
            description = "The id is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The account is pending or disabled, the credential is a gateway token, or the provider is personal-only on a team.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller has no such key.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The provider is not available.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        (
            status = 502,
            description = "The provider refused the key or the request failed.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unavailable,
        (
            status = 504,
            description = "The provider did not answer in time.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn list_personal_key_models(
    State(state): State<ApiState>,
    Scope(scope): Scope,
    ApiPath(key_id): ApiPath<ProviderCredentialId>,
) -> Result<Json<Vec<Model>>, ApiError> {
    list_key_models(&state, scope, key_id).await
}

/// The models a team's provider key can reach. Any member may read them.
#[utoipa::path(
    get,
    path = "/teams/{id}/keys/{key_id}/models",
    tag = "models",
    security(("oidc" = []), ("bearer" = [])),
    params(
        ("id" = TeamId, Path, description = "The id of the team."),
        ("key_id" = ProviderCredentialId, Path, description = "The id of the key.")
    ),
    responses(
        (status = 200, description = "The models the key can reach.", body = Vec<Model>),
        (
            status = 400,
            description = "An id is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The account is pending or disabled, or the provider is personal-only on a team.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, or there is no such key.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The provider is not available.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        (
            status = 502,
            description = "The provider refused the key or the request failed.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unavailable,
        (
            status = 504,
            description = "The provider did not answer in time.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn list_team_key_models(
    State(state): State<ApiState>,
    team: TeamScope<TeamMemberRole>,
    ApiPath((_team, key_id)): ApiPath<(TeamId, ProviderCredentialId)>,
) -> Result<Json<Vec<Model>>, ApiError> {
    list_key_models(&state, team.0, key_id).await
}
