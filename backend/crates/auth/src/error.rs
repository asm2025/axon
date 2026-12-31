//! The errors of authentication and of the services. Their messages are fixed text: none quotes a
//! token, a claim or an email.

use std::time::Duration;

use axon_core::{NameError, TeamId};
use axon_data::DataError;

use crate::codes::CodeError;

/// Why a request was not authenticated.
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("unauthenticated")]
    Unauthenticated(Unauthenticated),
    #[error("gateway tokens are not accepted here")]
    GatewayTokenNotAllowed,
    #[error("the account awaits approval")]
    AccountPending,
    #[error("the account is disabled")]
    AccountDisabled,
    /// The caller's gate refused to let a new user be provisioned. The sign-in may be tried again
    /// after `retry_after`.
    #[error("too many sign-ins; try again later")]
    RateLimited { retry_after: Duration },
    /// The database or the identity provider cannot be reached.
    #[error("authentication is unavailable")]
    Unavailable,
    #[error("authentication failed")]
    Internal(#[source] DataError),
    /// A gateway token could not be hashed. The message is fixed text.
    #[error(transparent)]
    Code(#[from] CodeError),
}

/// What was wrong with a credential. It is for the log: F6 answers them all alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unauthenticated {
    Malformed,
    AlgorithmNotAllowed,
    MissingKid,
    UnknownKey,
    BadSignature,
    WrongIssuer,
    WrongAudience,
    Expired,
    NotYetValid,
    MissingSubject,
    WrongKey,
    UnknownToken,
    WrongMode,
}

/// Why a service refused or failed to do what it was asked.
#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error("the account awaits approval")]
    AccountPending,
    #[error("the account is disabled")]
    AccountDisabled,
    #[error("not allowed")]
    Forbidden,
    #[error("not found")]
    NotFound,
    #[error("the change conflicts with what exists")]
    Conflict,
    #[error("the deployment must keep an active admin")]
    LastAdmin,
    #[error("the team must keep an active owner")]
    LastTeamOwner,
    #[error("a team would have no active owner")]
    SoleTeamOwner { teams: Vec<TeamId> },
    #[error("too many gateway tokens")]
    TokenLimitReached,
    /// The input was refused. The message is fixed text.
    #[error("{0}")]
    Validation(&'static str),
    #[error("the invite is not valid")]
    InviteInvalid,
    /// What was to be locked kept changing; the same request can succeed later.
    #[error("busy; try again")]
    Busy,
    #[error("the service is unavailable")]
    Unavailable,
    #[error("the request failed")]
    Internal(#[source] DataError),
    #[error(transparent)]
    Code(#[from] CodeError),
}

impl From<DataError> for AuthError {
    fn from(error: DataError) -> Self {
        // Authentication locks no team, so `LockContended` is a fault like any other here.
        if error.is_unavailable() {
            Self::Unavailable
        } else {
            Self::Internal(error)
        }
    }
}

impl From<DataError> for ServiceError {
    fn from(error: DataError) -> Self {
        match error {
            DataError::LockContended => Self::Busy,
            error if error.is_unavailable() => Self::Unavailable,
            error => Self::Internal(error),
        }
    }
}

impl From<NameError> for ServiceError {
    fn from(error: NameError) -> Self {
        Self::Validation(error.reason())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_does_not_say_it_is_early() {
        // The outage may come long after start, so the text must not say "yet".
        assert_eq!(
            AuthError::Unavailable.to_string(),
            "authentication is unavailable"
        );
        assert_eq!(
            ServiceError::Unavailable.to_string(),
            "the service is unavailable"
        );
    }

    #[test]
    fn a_rate_limit_says_nothing_about_who() {
        let limited = AuthError::RateLimited {
            retry_after: Duration::from_secs(7),
        };

        assert_eq!(limited.to_string(), "too many sign-ins; try again later");
    }

    #[test]
    fn lock_contended_is_busy() {
        assert!(matches!(
            ServiceError::from(DataError::LockContended),
            ServiceError::Busy
        ));
        // The auth path never locks teams.
        assert!(matches!(
            AuthError::from(DataError::LockContended),
            AuthError::Internal(DataError::LockContended)
        ));
    }

    #[test]
    fn an_unavailable_database_is_unavailable() {
        assert!(matches!(
            ServiceError::from(DataError::ConnectTimeout),
            ServiceError::Unavailable
        ));
        assert!(matches!(
            AuthError::from(DataError::ConnectTimeout),
            AuthError::Unavailable
        ));
    }

    #[test]
    fn any_other_data_error_is_internal() {
        assert!(matches!(
            ServiceError::from(DataError::NoDatabaseName),
            ServiceError::Internal(DataError::NoDatabaseName)
        ));
        assert!(matches!(
            AuthError::from(DataError::NoDatabaseName),
            AuthError::Internal(DataError::NoDatabaseName)
        ));
    }
}
