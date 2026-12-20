//! `/api/v1/tokens`: the gateway tokens of the signed-in user.

use axon_core::GatewayTokenId;
use axon_core::wire::{CreateTokenRequest, CreatedToken, Token};
use axon_http::Method;

use crate::client::Call;
use crate::error::ClientError;
use crate::session::Session;
use crate::store::TokenStore;

impl<S: TokenStore> Session<S> {
    /// The live gateway tokens of the signed-in user, newest first (`GET /api/v1/tokens`).
    ///
    /// # Errors
    ///
    /// Returns the errors of loading the session, refreshing it, sending the request and decoding
    /// the body.
    pub async fn tokens(&self) -> Result<Vec<Token>, ClientError> {
        self.call(Call::get("api/v1/tokens")).await
    }

    /// Creates a gateway token (`POST /api/v1/tokens`). The secret is in this answer only.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::Encode`] when the request cannot be encoded, and the errors of
    /// loading the session, refreshing it, sending the request and decoding the body.
    pub async fn create_token(
        &self,
        request: &CreateTokenRequest,
    ) -> Result<CreatedToken, ClientError> {
        let call = Call::get("api/v1/tokens")
            .method(Method::POST)
            .json(request)?;
        self.call(call).await
    }

    /// Revokes a gateway token of the signed-in user (`DELETE /api/v1/tokens/{id}`).
    ///
    /// # Errors
    ///
    /// Returns the errors of loading the session, refreshing it and sending the request.
    pub async fn revoke_token(&self, id: GatewayTokenId) -> Result<(), ClientError> {
        self.call_empty(Call::delete(format!("api/v1/tokens/{id}")))
            .await
    }
}
