//! `/api/v1/teams` and `/api/v1/invites`: teams, their members and invites.

use axon_core::wire::{
    CreateInviteRequest, CreateTeamRequest, CreatedInvite, DeleteTeamRequest, Invite,
    InviteCodeRequest, InvitePreview, RenameTeamRequest, SetMemberRoleRequest, Team, TeamDetail,
    TeamMembership,
};
use axon_core::{TeamId, TeamInviteId, UserId};
use axon_http::Method;

use crate::client::Call;
use crate::error::ClientError;
use crate::session::Session;
use crate::store::TokenStore;

impl<S: TokenStore> Session<S> {
    /// The teams of the signed-in user, with their role in each (`GET /api/v1/teams`).
    ///
    /// # Errors
    ///
    /// Returns the errors of loading the session, refreshing it, sending the request and decoding
    /// the body.
    pub async fn teams(&self) -> Result<Vec<TeamMembership>, ClientError> {
        self.call(Call::get("api/v1/teams")).await
    }

    /// Makes a team (`POST /api/v1/teams`). The caller becomes its owner.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when the request cannot be encoded, and the errors of
    /// loading the session, refreshing it, sending the request and decoding the body.
    pub async fn create_team(&self, request: &CreateTeamRequest) -> Result<Team, ClientError> {
        let call = Call::get("api/v1/teams")
            .method(Method::POST)
            .json(request)?;
        self.call(call).await
    }

    /// A team with its members (`GET /api/v1/teams/{id}`).
    ///
    /// # Errors
    ///
    /// Returns the errors of loading the session, refreshing it, sending the request and decoding
    /// the body.
    pub async fn team(&self, id: TeamId) -> Result<TeamDetail, ClientError> {
        self.call(Call::get(format!("api/v1/teams/{id}"))).await
    }

    /// Renames a team (`PATCH /api/v1/teams/{id}`). Owners only.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when the request cannot be encoded, and the errors of
    /// loading the session, refreshing it, sending the request and decoding the body.
    pub async fn rename_team(
        &self,
        id: TeamId,
        request: &RenameTeamRequest,
    ) -> Result<Team, ClientError> {
        let call = Call::get(format!("api/v1/teams/{id}"))
            .method(Method::PATCH)
            .json(request)?;
        self.call(call).await
    }

    /// Deletes a team after the caller typed its name (`DELETE /api/v1/teams/{id}`).
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when the request cannot be encoded, and the errors of
    /// loading the session, refreshing it and sending the request.
    pub async fn delete_team(
        &self,
        id: TeamId,
        request: &DeleteTeamRequest,
    ) -> Result<(), ClientError> {
        let call = Call::delete(format!("api/v1/teams/{id}")).json(request)?;
        self.call_empty(call).await
    }

    /// The open invites of a team, without their codes (`GET /api/v1/teams/{id}/invites`).
    ///
    /// # Errors
    ///
    /// Returns the errors of loading the session, refreshing it, sending the request and decoding
    /// the body.
    pub async fn invites(&self, id: TeamId) -> Result<Vec<Invite>, ClientError> {
        self.call(Call::get(format!("api/v1/teams/{id}/invites")))
            .await
    }

    /// Creates an invite to a team (`POST /api/v1/teams/{id}/invites`). The code is in this answer
    /// only.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when the request cannot be encoded, and the errors of
    /// loading the session, refreshing it, sending the request and decoding the body.
    pub async fn create_invite(
        &self,
        id: TeamId,
        request: &CreateInviteRequest,
    ) -> Result<CreatedInvite, ClientError> {
        let call = Call::get(format!("api/v1/teams/{id}/invites"))
            .method(Method::POST)
            .json(request)?;
        self.call(call).await
    }

    /// Revokes an open invite of a team (`DELETE /api/v1/teams/{id}/invites/{invite_id}`).
    ///
    /// # Errors
    ///
    /// Returns the errors of loading the session, refreshing it and sending the request.
    pub async fn revoke_invite(
        &self,
        id: TeamId,
        invite_id: TeamInviteId,
    ) -> Result<(), ClientError> {
        self.call_empty(Call::delete(format!(
            "api/v1/teams/{id}/invites/{invite_id}"
        )))
        .await
    }

    /// What an invite code leads into (`POST /api/v1/invites/inspect`).
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when the request cannot be encoded, and the errors of
    /// loading the session, refreshing it, sending the request and decoding the body.
    pub async fn inspect_invite(
        &self,
        request: &InviteCodeRequest,
    ) -> Result<InvitePreview, ClientError> {
        let call = Call::get("api/v1/invites/inspect")
            .method(Method::POST)
            .json(request)?;
        self.call(call).await
    }

    /// Joins the team an invite code leads into (`POST /api/v1/invites/redeem`).
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when the request cannot be encoded, and the errors of
    /// loading the session, refreshing it, sending the request and decoding the body.
    pub async fn redeem_invite(
        &self,
        request: &InviteCodeRequest,
    ) -> Result<TeamMembership, ClientError> {
        let call = Call::get("api/v1/invites/redeem")
            .method(Method::POST)
            .json(request)?;
        self.call(call).await
    }

    /// Gives a member of a team another role (`PATCH /api/v1/teams/{id}/members/{user_id}`).
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when the request cannot be encoded, and the errors of
    /// loading the session, refreshing it and sending the request.
    pub async fn set_member_role(
        &self,
        id: TeamId,
        user_id: UserId,
        request: &SetMemberRoleRequest,
    ) -> Result<(), ClientError> {
        let call = Call::get(format!("api/v1/teams/{id}/members/{user_id}"))
            .method(Method::PATCH)
            .json(request)?;
        self.call_empty(call).await
    }

    /// Removes a member from a team (`DELETE /api/v1/teams/{id}/members/{user_id}`).
    ///
    /// # Errors
    ///
    /// Returns the errors of loading the session, refreshing it and sending the request.
    pub async fn remove_member(&self, id: TeamId, user_id: UserId) -> Result<(), ClientError> {
        self.call_empty(Call::delete(format!("api/v1/teams/{id}/members/{user_id}")))
            .await
    }
}
