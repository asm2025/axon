//! `/api/v1/admin/providers`: the registered providers and the admin enable toggle.

use axon_core::wire::{AdminProvider, Problem, UpdateAdminProviderRequest};
use axum::Json;
use axum::extract::State;

use crate::auth::RequireAdmin;
use crate::convert::admin_provider;
use crate::error::ApiError;
use crate::input::{ApiJson, ApiPath};
use crate::routes::problems;
use crate::state::ApiState;

/// Every provider this build registers, in id order. A `providers` row this build does not
/// register is left out.
#[utoipa::path(
    get,
    path = "/admin/providers",
    tag = "admin",
    security(("oidc" = []), ("bearer" = [])),
    responses(
        (status = 200, description = "The registered providers.", body = Vec<AdminProvider>),
        problems::Unauthenticated,
        (
            status = 403,
            description = "The caller is not an active admin, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn list_admin_providers(
    State(state): State<ApiState>,
    RequireAdmin(principal): RequireAdmin,
) -> Result<Json<Vec<AdminProvider>>, ApiError> {
    let views = state
        .parts()
        .admin_providers
        .list(principal.actor())
        .await?;
    Ok(Json(views.iter().map(admin_provider).collect()))
}

/// Turns a registered provider on or off for the deployment.
#[utoipa::path(
    patch,
    path = "/admin/providers/{provider_id}",
    tag = "admin",
    security(("oidc" = []), ("bearer" = [])),
    params(("provider_id" = String, Path, description = "The id of the provider.")),
    request_body = UpdateAdminProviderRequest,
    responses(
        (status = 200, description = "The provider after the change.", body = AdminProvider),
        problems::NotJson,
        (
            status = 400,
            description = "The body is not JSON.",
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
            description = "This build does not register that provider.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::TooLarge,
        problems::NotDeclaredJson,
        (
            status = 422,
            description = "The body does not name `enabled` as a boolean.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        problems::RateLimited,
        problems::Unavailable
    )
)]
pub(crate) async fn update_admin_provider(
    State(state): State<ApiState>,
    RequireAdmin(principal): RequireAdmin,
    ApiPath(provider_id): ApiPath<String>,
    ApiJson(request): ApiJson<UpdateAdminProviderRequest>,
) -> Result<Json<AdminProvider>, ApiError> {
    let view = state
        .parts()
        .admin_providers
        .set_enabled(principal.actor(), &provider_id, request.enabled)
        .await?;
    Ok(Json(admin_provider(&view)))
}
