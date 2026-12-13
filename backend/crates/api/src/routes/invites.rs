//! `/api/v1/invites`: what an invite code leads into, and joining the team with it.
//!
//! Both routes sit inside the provisioning rate limit and outside authentication (the layer comes
//! first, so a request it admits carries `ProvisioningAdmitted` and a sign-in is not charged
//! twice), and both take `Auth`: a pending user may use an invite. A code is read into a
//! `SecretString` and dropped with the request; nothing that carries it is logged or echoed.

use axon_core::wire::{InviteCodeRequest, InvitePreview, Problem, TeamMembership};
use axum::Json;
use axum::extract::State;
use secrecy::SecretString;

use crate::auth::Auth;
use crate::convert::{invite_preview, membership};
use crate::error::ApiError;
use crate::input::ApiJson;
use crate::state::ApiState;

/// The code of a request, as a secret that is dropped with it.
fn code_of(request: &InviteCodeRequest) -> SecretString {
    SecretString::from(request.code.expose().to_owned())
}

/// What the invite code leads into, for someone who has not joined yet. A pending user may ask.
#[utoipa::path(
    post,
    path = "/invites/inspect",
    tag = "invites",
    security(("oidc" = []), ("bearer" = [])),
    request_body = InviteCodeRequest,
    responses(
        (status = 200, description = "The team the code opens.", body = InvitePreview),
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
            description = "The account is disabled, or the credential is a gateway token.",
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
            description = "The body is of the wrong shape, or the code is not valid (`invite_invalid`): malformed, unknown, expired, used, revoked, or limited to another email.",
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
pub(crate) async fn inspect_invite(
    State(state): State<ApiState>,
    Auth(principal): Auth,
    ApiJson(request): ApiJson<InviteCodeRequest>,
) -> Result<Json<InvitePreview>, ApiError> {
    let code = code_of(&request);
    drop(request);
    let preview = state
        .parts()
        .teams
        .inspect_invite(&principal, &code)
        .await?;
    Ok(Json(invite_preview(&preview)))
}

/// Joins the team the invite code leads into, as a member. A pending user joins and stays pending.
#[utoipa::path(
    post,
    path = "/invites/redeem",
    tag = "invites",
    security(("oidc" = []), ("bearer" = [])),
    request_body = InviteCodeRequest,
    responses(
        (status = 200, description = "The team the caller joined, with their role in it.", body = TeamMembership),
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
            description = "The account is disabled, or the credential is a gateway token.",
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
            description = "The caller is a member of the team already; the code stays unused (`conflict`).",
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
            description = "The body is of the wrong shape, or the code is not valid (`invite_invalid`): malformed, unknown, expired, used, revoked, or limited to another email.",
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
pub(crate) async fn redeem_invite(
    State(state): State<ApiState>,
    Auth(principal): Auth,
    ApiJson(request): ApiJson<InviteCodeRequest>,
) -> Result<Json<TeamMembership>, ApiError> {
    let code = code_of(&request);
    drop(request);
    let joined = state.parts().teams.redeem_invite(&principal, &code).await?;
    Ok(Json(membership(&joined)))
}
