//! `/api/v1/admin`: user administration, the audit log, and ownerless team administration.

use axon_core::wire::{
    AuditPage, AuditQuery, DeleteTeamRequest, MakeTeamOwnerRequest, OwnerlessTeamPage,
    OwnerlessTeamQuery, User, UserDetail, UserListQuery, UserPage, UserPatch,
};
use axon_core::{TeamId, UserId};
use axon_http::Method;

use super::{enum_value, optional, timestamp};
use crate::client::Call;
use crate::error::ClientError;
use crate::session::Session;
use crate::store::TokenStore;

impl<S: TokenStore> Session<S> {
    /// One page of the users, filtered by status and by text (`GET /api/v1/admin/users`).
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when the status cannot be encoded, and the errors of loading
    /// the session, refreshing it, sending the request and decoding the body.
    pub async fn users(&self, query: &UserListQuery) -> Result<UserPage, ClientError> {
        let status = query.status.as_ref().map(enum_value).transpose()?;
        let call = optional(
            Call::get("api/v1/admin/users"),
            "search",
            query.search.clone(),
        );
        let call = optional(call, "status", status);
        let call = optional(call, "page", query.page.map(|page| page.to_string()));
        let call = optional(
            call,
            "page_size",
            query.page_size.map(|size| size.to_string()),
        );
        self.call(call).await
    }

    /// A user with their teams (`GET /api/v1/admin/users/{id}`).
    ///
    /// # Errors
    ///
    /// Returns the errors of loading the session, refreshing it, sending the request and decoding
    /// the body.
    pub async fn user(&self, id: UserId) -> Result<UserDetail, ClientError> {
        self.call(Call::get(format!("api/v1/admin/users/{id}")))
            .await
    }

    /// Changes the role or status of a user (`PATCH /api/v1/admin/users/{id}`). A field left out
    /// stays as it is.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when the patch cannot be encoded, and the errors of loading
    /// the session, refreshing it, sending the request and decoding the body.
    pub async fn update_user(&self, id: UserId, patch: &UserPatch) -> Result<User, ClientError> {
        let call = Call::get(format!("api/v1/admin/users/{id}"))
            .method(Method::PATCH)
            .json(patch)?;
        self.call(call).await
    }

    /// Deletes another user (`DELETE /api/v1/admin/users/{id}`).
    ///
    /// # Errors
    ///
    /// Returns the errors of loading the session, refreshing it and sending the request.
    pub async fn delete_user(&self, id: UserId) -> Result<(), ClientError> {
        self.call_empty(Call::delete(format!("api/v1/admin/users/{id}")))
            .await
    }

    /// One page of the teams without an active owner (`GET /api/v1/admin/teams/ownerless`).
    ///
    /// # Errors
    ///
    /// Returns the errors of loading the session, refreshing it, sending the request and decoding
    /// the body.
    pub async fn ownerless_teams(
        &self,
        query: &OwnerlessTeamQuery,
    ) -> Result<OwnerlessTeamPage, ClientError> {
        let call = Call::get("api/v1/admin/teams/ownerless");
        let call = optional(call, "page", query.page.map(|page| page.to_string()));
        let call = optional(
            call,
            "page_size",
            query.page_size.map(|size| size.to_string()),
        );
        self.call(call).await
    }

    /// Makes an active member an owner of a team without an active owner
    /// (`POST /api/v1/admin/teams/{id}/owners`).
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when the request cannot be encoded, and the errors of
    /// loading the session, refreshing it and sending the request.
    pub async fn make_team_owner(
        &self,
        id: TeamId,
        request: &MakeTeamOwnerRequest,
    ) -> Result<(), ClientError> {
        let call = Call::get(format!("api/v1/admin/teams/{id}/owners"))
            .method(Method::POST)
            .json(request)?;
        self.call_empty(call).await
    }

    /// Makes an owner of a team without an active owner a member again
    /// (`DELETE /api/v1/admin/teams/{id}/owners/{user_id}`).
    ///
    /// # Errors
    ///
    /// Returns the errors of loading the session, refreshing it and sending the request.
    pub async fn remove_team_owner(&self, id: TeamId, user: UserId) -> Result<(), ClientError> {
        self.call_empty(Call::delete(format!(
            "api/v1/admin/teams/{id}/owners/{user}"
        )))
        .await
    }

    /// Deletes a team without an active owner (`DELETE /api/v1/admin/teams/{id}`), after the caller
    /// typed its name.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when the request cannot be encoded, and the errors of
    /// loading the session, refreshing it and sending the request.
    pub async fn delete_ownerless_team(
        &self,
        id: TeamId,
        request: &DeleteTeamRequest,
    ) -> Result<(), ClientError> {
        let call = Call::delete(format!("api/v1/admin/teams/{id}")).json(request)?;
        self.call_empty(call).await
    }

    /// One page of the audit log, newest first (`GET /api/v1/admin/audit`).
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when the kind or a time cannot be encoded, and the errors of
    /// loading the session, refreshing it, sending the request and decoding the body.
    pub async fn audit(&self, query: &AuditQuery) -> Result<AuditPage, ClientError> {
        let kind = query.kind.as_ref().map(enum_value).transpose()?;
        let from = query.from.map(timestamp).transpose()?;
        let to = query.to.map(timestamp).transpose()?;
        let user = query.user.map(|user| user.to_string());
        let call = optional(Call::get("api/v1/admin/audit"), "kind", kind);
        let call = optional(call, "from", from);
        let call = optional(call, "to", to);
        let call = optional(call, "user", user);
        let call = optional(call, "page", query.page.map(|page| page.to_string()));
        let call = optional(
            call,
            "page_size",
            query.page_size.map(|size| size.to_string()),
        );
        self.call(call).await
    }
}
