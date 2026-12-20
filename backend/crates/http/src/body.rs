//! Reading response bodies. `reqwest`'s own readers put the unredacted URL into their errors, so
//! `clippy.toml` disallows them and these are the way to a body.

use encoding_rs::{Encoding, UTF_8};
use serde::de::DeserializeOwned;

use crate::header::CONTENT_TYPE;
use crate::{HttpError, Response, redact_url};

/// The largest response body [`read_bytes`], [`read_json`] and [`read_text`] accept, in bytes.
pub const MAX_BODY_BYTES: usize = 1024 * 1024;

/// The whole body of `response`.
///
/// # Errors
///
/// Returns `HttpError::Timeout` when the body does not arrive in time, `HttpError::Request` when it
/// cannot be read, and `HttpError::TooLarge` when it is longer than [`MAX_BODY_BYTES`].
pub async fn read_bytes(mut response: Response) -> Result<Vec<u8>, HttpError> {
    let url = redact_url(response.url());
    let limit = u64::try_from(MAX_BODY_BYTES).unwrap_or(u64::MAX);
    if response
        .content_length()
        .is_some_and(|length| length > limit)
    {
        return Err(HttpError::TooLarge {
            url,
            limit: MAX_BODY_BYTES,
        });
    }
    let mut body = Vec::new();
    loop {
        #[expect(
            clippy::disallowed_methods,
            reason = "the error is mapped to one with a redacted URL"
        )]
        let chunk = response
            .chunk()
            .await
            .map_err(|error| HttpError::transport(url.clone(), error))?;
        let Some(chunk) = chunk else {
            return Ok(body);
        };
        if body.len().saturating_add(chunk.len()) > MAX_BODY_BYTES {
            return Err(HttpError::TooLarge {
                url,
                limit: MAX_BODY_BYTES,
            });
        }
        body.extend_from_slice(&chunk);
    }
}

/// The whole body of `response` as text, in the charset its `Content-Type` names, or UTF-8.
///
/// # Errors
///
/// Returns the errors of [`read_bytes`].
pub async fn read_text(response: Response) -> Result<String, HttpError> {
    let encoding = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(charset_of)
        .and_then(|charset| Encoding::for_label(charset.as_bytes()))
        .unwrap_or(UTF_8);
    let body = read_bytes(response).await?;
    let (text, _, _) = encoding.decode(&body);
    Ok(text.into_owned())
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
