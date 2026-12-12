//! Reading response bodies. `reqwest`'s own readers put the unredacted URL into their errors, so
//! `clippy.toml` disallows them and these are the way to a body.

use serde::de::DeserializeOwned;

use crate::{HttpError, Response, redact_url};

/// The whole body of `response`.
///
/// # Errors
///
/// Returns `HttpError::Timeout` when the body does not arrive in time, and `HttpError::Request` when
/// it cannot be read.
pub async fn read_bytes(response: Response) -> Result<Vec<u8>, HttpError> {
    let url = redact_url(response.url());
    #[expect(
        clippy::disallowed_methods,
        reason = "the error is mapped to one with a redacted URL"
    )]
    let body = response.bytes().await;
    body.map(Vec::from)
        .map_err(|error| HttpError::transport(url, error))
}

/// The whole body of `response` as text, in the charset its `Content-Type` names, or UTF-8.
///
/// # Errors
///
/// Returns the errors of `read_bytes`.
pub async fn read_text(response: Response) -> Result<String, HttpError> {
    let url = redact_url(response.url());
    #[expect(
        clippy::disallowed_methods,
        reason = "the error is mapped to one with a redacted URL"
    )]
    let text = response.text().await;
    text.map_err(|error| HttpError::transport(url, error))
}

/// The body of `response`, decoded from JSON.
///
/// # Errors
///
/// Returns the errors of `read_bytes`, and `HttpError::Decode`, classed `Permanent`, when the body
/// is not the JSON of a `T`. That error keeps only the position: the decoder's message quotes the
/// value it rejected, which in a token response is a token.
pub async fn read_json<T: DeserializeOwned>(response: Response) -> Result<T, HttpError> {
    let url = redact_url(response.url());
    let body = read_bytes(response).await?;
    serde_json::from_slice(&body).map_err(|error| HttpError::Decode {
        url,
        line: error.line(),
        column: error.column(),
    })
}
