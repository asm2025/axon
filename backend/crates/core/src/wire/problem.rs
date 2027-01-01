//! The error document (RFC 9457) and the health body.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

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
    /// For `capability_unsupported`: the missing capability, such as `web_search`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability: Option<String>,
    /// For `quota_exceeded`: when the quota resets.
    #[serde(
        default,
        with = "time::serde::rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub resets_at: Option<OffsetDateTime>,
    /// For `no_capable_provider`: every step that was skipped or tried, in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempts: Option<Vec<ProblemAttempt>>,
}

/// One step of a route that was skipped or tried.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ProblemAttempt {
    /// The provider of the step.
    pub provider_id: String,
    /// The model of the step.
    pub model_id: String,
    /// Whether the step was actually called.
    pub tried: bool,
    /// The `snake_case` reason the step was skipped or failed.
    pub reason: String,
}

/// The body of `/health` and `/ready`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Health {
    /// `ok`.
    pub status: String,
}
