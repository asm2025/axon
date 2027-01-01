//! The errors of the router services. Their messages are fixed text: none quotes a secret, a hint,
//! a label or a provider message.

use std::error::Error;
use std::time::Duration;

use axon_core::NameError;
use axon_data::DataError;
use axon_keys::KeysError;

/// Why a router service refused or failed to do what it was asked.
#[derive(Debug, thiserror::Error)]
pub enum RouterError {
    /// The acting account is awaiting approval.
    #[error("the account awaits approval")]
    AccountPending,
    /// The acting account is disabled.
    #[error("the account is disabled")]
    AccountDisabled,
    /// The acting account may not do this.
    #[error("not allowed")]
    Forbidden,
    /// The key, provider, team or account does not exist.
    #[error("not found")]
    NotFound,
    /// A write named a revision other than the key's current one.
    #[error("the change conflicts with what exists")]
    Conflict,
    /// The input was refused. The message is fixed text.
    #[error("{0}")]
    Validation(&'static str),
    /// What was to be locked kept changing; the same request can succeed later.
    #[error("busy; try again")]
    Busy,
    /// The database cannot be reached.
    #[error("the service is unavailable")]
    Unavailable,
    /// The provider refused the key.
    #[error("the provider refused the key")]
    ProviderAuthFailed,
    /// The provider request failed.
    #[error("the provider request failed")]
    ProviderFailed,
    /// The provider did not answer in time.
    #[error("the provider timed out")]
    ProviderTimeout,
    /// The provider rate limited the call.
    #[error("the provider rate limited the call")]
    RateLimited {
        /// The wait the provider asked for.
        retry_after: Option<Duration>,
    },
    /// Any other failure.
    #[error("the request failed")]
    Internal(#[source] Box<dyn Error + Send + Sync>),
}

impl From<KeysError> for RouterError {
    fn from(error: KeysError) -> Self {
        match error {
            KeysError::AccountPending => Self::AccountPending,
            KeysError::AccountDisabled => Self::AccountDisabled,
            KeysError::Forbidden => Self::Forbidden,
            KeysError::NotFound => Self::NotFound,
            KeysError::Conflict => Self::Conflict,
            KeysError::Validation(text) => Self::Validation(text),
            KeysError::Busy => Self::Busy,
            KeysError::Unavailable => Self::Unavailable,
            error @ (KeysError::Crypto(_) | KeysError::Internal(_)) => {
                Self::Internal(Box::new(error))
            }
        }
    }
}

impl From<DataError> for RouterError {
    fn from(error: DataError) -> Self {
        match error {
            DataError::LockContended => Self::Busy,
            error if error.is_unavailable() => Self::Unavailable,
            error => Self::Internal(Box::new(error)),
        }
    }
}

impl From<NameError> for RouterError {
    fn from(error: NameError) -> Self {
        Self::Validation(error.reason())
    }
}
