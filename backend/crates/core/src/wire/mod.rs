//! The request and response types of `/api/v1/*`, shared by `axon-api` (which serves them) and
//! `axon-client` (which sends them).
//!
//! Every type is plain data (no generics, no lifetimes) so `utoipa` and `flutter_rust_bridge` both
//! accept it. `serde` is always on; the `utoipa` derives sit behind the `openapi` feature, which only
//! `axon-api` and `xtask` enable. Responses ignore fields they do not know (no `deny_unknown_fields`),
//! and every enum reads a value it does not know as `Unknown`, so an older client survives a newer
//! server. `Unknown` is never written.

mod account;
mod enums;
mod keys;
mod problem;
mod routes;
mod teams;
mod tokens;

use std::fmt;

use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize, Serializer};

pub use account::{
    AuditEvent, AuditPage, AuditQuery, AuthConfig, DeleteMeRequest, Me, OidcConfig, User,
    UserDetail, UserListQuery, UserPage, UserPatch,
};
pub use enums::{
    AuditKind, AuthMode, ErrorCode, KeyStatus, TeamRole, UnknownValue, UserRole, UserStatus,
};
#[cfg(feature = "openapi")]
pub use keys::EffortSetting;
pub use keys::{
    AdminProvider, CreateKeyRequest, KeySettings, ModelSettings, ProviderKey, RotateKeyRequest,
    UpdateAdminProviderRequest, UpdateKeyRequest,
};
pub use problem::{Health, Problem, ProblemAttempt};
pub use routes::{
    CreateRouteRequest, Model, ModelCapabilities, Route, RouteStep, RouteStepInput,
    UpdateRouteRequest,
};
pub use teams::{
    CreateInviteRequest, CreateTeamRequest, CreatedInvite, DeleteTeamRequest, Invite,
    InviteCodeRequest, InvitePreview, MakeTeamOwnerRequest, OwnerlessTeam, OwnerlessTeamMember,
    OwnerlessTeamPage, OwnerlessTeamQuery, RenameTeamRequest, SetMemberRoleRequest, Team,
    TeamDetail, TeamMember, TeamMembership,
};
pub use tokens::{CreateTokenRequest, CreatedToken, Token};

/// A secret sent as a plain string on the wire: the one-time value of a gateway token, an invite
/// code or a provider key. Its `Debug` never prints the value, so a logged request or response
/// cannot leak it, and its memory is zeroized when it is dropped.
// It compares with `PartialEq` only because the response types that hold it derive `PartialEq`;
// never use that comparison to authenticate (it is not constant time). A plain comment, not a doc
// line, which would end up in the OpenAPI description of `Secret`.
#[derive(Clone, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(value_type = String))]
pub struct Secret(SecretString);

impl Secret {
    /// Wraps the secret text.
    #[must_use]
    pub fn new(value: String) -> Self {
        Self(SecretString::from(value))
    }

    /// The secret text. Call it only where the value must leave the process.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }

    /// The secret, moved out without a copy of its text.
    #[must_use]
    pub fn into_inner(self) -> SecretString {
        self.0
    }
}

impl PartialEq for Secret {
    fn eq(&self, other: &Self) -> bool {
        self.expose() == other.expose()
    }
}

impl Serialize for Secret {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.expose())
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([REDACTED])")
    }
}
