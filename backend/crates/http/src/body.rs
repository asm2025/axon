//! Reading response bodies. `reqwest`'s own readers put the unredacted URL into their errors, so
//! `clippy.toml` disallows them and these are the way to a body.

use bytes::Bytes;
use encoding_rs::{Encoding, UTF_8};
use serde::de::DeserializeOwned;

use crate::header::{CONTENT_TYPE, HeaderMap};
use crate::stream::BodyStream;
use crate::{HttpError, RedactedUrl, Response, redact_url};

/// The largest response body [`read_bytes`], [`read_json`] and [`read_text`] accept, in bytes.
pub const MAX_BODY_BYTES: usize = 1024 * 1024;

/// The next raw chunk of `response`, with `clippy::disallowed_methods` allowed in this one place.
pub(crate) async fn next_raw_chunk(
    response: &mut Response,
    url: &RedactedUrl,
) -> Result<Option<Bytes>, HttpError> {
    #[expect(
        clippy::disallowed_methods,
        reason = "the error is mapped to one with a redacted URL"
    )]
    response
        .chunk()
        .await
        .map_err(|error| HttpError::transport(url.clone(), error))
}

/// The whole body of `response`.
///
/// # Errors
///
/// Returns `HttpError::Timeout` when the body does not arrive in time, `HttpError::Request` when it
/// cannot be read, and `HttpError::TooLarge` when it is longer than [`MAX_BODY_BYTES`].
pub async fn read_bytes(response: Response) -> Result<Vec<u8>, HttpError> {
    read_bytes_limit(response, MAX_BODY_BYTES).await
}

/// The whole body of `response`, at most `max_bytes`.
///
/// # Errors
///
/// Returns the errors of [`read_bytes`], with `max_bytes` as the limit of `TooLarge`.
pub async fn read_bytes_limit(response: Response, max_bytes: usize) -> Result<Vec<u8>, HttpError> {
    BodyStream::new(response).read_to_end(max_bytes).await
}

/// The whole body of `response` as text, in the charset its `Content-Type` names, or UTF-8.
///
/// # Errors
///
/// Returns the errors of [`read_bytes`].
pub async fn read_text(response: Response) -> Result<String, HttpError> {
    read_text_limit(response, MAX_BODY_BYTES).await
}

/// The whole body of `response` as text, at most `max_bytes`.
///
/// # Errors
///
/// Returns the errors of [`read_bytes_limit`].
pub async fn read_text_limit(response: Response, max_bytes: usize) -> Result<String, HttpError> {
    let encoding = encoding_of(response.headers());
    let body = read_bytes_limit(response, max_bytes).await?;
    let (text, _, _) = encoding.decode(&body);
    Ok(text.into_owned())
}

/// The encoding the `Content-Type` header names, or UTF-8.
pub(crate) fn encoding_of(headers: &HeaderMap) -> &'static Encoding {
    headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(charset_of)
        .and_then(|charset| Encoding::for_label(charset.as_bytes()))
        .unwrap_or(UTF_8)
}

/// The `charset` parameter of a `Content-Type` value, if it names one.
fn charset_of(content_type: &str) -> Option<&str> {
    content_type.split(';').skip(1).find_map(|parameter| {
        let (name, value) = parameter.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case("charset")
            .then(|| value.trim().trim_matches('"'))
    })
}

/// The body of `response`, decoded from JSON.
///
/// # Errors
///
/// Returns the errors of [`read_bytes`], and `HttpError::Decode`, classed `Permanent`, when the body
/// is not the JSON of a `T`. That error keeps only the position: the decoder's message quotes the
/// value it rejected, which in a token response is a token.
pub async fn read_json<T: DeserializeOwned>(response: Response) -> Result<T, HttpError> {
    read_json_limit(response, MAX_BODY_BYTES).await
}

/// The body of `response`, decoded from JSON, at most `max_bytes`.
///
/// # Errors
///
/// Returns the errors of [`read_bytes_limit`], and `HttpError::Decode`.
pub async fn read_json_limit<T: DeserializeOwned>(
    response: Response,
    max_bytes: usize,
) -> Result<T, HttpError> {
    let url = redact_url(response.url());
    let body = read_bytes_limit(response, max_bytes).await?;
    decode_json(&body, url)
}

/// The JSON body `body` of a response from `url`, keeping only the position of a decode error.
pub(crate) fn decode_json<T: DeserializeOwned>(
    body: &[u8],
    url: RedactedUrl,
) -> Result<T, HttpError> {
    serde_json::from_slice(body).map_err(|error| HttpError::Decode {
        url,
        line: error.line(),
        column: error.column(),
    })
}
