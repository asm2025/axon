//! The owner a request works on: the personal scope of the user, or a team's after the user's
//! membership and role were checked.
//!
//! This is the one place that builds [`OwnerScope::team`], which `clippy.toml` disallows
//! everywhere else; `crates/core/tests/constructor_guard.rs` keeps it so.

use std::collections::HashMap;
use std::future::{Future, ready};
use std::marker::PhantomData;
use std::str::FromStr as _;

use axon_auth::ServiceError;
use axon_core::wire::ErrorCode;
use axon_core::{OwnerScope, TeamId, TeamRole};
use axon_data::DataError;
use axon_data::teams;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;

use super::active_principal;
use crate::error::ApiError;
use crate::input::ApiPath;
use crate::state::ApiState;

/// The name of the route parameter that holds the team's id.
const TEAM_PARAM: &str = "id";

/// The personal scope of an active user: their own content.
pub struct Scope(pub OwnerScope);

impl FromRequestParts<ApiState> for Scope {
    type Rejection = ApiError;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &ApiState,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> {
        ready(
            active_principal(parts).map(|principal| Self(OwnerScope::personal(principal.actor()))),
        )
    }
}

/// The role a [`TeamScope`] needs.
pub trait NeededTeamRole {
    /// The least role that passes: a member passes for `Member`, only an owner for `Owner`.
    const ROLE: TeamRole;
}

/// Needs the owner role of the team.
pub struct TeamOwner;

impl NeededTeamRole for TeamOwner {
    const ROLE: TeamRole = TeamRole::Owner;
}

/// Needs any role of the team: its members.
pub struct TeamMemberRole;

impl NeededTeamRole for TeamMemberRole {
    const ROLE: TeamRole = TeamRole::Member;
}

/// The scope of the team named by the route's `{id}`, for an active user who is a member of it with
/// at least the role `R`. Non-members get 404 `not_found`, so the answer does not say whether the
/// team exists, and members without the role 403 `forbidden`. A user who is not active is refused
/// before the membership is read.
pub struct TeamScope<R: NeededTeamRole>(pub OwnerScope, PhantomData<R>);

impl<R: NeededTeamRole> FromRequestParts<ApiState> for TeamScope<R> {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &ApiState,
    ) -> Result<Self, Self::Rejection> {
        let principal = active_principal(parts)?;
        let ApiPath(params) =
            ApiPath::<HashMap<String, String>>::from_request_parts(parts, state).await?;
        let team = params
            .get(TEAM_PARAM)
            .and_then(|id| TeamId::from_str(id).ok())
            .ok_or_else(|| ApiError::new(ErrorCode::BadRequest))?;
        let mut connection = state
            .parts()
            .pool
            .acquire()
            .await
            .map_err(|error| ApiError::from(ServiceError::from(DataError::from(error))))?;
        let role = teams::member_role(&mut connection, team, principal.user_id)
            .await
            .map_err(|error| ApiError::from(ServiceError::from(error)))?;
        match role {
            None => Err(ApiError::new(ErrorCode::NotFound)),
            Some(role) if suffices(role, R::ROLE) => {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "the membership and the role were checked just above"
                )]
                let scope = OwnerScope::team(principal.actor(), team);
                Ok(Self(scope, PhantomData))
            }
            Some(_) => Err(ApiError::new(ErrorCode::Forbidden)),
        }
    }
}

/// Whether `held` is at least `needed`.
const fn suffices(held: TeamRole, needed: TeamRole) -> bool {
    matches!(
        (held, needed),
        (TeamRole::Owner, _) | (TeamRole::Member, TeamRole::Member)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_owner_passes_for_any_role_and_a_member_only_for_member() {
        assert!(suffices(TeamRole::Owner, TeamRole::Owner));
        assert!(suffices(TeamRole::Owner, TeamRole::Member));
        assert!(suffices(TeamRole::Member, TeamRole::Member));
        assert!(!suffices(TeamRole::Member, TeamRole::Owner));
    }
}
