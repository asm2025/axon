//! How the errors of authentication and of the services become problems.

use std::time::Duration;

use axon_auth::{AuthError, InvitePreview, ServiceError, TeamDetail};
use axon_config::AuthMode;
use axon_core::wire::{self, ErrorCode, UnknownValue};
use axon_data::audit::{AuditFilter, AuditRecord};
use axon_data::invites::InviteRow;
use axon_data::teams::{MemberRow, Membership, TeamRow};
use axon_data::tokens::TokenRow;
use axon_data::users::{UserFilter, UserRow};
use url::Url;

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

/// The authentication mode of the settings, as the API names it.
pub(crate) const fn auth_mode(mode: AuthMode) -> wire::AuthMode {
    match mode {
        AuthMode::Oidc => wire::AuthMode::Oidc,
        AuthMode::ApiKey => wire::AuthMode::ApiKey,
    }
}

/// The user of a stored row, as the API shows it.
pub(crate) fn user(row: &UserRow) -> wire::User {
    wire::User {
        id: row.id,
        display_name: row.display_name.clone(),
        email: row.email.clone(),
        email_verified: row.email_verified,
        role: row.role.into(),
        status: row.status.into(),
        last_seen_at: row.last_seen_at,
        created_at: row.created_at,
    }
}

/// A team of a stored row.
pub(crate) fn team(row: &TeamRow) -> wire::Team {
    wire::Team {
        id: row.id,
        name: row.name.clone(),
        created_at: row.created_at,
    }
}

/// A team a user belongs to, with the user's role in it.
pub(crate) fn membership(membership: &Membership) -> wire::TeamMembership {
    wire::TeamMembership {
        team: team(&membership.team),
        role: membership.role.into(),
        invited_by: membership.invited_by,
    }
}

/// A team with its members, as one of its members sees it.
pub(crate) fn team_detail(detail: &TeamDetail) -> wire::TeamDetail {
    wire::TeamDetail {
        team: team(&detail.team),
        role: detail.role.into(),
        members: detail.members.iter().map(member).collect(),
    }
}

/// A member of a team.
pub(crate) fn member(row: &MemberRow) -> wire::TeamMember {
    wire::TeamMember {
        user_id: row.user_id,
        display_name: row.display_name.clone(),
        email: row.email.clone(),
        status: row.status.into(),
        role: row.role.into(),
        joined_at: row.joined_at,
    }
}

/// An open invite, without its code (which the server does not keep).
pub(crate) fn invite(row: &InviteRow) -> wire::Invite {
    wire::Invite {
        id: row.id,
        team_id: row.team_id,
        email: row.email.clone(),
        created_by: row.created_by,
        expires_at: row.expires_at,
        created_at: row.created_at,
    }
}

/// What an invite code leads into.
pub(crate) fn invite_preview(preview: &InvitePreview) -> wire::InvitePreview {
    wire::InvitePreview {
        team_id: preview.team_id,
        team_name: preview.team_name.clone(),
        expires_at: preview.expires_at,
    }
}

/// A gateway token as it is listed: no secret, only its prefix.
pub(crate) fn token(row: &TokenRow) -> wire::Token {
    wire::Token {
        id: row.id,
        name: row.name.clone(),
        prefix: row.prefix.clone(),
        expires_at: row.expires_at,
        last_used_at: row.last_used_at,
        created_at: row.created_at,
    }
}

/// What a user list request asks for, as the data layer filters it.
///
/// # Errors
///
/// 422 `validation_failed` when `status` is a value this server does not know.
pub(crate) fn user_filter(query: &wire::UserListQuery) -> Result<UserFilter, ApiError> {
    Ok(UserFilter {
        search: query.search.clone(),
        status: query.status.map(known).transpose()?,
    })
}

/// What an audit request asks for, as the data layer filters it.
///
/// # Errors
///
/// 422 `validation_failed` when `kind` is a value this server does not know.
pub(crate) fn audit_filter(query: &wire::AuditQuery) -> Result<AuditFilter, ApiError> {
    Ok(AuditFilter {
        kind: query.kind.map(known).transpose()?,
        from: query.from,
        to: query.to,
        user: query.user,
    })
}

/// The domain value of a wire value a request carried; `Unknown` is 422 `validation_failed`.
pub(crate) fn known<W, D>(value: W) -> Result<D, ApiError>
where
    D: TryFrom<W, Error = UnknownValue>,
{
    D::try_from(value).map_err(|_| ApiError::new(ErrorCode::ValidationFailed))
}

/// A recorded audit event, as the API shows it.
pub(crate) fn audit_event(record: &AuditRecord) -> wire::AuditEvent {
    wire::AuditEvent {
        id: record.id,
        occurred_at: record.occurred_at,
        kind: record.kind.into(),
        actor_id: record.actor_id,
        subject_user_id: record.subject_user_id,
        subject_team_id: record.subject_team_id,
        subject_id: record.subject_id,
        details: record.details.clone(),
    }
}

/// `url` as text, without the `/` that `Url` adds to a URL that has no path: `https://web.test/`
/// is written `https://web.test`. A URL with a path, a query or a fragment is written as it is.
pub(crate) fn without_root_slash(url: &Url) -> String {
    let text = url.as_str();
    if url.path() == "/" && url.query().is_none() && url.fragment().is_none() {
        text.strip_suffix('/').unwrap_or(text).to_owned()
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_only_url_loses_its_slash() {
        let url = |text: &str| Url::parse(text).unwrap();
        assert_eq!(
            without_root_slash(&url("https://web.test")),
            "https://web.test"
        );
        assert_eq!(
            without_root_slash(&url("https://web.test:8443/")),
            "https://web.test:8443"
        );
        assert_eq!(
            without_root_slash(&url("https://idp.test/realms/axon/")),
            "https://idp.test/realms/axon/"
        );
        assert_eq!(
            without_root_slash(&url("https://web.test/?a=1")),
            "https://web.test/?a=1"
        );
    }
}
