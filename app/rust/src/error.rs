//! The error type that crosses the bridge and the storage failure type.

use axon_client::storage::ServerUrlError;
use axon_client::{ClientError, LoopbackError};
use axon_core::wire::ErrorCode;

/// Why a secure-storage callback failed. Its messages are fixed text; Dart's exception text is
/// never kept, because it could carry a stored value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StorageError {
    /// The value could not be read.
    #[error("the secure storage could not be read")]
    Get,
    /// The value could not be written.
    #[error("the secure storage could not be written")]
    Set,
    /// The value could not be deleted.
    #[error("the secure storage could not be updated")]
    Delete,
    /// The storage lock could not be taken.
    #[error("the secure storage could not be locked")]
    Lock,
    /// The value passed to the callback was not valid UTF-8.
    #[error("the secure storage value is not UTF-8")]
    Encode,
}

/// The kind of an [`ApiError`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApiErrorKind {
    /// The server answered with a problem document.
    Problem,
    /// The server answered with a non-2xx status and no problem document.
    UnexpectedStatus,
    /// The request could not be sent or the client could not be built.
    Network,
    /// The server URL failed the client's URL rule.
    InvalidUrl,
    /// No session is stored, or the refresh was refused.
    NotSignedIn,
    /// The secure storage or its lock failed.
    Storage,
    /// A desktop wait was canceled, or its pending operation was gone.
    Canceled,
    /// The loopback callback timed out.
    Timeout,
    /// The identity provider or its response failed the sign-in or sign-out check.
    SignIn,
    /// A local failure or an error this build does not know.
    Internal,
}

/// The one error type returned by the bridge. Its text never contains a secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiError {
    /// The kind of failure.
    pub kind: ApiErrorKind,
    /// The problem code, when the server sent one.
    pub code: Option<ErrorCode>,
    /// The server's problem title or fixed text.
    pub title: String,
    /// The server's fixed detail text, when it sent one.
    pub detail: Option<String>,
    /// The request id of a problem, when the server sent one.
    pub request_id: Option<String>,
    /// The HTTP status, when there was a response.
    pub status: Option<u16>,
    /// The wait a `Retry-After` header asked for, in seconds.
    pub retry_after_secs: Option<u64>,
    /// The teams named by a `sole_team_owner` problem.
    pub teams: Option<Vec<String>>,
}

impl ApiError {
    /// A fixed-text error of `kind`.
    pub(crate) fn fixed(kind: ApiErrorKind, title: impl Into<String>) -> Self {
        Self {
            kind,
            code: None,
            title: title.into(),
            detail: None,
            request_id: None,
            status: None,
            retry_after_secs: None,
            teams: None,
        }
    }

    /// The error of a canceled desktop wait or an unknown pending id.
    pub(crate) fn canceled() -> Self {
        Self::fixed(ApiErrorKind::Canceled, "the sign-in was canceled")
    }

    /// The error of an invalid local input or an unknown mobile pending id.
    pub(crate) fn internal(title: impl Into<String>) -> Self {
        Self::fixed(ApiErrorKind::Internal, title)
    }

    /// The error of a sign-out redirect whose state did not match.
    pub(crate) fn wrong_state() -> Self {
        Self::fixed(
            ApiErrorKind::SignIn,
            "the identity provider's response did not match this sign-in",
        )
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.title)
    }
}

impl std::error::Error for ApiError {}

impl From<ClientError> for ApiError {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Api(api) => Self {
                kind: ApiErrorKind::Problem,
                code: Some(api.problem.code),
                title: api.problem.title,
                detail: api.problem.detail,
                request_id: api.problem.request_id,
                status: Some(u16::from(api.status)),
                retry_after_secs: api.retry_after.map(|wait| wait.as_secs()),
                teams: api
                    .problem
                    .teams
                    .map(|teams| teams.into_iter().map(|team| team.to_string()).collect()),
            },
            ClientError::UnexpectedStatus { status } => Self {
                kind: ApiErrorKind::UnexpectedStatus,
                code: None,
                title: format!("the server answered {status}"),
                detail: None,
                request_id: None,
                status: Some(u16::from(status)),
                retry_after_secs: None,
                teams: None,
            },
            ClientError::Http(_) | ClientError::Build(_) => {
                Self::fixed(ApiErrorKind::Network, "the server could not be reached")
            }
            ClientError::InsecureUrl { .. } => {
                Self::fixed(ApiErrorKind::InvalidUrl, "the server URL is not valid")
            }
            ClientError::NotSignedIn => Self::fixed(ApiErrorKind::NotSignedIn, "not signed in"),
            ClientError::Store(_) => {
                Self::fixed(ApiErrorKind::Storage, "the secure storage failed")
            }
            ClientError::Loopback(LoopbackError::Timeout) => {
                Self::fixed(ApiErrorKind::Timeout, "the loopback callback timed out")
            }
            ClientError::OAuth(_) => Self::fixed(
                ApiErrorKind::SignIn,
                "the identity provider refused the sign-in",
            ),
            ClientError::StateMismatch | ClientError::IssuerMismatch => Self::wrong_state(),
            ClientError::UnsupportedAuthMode => Self::fixed(
                ApiErrorKind::SignIn,
                "the server's auth mode is not supported",
            ),
            ClientError::ClientNotConfigured { .. } => Self::fixed(
                ApiErrorKind::SignIn,
                "the server is not configured for this client",
            ),
            ClientError::MissingEndpoint { .. } => Self::fixed(
                ApiErrorKind::SignIn,
                "the identity provider is not configured",
            ),
            ClientError::DeviceDenied => {
                Self::fixed(ApiErrorKind::SignIn, "the sign-in was denied")
            }
            ClientError::DeviceExpired => {
                Self::fixed(ApiErrorKind::SignIn, "the sign-in code expired")
            }
            ClientError::Loopback(_) => {
                Self::fixed(ApiErrorKind::SignIn, "the loopback callback failed")
            }
            ClientError::Random | ClientError::Encode => {
                Self::fixed(ApiErrorKind::Internal, "the operation failed")
            }
            ClientError::RefreshFailed(inner) => Self::from((*inner).clone()),
            _ => Self::fixed(ApiErrorKind::Internal, "the operation failed"),
        }
    }
}

impl From<ServerUrlError> for ApiError {
    fn from(_error: ServerUrlError) -> Self {
        Self::fixed(ApiErrorKind::InvalidUrl, "the server URL is not valid")
    }
}
