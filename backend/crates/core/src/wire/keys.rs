//! Provider keys and the admin provider list.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::{KeyStatus, Secret};
use crate::ProviderCredentialId;
use crate::gateway::EffortValue;

/// A provider key, without its secret.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ProviderKey {
    /// The id of the key.
    pub id: ProviderCredentialId,
    /// The id of the provider the key is for.
    pub provider_id: String,
    /// The name the owner gave the key.
    pub label: String,
    /// Whether the key holds a secret; a keyless key needs none.
    pub has_secret: bool,
    /// The first and last characters of the secret, when it is long enough to show them.
    #[serde(default)]
    pub hint: Option<String>,
    /// The non-secret fields of the key; `null` for a team member who is not an owner.
    #[serde(default)]
    pub config: Option<BTreeMap<String, String>>,
    /// The settings of the key; `null` for a team member who is not an owner.
    #[serde(default)]
    pub settings: Option<KeySettings>,
    /// Whether the provider accepted the key.
    pub status: KeyStatus,
    /// Whether the key is the default for its owner and provider.
    pub is_default: bool,
    /// When the key was last checked.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub checked_at: Option<OffsetDateTime>,
    /// When the secret was last rotated.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub rotated_at: Option<OffsetDateTime>,
    /// When the provider's notice was accepted.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub notice_accepted_at: Option<OffsetDateTime>,
    /// The names of the routes that use the key.
    #[serde(default)]
    pub route_names: Vec<String>,
    /// When the key was created.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// When the key was last changed.
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

impl fmt::Debug for ProviderKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderKey")
            .field("id", &self.id)
            .field("provider_id", &self.provider_id)
            .field("label", &self.label)
            .field("has_secret", &self.has_secret)
            .field("hint", &self.hint.as_deref().map(|_| "[REDACTED]"))
            .field(
                "config",
                &self
                    .config
                    .as_ref()
                    .map(|config| config.keys().collect::<Vec<_>>()),
            )
            .field("settings", &self.settings)
            .field("status", &self.status)
            .field("is_default", &self.is_default)
            .field("checked_at", &self.checked_at)
            .field("rotated_at", &self.rotated_at)
            .field("notice_accepted_at", &self.notice_accepted_at)
            .field("route_names", &self.route_names)
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

/// Creates a provider key.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreateKeyRequest {
    /// The id of the provider.
    pub provider_id: String,
    /// The name the owner gives the key.
    pub label: String,
    /// The secret, when the provider needs one.
    #[serde(default)]
    pub secret: Option<Secret>,
    /// The non-secret fields of the key.
    #[serde(default)]
    pub config: BTreeMap<String, String>,
    /// The settings of the key.
    #[serde(default)]
    pub settings: Option<KeySettings>,
    /// Whether the owner accepted the provider's notice.
    #[serde(default)]
    pub accept_notice: bool,
}

impl fmt::Debug for CreateKeyRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateKeyRequest")
            .field("provider_id", &self.provider_id)
            .field("label", &self.label)
            .field("secret", &self.secret)
            .field("config", &self.config.keys().collect::<Vec<_>>())
            .field("settings", &self.settings)
            .field("accept_notice", &self.accept_notice)
            .finish()
    }
}

/// Changes a provider key; a field left out stays as it is.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateKeyRequest {
    /// The new name.
    #[serde(default)]
    pub label: Option<String>,
    /// Whether the key becomes the default for its owner and provider.
    #[serde(default)]
    pub is_default: Option<bool>,
    /// The non-secret fields of the key.
    #[serde(default)]
    pub config: Option<BTreeMap<String, String>>,
    /// The new secret, only alongside a new base URL of a `custom` key.
    #[serde(default)]
    pub secret: Option<Secret>,
    /// The settings of the key, replacing the stored ones; `{}` clears them.
    #[serde(default)]
    pub settings: Option<KeySettings>,
}

impl fmt::Debug for UpdateKeyRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UpdateKeyRequest")
            .field("label", &self.label)
            .field("is_default", &self.is_default)
            .field(
                "config",
                &self
                    .config
                    .as_ref()
                    .map(|config| config.keys().collect::<Vec<_>>()),
            )
            .field("secret", &self.secret)
            .field("settings", &self.settings)
            .finish()
    }
}

/// What a provider takes for one effort level: a text, a number or a boolean. `null` sends the name
/// of the level. Only the schema of the `Option<EffortValue>` in the dictionaries below, because
/// `utoipa` has none for a map with optional values.
#[cfg(feature = "openapi")]
pub struct EffortSetting;

#[cfg(feature = "openapi")]
impl utoipa::PartialSchema for EffortSetting {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        use utoipa::openapi::schema::{ObjectBuilder, OneOfBuilder, Type};

        [Type::String, Type::Number, Type::Boolean, Type::Null]
            .into_iter()
            .fold(OneOfBuilder::new(), |one_of, kind| {
                one_of.item(ObjectBuilder::new().schema_type(kind))
            })
            .description(Some(
                "What the provider takes for this effort level; null sends the name of the level.",
            ))
            .into()
    }
}

#[cfg(feature = "openapi")]
impl utoipa::ToSchema for EffortSetting {}

/// The settings of a key as the API sees them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct KeySettings {
    /// The effort levels defined for every model of the provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<BTreeMap<String, EffortSetting>>))]
    pub reasoning_efforts: Option<BTreeMap<String, Option<EffortValue>>>,
    /// Per-model settings, keyed by model id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub models: BTreeMap<String, ModelSettings>,
}

/// The settings of one model on a key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct ModelSettings {
    /// The effort levels defined for this model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<BTreeMap<String, EffortSetting>>))]
    pub reasoning_efforts: Option<BTreeMap<String, Option<EffortValue>>>,
}

impl From<KeySettings> for crate::gateway::KeySettings {
    fn from(value: KeySettings) -> Self {
        Self {
            reasoning_efforts: value
                .reasoning_efforts
                .map(|map| crate::gateway::EffortMap(map.into_iter().collect())),
            models: value
                .models
                .into_iter()
                .map(|(id, settings)| {
                    (
                        id,
                        crate::gateway::ModelSettings {
                            reasoning_efforts: settings
                                .reasoning_efforts
                                .map(|map| crate::gateway::EffortMap(map.into_iter().collect())),
                        },
                    )
                })
                .collect(),
        }
    }
}

impl From<crate::gateway::KeySettings> for KeySettings {
    fn from(value: crate::gateway::KeySettings) -> Self {
        Self {
            reasoning_efforts: value.reasoning_efforts.map(|map| map.0),
            models: value
                .models
                .into_iter()
                .map(|(id, settings)| {
                    (
                        id,
                        ModelSettings {
                            reasoning_efforts: settings.reasoning_efforts.map(|map| map.0),
                        },
                    )
                })
                .collect(),
        }
    }
}

/// Replaces the secret of a provider key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RotateKeyRequest {
    /// The new secret.
    pub secret: Secret,
}

/// A provider as an admin sees it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AdminProvider {
    /// The provider's id.
    pub id: String,
    /// The provider's display name.
    pub display_name: String,
    /// Whether the provider is on for the deployment.
    pub enabled: bool,
    /// Whether the provider is experimental.
    pub experimental: bool,
}

/// Turns a provider on or off for the deployment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UpdateAdminProviderRequest {
    /// Whether the provider should be on.
    pub enabled: bool,
}
