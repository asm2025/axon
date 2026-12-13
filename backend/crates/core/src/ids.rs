//! Id newtypes: one `UUIDv7` type per entity, so a user id never passes for a team id.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::IdGenerator;

/// The text of an id failed to parse as a UUID.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid {kind} id")]
pub struct ParseIdError {
    /// The kind of id that was being parsed, for example `team invite`.
    pub kind: &'static str,
}

macro_rules! id_types {
    ($($(#[$meta:meta])* $name:ident => $kind:literal),+ $(,)?) => {$(
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        #[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
        #[cfg_attr(feature = "openapi", schema(value_type = String, format = Uuid))]
        pub struct $name(Uuid);

        impl $name {
            /// Wraps an existing UUID (any version), for example one read from the database.
            #[must_use]
            pub const fn from_uuid(uuid: Uuid) -> Self {
                Self(uuid)
            }

            /// The underlying UUID.
            #[must_use]
            pub const fn as_uuid(self) -> Uuid {
                self.0
            }

            /// Makes a new id from `ids`.
            #[must_use]
            pub fn generate(ids: &(impl IdGenerator + ?Sized)) -> Self {
                Self(ids.next_uuid())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0.hyphenated(), f)
            }
        }

        impl FromStr for $name {
            type Err = ParseIdError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                Uuid::parse_str(text)
                    .map(Self)
                    .map_err(|_| ParseIdError { kind: $kind })
            }
        }
    )+};
}

id_types! {
    /// The id of an owner: a user or a team.
    OwnerId => "owner",
    /// The id of a user.
    UserId => "user",
    /// The id of a team.
    TeamId => "team",
    /// The id of a team invite.
    TeamInviteId => "team invite",
    /// The id of a gateway token.
    GatewayTokenId => "gateway token",
    /// The id of a paired device.
    DeviceId => "device",
    /// The id of a provider credential.
    ProviderCredentialId => "provider credential",
    /// The id of a route.
    RouteId => "route",
    /// The id of a route step.
    RouteStepId => "route step",
    /// The id of a conversation.
    ConversationId => "conversation",
    /// The id of a message.
    MessageId => "message",
    /// The id of a project.
    ProjectId => "project",
    /// The id of an agent session.
    AgentSessionId => "agent session",
    /// The id of a limit policy.
    LimitPolicyId => "limit policy",
    /// The id of a Kaggle session.
    KaggleSessionId => "Kaggle session",
    /// The id of a usage event.
    UsageEventId => "usage event",
    /// The id of an audit event.
    AuditEventId => "audit event",
}

impl From<UserId> for OwnerId {
    /// A user shares its id with its `owners` row.
    fn from(user: UserId) -> Self {
        Self(user.0)
    }
}

impl From<TeamId> for OwnerId {
    /// A team shares its id with its `owners` row.
    fn from(team: TeamId) -> Self {
        Self(team.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SequentialIdGenerator;
    use uuid::Builder;

    #[test]
    fn id_display_and_from_str_round_trip() {
        let g = SequentialIdGenerator::new();
        let id = UserId::generate(&g);
        let text = id.to_string();
        assert_eq!(text.len(), 36);
        assert_eq!(text, text.to_lowercase());
        assert_eq!(text.parse::<UserId>().unwrap(), id);
    }

    #[test]
    fn id_from_str_rejects_malformed_input() {
        for input in ["not-a-uuid", ""] {
            let err = input.parse::<TeamInviteId>().unwrap_err();
            assert_eq!(
                err,
                ParseIdError {
                    kind: "team invite"
                }
            );
            assert_eq!(err.to_string(), "invalid team invite id");
        }
    }

    #[test]
    fn id_from_str_accepts_uppercase_and_non_v7() {
        let id: UserId = "67E55044-10B1-426F-9247-BB680E5FE0C8".parse().unwrap();
        assert_eq!(id.to_string(), "67e55044-10b1-426f-9247-bb680e5fe0c8");
    }

    #[test]
    fn id_serializes_as_bare_string() {
        let id = UserId::generate(&SequentialIdGenerator::new());
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, format!("\"{id}\""));
        assert_eq!(serde_json::from_str::<UserId>(&json).unwrap(), id);
        assert!(serde_json::from_str::<UserId>("123").is_err());
        assert!(serde_json::from_str::<UserId>("\"nope\"").is_err());
    }

    #[test]
    fn generate_uses_the_generator() {
        let g = SequentialIdGenerator::new();
        let first =
            Builder::from_unix_timestamp_millis(0, &[0, 0, 0, 0, 0, 0, 0, 0, 0, 1]).into_uuid();
        let user = UserId::generate(&g);
        assert_eq!(user.as_uuid(), first);
        assert!(TeamId::generate(&g).as_uuid() > first);
    }

    #[test]
    fn user_and_team_ids_convert_to_owner_id_with_same_uuid() {
        let g = SequentialIdGenerator::new();
        let user = UserId::generate(&g);
        let team = TeamId::generate(&g);
        assert_eq!(OwnerId::from(user).as_uuid(), user.as_uuid());
        assert_eq!(OwnerId::from(team).as_uuid(), team.as_uuid());
    }
}
