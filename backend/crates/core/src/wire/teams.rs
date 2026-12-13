//! Teams, memberships and invites.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::{Secret, TeamRole, UserStatus};
use crate::{TeamId, TeamInviteId, UserId};

/// A team.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Team {
    /// The id of the team.
    pub id: TeamId,
    /// The name of the team.
    pub name: String,
    /// When the team was created.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// A team a user belongs to, with the user's role in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TeamMembership {
    /// The team.
    pub team: Team,
    /// The user's role in it.
    pub role: TeamRole,
    /// Who invited the user; `null` for the creator of the team.
    #[serde(default)]
    pub invited_by: Option<UserId>,
}

/// A member of a team.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TeamMember {
    /// The id of the user.
    pub user_id: UserId,
    /// The name of the user.
    pub display_name: String,
    /// The email of the user, when the identity provider gave one.
    #[serde(default)]
    pub email: Option<String>,
    /// The status of the user's account.
    pub status: UserStatus,
    /// The user's role in the team.
    pub role: TeamRole,
    /// When the user joined the team.
    #[serde(with = "time::serde::rfc3339")]
    pub joined_at: OffsetDateTime,
}

/// A team with its members, as its members see it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TeamDetail {
    /// The team.
    pub team: Team,
    /// The caller's role in it.
    pub role: TeamRole,
    /// Everyone in the team.
    pub members: Vec<TeamMember>,
}

/// Creates a team; the caller becomes its owner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreateTeamRequest {
    /// The name of the new team.
    pub name: String,
}

/// Renames a team.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RenameTeamRequest {
    /// The new name.
    pub name: String,
}

/// Deletes a team after the caller typed its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeleteTeamRequest {
    /// The current name of the team, to confirm the deletion.
    pub confirm_name: String,
}

/// An open invite to a team, without its code.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Invite {
    /// The id of the invite.
    pub id: TeamInviteId,
    /// The team it is for.
    pub team_id: TeamId,
    /// The email it is limited to, if any.
    #[serde(default)]
    pub email: Option<String>,
    /// Who created it.
    pub created_by: UserId,
    /// When it stops working.
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    /// When it was created.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// Creates an invite to a team.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreateInviteRequest {
    /// Limits the invite to one email; omitted for anyone with the code.
    #[serde(default)]
    pub email: Option<String>,
}

/// A new invite with its code, which is shown once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreatedInvite {
    /// The invite.
    pub invite: Invite,
    /// The code to hand to the invitee, never shown again.
    pub code: Secret,
}

/// A request that carries an invite code (preview or redeem).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct InviteCodeRequest {
    /// The invite code.
    pub code: Secret,
}

/// What an invite code is for, shown before the invitee redeems it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct InvitePreview {
    /// The team the code opens.
    pub team_id: TeamId,
    /// The name of that team.
    pub team_name: String,
    /// When the invite stops working.
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

/// Changes the role of a team member.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SetMemberRoleRequest {
    /// The new role.
    pub role: TeamRole,
}
