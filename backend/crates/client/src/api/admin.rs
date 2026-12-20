//! `/api/v1/admin`: user administration and the audit log.

use axon_core::UserId;
use axon_core::wire::{
    AuditPage, AuditQuery, User, UserDetail, UserListQuery, UserPage, UserPatch,
};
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
