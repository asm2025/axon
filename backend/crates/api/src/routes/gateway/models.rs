//! `GET /v1/models`: the owner's aliases and the models of the providers it can use, in `OpenAI`
//! form, or Anthropic form when the request carries `anthropic-version`.

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde_json::{Value, json};

use crate::GatewayAuth;
use crate::error::{ApiError, has_anthropic_version};
use crate::state::ApiState;

/// axon knows no release date of a model: `OpenAI` and Anthropic lists both report the Unix epoch.
const CREATED: u64 = 0;
const CREATED_AT: &str = "1970-01-01T00:00:00Z";

/// Answers the models of the caller's owner scope.
///
/// # Errors
///
/// What the model catalog answers: 503 `service_unavailable` when the database cannot be asked.
#[utoipa::path(
    get,
    path = "/models",
    tag = "gateway",
    description = "The owner's aliases and the models of the providers it can use, in OpenAI form or, with anthropic-version, in Anthropic form.",
    responses(
        (
            status = 200,
            description = "The model list in OpenAI or Anthropic form.",
            body = serde_json::Value,
            content_type = "application/json"
        ),
        (
            status = 401,
            description = "The credential is missing or refused.",
            body = axon_core::wire::Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 404,
            description = "The selected X-Axon-Owner team does not exist or the user is not a member.",
            body = axon_core::wire::Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 503,
            description = "The database cannot be asked.",
            body = axon_core::wire::Problem,
            content_type = "application/problem+json"
        )
    ),
    security(("oidc" = []), ("bearer" = []), ("api_key" = []))
)]
pub(crate) async fn list_gateway_models(
    State(state): State<ApiState>,
    GatewayAuth { scope, .. }: GatewayAuth,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let entries = state
        .parts()
        .models
        .list_for_gateway(scope, &state.parts().routes)
        .await?;
    if has_anthropic_version(&headers) {
        let data: Vec<Value> = entries
            .iter()
            .map(|entry| {
                json!({
                    "type": "model",
                    "id": entry.id,
                    "display_name": entry.display_name.clone().unwrap_or_else(|| entry.id.clone()),
                    "created_at": CREATED_AT,
                })
            })
            .collect();
        let first_id = entries.first().map(|entry| entry.id.clone());
        let last_id = entries.last().map(|entry| entry.id.clone());
        Ok(Json(json!({
            "data": data,
            "first_id": first_id,
            "last_id": last_id,
            "has_more": false,
        })))
    } else {
        let data: Vec<Value> = entries
            .iter()
            .map(|entry| {
                json!({
                    "id": entry.id,
                    "object": "model",
                    "created": CREATED,
                    "owned_by": entry.owned_by,
                })
            })
            .collect();
        Ok(Json(json!({ "object": "list", "data": data })))
    }
}
