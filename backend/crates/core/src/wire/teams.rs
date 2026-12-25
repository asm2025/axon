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

/// Filters and page of the ownerless team list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema, utoipa::IntoParams))]
#[cfg_attr(feature = "openapi", into_params(parameter_in = Query))]
pub struct OwnerlessTeamQuery {
    /// The page, from 1 (default 1).
    #[serde(default)]
    pub page: Option<u64>,
    /// Items per page, 1 to 100 (default 50).
    #[serde(default)]
    pub page_size: Option<u64>,
}

/// An owner or active member of a team without an active owner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OwnerlessTeamMember {
    /// The id of the user.
    pub user_id: UserId,
    /// The name of the user.
    pub display_name: String,
    /// The email of the user, when the identity provider gave one.
    #[serde(default)]
    pub email: Option<String>,
    /// The user's role in the team.
    pub role: TeamRole,
}

/// A team without an active owner, as an admin sees it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OwnerlessTeam {
    /// The team.
    pub team: Team,
    /// Its owners and active members. The local user of `api_key` mode is left out, so a team it
    /// owns can show no owner.
    pub members: Vec<OwnerlessTeamMember>,
    /// Whether an admin can delete it. False when the local user of `api_key` mode is an owner:
    /// then only an owner of the team can delete it.
    pub can_delete: bool,
}

/// A page of teams without an active owner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OwnerlessTeamPage {
    /// The teams on this page.
    pub items: Vec<OwnerlessTeam>,
    /// How many teams are listed in all. A team that the local user of `api_key` mode owns and that
    /// has no active OIDC member is not listed.
    pub total: u64,
    /// This page, from 1.
    pub page: u64,
    /// Items per page.
    pub page_size: u64,
}

/// Makes an active member an owner of a team without an active owner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MakeTeamOwnerRequest {
    /// The id of the user to make an owner.
    pub user_id: UserId,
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
    /// The user's role in the team. In `oidc` mode the local user of `api_key` mode does not count
    /// as an active owner, whatever its role and status say.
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
