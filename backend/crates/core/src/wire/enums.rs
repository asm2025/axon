//! The wire enums. Each reads an unrecognized value as `Unknown` and never writes it, and none of them
//! is the domain enum of the same name: `From` maps a domain value to the wire, `TryFrom` maps a wire
//! value back and refuses `Unknown`. Both impls match exhaustively, so a variant added to either side
//! does not compile until the other has it.

use serde::{Deserialize, Serialize};

/// A wire enum carried `Unknown`, which no request may hold and no response writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("unknown value")]
pub struct UnknownValue;

macro_rules! wire_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($(#[$vmeta])* $variant,)+
            /// A value this build does not know. Read from a newer peer; never written, and left
            /// out of the schema.
            #[serde(other, skip_serializing)]
            Unknown,
        }
    };
}

macro_rules! pair_with_domain {
    ($name:ident { $($variant:ident),+ $(,)? }) => {
        impl From<crate::$name> for $name {
            fn from(value: crate::$name) -> Self {
                match value {
                    $(crate::$name::$variant => Self::$variant,)+
                }
            }
        }

        impl TryFrom<$name> for crate::$name {
            type Error = UnknownValue;

            fn try_from(value: $name) -> Result<Self, Self::Error> {
                match value {
                    $($name::$variant => Ok(Self::$variant),)+
                    $name::Unknown => Err(UnknownValue),
                }
            }
        }
    };
}

wire_enum! {
    /// A user's role in the deployment.
    UserRole {
        /// Manages users and reads the audit log.
        Admin,
        /// An ordinary user.
        Member,
    }
}
pair_with_domain!(UserRole { Admin, Member });

wire_enum! {
    /// A user's account status.
    UserStatus {
        /// Signed in but not yet approved by an admin.
        Pending,
        /// Approved and allowed to use the system.
        Active,
        /// Blocked by an admin.
        Disabled,
    }
}
pair_with_domain!(UserStatus {
    Pending,
    Active,
    Disabled
});

wire_enum! {
    /// A user's role inside a team.
    TeamRole {
        /// Manages the team and its members.
        Owner,
        /// An ordinary team member.
        Member,
    }
}
pair_with_domain!(TeamRole { Owner, Member });

wire_enum! {
    /// Whether a provider key was accepted by its provider.
    KeyStatus {
        /// The provider accepted the key.
        Valid,
        /// The provider refused the key.
        AuthFailed,
        /// The key has not been checked.
        Unchecked,
    }
}
pair_with_domain!(KeyStatus {
    Valid,
    AuthFailed,
    Unchecked
});

wire_enum! {
    /// How the server authenticates users.
    AuthMode {
        /// Users sign in with an `OpenID` Connect identity provider.
        Oidc,
        /// A single local API key, for a deployment without an identity provider.
        ApiKey,
    }
}

wire_enum! {
    /// What an audit event records.
    AuditKind {
        /// A user signed in for the first time.
        UserProvisioned,
        /// A user became an admin through the bootstrap setting.
        BootstrapAdminGranted,
        /// An admin approved a pending user.
        UserApproved,
        /// An admin blocked a user.
        UserDisabled,
        /// An admin unblocked a user.
        UserEnabled,
        /// An admin changed the role of a user.
        RoleChanged,
        /// An admin deleted a user.
        UserDeleted,
        /// A user created a gateway token.
        GatewayTokenCreated,
        /// A user revoked a gateway token.
        GatewayTokenRevoked,
        /// A team was created.
        TeamCreated,
        /// A team was renamed.
        TeamRenamed,
        /// A team was deleted.
        TeamDeleted,
        /// An invite to a team was created.
        TeamInviteCreated,
        /// An invite to a team was revoked.
        TeamInviteRevoked,
        /// A user joined a team with an invite.
        TeamMemberJoined,
        /// A member was removed from a team.
        TeamMemberRemoved,
        /// A member left a team.
        TeamMemberLeft,
        /// The role of a team member was changed.
        TeamRoleChanged,
        /// A provider key was created.
        ProviderKeyCreated,
        /// A provider key's secret was rotated.
        ProviderKeyRotated,
        /// A provider key was deleted.
        ProviderKeyDeleted,
        /// An admin enabled a provider.
        ProviderEnabled,
        /// An admin disabled a provider.
        ProviderDisabled,
    }
}
pair_with_domain!(AuditKind {
    UserProvisioned,
    BootstrapAdminGranted,
    UserApproved,
    UserDisabled,
    UserEnabled,
    RoleChanged,
    UserDeleted,
    GatewayTokenCreated,
    GatewayTokenRevoked,
    TeamCreated,
    TeamRenamed,
    TeamDeleted,
    TeamInviteCreated,
    TeamInviteRevoked,
    TeamMemberJoined,
    TeamMemberRemoved,
    TeamMemberLeft,
    TeamRoleChanged,
    ProviderKeyCreated,
    ProviderKeyRotated,
    ProviderKeyDeleted,
    ProviderEnabled,
    ProviderDisabled,
});

wire_enum! {
    /// The stable `code` of a problem document.
    ErrorCode {
        /// 400: malformed JSON, path or query.
        BadRequest,
        /// 400: a header that cannot be used with this credential.
        HeaderNotAllowed,
        /// 401: no credential, or one that does not verify.
        Unauthenticated,
        /// 403: the account waits for an admin's approval.
        AccountPending,
        /// 403: an admin blocked the account.
        AccountDisabled,
        /// 403: the role does not allow this.
        Forbidden,
        /// 403: a gateway token cannot call this route.
        GatewayTokenNotAllowed,
        /// 404: no such resource, or none the caller may see.
        NotFound,
        /// 405: the route does not take this method.
        MethodNotAllowed,
        /// 409: the request conflicts with the current state.
        Conflict,
        /// 409: the change would leave no active admin.
        LastAdmin,
        /// 409: the change would leave a team without an active owner.
        LastTeamOwner,
        /// 409: a team would have no active owner without the user.
        SoleTeamOwner,
        /// 409: the user already holds the most gateway tokens allowed.
        TokenLimitReached,
        /// 413: the body is over the limit.
        PayloadTooLarge,
        /// 415: the body is not JSON.
        UnsupportedMediaType,
        /// 422: the request is well formed but not valid.
        ValidationFailed,
        /// 422: the invite code is unknown, expired, used, revoked, or for another email.
        InviteInvalid,
        /// 429: too many requests.
        RateLimited,
        /// 500: a fault on the server.
        Internal,
        /// 503: a dependency is not ready; retry later.
        ServiceUnavailable,
        /// 504: the request took longer than the timeout.
        RequestTimeout,
        /// 502: the provider refused the key.
        ProviderAuthFailed,
        /// 502: the provider request failed.
        ProviderFailed,
        /// 504: the provider took too long.
        ProviderTimeout,
        /// 400: a request parameter cannot be honored by this model or format.
        UnsupportedParameter,
        /// 400: the prompt is longer than the context window.
        ContextLengthExceeded,
        /// 400: the provider refused the request.
        ProviderRejected,
        /// 404: the requested model does not exist.
        ModelNotFound,
        /// 422: the model or provider does not support a capability the request needs.
        CapabilityUnsupported,
        /// 429: the owner or team has used its quota.
        QuotaExceeded,
        /// 503: no step of the route could serve the request right now.
        NoCapableProvider,
    }
}
