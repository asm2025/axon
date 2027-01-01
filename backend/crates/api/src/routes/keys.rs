//! `/api/v1/keys` and `/api/v1/teams/{id}/keys`: the personal and team provider keys.
//!
//! The personal routes work on the caller's own keys ([`Scope`]); the team routes work on a team's
//! keys after the caller's membership and role were checked ([`TeamScope`]). Any member reads a
//! team's keys, without their non-secret fields; only an owner sees those and writes the keys.

use axon_core::wire::{
    CreateKeyRequest, Problem, ProviderKey, RotateKeyRequest, Secret, UpdateKeyRequest,
};
use axon_core::{OwnerScope, ProviderCredentialId, TeamId, TeamRole};
use axon_data::credentials::CredentialRow;
use axon_router::{CreateKeyInput, UpdateKeyInput};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;

use crate::auth::{Scope, TeamMemberRole, TeamOwner, TeamScope};
use crate::convert::{provider_key, provider_key_for_member};
use crate::error::ApiError;
use crate::input::{ApiJson, ApiPath};
use crate::routes::problems;
use crate::state::ApiState;

async fn create_key(
    state: &ApiState,
    scope: OwnerScope,
    request: CreateKeyRequest,
) -> Result<(StatusCode, Json<ProviderKey>), ApiError> {
    let secret = request.secret.map(Secret::into_inner);
    let settings = request.settings.map(Into::into);
    let row = state
        .parts()
        .provider_keys
        .create(
            scope,
            &CreateKeyInput {
                provider_id: &request.provider_id,
                label: &request.label,
                secret: secret.as_ref(),
                config: &request.config,
                settings: settings.as_ref(),
                accept_notice: request.accept_notice,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(provider_key(&row))))
}

/// How a reader sees a stored key.
type View = fn(&CredentialRow) -> ProviderKey;

/// What a team member with `role` sees of the team's keys.
fn team_view(role: TeamRole) -> View {
    match role {
        TeamRole::Owner => provider_key,
        TeamRole::Member => provider_key_for_member,
    }
}

async fn list_keys(
    state: &ApiState,
    scope: OwnerScope,
    view: View,
) -> Result<Json<Vec<ProviderKey>>, ApiError> {
    let rows = state.parts().provider_keys.list(scope).await?;
    Ok(Json(rows.iter().map(view).collect()))
}

async fn get_key(
    state: &ApiState,
    scope: OwnerScope,
    id: ProviderCredentialId,
    view: View,
) -> Result<Json<ProviderKey>, ApiError> {
    let row = state.parts().provider_keys.get(scope, id).await?;
    Ok(Json(view(&row)))
}

async fn update_key(
    state: &ApiState,
    scope: OwnerScope,
    id: ProviderCredentialId,
    request: UpdateKeyRequest,
) -> Result<Json<ProviderKey>, ApiError> {
    let secret = request.secret.map(Secret::into_inner);
    let settings = request.settings.map(Into::into);
    let row = state
        .parts()
        .provider_keys
        .update(
            scope,
            id,
            &UpdateKeyInput {
                label: request.label.as_deref(),
                is_default: request.is_default,
                config: request.config.as_ref(),
                settings: settings.as_ref(),
                secret: secret.as_ref(),
            },
        )
        .await?;
    Ok(Json(provider_key(&row)))
}

async fn delete_key(
    state: &ApiState,
    scope: OwnerScope,
    id: ProviderCredentialId,
) -> Result<StatusCode, ApiError> {
    state.parts().provider_keys.delete(scope, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn rotate_key(
    state: &ApiState,
    scope: OwnerScope,
    id: ProviderCredentialId,
    request: RotateKeyRequest,
) -> Result<Json<ProviderKey>, ApiError> {
    let secret = request.secret.into_inner();
    let row = state
        .parts()
        .provider_keys
        .rotate(scope, id, &secret)
        .await?;
    Ok(Json(provider_key(&row)))
}

async fn check_key(
    state: &ApiState,
    scope: OwnerScope,
    id: ProviderCredentialId,
) -> Result<Json<ProviderKey>, ApiError> {
    let row = state.parts().provider_keys.check(scope, id).await?;
    Ok(Json(provider_key(&row)))
}

/// The caller's provider keys, by provider, the default first within a provider.
#[utoipa::path(
    get,
    path = "/keys",
    tag = "keys",
    security(("oidc" = []), ("bearer" = [])),
    responses(
        (status = 200, description = "The personal keys of the caller.", body = Vec<ProviderKey>),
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
pub(crate) async fn list_personal_keys(
    State(state): State<ApiState>,
    Scope(scope): Scope,
) -> Result<Json<Vec<ProviderKey>>, ApiError> {
    list_keys(&state, scope, provider_key).await
}

/// Creates a personal provider key, after checking it against its provider.
#[utoipa::path(
    post,
    path = "/keys",
    tag = "keys",
    security(("oidc" = []), ("bearer" = [])),
    request_body = CreateKeyRequest,
    responses(
        (status = 201, description = "The new key.", body = ProviderKey),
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
            status = 422,
            description = "The key is not valid, the provider refused it, the provider is not available, or its notice was not accepted.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn create_personal_key(
    State(state): State<ApiState>,
    Scope(scope): Scope,
    ApiJson(request): ApiJson<CreateKeyRequest>,
) -> Result<(StatusCode, Json<ProviderKey>), ApiError> {
    create_key(&state, scope, request).await
}

/// A personal provider key of the caller.
#[utoipa::path(
    get,
    path = "/keys/{key_id}",
    tag = "keys",
    security(("oidc" = []), ("bearer" = [])),
    params(("key_id" = ProviderCredentialId, Path, description = "The id of the key.")),
    responses(
        (status = 200, description = "The key.", body = ProviderKey),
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
            description = "The caller has no such key.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn get_personal_key(
    State(state): State<ApiState>,
    Scope(scope): Scope,
    ApiPath(key_id): ApiPath<ProviderCredentialId>,
) -> Result<Json<ProviderKey>, ApiError> {
    get_key(&state, scope, key_id, provider_key).await
}

/// Changes a personal provider key; a field left out stays as it is.
#[utoipa::path(
    patch,
    path = "/keys/{key_id}",
    tag = "keys",
    security(("oidc" = []), ("bearer" = [])),
    params(("key_id" = ProviderCredentialId, Path, description = "The id of the key.")),
    request_body = UpdateKeyRequest,
    responses(
        (status = 200, description = "The key after the change.", body = ProviderKey),
        (
            status = 400,
            description = "The id is not an id, or the body is not JSON.",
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
            description = "The caller has no such key.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 409,
            description = "The key changed since it was read (`conflict`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::TooLarge,
        problems::NotDeclaredJson,
        (
            status = 422,
            description = "The patch changes nothing, holds a value the provider does not accept, or another field needs the new secret (or forbids it).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn update_personal_key(
    State(state): State<ApiState>,
    Scope(scope): Scope,
    ApiPath(key_id): ApiPath<ProviderCredentialId>,
    ApiJson(request): ApiJson<UpdateKeyRequest>,
) -> Result<Json<ProviderKey>, ApiError> {
    update_key(&state, scope, key_id, request).await
}

/// Deletes a personal provider key. It succeeds whatever the provider's state is.
#[utoipa::path(
    delete,
    path = "/keys/{key_id}",
    tag = "keys",
    security(("oidc" = []), ("bearer" = [])),
    params(("key_id" = ProviderCredentialId, Path, description = "The id of the key.")),
    responses(
        (status = 204, description = "The key is deleted."),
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
            description = "The caller has no such key.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn delete_personal_key(
    State(state): State<ApiState>,
    Scope(scope): Scope,
    ApiPath(key_id): ApiPath<ProviderCredentialId>,
) -> Result<StatusCode, ApiError> {
    delete_key(&state, scope, key_id).await
}

/// Replaces the secret of a personal provider key after checking it.
#[utoipa::path(
    post,
    path = "/keys/{key_id}/rotate",
    tag = "keys",
    security(("oidc" = []), ("bearer" = [])),
    params(("key_id" = ProviderCredentialId, Path, description = "The id of the key.")),
    request_body = RotateKeyRequest,
    responses(
        (status = 200, description = "The key with its new secret.", body = ProviderKey),
        (
            status = 400,
            description = "The id is not an id, or the body is not JSON.",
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
            description = "The caller has no such key.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 409,
            description = "The key changed since it was read (`conflict`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::TooLarge,
        problems::NotDeclaredJson,
        (
            status = 422,
            description = "The provider refused the secret, the provider does not take one, or the provider is not available.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn rotate_personal_key(
    State(state): State<ApiState>,
    Scope(scope): Scope,
    ApiPath(key_id): ApiPath<ProviderCredentialId>,
    ApiJson(request): ApiJson<RotateKeyRequest>,
) -> Result<Json<ProviderKey>, ApiError> {
    rotate_key(&state, scope, key_id, request).await
}

/// Checks a personal provider key and saves the result.
#[utoipa::path(
    post,
    path = "/keys/{key_id}/check",
    tag = "keys",
    security(("oidc" = []), ("bearer" = [])),
    params(("key_id" = ProviderCredentialId, Path, description = "The id of the key.")),
    responses(
        (status = 200, description = "The key with its new status and check time.", body = ProviderKey),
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
            description = "The caller has no such key.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 409,
            description = "The key changed since it was read, or a check that started later was saved (`conflict`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The provider is not registered or is turned off.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn check_personal_key(
    State(state): State<ApiState>,
    Scope(scope): Scope,
    ApiPath(key_id): ApiPath<ProviderCredentialId>,
) -> Result<Json<ProviderKey>, ApiError> {
    check_key(&state, scope, key_id).await
}

/// The provider keys of a team, by provider, the default first within a provider.
#[utoipa::path(
    get,
    path = "/teams/{id}/keys",
    tag = "keys",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = TeamId, Path, description = "The id of the team.")),
    responses(
        (status = 200, description = "The team's keys.", body = Vec<ProviderKey>),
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
            description = "The caller is not a member of the team, or there is no such team.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn list_team_keys(
    State(state): State<ApiState>,
    team: TeamScope<TeamMemberRole>,
) -> Result<Json<Vec<ProviderKey>>, ApiError> {
    list_keys(&state, team.0, team_view(team.1)).await
}

/// Creates a key of a team, after checking it against its provider. Owners only.
#[utoipa::path(
    post,
    path = "/teams/{id}/keys",
    tag = "keys",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = TeamId, Path, description = "The id of the team.")),
    request_body = CreateKeyRequest,
    responses(
        (status = 201, description = "The new key.", body = ProviderKey),
        (
            status = 400,
            description = "The id is not an id, or the body is not JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The account is pending or disabled, the credential is a gateway token, the caller is not an owner of the team (`forbidden`), or the provider is personal only (`forbidden`).",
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
            status = 422,
            description = "The key is not valid, the provider refused it, the provider is not available, or its notice was not accepted.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn create_team_key(
    State(state): State<ApiState>,
    team: TeamScope<TeamOwner>,
    ApiJson(request): ApiJson<CreateKeyRequest>,
) -> Result<(StatusCode, Json<ProviderKey>), ApiError> {
    create_key(&state, team.0, request).await
}

/// A provider key of a team. Any member reads it; only an owner sees its non-secret fields.
#[utoipa::path(
    get,
    path = "/teams/{id}/keys/{key_id}",
    tag = "keys",
    security(("oidc" = []), ("bearer" = [])),
    params(
        ("id" = TeamId, Path, description = "The id of the team."),
        ("key_id" = ProviderCredentialId, Path, description = "The id of the key.")
    ),
    responses(
        (status = 200, description = "The key.", body = ProviderKey),
        (
            status = 400,
            description = "A path value is not an id.",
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
            description = "The caller is not a member of the team, there is no such team, or the team has no such key.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn get_team_key(
    State(state): State<ApiState>,
    team: TeamScope<TeamMemberRole>,
    ApiPath((_team, key_id)): ApiPath<(TeamId, ProviderCredentialId)>,
) -> Result<Json<ProviderKey>, ApiError> {
    get_key(&state, team.0, key_id, team_view(team.1)).await
}

/// Changes a provider key of a team; a field left out stays as it is. Owners only.
#[utoipa::path(
    patch,
    path = "/teams/{id}/keys/{key_id}",
    tag = "keys",
    security(("oidc" = []), ("bearer" = [])),
    params(
        ("id" = TeamId, Path, description = "The id of the team."),
        ("key_id" = ProviderCredentialId, Path, description = "The id of the key.")
    ),
    request_body = UpdateKeyRequest,
    responses(
        (status = 200, description = "The key after the change.", body = ProviderKey),
        (
            status = 400,
            description = "A path value is not an id, or the body is not JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The account is pending or disabled, the credential is a gateway token, the caller is not an owner of the team (`forbidden`), or the provider is personal only (`forbidden`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, there is no such team, or the team has no such key.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 409,
            description = "The key changed since it was read (`conflict`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::TooLarge,
        problems::NotDeclaredJson,
        (
            status = 422,
            description = "The patch changes nothing, holds a value the provider does not accept, or another field needs the new secret (or forbids it).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn update_team_key(
    State(state): State<ApiState>,
    team: TeamScope<TeamOwner>,
    ApiPath((_team, key_id)): ApiPath<(TeamId, ProviderCredentialId)>,
    ApiJson(request): ApiJson<UpdateKeyRequest>,
) -> Result<Json<ProviderKey>, ApiError> {
    update_key(&state, team.0, key_id, request).await
}

/// Deletes a provider key of a team. Owners only; it succeeds whatever the provider's state is.
#[utoipa::path(
    delete,
    path = "/teams/{id}/keys/{key_id}",
    tag = "keys",
    security(("oidc" = []), ("bearer" = [])),
    params(
        ("id" = TeamId, Path, description = "The id of the team."),
        ("key_id" = ProviderCredentialId, Path, description = "The id of the key.")
    ),
    responses(
        (status = 204, description = "The key is deleted."),
        (
            status = 400,
            description = "A path value is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The account is pending or disabled, the credential is a gateway token, or the caller is not an owner of the team (`forbidden`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, there is no such team, or the team has no such key.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn delete_team_key(
    State(state): State<ApiState>,
    team: TeamScope<TeamOwner>,
    ApiPath((_team, key_id)): ApiPath<(TeamId, ProviderCredentialId)>,
) -> Result<StatusCode, ApiError> {
    delete_key(&state, team.0, key_id).await
}

/// Replaces the secret of a provider key of a team after checking it. Owners only.
#[utoipa::path(
    post,
    path = "/teams/{id}/keys/{key_id}/rotate",
    tag = "keys",
    security(("oidc" = []), ("bearer" = [])),
    params(
        ("id" = TeamId, Path, description = "The id of the team."),
        ("key_id" = ProviderCredentialId, Path, description = "The id of the key.")
    ),
    request_body = RotateKeyRequest,
    responses(
        (status = 200, description = "The key with its new secret.", body = ProviderKey),
        (
            status = 400,
            description = "A path value is not an id, or the body is not JSON.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The account is pending or disabled, the credential is a gateway token, the caller is not an owner of the team (`forbidden`), or the provider is personal only (`forbidden`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, there is no such team, or the team has no such key.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 409,
            description = "The key changed since it was read (`conflict`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::TooLarge,
        problems::NotDeclaredJson,
        (
            status = 422,
            description = "The provider refused the secret, the provider does not take one, or the provider is not available.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn rotate_team_key(
    State(state): State<ApiState>,
    team: TeamScope<TeamOwner>,
    ApiPath((_team, key_id)): ApiPath<(TeamId, ProviderCredentialId)>,
    ApiJson(request): ApiJson<RotateKeyRequest>,
) -> Result<Json<ProviderKey>, ApiError> {
    rotate_key(&state, team.0, key_id, request).await
}

/// Checks a provider key of a team and saves the result. Owners only.
#[utoipa::path(
    post,
    path = "/teams/{id}/keys/{key_id}/check",
    tag = "keys",
    security(("oidc" = []), ("bearer" = [])),
    params(
        ("id" = TeamId, Path, description = "The id of the team."),
        ("key_id" = ProviderCredentialId, Path, description = "The id of the key.")
    ),
    responses(
        (status = 200, description = "The key with its new status and check time.", body = ProviderKey),
        (
            status = 400,
            description = "A path value is not an id.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The account is pending or disabled, the credential is a gateway token, the caller is not an owner of the team (`forbidden`), or the provider is personal only (`forbidden`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The caller is not a member of the team, there is no such team, or the team has no such key.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 409,
            description = "The key changed since it was read, or a check that started later was saved (`conflict`).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The provider is not registered or is turned off.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn check_team_key(
    State(state): State<ApiState>,
    team: TeamScope<TeamOwner>,
    ApiPath((_team, key_id)): ApiPath<(TeamId, ProviderCredentialId)>,
) -> Result<Json<ProviderKey>, ApiError> {
    check_key(&state, team.0, key_id).await
}
