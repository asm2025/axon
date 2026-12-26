//! `/api/v1/me`: the signed-in user and the deletion of their account.

use axon_core::wire::{DeleteMeRequest, Me};

use crate::client::Call;
use crate::error::ClientError;
use crate::session::Session;
use crate::store::TokenStore;

impl<S: TokenStore> Session<S> {
    /// The signed-in user, whatever their status, with their teams (`GET /api/v1/me`).
    ///
    /// # Errors
    ///
    /// Returns the errors of loading the session, refreshing it, sending the request and decoding
    /// the body.
    pub async fn me(&self) -> Result<Me, ClientError> {
        self.call(Call::get("api/v1/me")).await
    }

    /// Deletes the signed-in user's account (`DELETE /api/v1/me`). After the server answers 204,
    /// the session clears its store and cache, because a token outlives the account and the next
    /// request with it would provision a new pending user.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when the request cannot be encoded, the errors of loading
    /// the session, refreshing it and sending the request, and [`ClientError::Store`] when the
    /// store cannot be cleared.
    pub async fn delete_me(&self, request: &DeleteMeRequest) -> Result<(), ClientError> {
        let call = Call::delete("api/v1/me").json(request)?;
        self.call_empty(call).await?;
        self.sign_out().await.map(|_| ())
    }
}
