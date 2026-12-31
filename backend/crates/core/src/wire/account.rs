//! Sign-in configuration, the signed-in user, user administration and the audit log.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{AuditKind, AuthMode, TeamMembership, UserRole, UserStatus};
use crate::{AuditEventId, TeamId, UserId};

/// What a client needs to sign in. Public.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AuthConfig {
    /// How users authenticate.
    pub mode: AuthMode,
    /// The address of the web client, when configured.
    #[serde(default)]
    pub web_url: Option<String>,
    /// The identity provider; `null` unless `mode` is `oidc`.
    #[serde(default)]
    pub oidc: Option<OidcConfig>,
}

/// The identity provider settings a client needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OidcConfig {
    /// The issuer URL.
    pub issuer: String,
    /// The audiences the server accepts.
    pub audiences: Vec<String>,
    /// The scopes a client requests.
    pub scopes: Vec<String>,
    /// The client id of the web client.
    #[serde(default)]
    pub web_client_id: Option<String>,
    /// The client id of the mobile and desktop app.
    #[serde(default)]
    pub app_client_id: Option<String>,
    /// The client id of the command line client.
    #[serde(default)]
    pub cli_client_id: Option<String>,
}

/// A user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct User {
    /// The id of the user.
    pub id: UserId,
    /// The name of the user.
    pub display_name: String,
    /// The email, when the identity provider gave one.
    #[serde(default)]
    pub email: Option<String>,
    /// Whether the identity provider verified the email.
    pub email_verified: bool,
    /// The role in the deployment.
    pub role: UserRole,
    /// The status of the account.
    pub status: UserStatus,
    /// When the user last made a request.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_seen_at: Option<OffsetDateTime>,
    /// When the user was created.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// The signed-in user with their teams.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Me {
    /// The user.
    pub user: User,
    /// The teams the user belongs to.
    pub teams: Vec<TeamMembership>,
    /// Where the user manages the account at the identity provider, when known.
    #[serde(default)]
    pub account_url: Option<String>,
}

/// Deletes the signed-in user's account after they typed their name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeleteMeRequest {
    /// The user's display name, to confirm the deletion.
    pub confirm_display_name: String,
}

/// Filters and page of the user list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema, utoipa::IntoParams))]
#[cfg_attr(feature = "openapi", into_params(parameter_in = Query))]
pub struct UserListQuery {
    /// Text to look for in names and emails.
    #[serde(default)]
    pub search: Option<String>,
    /// Only users with this status.
    #[serde(default)]
    pub status: Option<UserStatus>,
    /// The page, from 1 (default 1).
    #[serde(default)]
    pub page: Option<u64>,
    /// Items per page, 1 to 100 (default 50).
    #[serde(default)]
    pub page_size: Option<u64>,
}

/// A page of users.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UserPage {
    /// The users on this page.
    pub items: Vec<User>,
    /// How many users match in all.
    pub total: u64,
    /// This page, from 1.
    pub page: u64,
    /// Items per page.
    pub page_size: u64,
}

/// A user with their teams, as an admin sees it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UserDetail {
    /// The user.
    pub user: User,
    /// The teams the user belongs to.
    pub teams: Vec<TeamMembership>,
}

/// Changes a user's role or status; a field left out stays as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UserPatch {
    /// The new role.
    #[serde(default)]
    pub role: Option<UserRole>,
    /// The new status.
    #[serde(default)]
    pub status: Option<UserStatus>,
}

/// Filters and page of the audit log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema, utoipa::IntoParams))]
#[cfg_attr(feature = "openapi", into_params(parameter_in = Query))]
pub struct AuditQuery {
    /// Only events of this kind.
    #[serde(default)]
    pub kind: Option<AuditKind>,
    /// Only events at or after this time.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub from: Option<OffsetDateTime>,
    /// Only events before this time.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub to: Option<OffsetDateTime>,
    /// Only events whose actor or subject is this user.
    #[serde(default)]
    pub user: Option<UserId>,
    /// The page, from 1 (default 1).
    #[serde(default)]
    pub page: Option<u64>,
    /// Items per page, 1 to 100 (default 50).
    #[serde(default)]
    pub page_size: Option<u64>,
}

/// One audit event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AuditEvent {
    /// The id of the event.
    pub id: AuditEventId,
    /// When it happened.
    #[serde(with = "time::serde::rfc3339")]
    pub occurred_at: OffsetDateTime,
    /// What happened.
    pub kind: AuditKind,
    /// Who did it.
    pub actor_id: UserId,
    /// The user it was done to, if any.
    #[serde(default)]
    pub subject_user_id: Option<UserId>,
    /// The team it was done to, if any.
    #[serde(default)]
    pub subject_team_id: Option<TeamId>,
    /// Another thing it was done to (a token, an invite or a provider key), if any.
    #[serde(default)]
    pub subject_id: Option<Uuid>,
    /// Small typed details of the event.
    pub details: serde_json::Value,
}

/// A page of audit events.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AuditPage {
    /// The events on this page, newest first.
    pub items: Vec<AuditEvent>,
    /// How many events match in all.
    pub total: u64,
    /// This page, from 1.
    pub page: u64,
    /// Items per page.
    pub page_size: u64,
}
