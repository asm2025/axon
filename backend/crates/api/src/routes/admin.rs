//! `/api/v1/admin`: what an admin does to users, and the audit log.

use axon_auth::UserPatch as ServicePatch;
use axon_core::UserId;
use axon_core::wire::{
    AuditPage, AuditQuery, Problem, User, UserDetail, UserListQuery, UserPage, UserPatch,
};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;

use crate::auth::RequireAdmin;
use crate::convert::{audit_event, audit_filter, known, membership, user, user_filter};
use crate::error::ApiError;
use crate::input::{ApiJson, ApiPath, ApiQuery, PageParams};
use crate::state::ApiState;

/// One page of the users, filtered by status and by text in the name or the email.
#[utoipa::path(
    get,
    path = "/admin/users",
    tag = "admin",
    security(("oidc" = []), ("bearer" = [])),
    params(UserListQuery),
    responses(
        (status = 200, description = "The page of users.", body = UserPage),
        (
            status = 400,
            description = "The query string is not valid.",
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
            description = "The caller is not an active admin, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The page is out of range, or the status is not one this server knows.",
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
pub(crate) async fn list_users(
    State(state): State<ApiState>,
    RequireAdmin(principal): RequireAdmin,
    ApiQuery(query): ApiQuery<UserListQuery>,
) -> Result<Json<UserPage>, ApiError> {
    let page = PageParams::from_query(query.page, query.page_size)?;
    let filter = user_filter(&query)?;
    let found = state.parts().users.list(&principal, &filter, page).await?;
    Ok(Json(UserPage {
        items: found.data.iter().map(user).collect(),
        total: found.total,
        page: page.page,
        page_size: page.page_size,
    }))
}

/// A user with their teams.
#[utoipa::path(
    get,
    path = "/admin/users/{id}",
    tag = "admin",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = UserId, Path, description = "The id of the user.")),
    responses(
        (status = 200, description = "The user and their teams.", body = UserDetail),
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
            description = "The caller is not an active admin, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "There is no such user.",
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
pub(crate) async fn get_user(
    State(state): State<ApiState>,
    RequireAdmin(principal): RequireAdmin,
    ApiPath(id): ApiPath<UserId>,
) -> Result<Json<UserDetail>, ApiError> {
    let found = state.parts().users.get(&principal, id).await?;
    Ok(Json(UserDetail {
        user: user(&found.user),
        teams: found.teams.iter().map(membership).collect(),
    }))
}

/// Changes the status or the role of a user. A field left out stays as it is.
#[utoipa::path(
    patch,
    path = "/admin/users/{id}",
    tag = "admin",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = UserId, Path, description = "The id of the user.")),
    request_body = UserPatch,
    responses(
        (status = 200, description = "The user after the change.", body = User),
        (
            status = 400,
            description = "The id is not an id, or the body is not JSON.",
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
            description = "The caller is not an active admin, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "There is no such user.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 409,
            description = "The change would leave no active admin (`last_admin`).",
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
            description = "The patch changes nothing, holds a value this server does not know, or asks for a change that is not allowed.",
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
pub(crate) async fn update_user(
    State(state): State<ApiState>,
    RequireAdmin(principal): RequireAdmin,
    ApiPath(id): ApiPath<UserId>,
    ApiJson(patch): ApiJson<UserPatch>,
) -> Result<Json<User>, ApiError> {
    let patch = ServicePatch {
        role: patch.role.map(known).transpose()?,
        status: patch.status.map(known).transpose()?,
    };
    let updated = state.parts().users.update(&principal, id, &patch).await?;
    Ok(Json(user(&updated)))
}

/// Deletes a user other than the caller.
#[utoipa::path(
    delete,
    path = "/admin/users/{id}",
    tag = "admin",
    security(("oidc" = []), ("bearer" = [])),
    params(("id" = UserId, Path, description = "The id of the user.")),
    responses(
        (status = 204, description = "The user is deleted."),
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
            description = "The caller is not an active admin, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "There is no such user.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 409,
            description = "The user is the last admin (`last_admin`) or the only owner of a team (`sole_team_owner`, with the teams).",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The user is the caller, who deletes their own account through `DELETE /me`.",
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
pub(crate) async fn delete_user(
    State(state): State<ApiState>,
    RequireAdmin(principal): RequireAdmin,
    ApiPath(id): ApiPath<UserId>,
) -> Result<StatusCode, ApiError> {
    state.parts().users.delete(&principal, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// One page of the audit log, the newest event first.
#[utoipa::path(
    get,
    path = "/admin/audit",
    tag = "admin",
    security(("oidc" = []), ("bearer" = [])),
    params(AuditQuery),
    responses(
        (status = 200, description = "The page of events.", body = AuditPage),
        (
            status = 400,
            description = "The query string is not valid.",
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
            description = "The caller is not an active admin, or the credential is a gateway token.",
            body = Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The page is out of range, or the kind is not one this server knows.",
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
pub(crate) async fn audit_log(
    State(state): State<ApiState>,
    RequireAdmin(principal): RequireAdmin,
    ApiQuery(query): ApiQuery<AuditQuery>,
) -> Result<Json<AuditPage>, ApiError> {
    let page = PageParams::from_query(query.page, query.page_size)?;
    let filter = audit_filter(&query)?;
    let found = state.parts().users.audit(&principal, &filter, page).await?;
    Ok(Json(AuditPage {
        items: found.data.iter().map(audit_event).collect(),
        total: found.total,
        page: page.page,
        page_size: page.page_size,
    }))
}
