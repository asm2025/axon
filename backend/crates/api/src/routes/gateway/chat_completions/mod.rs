//! `POST /v1/chat/completions`: the `OpenAI` Chat front door, streaming and not.

mod request;
mod response;

use axon_core::gateway::{TokenUsage, WireFormat, estimate_response_tokens};
use axon_data::usage_events::UsageOutcome;
use axon_router::{RouteProgress, RouteResult};
use axum::Json;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::sse::{KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use tokio::time::Instant;

use crate::GatewayAuth;
use crate::error::{ApiError, code_name};
use crate::routes::gateway::call::{
    AdmittedCall, CallMeta, CallRecord, StreamMeta, UsageCounts, gateway_headers, read_body,
    spawn_stream,
};
use crate::state::ApiState;
use response::OpenAiSse;

pub(crate) use request::ChatCompletionsRequest;

/// Chat completions in the `OpenAI` Chat format, as JSON or as a server-sent event stream.
///
/// # Errors
///
/// What the gateway refuses: 400, 401, 403, 404, 413, 422, 429, 502, 503 and 504, all with the
/// `OpenAI` `error` object alongside the problem fields.
#[utoipa::path(
    post,
    path = "/chat/completions",
    tag = "gateway",
    description = "Chat completions in the OpenAI Chat format, streaming (SSE) or not.",
    request_body(
        content = serde_json::Value,
        content_type = "application/json",
        description = "An OpenAI Chat Completions request."
    ),
    responses(
        (
            status = 200,
            description = "A chat completion, as JSON or as a server-sent event stream.",
            body = serde_json::Value,
            content_type = "application/json"
        ),
        (
            status = 400,
            description = "The request is malformed or a parameter is not supported.",
            body = axon_core::wire::Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 401,
            description = "The credential is missing or refused.",
            body = axon_core::wire::Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 413,
            description = "The body is over the gateway body limit.",
            body = axon_core::wire::Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 422,
            description = "The request is well formed but not valid.",
            body = axon_core::wire::Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 429,
            description = "Too many concurrent calls, or rate limited.",
            body = axon_core::wire::Problem,
            content_type = "application/problem+json"
        ),
        (
            status = 503,
            description = "No capable provider can serve the call.",
            body = axon_core::wire::Problem,
            content_type = "application/problem+json"
        )
    ),
    security(("oidc" = []), ("bearer" = []), ("api_key" = []))
)]
#[expect(
    clippy::too_many_lines,
    reason = "the handler admits, routes and renders both collected and streamed answers"
)]
pub(crate) async fn chat_completions(
    State(state): State<ApiState>,
    GatewayAuth { principal, scope }: GatewayAuth,
    request: Request,
) -> Result<Response, ApiError> {
    // The place is taken before the body is read, so bodies in memory are bounded per user.
    let guard = state.concurrency().acquire(principal.user_id)?;
    let body = read_body::<ChatCompletionsRequest>(request, &state).await?;
    let (gateway_request, dropped_by_front) = body.into_gateway_request()?;
    let required = gateway_request.required_capabilities();
    let occurred_at = state.parts().clock.now();
    let started = Instant::now();
    let progress = RouteProgress::default();
    let deadline = started + state.parts().settings.gateway.total_timeout;
    let admitted = AdmittedCall::new(
        guard,
        state.usage().clone(),
        progress.clone(),
        state.parts().ids.clone(),
        CallMeta {
            actor_id: principal.user_id,
            owner_id: scope.owner(),
            front_door: WireFormat::OpenAiChat,
            requested_model: gateway_request.model.clone(),
            occurred_at,
            started,
        },
    );
    let routed = match state
        .parts()
        .gateway_router
        .route_recorded(scope, &gateway_request, &progress)
        .await
    {
        Ok(routed) => routed,
        Err(error) => {
            let api = ApiError::from(error);
            admitted.finish(CallRecord {
                provider_id: None,
                model_id: None,
                usage: UsageCounts::default(),
                ttft: None,
                outcome: UsageOutcome::Failed,
                error_code: Some(code_name(api.code())),
            });
            return Err(api);
        }
    };
    let created = u64::try_from(occurred_at.unix_timestamp()).unwrap_or(0);
    match routed {
        RouteResult::Collected(routed) => {
            let dropped = merge_dropped(&dropped_by_front, &routed.dropped_params);
            let headers = gateway_headers(
                &routed.provider_id,
                &routed.model_id,
                &routed.attempts,
                &dropped,
            );
            let usage = routed.response.usage.clone().unwrap_or_else(|| TokenUsage {
                input_tokens: required.estimated_input_tokens,
                output_tokens: estimate_response_tokens(&routed.response.parts),
                cached_input_tokens: 0,
                cache_creation_input_tokens: 0,
                reasoning_tokens: None,
                estimated: true,
            });
            let id = routed
                .response
                .id
                .clone()
                .unwrap_or_else(|| format!("chatcmpl-{}", state.parts().ids.next_uuid()));
            let model = routed
                .response
                .model
                .clone()
                .unwrap_or_else(|| routed.model_id.clone());
            let body = response::completion_json(&id, created, &model, &routed.response, &usage);
            admitted.finish(CallRecord {
                provider_id: Some(routed.provider_id),
                model_id: Some(routed.model_id),
                usage: UsageCounts::from_tokens(&usage),
                ttft: routed.ttft,
                outcome: UsageOutcome::Succeeded,
                error_code: None,
            });
            let mut answer = (StatusCode::OK, Json(body)).into_response();
            answer.headers_mut().extend(headers);
            Ok(answer)
        }
        RouteResult::Streamed(routed) => {
            let dropped = merge_dropped(&dropped_by_front, &routed.dropped_params);
            let headers = gateway_headers(
                &routed.provider_id,
                &routed.model_id,
                &routed.attempts,
                &dropped,
            );
            let meta = StreamMeta {
                provider_id: routed.provider_id,
                model_id: routed.model_id,
                ttft: routed.ttft,
                estimated_input_tokens: required.estimated_input_tokens,
                total_deadline: deadline,
            };
            let model = meta.model_id.clone();
            let items = spawn_stream(routed.stream, admitted, meta);
            let id = format!("chatcmpl-{}", state.parts().ids.next_uuid());
            let stream = OpenAiSse::new(items, gateway_request.include_usage, id, model, created);
            let body = Sse::new(stream).keep_alive(
                KeepAlive::new()
                    .interval(state.parts().keep_alive_interval)
                    .text("keep-alive"),
            );
            let mut answer = body.into_response();
            answer.headers_mut().extend(headers);
            Ok(answer)
        }
    }
}

fn merge_dropped(front: &[String], router: &[String]) -> Vec<String> {
    let mut all: Vec<String> = front.iter().chain(router.iter()).cloned().collect();
    all.sort();
    all.dedup();
    all
}
