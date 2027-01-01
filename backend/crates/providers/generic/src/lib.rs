#![expect(
    clippy::needless_pass_by_value,
    reason = "owned errors, clients and clocks are passed through to their callers"
)]

//! The generic OpenAI-compatible providers: `deepseek`, `mistral`, `together`, `fireworks`,
//! `cerebras`, `abacus` and `custom`.

mod presets;
mod rate_limit;

use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::SystemTime;

use axon_core::Clock;
use axon_core::gateway::{EffortChoice, GatewayRequest, StreamEvent};
use axon_http::{
    CallTimeouts, DEFAULT_MAX_SSE_EVENT_BYTES, HttpClient, HttpError, Method, Url, header,
    read_bytes_limit, read_json_limit,
};
use axon_router::openai_chat::{
    self, MAX_MODEL_LIST_BYTES, build_chat_request, chat_stream, classify_check_error,
    classify_error,
};
use axon_router::{
    BoxFuture, OpenedCredential, Provider, ProviderCall, ProviderDescriptor, ProviderError,
    ProviderModel, ProviderRegistry, ProviderStream, RegistryError,
};
use futures_core::Stream;
use secrecy::ExposeSecret as _;
use serde_json::Value;

pub use presets::GenericPreset;

use rate_limit::from_headers;

const ADDRESS_REFUSED: &str = "the address of this provider is not allowed";
const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;

/// A provider of one generic preset.
pub struct GenericProvider {
    preset: GenericPreset,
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
}

/// Joins `path` onto the base URL path, with or without a trailing slash.
#[must_use]
pub fn join_path(base: &Url, path: &str) -> Url {
    let mut joined = base.clone();
    let prefix = base.path().trim_end_matches('/');
    let joined_path = format!("{prefix}/{path}");
    joined.set_path(&joined_path);
    joined.set_query(None);
    joined.set_fragment(None);
    joined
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
        models.push(ProviderModel {
            id: id.to_owned(),
            display_name,
            capabilities: None,
        });
    }
    Ok(models)
}

impl Provider for GenericProvider {
    fn descriptor(&self) -> &ProviderDescriptor {
        // The descriptor is recomputed once per provider; cache-free is fine because the registry
        // only calls it during registration, so store it on the provider instead.
        self.descriptor_ref()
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
                let retry_after = response.retry_after(SystemTime::now());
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
                    stream: ProviderStream::new(VecStream {
                        items: events
                            .into_iter()
                            .map(Ok)
                            .collect::<std::collections::VecDeque<_>>(),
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
            let base = self.base_url(credential)?;
            let url = join_path(&base, "models");
            let builder = self.request(Method::GET, url, credential);
            let response = self.http.send(builder).await.map_err(map_check_transport)?;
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
            let base = self.base_url(credential)?;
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

impl GenericProvider {
    fn descriptor_ref(&self) -> &ProviderDescriptor {
        // Each preset's descriptor is static data; leak-free storage is kept in a static table.
        static DESCRIPTORS: std::sync::OnceLock<[ProviderDescriptor; 7]> =
            std::sync::OnceLock::new();
        let table = DESCRIPTORS.get_or_init(|| GenericPreset::ALL.map(GenericPreset::descriptor));
        let index = GenericPreset::ALL
            .iter()
            .position(|preset| *preset == self.preset)
            .unwrap_or(0);
        &table[index]
    }
}

fn map_check_transport(error: HttpError) -> ProviderError {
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

struct VecStream {
    items: std::collections::VecDeque<Result<StreamEvent, ProviderError>>,
}

impl Stream for VecStream {
    type Item = Result<StreamEvent, ProviderError>;

    fn poll_next(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(self.items.pop_front())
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
