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
mod teams;
mod tokens;

use std::fmt;

use serde::{Deserialize, Serialize};

pub use account::{
    AuditEvent, AuditPage, AuditQuery, AuthConfig, DeleteMeRequest, Me, OidcConfig, User,
    UserDetail, UserListQuery, UserPage, UserPatch,
};
pub use enums::{
    AuditKind, AuthMode, ErrorCode, KeyStatus, TeamRole, UnknownValue, UserRole, UserStatus,
};
pub use keys::{
    AdminProvider, CreateKeyRequest, ProviderKey, RotateKeyRequest, UpdateAdminProviderRequest,
    UpdateKeyRequest,
};
pub use problem::{Health, Problem};
pub use teams::{
    CreateInviteRequest, CreateTeamRequest, CreatedInvite, DeleteTeamRequest, Invite,
    InviteCodeRequest, InvitePreview, MakeTeamOwnerRequest, OwnerlessTeam, OwnerlessTeamMember,
    OwnerlessTeamPage, OwnerlessTeamQuery, RenameTeamRequest, SetMemberRoleRequest, Team,
    TeamDetail, TeamMember, TeamMembership,
};
pub use tokens::{CreateTokenRequest, CreatedToken, Token};

/// A secret sent as a plain string on the wire: the one-time value of a gateway token or an invite
/// code. Its `Debug` never prints the value, so a logged request or response cannot leak it.
// It compares with `PartialEq` only because the response types that hold it derive `PartialEq`;
// never use that comparison to authenticate (it is not constant time). A plain comment, not a doc
// line, which would end up in the OpenAPI description of `Secret`.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(value_type = String))]
pub struct Secret(String);

impl Secret {
    /// Wraps the secret text.
    #[must_use]
    pub const fn new(value: String) -> Self {
        Self(value)
    }

    /// The secret text. Call it only where the value must leave the process.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([REDACTED])")
    }
}
