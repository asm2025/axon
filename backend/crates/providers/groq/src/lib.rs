//! `axon-provider-groq`: Groq's OpenAI-compatible API.

#![expect(
    clippy::needless_pass_by_value,
    reason = "owned errors, clients and clocks are passed through to their callers"
)]

mod rate_limit;

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::SystemTime;

use axon_core::Clock;
use axon_core::gateway::{
    Content, EffortChoice, GatewayRequest, ModelCapabilities, ProviderCapabilities,
    ReasoningEffort, StreamEvent, WireFormat,
};
use axon_http::{
    CallTimeouts, DEFAULT_MAX_SSE_EVENT_BYTES, HttpClient, HttpError, Method, Url, header,
    read_bytes_limit, read_json_limit,
};
use axon_router::openai_chat::{
    self, ChatProfile, ExtraFields, MAX_MODEL_LIST_BYTES, ReasoningHistory, StreamUsage,
    build_chat_request, chat_stream, classify_check_error, classify_error,
};
use axon_router::{
    BoxFuture, KeyFieldKind, KeyFieldSpec, OpenedCredential, Provider, ProviderCall,
    ProviderDescriptor, ProviderError, ProviderModel, ProviderStream, RateLimitWindow,
};
use futures_core::Stream;
use secrecy::ExposeSecret as _;
use serde_json::Value;

const ADDRESS_REFUSED: &str = "the address of this provider is not allowed";
const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;
const BASE_URL: &str = "https://api.groq.com/openai/v1";
const PARSED_REASONING_MODELS: &[&str] = &[
    "qwen/qwen3.8-27b",
    "minimaxai/minimax-m2.7",
    "meta-models/muse-spark-open",
];

const PROFILE: ChatProfile = ChatProfile {
    stream_usage: StreamUsage::Always,
    max_tokens_field: "max_completion_tokens",
    seed_field: Some("seed"),
    top_k: false,
    reasoning_effort: groq_effort,
    reasoning_history: ReasoningHistory::Field("reasoning"),
    forced_tool_ends_thinking: false,
    extra_fields: ExtraFields::Except(&["logit_bias"]),
};

#[expect(
    clippy::unnecessary_wraps,
    reason = "the profile function type returns Option"
)]
fn groq_effort(level: ReasoningEffort) -> Option<&'static str> {
    Some(match level {
        ReasoningEffort::Minimal => "low",
        ReasoningEffort::Max => "xhigh",
        other => other.as_str(),
    })
}

fn secret_field() -> KeyFieldSpec {
    KeyFieldSpec {
        name: "api_key",
        label: "API key",
        kind: KeyFieldKind::Secret,
        required: true,
        recheck_on_change: false,
        require_secret_on_change: false,
    }
}

fn descriptor() -> ProviderDescriptor {
    ProviderDescriptor {
        id: "groq",
        display_name: "Groq",
        experimental: false,
        personal_only: false,
        requires_session: false,
        notice: None,
        key_fields: vec![secret_field()],
        capabilities: ProviderCapabilities {
            remote_media: true,
            hosted_tools: std::collections::BTreeSet::new(),
            freeform_tools: false,
            tool_namespaces: false,
            mid_conversation_instructions: true,
            native_format: Some(WireFormat::OpenAiChat),
            any_effort_value: false,
        },
    }
}

/// The Groq provider.
pub struct GroqProvider {
    base_url: String,
    http: HttpClient,
    clock: Arc<dyn Clock>,
    descriptor: ProviderDescriptor,
}

impl GroqProvider {
    /// A provider calling `https://api.groq.com/openai/v1`.
    #[must_use]
    pub fn new(http: HttpClient, clock: Arc<dyn Clock>) -> Self {
        Self {
            base_url: BASE_URL.to_owned(),
            http,
            clock,
            descriptor: descriptor(),
        }
    }

    /// A provider calling `base_url`. For tests.
    #[must_use]
    pub fn with_base_url(base_url: Url, http: HttpClient, clock: Arc<dyn Clock>) -> Self {
        Self {
            base_url: base_url.to_string(),
            http,
            clock,
            descriptor: descriptor(),
        }
    }

    fn base_url(&self) -> Result<Url, ProviderError> {
        Url::parse(&self.base_url).map_err(|_| ProviderError::Rejected {
            message: Content::new(ADDRESS_REFUSED),
        })
    }

    fn request(
        &self,
        method: Method,
        url: Url,
        credential: &OpenedCredential,
    ) -> axon_http::RequestBuilder {
        let mut builder = self.http.request(method, url);
        if let Some(secret) = &credential.secret
            && !secret.expose_secret().is_empty()
        {
            builder = builder.header(
                header::AUTHORIZATION,
                format!("Bearer {}", secret.expose_secret()),
            );
        }
        builder
    }
}

fn join_path(base: &Url, path: &str) -> Url {
    let mut joined = base.clone();
    let prefix = base.path().trim_end_matches('/');
    joined.set_path(&format!("{prefix}/{path}"));
    joined.set_query(None);
    joined.set_fragment(None);
    joined
}

fn map_http_error(error: HttpError) -> ProviderError {
    match error {
        HttpError::AddressRefused { .. } => ProviderError::Rejected {
            message: Content::new(ADDRESS_REFUSED),
        },
        HttpError::Timeout { .. } => ProviderError::Timeout,
        _ => ProviderError::Transient {
            status: None,
            retry_after: None,
        },
    }
}

fn map_sse_error(error: HttpError) -> ProviderError {
    match error {
        HttpError::Timeout { .. } => ProviderError::Timeout,
        _ => ProviderError::Transient {
            status: None,
            retry_after: None,
        },
    }
}

fn is_json_response(headers: &header::HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.to_ascii_lowercase().starts_with("application/json"))
}

fn parse_models(value: &Value) -> Result<Vec<ProviderModel>, ProviderError> {
    let Some(data) = value.get("data").and_then(Value::as_array) else {
        return Err(ProviderError::Transient {
            status: None,
            retry_after: None,
        });
    };
    let mut models = Vec::new();
    for entry in data {
        let Some(id) = entry.get("id").and_then(Value::as_str) else {
            continue;
        };
        if entry.get("active").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let display_name = entry
            .get("display_name")
            .or_else(|| entry.get("name"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let capabilities = entry
            .get("context_window")
            .and_then(Value::as_u64)
            .and_then(|window| u32::try_from(window).ok())
            .map(|window| ModelCapabilities {
                context_window: Some(window),
                ..ModelCapabilities::default()
            });
        models.push(ProviderModel {
            id: id.to_owned(),
            display_name,
            capabilities,
        });
    }
    Ok(models)
}

fn is_token_rate_limit(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("tokens per minute")
        || (lower.contains("token")
            && (lower.contains("rate limit")
                || lower.contains("rate_limit")
                || lower.contains("tpm")))
}

impl Provider for GroqProvider {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }

    fn call<'a>(
        &'a self,
        request: &'a GatewayRequest,
        model: &'a str,
        credential: &'a OpenedCredential,
        effort: &'a EffortChoice,
    ) -> BoxFuture<'a, Result<ProviderCall, ProviderError>> {
        Box::pin(async move {
            let base = self.base_url()?;
            let url = join_path(&base, "chat/completions");
            let (mut body, dropped_params) = build_chat_request(request, model, effort, &PROFILE);
            if PARSED_REASONING_MODELS.contains(&model)
                && let Some(object) = body.as_object_mut()
                && !object.contains_key("reasoning_format")
                && !object.contains_key("include_reasoning")
            {
                object.insert("reasoning_format".into(), Value::String("parsed".into()));
            }
            let builder = self.request(Method::POST, url, credential).json(&body);
            let response = self
                .http
                .send_with_timeouts(builder, CallTimeouts::default())
                .await
                .map_err(map_http_error)?;
            let status = response.status().as_u16();
            if status >= 400 {
                let now = self.clock.now();
                let rate_limit = rate_limit::from_headers(response.headers(), now);
                let retry_after = rate_limit::retry_after(response.headers())
                    .or_else(|| response.retry_after(SystemTime::now()));
                let error_body = response
                    .read_bytes(MAX_ERROR_BODY_BYTES)
                    .await
                    .unwrap_or_default();
                if status == 413 {
                    let message = String::from_utf8_lossy(&error_body);
                    if is_token_rate_limit(&message) {
                        return Err(ProviderError::RateLimited {
                            retry_after,
                            rate_limit,
                        });
                    }
                }
                return Err(classify_error(status, &error_body, retry_after, rate_limit));
            }
            let rate_limit = rate_limit::from_headers(response.headers(), self.clock.now());
            if is_json_response(response.headers()) {
                let bytes = response
                    .read_bytes(axon_router::MAX_COLLECTED_BYTES)
                    .await
                    .map_err(|error| match error {
                        HttpError::TooLarge { .. } => ProviderError::AnswerTooLarge,
                        other => map_http_error(other),
                    })?;
                let events = openai_chat::parse_chat_completion(&bytes)?;
                return Ok(ProviderCall {
                    stream: ProviderStream::new(VecStream {
                        items: events.into_iter().map(Ok).collect(),
                    }),
                    rate_limit,
                    dropped_params,
                });
            }
            let source = response.into_sse(DEFAULT_MAX_SSE_EVENT_BYTES).into_stream();
            let stream = chat_stream(source, |item| match item {
                Ok(event) => Ok(event.data),
                Err(error) => Err(map_sse_error(error)),
            });
            Ok(ProviderCall {
                stream,
                rate_limit,
                dropped_params,
            })
        })
    }

    fn check_key<'a>(
        &'a self,
        credential: &'a OpenedCredential,
    ) -> BoxFuture<'a, Result<(), ProviderError>> {
        Box::pin(async move {
            let base = self.base_url()?;
            let url = join_path(&base, "models");
            let builder = self.request(Method::GET, url, credential);
            let response = self.http.send(builder).await.map_err(map_http_error)?;
            let status = response.status().as_u16();
            if status >= 400 {
                let body = read_bytes_limit(response, MAX_ERROR_BODY_BYTES)
                    .await
                    .unwrap_or_default();
                return Err(classify_check_error(status, &body));
            }
            let value: Value = read_json_limit(response, MAX_MODEL_LIST_BYTES)
                .await
                .map_err(|_| ProviderError::Transient {
                    status: None,
                    retry_after: None,
                })?;
            parse_models(&value)?;
            Ok(())
        })
    }

    fn list_models<'a>(
        &'a self,
        credential: &'a OpenedCredential,
    ) -> BoxFuture<'a, Result<Vec<ProviderModel>, ProviderError>> {
        Box::pin(async move {
            let base = self.base_url()?;
            let url = join_path(&base, "models");
            let builder = self.request(Method::GET, url, credential);
            let response = self.http.send(builder).await.map_err(map_http_error)?;
            let status = response.status().as_u16();
            if status >= 400 {
                let body = read_bytes_limit(response, MAX_ERROR_BODY_BYTES)
                    .await
                    .unwrap_or_default();
                return Err(classify_error(status, &body, None, None));
            }
            let value: Value = read_json_limit(response, MAX_MODEL_LIST_BYTES)
                .await
                .map_err(|_| ProviderError::Transient {
                    status: None,
                    retry_after: None,
                })?;
            parse_models(&value)
        })
    }
}

struct VecStream {
    items: std::collections::VecDeque<Result<StreamEvent, ProviderError>>,
}

impl Stream for VecStream {
    type Item = Result<StreamEvent, ProviderError>;

    fn poll_next(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(self.items.pop_front())
    }
}

/// Exposes the rate-limit window parser for unit tests.
#[must_use]
pub fn parse_rate_limit_headers(
    headers: &header::HeaderMap,
    now: time::OffsetDateTime,
) -> Option<RateLimitWindow> {
    rate_limit::from_headers(headers, now)
}
