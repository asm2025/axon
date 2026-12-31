//! The errors of the key store. Their messages are fixed text: none quotes a secret, a hint or a
//! label.

use axon_crypto::CryptoError;
use axon_data::DataError;

/// Why the key store refused or failed to do what it was asked.
#[derive(Debug, thiserror::Error)]
pub enum KeysError {
    /// The acting account is awaiting approval.
    #[error("the account awaits approval")]
    AccountPending,
    /// The acting account is disabled.
    #[error("the account is disabled")]
    AccountDisabled,
    /// The acting account is not an owner of the team.
    #[error("not allowed")]
    Forbidden,
    /// The key, team or account does not exist in the scope.
    #[error("not found")]
    NotFound,
    /// A write named a revision other than the key's current one.
    #[error("the change conflicts with what exists")]
    Conflict,
    /// The input was refused. The message is fixed text.
    #[error("{0}")]
    Validation(&'static str),
    /// A secret could not be sealed or opened.
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    /// What was to be locked kept changing; the same request can succeed later.
    #[error("busy; try again")]
    Busy,
    /// The database cannot be reached.
    #[error("the service is unavailable")]
    Unavailable,
    /// Any other database failure.
    #[error("the request failed")]
    Internal(#[source] DataError),
}

impl From<DataError> for KeysError {
    fn from(error: DataError) -> Self {
        match error {
            DataError::LockContended => Self::Busy,
            error if error.is_unavailable() => Self::Unavailable,
            error => Self::Internal(error),
        }
    }
}
