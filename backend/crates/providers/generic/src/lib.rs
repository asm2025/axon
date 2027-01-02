#![expect(
    clippy::needless_pass_by_value,
    reason = "owned errors, clients and clocks are passed through to their callers"
)]

//! The generic OpenAI-compatible providers: `deepseek`, `mistral`, `together`, `fireworks`,
//! `cerebras`, `abacus` and `custom`.

mod presets;
mod rate_limit;

use std::time::Duration;

use axon_core::Clock;
use axon_core::gateway::{EffortChoice, GatewayRequest};
use axon_http::{
    CallTimeouts, DEFAULT_MAX_SSE_EVENT_BYTES, HttpClient, HttpError, Method, Url, header,
    read_bytes_limit, read_json_limit, retry_after,
};
use axon_router::openai_chat::{
    self, MAX_MODEL_LIST_BYTES, build_chat_request, chat_stream, classify_check_error,
    classify_error, join_path, parse_model_list, ready_stream,
};
use axon_router::{
    BoxFuture, OpenedCredential, Provider, ProviderCall, ProviderDescriptor, ProviderError,
    ProviderModel, ProviderRegistry, RateLimitWindow, RegistryError,
};
use secrecy::ExposeSecret as _;
use serde_json::Value;

pub use presets::GenericPreset;

use rate_limit::from_headers;

const ADDRESS_REFUSED: &str = "the address of this provider is not allowed";
const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;

/// [`classify_error`] or [`classify_check_error`].
type Classify = fn(u16, &[u8], Option<Duration>, Option<RateLimitWindow>) -> ProviderError;

/// A provider of one generic preset.
pub struct GenericProvider {
    preset: GenericPreset,
    descriptor: ProviderDescriptor,
    base_url: Option<Url>,
    http: HttpClient,
    clock: std::sync::Arc<dyn Clock>,
}

impl GenericProvider {
    /// A provider of `preset` over `http` and `clock`, with its built-in base URL.
    #[must_use]
    pub fn new(preset: GenericPreset, http: HttpClient, clock: std::sync::Arc<dyn Clock>) -> Self {
        Self {
            preset,
            descriptor: preset.descriptor(),
            base_url: preset.base_url(),
            http,
            clock,
        }
    }

    /// A provider of `preset` whose calls go to `base_url`. For tests.
    #[must_use]
    pub fn with_base_url(
        preset: GenericPreset,
        base_url: Url,
        http: HttpClient,
        clock: std::sync::Arc<dyn Clock>,
    ) -> Self {
        Self {
            preset,
            descriptor: preset.descriptor(),
            base_url: Some(base_url),
            http,
            clock,
        }
    }

    fn base_url(&self, credential: &OpenedCredential) -> Result<Url, ProviderError> {
        if let Some(base) = &self.base_url {
            return Ok(base.clone());
        }
        credential
            .config
            .get("base_url")
            .and_then(|value| Url::parse(value).ok())
            .ok_or_else(|| ProviderError::Rejected {
                message: axon_core::gateway::Content::new(ADDRESS_REFUSED),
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

    /// The models of `GET /models`. `classify` names an error answer.
    async fn models(
        &self,
        credential: &OpenedCredential,
        classify: Classify,
    ) -> Result<Vec<ProviderModel>, ProviderError> {
        let url = join_path(&self.base_url(credential)?, "models");
        let builder = self.request(Method::GET, url, credential);
        let response = self.http.send(builder).await.map_err(map_http_error)?;
        let status = response.status().as_u16();
        if status >= 400 {
            let now = self.clock.now();
            let rate_limit = from_headers(response.headers(), now);
            let retry_after = retry_after(&response, now.into());
            let body = read_bytes_limit(response, MAX_ERROR_BODY_BYTES)
                .await
                .unwrap_or_default();
            return Err(classify(status, &body, retry_after, rate_limit));
        }
        let value: Value = read_json_limit(response, MAX_MODEL_LIST_BYTES)
            .await
            .map_err(|_| ProviderError::Transient {
                status: None,
                retry_after: None,
            })?;
        parse_model_list(&value, |_| None)
    }
}

fn map_http_error(error: HttpError) -> ProviderError {
    match error {
        HttpError::AddressRefused { .. } => ProviderError::Rejected {
            message: axon_core::gateway::Content::new(ADDRESS_REFUSED),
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

impl Provider for GenericProvider {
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
            let base = self.base_url(credential)?;
            let url = join_path(&base, "chat/completions");
            let profile = self.preset.profile();
            let (body, dropped_params) = build_chat_request(request, model, effort, &profile);
            let builder = self.request(Method::POST, url, credential).json(&body);
            let response = self
                .http
                .send_with_timeouts(builder, CallTimeouts::default())
                .await
                .map_err(map_http_error)?;
            let status = response.status().as_u16();
            if status >= 400 {
                let now = self.clock.now();
                let rate_limit = from_headers(response.headers(), now);
                let retry_after = response.retry_after(now.into());
                let body = response
                    .read_bytes(MAX_ERROR_BODY_BYTES)
                    .await
                    .unwrap_or_default();
                return Err(classify_error(status, &body, retry_after, rate_limit));
            }
            let rate_limit = from_headers(response.headers(), self.clock.now());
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
                    stream: ready_stream(events),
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
            self.models(credential, classify_check_error).await?;
            Ok(())
        })
    }

    fn list_models<'a>(
        &'a self,
        credential: &'a OpenedCredential,
    ) -> BoxFuture<'a, Result<Vec<ProviderModel>, ProviderError>> {
        Box::pin(self.models(credential, classify_error))
    }
}

/// Registers every generic preset in `registry`.
///
/// # Errors
///
/// Returns the registry error when a provider cannot be registered.
pub fn register_all(
    registry: &mut ProviderRegistry,
    http: HttpClient,
    clock: std::sync::Arc<dyn Clock>,
) -> Result<(), RegistryError> {
    for preset in GenericPreset::ALL {
        registry.register(std::sync::Arc::new(GenericProvider::new(
            preset,
            http.clone(),
            std::sync::Arc::clone(&clock),
        )))?;
    }
    Ok(())
}
