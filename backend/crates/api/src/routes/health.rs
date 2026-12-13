//! `/health` and `/ready`, for the probes of a container.

use axon_core::wire::{Health, Problem};
use axum::Json;
use axum::extract::State;

use crate::error::ApiError;
use crate::state::Readiness;

fn ok() -> Json<Health> {
    Json(Health {
        status: "ok".to_owned(),
    })
}

/// The process is up. It looks at nothing else.
#[utoipa::path(
    get,
    path = "/health",
    tag = "health",
    responses((status = 200, description = "The process is up.", body = Health))
)]
pub(crate) async fn health() -> Json<Health> {
    ok()
}

/// The process can serve: the database answers, and in `oidc` mode the signing keys are loaded and
/// the user-change listener runs.
#[utoipa::path(
    get,
    path = "/ready",
    tag = "health",
    responses(
        (status = 200, description = "Ready to serve.", body = Health),
        (
            status = 503,
            description = "Not ready; try again after `Retry-After`.",
            body = Problem,
            content_type = "application/problem+json"
        )
    )
)]
pub(crate) async fn ready(State(readiness): State<Readiness>) -> Result<Json<Health>, ApiError> {
    readiness.check().await?;
    Ok(ok())
}
