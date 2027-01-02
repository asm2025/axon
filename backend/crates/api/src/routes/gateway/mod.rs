//! The gateway front doors of `/v1`: `POST /chat/completions` and `GET /models`.

pub(crate) mod call;
pub(crate) mod chat_completions;
pub(crate) mod models;

use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::state::ApiState;

/// The routes of `/v1`, nested under it.
pub(crate) fn gateway() -> OpenApiRouter<ApiState> {
    OpenApiRouter::new()
        .routes(routes!(chat_completions::chat_completions))
        .routes(routes!(models::list_gateway_models))
}
