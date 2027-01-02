//! What the provider crates share of their HTTP calls.

use std::sync::Arc;
use std::time::Duration;

use axon_core::Clock;
use axon_core::gateway::{Content, ModelCapabilities};
use axon_http::{
    CallTimeouts, DEFAULT_MAX_SSE_EVENT_BYTES, HttpClient, HttpError, Method, RequestBuilder, Url,
    header, read_bytes_limit, read_json_limit, retry_after,
};
use secrecy::ExposeSecret as _;
use serde_json::Value;
use time::OffsetDateTime;

use crate::MAX_COLLECTED_BYTES;
use crate::openai_chat::{
    MAX_MODEL_LIST_BYTES, chat_stream, classify_error, join_path, parse_chat_completion,
    parse_model_list, ready_stream,
};
use crate::provider::{
    OpenedCredential, ProviderCall, ProviderError, ProviderModel, RateLimitWindow,
};

/// The most bytes of an error answer that are read.
const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;

const ADDRESS_REFUSED: &str = "the address of this provider is not allowed";

/// The refusal of a base URL that is missing, malformed or not allowed.
#[must_use]
pub fn address_refused() -> ProviderError {
    ProviderError::Rejected {
        message: Content::new(ADDRESS_REFUSED),
    }
}

impl From<HttpError> for ProviderError {
    fn from(error: HttpError) -> Self {
        match error {
            HttpError::AddressRefused { .. } => address_refused(),
            HttpError::Timeout { .. } => Self::Timeout,
            _ => Self::Transient {
                status: None,
                retry_after: None,
            },
        }
    }
}

/// [`classify_error`] or [`classify_check_error`](crate::openai_chat::classify_check_error).
pub type Classify = fn(u16, &[u8], Option<Duration>, Option<RateLimitWindow>) -> ProviderError;

/// The HTTP side of an OpenAI-compatible API: what is the same for every such provider.
pub struct ChatApi {
    pub http: HttpClient,
    pub clock: Arc<dyn Clock>,
    /// Reads the rate-limit headers of the provider.
    pub rate_limit: fn(&header::HeaderMap, OffsetDateTime) -> Option<RateLimitWindow>,
    /// Reads a wait that the provider writes in its own way. Without one, the standard
    /// `Retry-After` counts.
    pub retry_after: fn(&header::HeaderMap) -> Option<Duration>,
}

impl ChatApi {
    /// Sends `body` to `chat/completions` under `base` and reads the answer, as an event stream or
    /// as one JSON object.
    ///
    /// # Errors
    ///
    /// Returns what [`classify_error`] makes of an error answer, what a JSON answer reports, and
    /// the error of a request that got no answer.
    pub async fn complete(
        &self,
        base: &Url,
        credential: &OpenedCredential,
        body: &Value,
        dropped_params: Vec<String>,
    ) -> Result<ProviderCall, ProviderError> {
        let url = join_path(base, "chat/completions");
        let builder = request(&self.http, Method::POST, url, credential).json(body);
        let response = self
            .http
            .send_with_timeouts(builder, CallTimeouts::default())
            .await?;
        let now = self.clock.now();
        let rate_limit = (self.rate_limit)(response.headers(), now);
        let status = response.status().as_u16();
        if status >= 400 {
            let wait =
                (self.retry_after)(response.headers()).or_else(|| response.retry_after(now.into()));
            let body = response
                .read_bytes(MAX_ERROR_BODY_BYTES)
                .await
                .unwrap_or_default();
            return Err(classify_error(status, &body, wait, rate_limit));
        }
        let stream = if is_json_response(response.headers()) {
            let bytes =
                response
                    .read_bytes(MAX_COLLECTED_BYTES)
                    .await
                    .map_err(|error| match error {
                        HttpError::TooLarge { .. } => ProviderError::AnswerTooLarge,
                        other => other.into(),
                    })?;
            ready_stream(parse_chat_completion(&bytes)?)
        } else {
            let source = response.into_sse(DEFAULT_MAX_SSE_EVENT_BYTES).into_stream();
            chat_stream(source, |item| match item {
                Ok(event) => Ok(event.data),
                Err(error) => Err(error.into()),
            })
        };
        Ok(ProviderCall {
            stream,
            rate_limit,
            dropped_params,
        })
    }

    /// The models of `models` under `base`. `classify` names an error answer, and `capabilities`
    /// reads what the provider tells about one model.
    ///
    /// # Errors
    ///
    /// Returns what `classify` makes of an error answer, the error of a request that got no whole
    /// answer, and [`ProviderError::Transient`] for an answer that is no model list.
    pub async fn models(
        &self,
        base: &Url,
        credential: &OpenedCredential,
        classify: Classify,
        capabilities: fn(&Value) -> Option<ModelCapabilities>,
    ) -> Result<Vec<ProviderModel>, ProviderError> {
        let url = join_path(base, "models");
        let builder = request(&self.http, Method::GET, url, credential);
        let response = self.http.send(builder).await?;
        let status = response.status().as_u16();
        if status >= 400 {
            let now = self.clock.now();
            let rate_limit = (self.rate_limit)(response.headers(), now);
            let wait = (self.retry_after)(response.headers())
                .or_else(|| retry_after(&response, now.into()));
            let body = read_bytes_limit(response, MAX_ERROR_BODY_BYTES)
                .await
                .unwrap_or_default();
            return Err(classify(status, &body, wait, rate_limit));
        }
        let list: Value = read_json_limit(response, MAX_MODEL_LIST_BYTES).await?;
        parse_model_list(&list, capabilities)
    }
}

/// A request to `url` with the secret of `credential`, if it has one, as the bearer token.
fn request(
    http: &HttpClient,
    method: Method,
    url: Url,
    credential: &OpenedCredential,
) -> RequestBuilder {
    let builder = http.request(method, url);
    match &credential.secret {
        Some(secret) if !secret.expose_secret().is_empty() => builder.header(
            header::AUTHORIZATION,
            format!("Bearer {}", secret.expose_secret()),
        ),
        _ => builder,
    }
}

/// Whether an answer is JSON and not an event stream.
fn is_json_response(headers: &header::HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.to_ascii_lowercase().starts_with("application/json"))
}
