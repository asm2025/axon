//! The error document (RFC 9457) and the health body.

use serde::{Deserialize, Serialize};

use super::ErrorCode;
use crate::TeamId;

/// An `application/problem+json` document. It holds only fixed text, never a secret or the cause.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Problem {
    /// `urn:axon:problem:<code>`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Fixed English text for the code.
    pub title: String,
    /// The HTTP status.
    pub status: u16,
    /// The stable, machine-readable code.
    pub code: ErrorCode,
    /// The id of the request, also in the `x-request-id` header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Fixed text of a validation error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// For `sole_team_owner`: the teams that would have no active owner without the user. Each one
    /// needs another active owner, or must be deleted, first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teams: Option<Vec<TeamId>>,
}

/// The body of `/health` and `/ready`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Health {
    /// `ok`.
    pub status: String,
}
