//! `/api/v1/tokens`: the gateway tokens of the signed-in user.

use axon_core::GatewayTokenId;
use axon_core::wire::{CreateTokenRequest, CreatedToken, Problem, Secret, Token};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use secrecy::ExposeSecret as _;

use crate::auth::ActiveUser;
use crate::convert::token;
use crate::error::ApiError;
use crate::input::{ApiJson, ApiPath};
use crate::state::ApiState;

/// The tokens of the user that are not revoked, the newest first, without their secrets.
#[utoipa::path(
    get,
    path = "/tokens",
    tag = "tokens",
    security(("oidc" = []), ("bearer" = [])),
    responses(
        (status = 200, description = "The live tokens.", body = Vec<Token>),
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
pub(crate) async fn list_tokens(
    State(state): State<ApiState>,
    ActiveUser(principal): ActiveUser,
) -> Result<Json<Vec<Token>>, ApiError> {
    let rows = state.parts().tokens.list(&principal).await?;
    Ok(Json(rows.iter().map(token).collect()))
}

/// Makes a gateway token. Its secret is in this answer only.
#[utoipa::path(
    post,
    path = "/tokens",
    tag = "tokens",
    security(("oidc" = []), ("bearer" = [])),
    request_body = CreateTokenRequest,
    responses(
        (status = 201, description = "The token and its secret, which is shown once.", body = CreatedToken),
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
            status = 409,
            description = "The user holds the most live tokens allowed (`token_limit_reached`).",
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
            description = "The name is not valid, or the expiry is not in the future.",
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
pub(crate) async fn create_token(
    State(state): State<ApiState>,
    ActiveUser(principal): ActiveUser,
    ApiJson(request): ApiJson<CreateTokenRequest>,
) -> Result<(StatusCode, Json<CreatedToken>), ApiError> {
    let created = state
        .parts()
        .tokens
        .create(&principal, &request.name, request.expires_at)
        .await?;
    let body = CreatedToken {
        token: token(&created.row),
        secret: Secret::new(created.token.expose_secret().to_owned()),
    };
    Ok((StatusCode::CREATED, Json(body)))
}

/// Revokes a token of the user: it stops working at once.
#[utoipa::path(
    delete,
    path = "/tokens/{id}",
    tag = "tokens",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = GatewayTokenId, Path, description = "The id of the token.")),
    responses(
        (status = 204, description = "The token is revoked."),
        (
            status = 400,
            description = "The id is not an id.",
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
            description = "The user has no such token, or it is revoked already.",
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
pub(crate) async fn revoke_token(
    State(state): State<ApiState>,
    ActiveUser(principal): ActiveUser,
    ApiPath(id): ApiPath<GatewayTokenId>,
) -> Result<StatusCode, ApiError> {
    state.parts().tokens.revoke(&principal, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
