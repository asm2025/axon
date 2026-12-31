//! Identity enums and the acting user.

use std::fmt;
use std::str::FromStr;

use crate::UserId;

/// Text that is not one of the values of an identity enum.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown {kind}: {value:?}")]
pub struct ParseEnumError {
    /// The enum being parsed, for example `user role`.
    pub kind: &'static str,
    /// The rejected text.
    pub value: String,
}

macro_rules! text_enum {
    ($(#[$meta:meta])* $name:ident, $kind:literal, { $($(#[$vmeta:meta])* $variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$vmeta])* $variant),+
        }

        impl $name {
            /// The stored and displayed text of the value.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = ParseEnumError;

            /// Parsing is exact: case-sensitive, no trimming.
            fn from_str(text: &str) -> Result<Self, Self::Err> {
                match text {
                    $($text => Ok(Self::$variant),)+
                    _ => Err(ParseEnumError { kind: $kind, value: text.to_owned() }),
                }
            }
        }
    };
}

text_enum! {
    /// A user's role in the deployment.
    UserRole, "user role", {
        /// Manages users and reads the audit log.
        Admin => "admin",
        /// An ordinary user.
        Member => "member",
    }
}

text_enum! {
    /// A user's account status.
    UserStatus, "user status", {
        /// Signed in but not yet approved by an admin.
        Pending => "pending",
        /// Approved and allowed to use the system.
        Active => "active",
        /// Blocked by an admin.
        Disabled => "disabled",
    }
}

text_enum! {
    /// A user's role inside a team.
    TeamRole, "team role", {
        /// Manages the team and its members.
        Owner => "owner",
        /// An ordinary team member.
        Member => "member",
    }
}

text_enum! {
    /// Whether a provider key was accepted by its provider.
    KeyStatus, "key status", {
        /// The provider accepted the key.
        Valid => "valid",
        /// The provider refused the key.
        AuthFailed => "auth_failed",
        /// The key has not been checked.
        Unchecked => "unchecked",
    }
}

text_enum! {
    /// What an audit event records.
    AuditKind, "audit kind", {
        /// A user signed in for the first time.
        UserProvisioned => "user_provisioned",
        /// A user became an admin through the bootstrap setting.
        BootstrapAdminGranted => "bootstrap_admin_granted",
        /// An admin approved a pending user.
        UserApproved => "user_approved",
        /// An admin blocked a user.
        UserDisabled => "user_disabled",
        /// An admin unblocked a user.
        UserEnabled => "user_enabled",
        /// An admin changed the role of a user.
        RoleChanged => "role_changed",
        /// An admin deleted a user.
        UserDeleted => "user_deleted",
        /// A user created a gateway token.
        GatewayTokenCreated => "gateway_token_created",
        /// A user revoked a gateway token.
        GatewayTokenRevoked => "gateway_token_revoked",
        /// A team was created.
        TeamCreated => "team_created",
        /// A team was renamed.
        TeamRenamed => "team_renamed",
        /// A team was deleted.
        TeamDeleted => "team_deleted",
        /// An invite to a team was created.
        TeamInviteCreated => "team_invite_created",
        /// An invite to a team was revoked.
        TeamInviteRevoked => "team_invite_revoked",
        /// A user joined a team with an invite.
        TeamMemberJoined => "team_member_joined",
        /// A member was removed from a team.
        TeamMemberRemoved => "team_member_removed",
        /// A member left a team.
        TeamMemberLeft => "team_member_left",
        /// The role of a team member was changed.
        TeamRoleChanged => "team_role_changed",
        /// A provider key was created.
        ProviderKeyCreated => "provider_key_created",
        /// A provider key's secret was rotated.
        ProviderKeyRotated => "provider_key_rotated",
        /// A provider key was deleted.
        ProviderKeyDeleted => "provider_key_deleted",
        /// An admin enabled a provider.
        ProviderEnabled => "provider_enabled",
        /// An admin disabled a provider.
        ProviderDisabled => "provider_disabled",
    }
}

/// The signed-in user a request acts as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Actor {
    user_id: UserId,
    role: UserRole,
}

impl Actor {
    /// Makes an actor. Only `axon-auth` builds an `Actor`, from a verified `Principal` (F5).
    /// `clippy.toml` disallows this method, so each allowed call site carries a scoped
    /// `#[expect(clippy::disallowed_methods)]`, and `tests/constructor_guard.rs` limits where that
    /// expect may appear.
    #[must_use]
    pub const fn new(user_id: UserId, role: UserRole) -> Self {
        Self { user_id, role }
    }

    /// The acting user's id.
    #[must_use]
    pub const fn user_id(self) -> UserId {
        self.user_id
    }

    /// The acting user's role.
    #[must_use]
    pub const fn role(self) -> UserRole {
        self.role
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::{SequentialIdGenerator, UserId};

    fn round_trip<T>(cases: &[(T, &str)])
    where
        T: Copy + PartialEq + std::fmt::Debug + std::fmt::Display + std::str::FromStr,
        T::Err: std::fmt::Debug,
    {
        for &(variant, text) in cases {
            assert_eq!(variant.to_string(), text);
            assert_eq!(text.parse::<T>().unwrap(), variant);
        }
    }

    #[test]
    fn enum_strings_round_trip() {
        round_trip(&[(UserRole::Admin, "admin"), (UserRole::Member, "member")]);
        round_trip(&[
            (UserStatus::Pending, "pending"),
            (UserStatus::Active, "active"),
            (UserStatus::Disabled, "disabled"),
        ]);
        round_trip(&[(TeamRole::Owner, "owner"), (TeamRole::Member, "member")]);
        assert_eq!(UserRole::Admin.as_str(), "admin");
        assert_eq!(UserStatus::Disabled.as_str(), "disabled");
        assert_eq!(TeamRole::Owner.as_str(), "owner");
    }

    #[test]
    fn enum_from_str_rejects_other_case_and_unknown() {
        for input in ["Admin", "root", ""] {
            assert!(input.parse::<UserRole>().is_err(), "{input:?}");
        }
        let err = "root".parse::<UserRole>().unwrap_err();
        assert_eq!(
            err,
            ParseEnumError {
                kind: "user role",
                value: "root".into()
            }
        );
        assert_eq!(err.to_string(), "unknown user role: \"root\"");
        assert!(" active".parse::<UserStatus>().is_err());
        assert_eq!("x".parse::<TeamRole>().unwrap_err().kind, "team role");
        assert_eq!("x".parse::<UserStatus>().unwrap_err().kind, "user status");
    }

    #[test]
    fn audit_kind_round_trips() {
        let cases = [
            (AuditKind::UserProvisioned, "user_provisioned"),
            (AuditKind::BootstrapAdminGranted, "bootstrap_admin_granted"),
            (AuditKind::UserApproved, "user_approved"),
            (AuditKind::UserDisabled, "user_disabled"),
            (AuditKind::UserEnabled, "user_enabled"),
            (AuditKind::RoleChanged, "role_changed"),
            (AuditKind::UserDeleted, "user_deleted"),
            (AuditKind::GatewayTokenCreated, "gateway_token_created"),
            (AuditKind::GatewayTokenRevoked, "gateway_token_revoked"),
            (AuditKind::TeamCreated, "team_created"),
            (AuditKind::TeamRenamed, "team_renamed"),
            (AuditKind::TeamDeleted, "team_deleted"),
            (AuditKind::TeamInviteCreated, "team_invite_created"),
            (AuditKind::TeamInviteRevoked, "team_invite_revoked"),
            (AuditKind::TeamMemberJoined, "team_member_joined"),
            (AuditKind::TeamMemberRemoved, "team_member_removed"),
            (AuditKind::TeamMemberLeft, "team_member_left"),
            (AuditKind::TeamRoleChanged, "team_role_changed"),
            (AuditKind::ProviderKeyCreated, "provider_key_created"),
            (AuditKind::ProviderKeyRotated, "provider_key_rotated"),
            (AuditKind::ProviderKeyDeleted, "provider_key_deleted"),
            (AuditKind::ProviderEnabled, "provider_enabled"),
            (AuditKind::ProviderDisabled, "provider_disabled"),
        ];
        round_trip(&cases);
        let texts: HashSet<&str> = cases.iter().map(|(kind, _)| kind.as_str()).collect();
        assert_eq!(texts.len(), 23);
        assert_eq!("x".parse::<AuditKind>().unwrap_err().kind, "audit kind");
    }

    #[test]
    fn key_status_round_trips_and_rejects_other_text() {
        round_trip(&[
            (KeyStatus::Valid, "valid"),
            (KeyStatus::AuthFailed, "auth_failed"),
            (KeyStatus::Unchecked, "unchecked"),
        ]);
        for input in ["Valid", "unknown", ""] {
            assert!(input.parse::<KeyStatus>().is_err(), "{input:?}");
        }
        let err = "unknown".parse::<KeyStatus>().unwrap_err();
        assert_eq!(
            err,
            ParseEnumError {
                kind: "key status",
                value: "unknown".into()
            }
        );
        assert_eq!("x".parse::<KeyStatus>().unwrap_err().kind, "key status");
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "tests build actors directly")]
    fn actor_getters_return_constructor_values() {
        let user = UserId::generate(&SequentialIdGenerator::new());
        let actor = Actor::new(user, UserRole::Admin);
        assert_eq!(actor.user_id(), user);
        assert_eq!(actor.role(), UserRole::Admin);
    }
}
