//! The routes. Each handler's `#[utoipa::path]` is collected by [`router`] into the `OpenAPI`
//! document.

pub(crate) mod health;

use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::state::ApiState;

/// Every route of the API, with its description.
pub(crate) fn router() -> OpenApiRouter<ApiState> {
    OpenApiRouter::new()
        .routes(routes!(health::health))
        .routes(routes!(health::ready))
}
