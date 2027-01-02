//! What the provider crates share of their HTTP calls.

use axon_core::gateway::Content;
use axon_http::{HttpClient, HttpError, Method, RequestBuilder, Url, header};
use secrecy::ExposeSecret as _;

use crate::provider::{OpenedCredential, ProviderError};

/// The most bytes of an error answer that a provider crate reads.
pub const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;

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

/// A request to `url` with the secret of `credential`, if it has one, as the bearer token.
pub fn request(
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
#[must_use]
pub fn is_json_response(headers: &header::HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.to_ascii_lowercase().starts_with("application/json"))
}
