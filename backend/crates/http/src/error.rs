//! Why building a client or sending a request failed, and whether trying again can help.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use crate::header::{HeaderValue, RETRY_AFTER};
use crate::{Method, RedactedUrl, Response, StatusCode, redact_url};

/// Why `HttpClient::new` failed.
#[derive(Debug, thiserror::Error)]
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
    Client(#[source] reqwest::Error),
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
#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("request to {url} timed out")]
    Timeout {
        url: RedactedUrl,
        source: reqwest::Error,
    },
    #[error("cannot connect to {url}")]
    Connect {
        url: RedactedUrl,
        source: reqwest::Error,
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
        source: reqwest::Error,
    },
    #[error("invalid request")]
    InvalidRequest { source: reqwest::Error },
    #[error("{method} requests are not idempotent and are never retried")]
    RetryNotAllowed { method: Method },
}

impl HttpError {
    /// Whether the request is worth sending again.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::Timeout { .. } | Self::Connect { .. } => ErrorClass::Transient,
            Self::Status {
                status,
                retry_after,
                ..
            } => status_class(*status, *retry_after),
            Self::Request { source, .. } if source.is_request() || source.is_body() => {
                ErrorClass::Transient
            }
            Self::Request { .. } | Self::InvalidRequest { .. } | Self::RetryNotAllowed { .. } => {
                ErrorClass::Permanent
            }
        }
    }

    /// The error for a request to `url` that got no response.
    pub(crate) fn transport(url: RedactedUrl, source: reqwest::Error) -> Self {
        let source = source.without_url();
        if source.is_timeout() {
            Self::Timeout { url, source }
        } else if source.is_connect() {
            Self::Connect { url, source }
        } else {
            Self::Request { url, source }
        }
    }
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
pub(crate) fn retry_after(response: &Response, now: SystemTime) -> Option<Duration> {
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
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        return text.parse().ok().map(Duration::from_secs);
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
