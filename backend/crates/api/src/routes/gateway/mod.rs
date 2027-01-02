//! The gateway front doors of `/v1`: `GET /models` now, and the chat front door in G5 Task 8.

pub(crate) mod models;

use axum::Router;
use axum::routing::get;

use crate::state::ApiState;

/// The routes of `/v1`, nested under it.
pub(crate) fn gateway() -> Router<ApiState> {
    Router::new().route("/models", get(models::list_models))
}
