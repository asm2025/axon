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
    #[expect(clippy::disallowed_methods, reason = "tests build actors directly")]
    fn actor_getters_return_constructor_values() {
        let user = UserId::generate(&SequentialIdGenerator::new());
        let actor = Actor::new(user, UserRole::Admin);
        assert_eq!(actor.user_id(), user);
        assert_eq!(actor.role(), UserRole::Admin);
    }
}
