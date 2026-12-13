//! How the errors of authentication and of the services become problems.

use std::time::Duration;

use axon_auth::{AuthError, ServiceError};
use axon_core::wire::ErrorCode;

use crate::error::ApiError;

/// What a client waits before it retries after the database or the provider was out of reach.
const UNAVAILABLE_RETRY: Duration = Duration::from_secs(5);

/// What a client waits before it retries after a lock kept changing.
const BUSY_RETRY: Duration = Duration::from_secs(1);

impl From<AuthError> for ApiError {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::Unauthenticated(reason) => {
                // The reason is for the log: the client is told the same thing every time.
                tracing::debug!(?reason, "authentication refused");
                Self::new(ErrorCode::Unauthenticated)
            }
            AuthError::GatewayTokenNotAllowed => Self::new(ErrorCode::GatewayTokenNotAllowed),
            AuthError::AccountPending => Self::new(ErrorCode::AccountPending),
            AuthError::AccountDisabled => Self::new(ErrorCode::AccountDisabled),
            AuthError::RateLimited { retry_after } => {
                Self::new(ErrorCode::RateLimited).with_retry_after(retry_after)
            }
            AuthError::Unavailable => {
                Self::new(ErrorCode::ServiceUnavailable).with_retry_after(UNAVAILABLE_RETRY)
            }
            error @ (AuthError::Internal(_) | AuthError::Code(_)) => Self::internal(error),
        }
    }
}

impl From<ServiceError> for ApiError {
    fn from(error: ServiceError) -> Self {
        match error {
            ServiceError::AccountPending => Self::new(ErrorCode::AccountPending),
            ServiceError::AccountDisabled => Self::new(ErrorCode::AccountDisabled),
            ServiceError::Forbidden => Self::new(ErrorCode::Forbidden),
            ServiceError::NotFound => Self::new(ErrorCode::NotFound),
            ServiceError::Conflict => Self::new(ErrorCode::Conflict),
            ServiceError::LastAdmin => Self::new(ErrorCode::LastAdmin),
            ServiceError::LastTeamOwner => Self::new(ErrorCode::LastTeamOwner),
            ServiceError::SoleTeamOwner { teams } => {
                Self::new(ErrorCode::SoleTeamOwner).with_teams(teams)
            }
            ServiceError::TokenLimitReached => Self::new(ErrorCode::TokenLimitReached),
            ServiceError::Validation(text) => {
                Self::new(ErrorCode::ValidationFailed).with_detail(text)
            }
            ServiceError::InviteInvalid => Self::new(ErrorCode::InviteInvalid),
            ServiceError::Busy => {
                Self::new(ErrorCode::ServiceUnavailable).with_retry_after(BUSY_RETRY)
            }
            ServiceError::Unavailable => {
                Self::new(ErrorCode::ServiceUnavailable).with_retry_after(UNAVAILABLE_RETRY)
            }
            error @ (ServiceError::Internal(_) | ServiceError::Code(_)) => Self::internal(error),
        }
    }
}
