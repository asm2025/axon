#![expect(unexpected_cfgs, reason = "the frb attribute macro emits codegen cfgs")]

//! Types that cross the Flutter bridge: mirrored `axon_core::wire` enums and exhaustive DTO
//! conversions from the wire types. Adding or renaming a field in `axon_core::wire` breaks these
//! conversions at compile time.

use std::fmt;

use axon_client::Revocation;
use axon_core::wire;
use flutter_rust_bridge::frb;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

pub use axon_core::wire::{AuthMode, ErrorCode, TeamRole, UserRole, UserStatus};

#[frb(mirror(AuthMode))]
pub enum _AuthMode {
    Oidc,
    ApiKey,
    Unknown,
}

#[frb(mirror(UserRole))]
pub enum _UserRole {
    Admin,
    Member,
    Unknown,
}

#[frb(mirror(UserStatus))]
pub enum _UserStatus {
    Pending,
    Active,
    Disabled,
    Unknown,
}

#[frb(mirror(TeamRole))]
pub enum _TeamRole {
    Owner,
    Member,
    Unknown,
}

#[frb(mirror(ErrorCode))]
pub enum _ErrorCode {
    BadRequest,
    HeaderNotAllowed,
    Unauthenticated,
    AccountPending,
    AccountDisabled,
    Forbidden,
    GatewayTokenNotAllowed,
    NotFound,
    MethodNotAllowed,
    Conflict,
    LastAdmin,
    LastTeamOwner,
    SoleTeamOwner,
    TokenLimitReached,
    PayloadTooLarge,
    UnsupportedMediaType,
    ValidationFailed,
    InviteInvalid,
    RateLimited,
    Internal,
    ServiceUnavailable,
    RequestTimeout,
    ProviderAuthFailed,
    ProviderFailed,
    ProviderTimeout,
    UnsupportedParameter,
    ContextLengthExceeded,
    ProviderRejected,
    ModelNotFound,
    CapabilityUnsupported,
    QuotaExceeded,
    NoCapableProvider,
    Unknown,
}

fn timestamp(value: OffsetDateTime) -> String {
    value.format(&Rfc3339).unwrap_or_default()
}

fn optional_timestamp(value: Option<OffsetDateTime>) -> Option<String> {
    value.map(timestamp)
}

/// The server's sign-in configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeAuthConfig {
    /// How users authenticate.
    pub mode: AuthMode,
    /// The configured web client URL.
    pub web_url: Option<String>,
    /// The identity provider settings in `oidc` mode.
    pub oidc: Option<BridgeOidcConfig>,
}

impl From<wire::AuthConfig> for BridgeAuthConfig {
    fn from(value: wire::AuthConfig) -> Self {
        let wire::AuthConfig {
            mode,
            web_url,
            oidc,
        } = value;
        Self {
            mode,
            web_url,
            oidc: oidc.map(BridgeOidcConfig::from),
        }
    }
}

/// The OIDC settings a client needs.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeOidcConfig {
    /// The issuer URL.
    pub issuer: String,
    /// The accepted audiences.
    pub audiences: Vec<String>,
    /// The requested scopes.
    pub scopes: Vec<String>,
    /// The web client id.
    pub web_client_id: Option<String>,
    /// The app client id.
    pub app_client_id: Option<String>,
    /// The CLI client id.
    pub cli_client_id: Option<String>,
}

impl From<wire::OidcConfig> for BridgeOidcConfig {
    fn from(value: wire::OidcConfig) -> Self {
        let wire::OidcConfig {
            issuer,
            audiences,
            scopes,
            web_client_id,
            app_client_id,
            cli_client_id,
        } = value;
        Self {
            issuer,
            audiences,
            scopes,
            web_client_id,
            app_client_id,
            cli_client_id,
        }
    }
}

/// The body of `/health` and `/ready`.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeHealth {
    /// The status text.
    pub status: String,
}

impl From<wire::Health> for BridgeHealth {
    fn from(value: wire::Health) -> Self {
        let wire::Health { status } = value;
        Self { status }
    }
}

/// A user.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeUser {
    /// The user id.
    pub id: String,
    /// The display name.
    pub display_name: String,
    /// The email.
    pub email: Option<String>,
    /// Whether the email is verified.
    pub email_verified: bool,
    /// The deployment role.
    pub role: UserRole,
    /// The account status.
    pub status: UserStatus,
    /// When the user last made a request, as RFC 3339.
    pub last_seen_at: Option<String>,
    /// When the user was created, as RFC 3339.
    pub created_at: String,
}

impl From<wire::User> for BridgeUser {
    fn from(value: wire::User) -> Self {
        let wire::User {
            id,
            display_name,
            email,
            email_verified,
            role,
            status,
            last_seen_at,
            created_at,
        } = value;
        Self {
            id: id.to_string(),
            display_name,
            email,
            email_verified,
            role,
            status,
            last_seen_at: optional_timestamp(last_seen_at),
            created_at: timestamp(created_at),
        }
    }
}

/// The signed-in user with their teams.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeMe {
    /// The user.
    pub user: BridgeUser,
    /// The teams the user belongs to.
    pub teams: Vec<BridgeTeamMembership>,
    /// Where the user manages the account.
    pub account_url: Option<String>,
}

impl From<wire::Me> for BridgeMe {
    fn from(value: wire::Me) -> Self {
        let wire::Me {
            user,
            teams,
            account_url,
        } = value;
        Self {
            user: user.into(),
            teams: teams.into_iter().map(BridgeTeamMembership::from).collect(),
            account_url,
        }
    }
}

/// A team.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeTeam {
    /// The team id.
    pub id: String,
    /// The team name.
    pub name: String,
    /// When the team was created, as RFC 3339.
    pub created_at: String,
}

impl From<wire::Team> for BridgeTeam {
    fn from(value: wire::Team) -> Self {
        let wire::Team {
            id,
            name,
            created_at,
        } = value;
        Self {
            id: id.to_string(),
            name,
            created_at: timestamp(created_at),
        }
    }
}

/// A team with the signed-in user's role in it.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeTeamMembership {
    /// The team.
    pub team: BridgeTeam,
    /// The user's role.
    pub role: TeamRole,
    /// Who invited the user.
    pub invited_by: Option<String>,
}

impl From<wire::TeamMembership> for BridgeTeamMembership {
    fn from(value: wire::TeamMembership) -> Self {
        let wire::TeamMembership {
            team,
            role,
            invited_by,
        } = value;
        Self {
            team: team.into(),
            role,
            invited_by: invited_by.map(|id| id.to_string()),
        }
    }
}

/// A team member.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeTeamMember {
    /// The user id.
    pub user_id: String,
    /// The display name.
    pub display_name: String,
    /// The email.
    pub email: Option<String>,
    /// The account status.
    pub status: UserStatus,
    /// The team role.
    pub role: TeamRole,
    /// When the user joined, as RFC 3339.
    pub joined_at: String,
}

impl From<wire::TeamMember> for BridgeTeamMember {
    fn from(value: wire::TeamMember) -> Self {
        let wire::TeamMember {
            user_id,
            display_name,
            email,
            status,
            role,
            joined_at,
        } = value;
        Self {
            user_id: user_id.to_string(),
            display_name,
            email,
            status,
            role,
            joined_at: timestamp(joined_at),
        }
    }
}

/// A team with its members.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeTeamDetail {
    /// The team.
    pub team: BridgeTeam,
    /// The caller's role.
    pub role: TeamRole,
    /// Everyone in the team.
    pub members: Vec<BridgeTeamMember>,
}

impl From<wire::TeamDetail> for BridgeTeamDetail {
    fn from(value: wire::TeamDetail) -> Self {
        let wire::TeamDetail {
            team,
            role,
            members,
        } = value;
        Self {
            team: team.into(),
            role,
            members: members.into_iter().map(BridgeTeamMember::from).collect(),
        }
    }
}

/// A gateway token without its secret.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeToken {
    /// The token id.
    pub id: String,
    /// The token name.
    pub name: String,
    /// The visible prefix.
    pub prefix: String,
    /// The team the token acts for, if it is a team token.
    pub team_id: Option<String>,
    /// The name of that team, when the token has one.
    pub team_name: Option<String>,
    /// When it expires, as RFC 3339.
    pub expires_at: Option<String>,
    /// When it was last used, as RFC 3339.
    pub last_used_at: Option<String>,
    /// When it was created, as RFC 3339.
    pub created_at: String,
}

impl From<wire::Token> for BridgeToken {
    fn from(value: wire::Token) -> Self {
        let wire::Token {
            id,
            name,
            prefix,
            team_id,
            team_name,
            expires_at,
            last_used_at,
            created_at,
        } = value;
        Self {
            id: id.to_string(),
            name,
            prefix,
            team_id: team_id.map(|id| id.to_string()),
            team_name,
            expires_at: optional_timestamp(expires_at),
            last_used_at: optional_timestamp(last_used_at),
            created_at: timestamp(created_at),
        }
    }
}

/// A new gateway token with its one-time secret.
#[derive(Clone, PartialEq)]
pub struct BridgeCreatedToken {
    /// The token metadata.
    pub token: BridgeToken,
    /// The secret, shown once.
    pub secret: String,
}

impl fmt::Debug for BridgeCreatedToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BridgeCreatedToken")
            .field("token", &self.token)
            .field("secret", &"[REDACTED]")
            .finish()
    }
}

impl From<wire::CreatedToken> for BridgeCreatedToken {
    fn from(value: wire::CreatedToken) -> Self {
        let wire::CreatedToken { token, secret } = value;
        Self {
            token: token.into(),
            secret: secret.expose().to_owned(),
        }
    }
}

/// An open invite without its code.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeInvite {
    /// The invite id.
    pub id: String,
    /// The team id.
    pub team_id: String,
    /// The limited email.
    pub email: Option<String>,
    /// Who created it.
    pub created_by: String,
    /// When it expires, as RFC 3339.
    pub expires_at: String,
    /// When it was created, as RFC 3339.
    pub created_at: String,
}

impl From<wire::Invite> for BridgeInvite {
    fn from(value: wire::Invite) -> Self {
        let wire::Invite {
            id,
            team_id,
            email,
            created_by,
            expires_at,
            created_at,
        } = value;
        Self {
            id: id.to_string(),
            team_id: team_id.to_string(),
            email,
            created_by: created_by.to_string(),
            expires_at: timestamp(expires_at),
            created_at: timestamp(created_at),
        }
    }
}

/// A new invite with its one-time code.
#[derive(Clone, PartialEq)]
pub struct BridgeCreatedInvite {
    /// The invite metadata.
    pub invite: BridgeInvite,
    /// The invite code, shown once.
    pub code: String,
}

impl fmt::Debug for BridgeCreatedInvite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BridgeCreatedInvite")
            .field("invite", &self.invite)
            .field("code", &"[REDACTED]")
            .finish()
    }
}

impl From<wire::CreatedInvite> for BridgeCreatedInvite {
    fn from(value: wire::CreatedInvite) -> Self {
        let wire::CreatedInvite { invite, code } = value;
        Self {
            invite: invite.into(),
            code: code.expose().to_owned(),
        }
    }
}

/// What an invite code opens.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeInvitePreview {
    /// The team id.
    pub team_id: String,
    /// The team name.
    pub team_name: String,
    /// When the invite stops working, as RFC 3339.
    pub expires_at: String,
}

impl From<wire::InvitePreview> for BridgeInvitePreview {
    fn from(value: wire::InvitePreview) -> Self {
        let wire::InvitePreview {
            team_id,
            team_name,
            expires_at,
        } = value;
        Self {
            team_id: team_id.to_string(),
            team_name,
            expires_at: timestamp(expires_at),
        }
    }
}

/// A page of users.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeUserPage {
    /// The users on the page.
    pub items: Vec<BridgeUser>,
    /// The total number of matches.
    pub total: u64,
    /// This page.
    pub page: u64,
    /// Items per page.
    pub page_size: u64,
}

impl From<wire::UserPage> for BridgeUserPage {
    fn from(value: wire::UserPage) -> Self {
        let wire::UserPage {
            items,
            total,
            page,
            page_size,
        } = value;
        Self {
            items: items.into_iter().map(BridgeUser::from).collect(),
            total,
            page,
            page_size,
        }
    }
}

/// A user with their teams, as an admin sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeUserDetail {
    /// The user.
    pub user: BridgeUser,
    /// The user's teams.
    pub teams: Vec<BridgeTeamMembership>,
}

impl From<wire::UserDetail> for BridgeUserDetail {
    fn from(value: wire::UserDetail) -> Self {
        let wire::UserDetail { user, teams } = value;
        Self {
            user: user.into(),
            teams: teams.into_iter().map(BridgeTeamMembership::from).collect(),
        }
    }
}

/// An owner or active member of a team without an active owner.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeOwnerlessTeamMember {
    /// The user id.
    pub user_id: String,
    /// The display name.
    pub display_name: String,
    /// The email.
    pub email: Option<String>,
    /// The team role.
    pub role: TeamRole,
}

impl From<wire::OwnerlessTeamMember> for BridgeOwnerlessTeamMember {
    fn from(value: wire::OwnerlessTeamMember) -> Self {
        let wire::OwnerlessTeamMember {
            user_id,
            display_name,
            email,
            role,
        } = value;
        Self {
            user_id: user_id.to_string(),
            display_name,
            email,
            role,
        }
    }
}

/// A team without an active owner.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeOwnerlessTeam {
    /// The team.
    pub team: BridgeTeam,
    /// Its members.
    pub members: Vec<BridgeOwnerlessTeamMember>,
    /// Whether an admin can delete it.
    pub can_delete: bool,
}

impl From<wire::OwnerlessTeam> for BridgeOwnerlessTeam {
    fn from(value: wire::OwnerlessTeam) -> Self {
        let wire::OwnerlessTeam {
            team,
            members,
            can_delete,
        } = value;
        Self {
            team: team.into(),
            members: members
                .into_iter()
                .map(BridgeOwnerlessTeamMember::from)
                .collect(),
            can_delete,
        }
    }
}

/// A page of teams without an active owner.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeOwnerlessTeamPage {
    /// The teams on the page.
    pub items: Vec<BridgeOwnerlessTeam>,
    /// The total number.
    pub total: u64,
    /// This page.
    pub page: u64,
    /// Items per page.
    pub page_size: u64,
}

impl From<wire::OwnerlessTeamPage> for BridgeOwnerlessTeamPage {
    fn from(value: wire::OwnerlessTeamPage) -> Self {
        let wire::OwnerlessTeamPage {
            items,
            total,
            page,
            page_size,
        } = value;
        Self {
            items: items.into_iter().map(BridgeOwnerlessTeam::from).collect(),
            total,
            page,
            page_size,
        }
    }
}

/// A started mobile PKCE sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgePkceStart {
    /// The pending id to pass to `complete_mobile_pkce`.
    pub pending_id: String,
    /// The authorization URL to open in the system browser.
    pub authorization_url: String,
}

/// A started desktop PKCE sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeDesktopPkceStart {
    /// The pending id to pass to `wait_desktop_pkce`.
    pub pending_id: String,
    /// The authorization URL to open in the system browser.
    pub authorization_url: String,
}

/// How sign-out ended revocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeRevocation {
    /// The provider revoked the token.
    Revoked,
    /// There was no refresh token to revoke.
    NotApplicable,
    /// Discovery named no revocation endpoint.
    NotSupported,
    /// Revocation failed.
    Failed,
}

impl From<Revocation> for BridgeRevocation {
    fn from(value: Revocation) -> Self {
        match value {
            Revocation::Revoked => Self::Revoked,
            Revocation::NotApplicable => Self::NotApplicable,
            Revocation::NotSupported => Self::NotSupported,
            Revocation::Failed => Self::Failed,
        }
    }
}

/// The result of signing out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeSignOutResult {
    /// Whether a session was stored before sign-out.
    pub was_signed_in: bool,
    /// How revoking the refresh token ended.
    pub revocation: BridgeRevocation,
    /// The end-session URL to open in the system browser.
    pub end_session_url: Option<String>,
    /// The pending id to pass to the logout wait or completion.
    pub logout_pending_id: Option<String>,
}
