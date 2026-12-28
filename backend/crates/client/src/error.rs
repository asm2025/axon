//! The errors of the client: why a call or a sign-in failed, the API's problem documents and the
//! identity provider's OAuth errors.

use std::error::Error as StdError;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axon_core::wire::{ErrorCode, Problem};
use axon_http::header::CONTENT_TYPE;
use axon_http::{BuildError, HttpError, RedactedUrl, Response, StatusCode, read_json, retry_after};

use crate::store::StoreError;

/// The media type of a problem document (RFC 9457), without parameters.
const PROBLEM_JSON: &str = "application/problem+json";

/// Which client signs in. The server stores a client id for each kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientKind {
    /// The command line client.
    Cli,
    /// The mobile and desktop app.
    App,
}

impl fmt::Display for ClientKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Cli => "cli",
            Self::App => "app",
        })
    }
}

/// A non-2xx answer whose body was an `application/problem+json` document.
#[derive(Clone, Debug, PartialEq)]
pub struct ApiError {
    /// The HTTP status of the response.
    pub status: StatusCode,
    /// The problem document.
    pub problem: Problem,
    /// The wait the `Retry-After` header asked for, if any.
    pub retry_after: Option<Duration>,
}

impl ApiError {
    /// The stable, machine-readable code of the problem.
    #[must_use]
    pub fn code(&self) -> ErrorCode {
        self.problem.code
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the server answered {}: {}",
            self.status, self.problem.title
        )
    }
}

/// An OAuth error answer from the identity provider. Its `Display` shows only the code, not the
/// provider's description.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the identity provider answered {code}")]
pub struct OAuthError {
    /// The error code, such as `invalid_grant`.
    pub code: String,
    /// The provider's own description, when it gave one.
    pub description: Option<String>,
}

/// Why the loopback redirect receiver failed. Its messages are fixed text and never echo secrets
/// or raw request data.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LoopbackError {
    /// The callback path is not a plain path starting with `/`.
    #[error("the loopback callback path is invalid")]
    InvalidPath,
    /// The loopback listener could not bind.
    #[error("cannot bind the loopback callback listener")]
    Bind,
    /// No matching callback arrived before the deadline.
    #[error("the loopback callback timed out")]
    Timeout,
    /// The callback lacks a required query parameter.
    #[error("the callback is missing the {name} parameter")]
    MissingParameter {
        /// The missing parameter's name.
        name: &'static str,
    },
    /// The loopback receiver could not accept or read a connection.
    #[error("the loopback callback failed")]
    Io,
}

/// Why a client call or a sign-in failed.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum ClientError {
    /// A non-2xx answer with a problem document.
    Api(ApiError),
    /// A non-2xx answer without a problem document: a proxy's page, or a redirect the client does
    /// not follow.
    UnexpectedStatus { status: StatusCode },
    /// The HTTP client could not send the request or read the response.
    Http(HttpError),
    /// The HTTP client could not be built.
    Build(BuildError),
    /// A URL the client refuses to use. The URL is redacted.
    InsecureUrl { url: RedactedUrl },
    /// No session is stored, or a refresh was refused.
    NotSignedIn,
    /// The server's auth mode does not fit this operation.
    UnsupportedAuthMode,
    /// The server's auth config names no client id for this kind of client.
    ClientNotConfigured { kind: ClientKind },
    /// The discovery document names an issuer other than the expected one.
    IssuerMismatch,
    /// The discovery document lacks an endpoint the operation needs.
    MissingEndpoint { name: &'static str },
    /// The identity provider answered an OAuth error.
    OAuth(OAuthError),
    /// The user denied the device sign-in.
    DeviceDenied,
    /// The device sign-in code expired.
    DeviceExpired,
    /// The authorization response carried a state other than the one this sign-in sent.
    StateMismatch,
    /// The random source failed.
    Random,
    /// The token store failed.
    Store(StoreError),
    /// The loopback redirect receiver failed.
    Loopback(LoopbackError),
    /// A request body or query value cannot be encoded, or a request path cannot be joined to the
    /// base URL. The message names no value.
    Encode,
    /// A refresh that another call ran failed with the wrapped error.
    RefreshFailed(Arc<ClientError>),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Api(error) => fmt::Display::fmt(error, f),
            Self::UnexpectedStatus { status } => write!(f, "the server answered {status}"),
            Self::Http(error) => fmt::Display::fmt(error, f),
            Self::Build(error) => fmt::Display::fmt(error, f),
            Self::InsecureUrl { url } => write!(
                f,
                "{url} is not an https or loopback URL without credentials, query or fragment"
            ),
            Self::NotSignedIn => f.write_str("not signed in"),
            Self::UnsupportedAuthMode => f.write_str("the server's auth mode is not supported"),
            Self::ClientNotConfigured { kind } => {
                write!(f, "the server has no {kind} client id configured")
            }
            Self::IssuerMismatch => {
                f.write_str("the identity provider's issuer does not match the expected issuer")
            }
            Self::MissingEndpoint { name } => write!(f, "the discovery document has no {name}"),
            Self::OAuth(error) => fmt::Display::fmt(error, f),
            Self::DeviceDenied => f.write_str("the sign-in was denied"),
            Self::DeviceExpired => f.write_str("the sign-in code expired"),
            Self::StateMismatch => {
                f.write_str("the authorization response does not match this sign-in")
            }
            Self::Random => f.write_str("cannot read random bytes"),
            Self::Store(error) => fmt::Display::fmt(error, f),
            Self::Loopback(error) => fmt::Display::fmt(error, f),
            Self::Encode => f.write_str("the request cannot be encoded"),
            Self::RefreshFailed(error) => write!(f, "the token refresh failed: {error}"),
        }
    }
}

impl StdError for ClientError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Http(error) => Some(error),
            Self::Build(error) => Some(error),
            Self::Store(error) => Some(error),
            Self::Loopback(error) => Some(error),
            // The `#[source]` attribute of a derived `Error` would pick `Arc<ClientError>`, which
            // implements `Error` itself; the source is the error inside the `Arc`.
            Self::RefreshFailed(error) => Some(&**error),
            Self::Api(_)
            | Self::UnexpectedStatus { .. }
            | Self::InsecureUrl { .. }
            | Self::NotSignedIn
            | Self::UnsupportedAuthMode
            | Self::ClientNotConfigured { .. }
            | Self::IssuerMismatch
            | Self::MissingEndpoint { .. }
            | Self::OAuth(_)
            | Self::DeviceDenied
            | Self::DeviceExpired
            | Self::StateMismatch
            | Self::Random
            | Self::Encode => None,
        }
    }
}

impl From<HttpError> for ClientError {
    fn from(error: HttpError) -> Self {
        Self::Http(error)
    }
}

impl From<BuildError> for ClientError {
    fn from(error: BuildError) -> Self {
        Self::Build(error)
    }
}

impl From<StoreError> for ClientError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<LoopbackError> for ClientError {
    fn from(error: LoopbackError) -> Self {
        Self::Loopback(error)
    }
}

impl ClientError {
    /// The problem code of an API answer, looking through [`ClientError::RefreshFailed`]. Other
    /// errors have no code.
    #[must_use]
    pub fn code(&self) -> Option<ErrorCode> {
        match self {
            Self::Api(error) => Some(error.code()),
            Self::RefreshFailed(error) => error.code(),
            _ => None,
        }
    }

    /// A network failure, a 429 or a 5xx, also inside [`RefreshFailed`]: the session may still be
    /// good.
    #[must_use]
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Http(_) => true,
            Self::Api(api) => {
                api.status == StatusCode::TOO_MANY_REQUESTS || api.status.is_server_error()
            }
            Self::UnexpectedStatus { status } => {
                *status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
            }
            Self::RefreshFailed(inner) => inner.is_transient(),
            _ => false,
        }
    }
}

/// The error for a response with a non-2xx status: a problem document when the media type and the
/// body say so, and [`ClientError::UnexpectedStatus`] otherwise. The body of a response that is not
/// a problem document is not read.
pub(crate) async fn response_error(response: Response) -> ClientError {
    let status = response.status();
    if !is_problem_json(&response) {
        return ClientError::UnexpectedStatus { status };
    }
    let wait = retry_after(&response, SystemTime::now());
    match read_json::<Problem>(response).await {
        Ok(problem) => ClientError::Api(ApiError {
            status,
            problem,
            retry_after: wait,
        }),
        Err(HttpError::Decode { .. }) => ClientError::UnexpectedStatus { status },
        Err(error) => ClientError::Http(error),
    }
}

/// Whether `response` declares the media type `application/problem+json`, compared without
/// parameters and ignoring ASCII case.
fn is_problem_json(response: &Response) -> bool {
    response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|media| media.trim().eq_ignore_ascii_case(PROBLEM_JSON))
}
