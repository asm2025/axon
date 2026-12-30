//! Why building a client or sending a request failed, and whether trying again can help.

use std::error::Error;
use std::fmt;
use std::io;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::address::{AddressRefusal, AddressRefusedError};
use crate::header::{HeaderValue, RETRY_AFTER};
use crate::{Method, RedactedUrl, Response, StatusCode, redact_url};

/// A `reqwest::Error` shared behind an `Arc`, so [`HttpError`] and [`BuildError`] can be cloned.
/// It prints as the error it holds and exposes it through `Deref`.
#[derive(Clone)]
pub struct HttpSource(Arc<reqwest::Error>);

impl HttpSource {
    fn new(error: reqwest::Error) -> Self {
        Self(Arc::new(error))
    }
}

impl From<reqwest::Error> for HttpSource {
    fn from(error: reqwest::Error) -> Self {
        Self::new(error)
    }
}

impl fmt::Debug for HttpSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

impl fmt::Display for HttpSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl Error for HttpSource {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.0.source()
    }
}

impl Deref for HttpSource {
    type Target = reqwest::Error;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Why `HttpClient::new` failed.
#[derive(Clone, Debug, thiserror::Error)]
pub enum BuildError {
    #[error("cannot read CA file {path}: {reason}")]
    CaFile { path: PathBuf, reason: String },
    #[error("CA file {path} holds no PEM certificate")]
    CaFileEmpty { path: PathBuf },
    #[error(
        "no trusted root certificates: the platform store is empty and no extra CA file is set"
    )]
    NoRootCertificates,
    #[error("cannot set up TLS")]
    Tls(#[from] rustls::Error),
    #[error("cannot build the HTTP client")]
    Client(#[source] HttpSource),
    #[error("the host rate limit has a zero period or a sub-nanosecond interval")]
    InvalidRateLimit,
}

/// Whether a failed request is worth sending again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorClass {
    /// The same request may succeed later.
    Transient,
    /// The server asks for fewer requests, and may say how long to wait.
    RateLimited { retry_after: Option<Duration> },
    /// Sending the same request again fails the same way.
    Permanent,
}

/// Why a request failed. A stored `reqwest::Error` has no URL, which its `Display` would print
/// unredacted.
#[derive(Clone, Debug, thiserror::Error)]
pub enum HttpError {
    #[error("request to {url} timed out")]
    Timeout {
        url: RedactedUrl,
        #[source]
        source: Option<HttpSource>,
    },
    #[error("cannot connect to {url}")]
    Connect {
        url: RedactedUrl,
        source: HttpSource,
    },
    #[error("{url} answered {status}")]
    Status {
        url: RedactedUrl,
        status: StatusCode,
        retry_after: Option<Duration>,
    },
    #[error("request to {url} failed")]
    Request {
        url: RedactedUrl,
        source: HttpSource,
    },
    /// The body is not the JSON expected. Only the position is kept: the decoder's own message
    /// quotes the value it rejected.
    #[error("the body from {url} is not the JSON expected (line {line}, column {column})")]
    Decode {
        url: RedactedUrl,
        line: usize,
        column: usize,
    },
    /// The body is longer than the limit of [`read_bytes`](crate::read_bytes).
    #[error("the body from {url} is larger than {limit} bytes")]
    TooLarge { url: RedactedUrl, limit: usize },
    #[error("an SSE event from {url} is larger than {limit} bytes")]
    SseEventTooLarge { url: RedactedUrl, limit: usize },
    #[error("the address of {url} is refused: {reason}")]
    AddressRefused {
        url: RedactedUrl,
        reason: AddressRefusal,
    },
    #[error("invalid request")]
    InvalidRequest { source: HttpSource },
    #[error("{method} requests are not idempotent and are never retried")]
    RetryNotAllowed { method: Method },
}

impl HttpError {
    /// Whether the request is worth sending again.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            // A failed TLS handshake, such as an untrusted or expired certificate, fails again.
            Self::Connect { source, .. } if is_tls_failure(source) => ErrorClass::Permanent,
            Self::Timeout { .. } | Self::Connect { .. } => ErrorClass::Transient,
            Self::Status {
                status,
                retry_after,
                ..
            } => status_class(*status, *retry_after),
            Self::Request { source, .. }
                if source.is_request() || source.is_body() || body_was_cut_short(source) =>
            {
                ErrorClass::Transient
            }
            Self::Request { .. }
            | Self::Decode { .. }
            | Self::TooLarge { .. }
            | Self::SseEventTooLarge { .. }
            | Self::AddressRefused { .. }
            | Self::InvalidRequest { .. }
            | Self::RetryNotAllowed { .. } => ErrorClass::Permanent,
        }
    }

    /// The error for a request to `url` that got no response.
    pub(crate) fn transport(url: RedactedUrl, source: reqwest::Error) -> Self {
        let source = HttpSource::from(source.without_url());
        if let Some(refusal) =
            causes(&source).find_map(|cause| cause.downcast_ref::<AddressRefusedError>())
        {
            return Self::AddressRefused {
                url,
                reason: refusal.0,
            };
        }
        if source.is_timeout() {
            Self::Timeout {
                url,
                source: Some(source),
            }
        } else if source.is_connect() {
            Self::Connect { url, source }
        } else {
            Self::Request { url, source }
        }
    }
}

/// `error` and the errors behind it, outermost first: each one's source, and what an `io::Error`
/// wraps, which its `source` skips.
fn causes<'a>(error: &'a (dyn Error + 'static)) -> impl Iterator<Item = &'a (dyn Error + 'static)> {
    std::iter::successors(Some(error), |&error| {
        match error.downcast_ref::<io::Error>() {
            Some(io) => io.get_ref().map(|inner| inner as &(dyn Error + 'static)),
            None => error.source(),
        }
    })
}

fn is_tls_failure(error: &reqwest::Error) -> bool {
    causes(error).any(<dyn Error>::is::<rustls::Error>)
}

/// Whether reading the body failed on the connection. A body reader of `reqwest` reports that as a
/// decode error around the body error.
fn body_was_cut_short(error: &reqwest::Error) -> bool {
    causes(error)
        .skip(1)
        .any(|cause| cause.downcast_ref().is_some_and(reqwest::Error::is_body))
}

/// Whether a request answered with `status` is worth sending again.
pub(crate) fn status_class(status: StatusCode, retry_after: Option<Duration>) -> ErrorClass {
    match status {
        StatusCode::TOO_MANY_REQUESTS => ErrorClass::RateLimited { retry_after },
        StatusCode::REQUEST_TIMEOUT
        | StatusCode::INTERNAL_SERVER_ERROR
        | StatusCode::BAD_GATEWAY
        | StatusCode::SERVICE_UNAVAILABLE
        | StatusCode::GATEWAY_TIMEOUT => ErrorClass::Transient,
        _ => ErrorClass::Permanent,
    }
}

/// The wait the `Retry-After` header of `response` asks for, counted from `now`.
#[must_use]
pub fn retry_after(response: &Response, now: SystemTime) -> Option<Duration> {
    response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| parse_retry_after(value, now))
}

/// Turns a 4xx or 5xx response into `HttpError::Status`; any other response is returned as it is.
///
/// # Errors
///
/// Returns `HttpError::Status` for a status of 400 or above.
pub fn error_for_status(response: Response) -> Result<Response, HttpError> {
    let status = response.status();
    if status.as_u16() < 400 {
        return Ok(response);
    }
    Err(HttpError::Status {
        url: redact_url(response.url()),
        status,
        retry_after: retry_after(&response, SystemTime::now()),
    })
}

/// The wait a `Retry-After` value asks for: whole seconds, or the time from `now` to an HTTP date.
pub(crate) fn parse_retry_after(value: &HeaderValue, now: SystemTime) -> Option<Duration> {
    let text = value.to_str().ok()?;
    // `u64::from_str` alone would also take a leading `+`.
    if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) {
        // Only too many digits can fail, and they ask for longer than any caller waits.
        return Some(Duration::from_secs(text.parse().unwrap_or(u64::MAX)));
    }
    let date = httpdate::parse_http_date(text).ok()?;
    Some(date.duration_since(now).unwrap_or(Duration::ZERO))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::header::HeaderValue;
    use crate::{Method, StatusCode, Url, redact_url};

    fn class_of(status: u16, retry_after: Option<Duration>) -> ErrorClass {
        HttpError::Status {
            url: redact_url(&Url::parse("https://h.example/").unwrap()),
            status: StatusCode::from_u16(status).unwrap(),
            retry_after,
        }
        .class()
    }

    #[test]
    fn status_classes() {
        for status in [400, 401, 404, 501] {
            assert_eq!(class_of(status, None), ErrorClass::Permanent, "{status}");
        }
        for status in [408, 500, 502, 503, 504] {
            assert_eq!(class_of(status, None), ErrorClass::Transient, "{status}");
        }
        let retry_after = Some(Duration::from_secs(7));
        assert_eq!(
            class_of(429, retry_after),
            ErrorClass::RateLimited { retry_after }
        );
    }

    #[test]
    fn a_refused_retry_is_permanent_and_names_the_method() {
        let error = HttpError::RetryNotAllowed {
            method: Method::POST,
        };
        assert_eq!(error.class(), ErrorClass::Permanent);
        assert_eq!(
            error.to_string(),
            "POST requests are not idempotent and are never retried"
        );
    }

    #[test]
    fn retry_after_of_more_seconds_than_a_u64_holds_is_a_very_long_wait() {
        let value = HeaderValue::from_static("99999999999999999999999");
        assert_eq!(
            parse_retry_after(&value, SystemTime::UNIX_EPOCH),
            Some(Duration::from_secs(u64::MAX))
        );
    }

    #[test]
    fn retry_after_parses_seconds_and_http_dates() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        let parse = |text: &str| parse_retry_after(&HeaderValue::from_str(text).unwrap(), now);
        let half_minute = Duration::from_secs(30);
        assert_eq!(parse("7"), Some(Duration::from_secs(7)));
        assert_eq!(
            parse(&httpdate::fmt_http_date(now + half_minute)),
            Some(half_minute)
        );
        assert_eq!(
            parse(&httpdate::fmt_http_date(now - half_minute)),
            Some(Duration::ZERO)
        );
        for text in ["soon", "-1", "+7", "1.5", ""] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }
}
