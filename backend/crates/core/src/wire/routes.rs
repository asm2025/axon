//! Routes and models of the gateway.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::gateway;
use crate::{ProviderCredentialId, RouteId, RouteStepId};

/// What a catalog model can do. A `null` flag is unknown, not missing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ModelCapabilities {
    /// Whether the model accepts images; `null` when unknown.
    #[serde(default)]
    pub vision: Option<bool>,
    /// Whether the model accepts documents; `null` when unknown.
    #[serde(default)]
    pub documents: Option<bool>,
    /// Whether the model accepts function and freeform tools; `null` when unknown.
    #[serde(default)]
    pub tools: Option<bool>,
    /// Whether the model accepts a JSON schema response format; `null` when unknown.
    #[serde(default)]
    pub json_schema: Option<bool>,
    /// Whether the model reasons; `null` when unknown.
    #[serde(default)]
    pub reasoning: Option<bool>,
    /// The reasoning effort levels the model takes, in order; `null` when unknown, empty when it
    /// takes no level.
    #[serde(default)]
    pub reasoning_efforts: Option<Vec<String>>,
    /// The most input tokens the model accepts; `null` when unknown.
    #[serde(default)]
    pub context_window: Option<u32>,
    /// The most output tokens the model writes; `null` when unknown.
    #[serde(default)]
    pub max_output_tokens: Option<u32>,
}

impl From<gateway::ModelCapabilities> for ModelCapabilities {
    fn from(value: gateway::ModelCapabilities) -> Self {
        let gateway::ModelCapabilities {
            vision,
            documents,
            tools,
            json_schema,
            reasoning,
            reasoning_efforts,
            context_window,
            max_output_tokens,
        } = value;
        Self {
            vision,
            documents,
            tools,
            json_schema,
            reasoning,
            reasoning_efforts: reasoning_efforts.map(|efforts| {
                efforts
                    .iter()
                    .map(|level| level.as_str().to_owned())
                    .collect()
            }),
            context_window,
            max_output_tokens,
        }
    }
}

impl From<ModelCapabilities> for gateway::ModelCapabilities {
    fn from(value: ModelCapabilities) -> Self {
        let ModelCapabilities {
            vision,
            documents,
            tools,
            json_schema,
            reasoning,
            reasoning_efforts,
            context_window,
            max_output_tokens,
        } = value;
        Self {
            vision,
            documents,
            tools,
            json_schema,
            reasoning,
            reasoning_efforts: reasoning_efforts.as_ref().map(|levels| {
                levels
                    .iter()
                    .filter_map(|level| crate::gateway::ReasoningEffort::parse(level))
                    .collect()
            }),
            context_window,
            max_output_tokens,
        }
    }
}

/// A model of the catalog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Model {
    /// The id of the provider the model belongs to.
    pub provider_id: String,
    /// The model's id at its provider.
    pub model_id: String,
    /// The name shown to users.
    #[serde(default)]
    pub display_name: Option<String>,
    /// What the model can do; `null` when nothing is known of it.
    #[serde(default)]
    pub capabilities: Option<ModelCapabilities>,
}

/// One step of a route.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RouteStep {
    /// The id of the step; `null` for a step of a built-in alias.
    pub id: Option<RouteStepId>,
    /// The position of the step in the route, from 0.
    pub position: u32,
    /// The id of the provider.
    pub provider_id: String,
    /// The model's id at its provider.
    pub model_id: String,
    /// The key the step names; `null` for the owner's default key.
    #[serde(default)]
    pub credential_id: Option<ProviderCredentialId>,
}

/// A route: a name and the ordered steps that serve it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Route {
    /// The id of the route; `null` for a built-in alias.
    pub id: Option<RouteId>,
    /// The model name that selects this route.
    pub alias: String,
    /// Whether this is a built-in alias.
    pub built_in: bool,
    /// The steps in order.
    pub steps: Vec<RouteStep>,
    /// When the route was created; `null` for a built-in alias.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub created_at: Option<OffsetDateTime>,
    /// When the route was last changed; `null` for a built-in alias.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
}

/// A step to save in a route.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RouteStepInput {
    /// The id of the provider.
    pub provider_id: String,
    /// The model's id at its provider.
    pub model_id: String,
    /// The key the step names; `null` for the owner's default key.
    #[serde(default)]
    pub credential_id: Option<ProviderCredentialId>,
}

/// Creates a route.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreateRouteRequest {
    /// The model name that selects the route.
    pub alias: String,
    /// The steps in order.
    pub steps: Vec<RouteStepInput>,
}

/// Changes a route; a field left out stays as it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateRouteRequest {
    /// The new model name.
    #[serde(default)]
    pub alias: Option<String>,
    /// The new step list, which replaces the old one.
    #[serde(default)]
    pub steps: Option<Vec<RouteStepInput>>,
}
