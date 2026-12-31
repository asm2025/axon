//! Gateway tokens.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::Secret;
use crate::{GatewayTokenId, TeamId};

/// A gateway token, without its secret.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Token {
    /// The id of the token.
    pub id: GatewayTokenId,
    /// The name the user gave it.
    pub name: String,
    /// The first characters of the secret, to tell tokens apart.
    pub prefix: String,
    /// The team the token acts for; `null` for a personal token.
    #[serde(default)]
    pub team_id: Option<TeamId>,
    /// The name of that team, when the token has one.
    #[serde(default)]
    pub team_name: Option<String>,
    /// When the token stops working; `null` for never.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    /// When the token was last used.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_used_at: Option<OffsetDateTime>,
    /// When the token was created.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// Creates a gateway token.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreateTokenRequest {
    /// The name of the token.
    pub name: String,
    /// The team the token acts for; omitted for a personal token.
    #[serde(default)]
    pub team_id: Option<TeamId>,
    /// When the token should stop working; omitted for never.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
}

/// A new gateway token with its secret, which is shown once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreatedToken {
    /// The token.
    pub token: Token,
    /// The secret, never shown again.
    pub secret: Secret,
}
