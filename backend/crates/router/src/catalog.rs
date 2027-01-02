//! The model catalog: the `LiteLLM` parser, the committed catalog files, the overrides and the
//! built-in aliases, and the startup sync into the `models` table.

use std::collections::{BTreeMap, BTreeSet};

use axon_core::gateway::{ModelCapabilities, ReasoningEffort, ReasoningEfforts};
use axon_core::{NameError, OwnerScope, clean_alias, clean_model_id};
use axon_data::DataError;
use axon_data::models::{self, CatalogModelInput, ModelOverrideInput};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::Date;

use crate::RouterError;
use crate::registry::ProviderRegistry;

/// The providers that are experimental and never part of a built-in alias.
pub const EXPERIMENTAL_PROVIDERS: &[&str] = &["aihorde", "kaggle"];

/// The providers every built-in alias has a step for.
pub const SUPPORTED_CATALOG_PROVIDERS: &[&str] = &[
    "abacus",
    "cerebras",
    "cloudflare",
    "cohere",
    "deepseek",
    "fireworks",
    "gemini",
    "groq",
    "mistral",
    "openrouter",
    "together",
];

/// The `litellm_provider` values axon maps, to their axon provider id.
const PROVIDER_MAP: &[(&str, &str)] = &[
    ("groq", "groq"),
    ("gemini", "gemini"),
    ("openrouter", "openrouter"),
    ("cloudflare", "cloudflare"),
    ("deepseek", "deepseek"),
    ("mistral", "mistral"),
    ("cerebras", "cerebras"),
    ("cohere_chat", "cohere"),
    ("together_ai", "together"),
    ("fireworks_ai", "fireworks"),
];

/// Why the catalog files were refused.
#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    /// The catalog JSON is malformed.
    #[error("the catalog JSON is invalid")]
    Json(#[source] serde_json::Error),
    /// The catalog TOML is malformed.
    #[error("the catalog TOML is invalid")]
    Toml(#[source] toml::de::Error),
    /// Two entries give the same provider and model.
    #[error("the model {provider_id}/{model_id} appears twice")]
    DuplicateModel {
        provider_id: String,
        model_id: String,
    },
    /// A model id the grammar refuses.
    #[error("{0}")]
    InvalidModelId(#[source] NameError),
    /// A limit outside the range the database holds.
    #[error("the limit {name} of {provider_id}/{model_id} is out of range")]
    InvalidLimit {
        provider_id: String,
        model_id: String,
        name: &'static str,
    },
    /// Any other rule the files break.
    #[error("{0}")]
    Invalid(String),
}

/// A model of the catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogModel {
    pub provider_id: String,
    pub model_id: String,
    pub display_name: Option<String>,
    pub capabilities: ModelCapabilities,
}

/// The parsed `models.json`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "CatalogFileRepr")]
pub struct CatalogFile {
    pub source_commit: String,
    pub source_date: Date,
    pub models: Vec<CatalogModel>,
}

/// One override of a model's name and capabilities.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverrideEntry {
    pub provider_id: String,
    pub model_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub documents: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json_schema: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_efforts: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
}

/// A built-in alias and its ordered steps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuiltInAlias {
    pub alias: String,
    pub steps: Vec<BuiltInStep>,
}

/// One step of a built-in alias.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuiltInStep {
    pub provider_id: String,
    pub model_id: String,
}

impl BuiltInStep {
    /// Whether `scope`'s owner can use the step: its provider is registered, enabled, not
    /// experimental, allowed for the owner, and keyless or one of `owner_providers`, the providers
    /// the owner holds a key of.
    pub(crate) fn usable(
        &self,
        registry: &ProviderRegistry,
        scope: OwnerScope,
        enabled: &BTreeSet<String>,
        owner_providers: &BTreeSet<String>,
    ) -> bool {
        let Some(provider) = registry.get(&self.provider_id) else {
            return false;
        };
        let descriptor = provider.descriptor();
        !descriptor.experimental
            && (!descriptor.personal_only || scope.is_personal())
            && enabled.contains(&self.provider_id)
            && (descriptor.key_fields.is_empty() || owner_providers.contains(&self.provider_id))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OverridesFile {
    #[serde(default)]
    overrides: Vec<OverrideEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AliasesFile {
    #[serde(default)]
    aliases: Vec<BuiltInAlias>,
}

mod date_format {
    use serde::{Deserialize, Deserializer, Serializer};
    use time::Date;
    use time::format_description::well_known::Iso8601;

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde `with` passes a reference to the field"
    )]
    pub fn serialize<S: Serializer>(date: &Date, serializer: S) -> Result<S::Ok, S::Error> {
        let text = date
            .format(&Iso8601::DATE)
            .map_err(serde::ser::Error::custom)?;
        serializer.serialize_str(&text)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Date, D::Error> {
        let text = String::deserialize(deserializer)?;
        Date::parse(&text, &Iso8601::DATE).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct CapabilitiesRepr {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vision: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    documents: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tools: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    json_schema: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reasoning: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reasoning_efforts: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context_window: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_output_tokens: Option<u32>,
}

impl From<&ModelCapabilities> for CapabilitiesRepr {
    fn from(capabilities: &ModelCapabilities) -> Self {
        Self {
            vision: capabilities.vision,
            documents: capabilities.documents,
            tools: capabilities.tools,
            json_schema: capabilities.json_schema,
            reasoning: capabilities.reasoning,
            reasoning_efforts: capabilities.reasoning_efforts.map(|efforts| {
                efforts
                    .iter()
                    .map(|level| level.as_str().to_owned())
                    .collect()
            }),
            context_window: capabilities.context_window,
            max_output_tokens: capabilities.max_output_tokens,
        }
    }
}

impl CapabilitiesRepr {
    fn into_domain(self) -> ModelCapabilities {
        ModelCapabilities {
            vision: self.vision,
            documents: self.documents,
            tools: self.tools,
            json_schema: self.json_schema,
            reasoning: self.reasoning,
            reasoning_efforts: self.reasoning_efforts.as_ref().map(|levels| {
                levels
                    .iter()
                    .filter_map(|level| ReasoningEffort::parse(level))
                    .collect()
            }),
            context_window: self.context_window,
            max_output_tokens: self.max_output_tokens,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ModelRepr {
    provider_id: String,
    model_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display_name: Option<String>,
    #[serde(default)]
    capabilities: CapabilitiesRepr,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CatalogFileRepr {
    source_commit: String,
    #[serde(with = "date_format")]
    source_date: Date,
    models: Vec<ModelRepr>,
}

fn validate_limits(
    provider_id: &str,
    model_id: &str,
    capabilities: &ModelCapabilities,
) -> Result<(), CatalogError> {
    for (name, value) in [
        ("context_window", capabilities.context_window),
        ("max_output_tokens", capabilities.max_output_tokens),
    ] {
        if let Some(limit) = value
            && (limit == 0 || limit > i32::MAX as u32)
        {
            return Err(CatalogError::InvalidLimit {
                provider_id: provider_id.to_owned(),
                model_id: model_id.to_owned(),
                name,
            });
        }
    }
    Ok(())
}

fn model_from_repr(repr: ModelRepr) -> Result<CatalogModel, CatalogError> {
    if repr.provider_id.is_empty() {
        return Err(CatalogError::Invalid(
            "a model needs a provider id".to_owned(),
        ));
    }
    let model_id = clean_model_id(&repr.model_id).map_err(CatalogError::InvalidModelId)?;
    if repr
        .display_name
        .as_deref()
        .is_some_and(|name| name.trim().is_empty())
    {
        return Err(CatalogError::Invalid(
            "a display name must not be blank".to_owned(),
        ));
    }
    let capabilities = repr.capabilities.into_domain();
    validate_limits(&repr.provider_id, model_id, &capabilities)?;
    Ok(CatalogModel {
        provider_id: repr.provider_id,
        model_id: model_id.to_owned(),
        display_name: repr.display_name,
        capabilities,
    })
}

fn model_to_repr(model: &CatalogModel) -> Result<ModelRepr, CatalogError> {
    validate_limits(&model.provider_id, &model.model_id, &model.capabilities)?;
    Ok(ModelRepr {
        provider_id: model.provider_id.clone(),
        model_id: model.model_id.clone(),
        display_name: model.display_name.clone(),
        capabilities: CapabilitiesRepr::from(&model.capabilities),
    })
}

impl TryFrom<CatalogFileRepr> for CatalogFile {
    type Error = CatalogError;

    fn try_from(repr: CatalogFileRepr) -> Result<Self, CatalogError> {
        let mut models = Vec::with_capacity(repr.models.len());
        for model in repr.models {
            models.push(model_from_repr(model)?);
        }
        Ok(Self {
            source_commit: repr.source_commit,
            source_date: repr.source_date,
            models,
        })
    }
}

fn provider_for(litellm_provider: &str) -> Option<&'static str> {
    PROVIDER_MAP
        .iter()
        .find(|(name, _)| *name == litellm_provider)
        .map(|(_, provider_id)| *provider_id)
}

fn read_flag(
    entry: &serde_json::Map<String, serde_json::Value>,
    name: &str,
    provider_id: &str,
    model_id: &str,
) -> Result<Option<bool>, CatalogError> {
    match entry.get(name) {
        None => Ok(None),
        Some(serde_json::Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(CatalogError::Invalid(format!(
            "{name} of {provider_id}/{model_id} must be a boolean"
        ))),
    }
}

/// The largest limit the database `integer` column holds.
const MAX_LIMIT: u32 = 2_147_483_647;

fn whole_limit(float: f64) -> Option<u32> {
    if float.fract() == 0.0 && (1.0..=f64::from(MAX_LIMIT)).contains(&float) {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the range check above keeps the value whole, positive and in u32"
        )]
        Some(float as u32)
    } else {
        None
    }
}

fn read_limit(
    entry: &serde_json::Map<String, serde_json::Value>,
    name: &'static str,
    provider_id: &str,
    model_id: &str,
) -> Result<Option<u32>, CatalogError> {
    let Some(value) = entry.get(name) else {
        return Ok(None);
    };
    let invalid = || CatalogError::InvalidLimit {
        provider_id: provider_id.to_owned(),
        model_id: model_id.to_owned(),
        name,
    };
    let serde_json::Value::Number(number) = value else {
        return Err(invalid());
    };
    if let Some(int) = number.as_u64() {
        let limit = u32::try_from(int)
            .ok()
            .filter(|limit| (1..=MAX_LIMIT).contains(limit));
        return limit.map(Some).ok_or_else(invalid);
    }
    if let Some(float) = number.as_f64() {
        return whole_limit(float).map(Some).ok_or_else(invalid);
    }
    Err(invalid())
}

/// Reads `LiteLLM`'s `reasoning_effort_levels`: unknown level names are skipped, a missing array or
/// one without a known name is unknown, and a non-array or non-string item is refused.
fn read_litellm_efforts(
    entry: &serde_json::Map<String, serde_json::Value>,
    provider_id: &str,
    model_id: &str,
) -> Result<Option<ReasoningEfforts>, CatalogError> {
    let Some(value) = entry.get("reasoning_effort_levels") else {
        return Ok(None);
    };
    let serde_json::Value::Array(items) = value else {
        return Err(CatalogError::Invalid(format!(
            "reasoning_effort_levels of {provider_id}/{model_id} must be an array of strings"
        )));
    };
    let mut efforts = ReasoningEfforts::EMPTY;
    for item in items {
        let serde_json::Value::String(name) = item else {
            return Err(CatalogError::Invalid(format!(
                "reasoning_effort_levels of {provider_id}/{model_id} must be an array of strings"
            )));
        };
        if let Some(level) = ReasoningEffort::parse(name) {
            efforts = efforts.iter().chain([level]).collect();
        }
    }
    Ok((efforts != ReasoningEfforts::EMPTY).then_some(efforts))
}

/// Parses the pinned `LiteLLM` `model_prices_and_context_window.json`.
///
/// # Errors
///
/// [`CatalogError::Json`] when the bytes are not JSON, [`CatalogError::DuplicateModel`] when two
/// keys give one model, [`CatalogError::InvalidModelId`] when a model id is refused, and
/// [`CatalogError::InvalidLimit`] or [`CatalogError::Invalid`] for a bad flag or limit.
pub fn parse_litellm_catalog(
    json: &[u8],
    source_commit: &str,
    source_date: Date,
) -> Result<CatalogFile, CatalogError> {
    let value: serde_json::Value = serde_json::from_slice(json).map_err(CatalogError::Json)?;
    let object = value.as_object().ok_or_else(|| {
        CatalogError::Invalid("the LiteLLM catalog must be a JSON object".to_owned())
    })?;
    let mut models = Vec::new();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for (key, value) in object {
        let Some(entry) = value.as_object() else {
            continue;
        };
        if entry.get("mode").and_then(serde_json::Value::as_str) != Some("chat") {
            continue;
        }
        let Some(litellm_provider) = entry
            .get("litellm_provider")
            .and_then(serde_json::Value::as_str)
        else {
            continue;
        };
        let Some(provider_id) = provider_for(litellm_provider) else {
            continue;
        };
        let model_key = if let Some(rest) = key
            .strip_prefix(litellm_provider)
            .and_then(|rest| rest.strip_prefix('/'))
        {
            rest
        } else if litellm_provider == "cohere_chat" {
            key.as_str()
        } else {
            continue;
        };
        let model_id = clean_model_id(model_key).map_err(CatalogError::InvalidModelId)?;
        let capabilities = ModelCapabilities {
            vision: read_flag(entry, "supports_vision", provider_id, model_id)?,
            documents: read_flag(entry, "supports_pdf_input", provider_id, model_id)?,
            tools: read_flag(entry, "supports_function_calling", provider_id, model_id)?,
            json_schema: read_flag(entry, "supports_response_schema", provider_id, model_id)?,
            reasoning: read_flag(entry, "supports_reasoning", provider_id, model_id)?,
            reasoning_efforts: read_litellm_efforts(entry, provider_id, model_id)?,
            context_window: read_limit(entry, "max_input_tokens", provider_id, model_id)?,
            max_output_tokens: read_limit(entry, "max_output_tokens", provider_id, model_id)?,
        };
        let key = (provider_id.to_owned(), model_id.to_owned());
        if !seen.insert(key.clone()) {
            return Err(CatalogError::DuplicateModel {
                provider_id: key.0,
                model_id: key.1,
            });
        }
        models.push(CatalogModel {
            provider_id: provider_id.to_owned(),
            model_id: model_id.to_owned(),
            display_name: None,
            capabilities,
        });
    }
    models.sort_by(|a, b| {
        (a.provider_id.as_str(), a.model_id.as_str())
            .cmp(&(b.provider_id.as_str(), b.model_id.as_str()))
    });
    Ok(CatalogFile {
        source_commit: source_commit.to_owned(),
        source_date,
        models,
    })
}

/// The one canonical text of `models.json`: two-space indent, LF, a final newline, and unknown
/// fields left out.
///
/// # Errors
///
/// [`CatalogError::Json`] when the document cannot be serialized, and [`CatalogError::InvalidLimit`]
/// when a limit is out of range.
pub fn render_models_json(file: &CatalogFile) -> Result<String, CatalogError> {
    let mut models = file.models.clone();
    models.sort_by(|a, b| {
        (a.provider_id.as_str(), a.model_id.as_str())
            .cmp(&(b.provider_id.as_str(), b.model_id.as_str()))
    });
    let mut reprs = Vec::with_capacity(models.len());
    for model in &models {
        reprs.push(model_to_repr(model)?);
    }
    let repr = CatalogFileRepr {
        source_commit: file.source_commit.clone(),
        source_date: file.source_date,
        models: reprs,
    };
    let mut text = serde_json::to_string_pretty(&repr).map_err(CatalogError::Json)?;
    text.push('\n');
    Ok(text)
}

/// The dated extract of models.dev reasoning effort levels.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffortsFile {
    pub source_url: String,
    #[serde(with = "date_format")]
    pub source_date: Date,
    pub models: Vec<EffortsModel>,
}

/// One model of the models.dev extract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffortsModel {
    pub provider_id: String,
    pub model_id: String,
    pub efforts: Vec<String>,
}

/// The path of the models.dev efforts extract.
pub const EFFORTS_FILE: &str = "reasoning_efforts.json";
/// The URL the models.dev extract is downloaded from.
pub const MODELS_DEV_URL: &str = "https://models.dev/api.json";

/// Maps a models.dev provider id to axon's id.
fn axon_provider_for_models_dev(id: &str) -> Option<&'static str> {
    match id {
        "togetherai" => Some("together"),
        "fireworks-ai" => Some("fireworks"),
        "google" => Some("gemini"),
        "cloudflare-workers-ai" => Some("cloudflare"),
        _ => SUPPORTED_CATALOG_PROVIDERS
            .iter()
            .copied()
            .find(|provider| *provider == id || (*provider == "abacus" && id == "abacus")),
    }
}

/// Parses models.dev's `api.json` into the extract, keeping only models in `known`.
///
/// # Errors
///
/// [`CatalogError::Json`] when the bytes are not JSON.
pub fn parse_models_dev_efforts(
    json: &[u8],
    source_url: &str,
    source_date: Date,
    known: &BTreeSet<(String, String)>,
) -> Result<EffortsFile, CatalogError> {
    let value: serde_json::Value = serde_json::from_slice(json).map_err(CatalogError::Json)?;
    let providers = value.as_object().ok_or_else(|| {
        CatalogError::Invalid("the models.dev file must be a JSON object".to_owned())
    })?;
    let mut models = Vec::new();
    for (dev_provider, provider_value) in providers {
        let Some(provider_id) = axon_provider_for_models_dev(dev_provider) else {
            continue;
        };
        let Some(provider_models) = provider_value
            .get("models")
            .and_then(serde_json::Value::as_object)
        else {
            continue;
        };
        for (model_id, model_value) in provider_models {
            let key = (provider_id.to_owned(), model_id.clone());
            if !known.contains(&key) {
                continue;
            }
            let Some(options) = model_value
                .get("reasoning_options")
                .and_then(serde_json::Value::as_array)
            else {
                continue;
            };
            let mut efforts = ReasoningEfforts::EMPTY;
            let mut toggle = false;
            for option in options {
                match option.get("type").and_then(serde_json::Value::as_str) {
                    Some("effort") => {
                        if let Some(values) =
                            option.get("values").and_then(serde_json::Value::as_array)
                        {
                            for name in values {
                                if name.as_str() == Some("default") {
                                    continue;
                                }
                                if name.as_str() == Some("none") && provider_id == "together" {
                                    continue;
                                }
                                if let Some(level) = name.as_str().and_then(ReasoningEffort::parse)
                                {
                                    efforts = efforts.iter().chain([level]).collect();
                                }
                            }
                        }
                    }
                    Some("toggle") => toggle = true,
                    _ => {}
                }
            }
            if toggle && matches!(provider_id, "deepseek" | "fireworks") {
                efforts = efforts.iter().chain([ReasoningEffort::None]).collect();
            }
            if efforts == ReasoningEfforts::EMPTY {
                continue;
            }
            models.push(EffortsModel {
                provider_id: provider_id.to_owned(),
                model_id: model_id.clone(),
                efforts: efforts
                    .iter()
                    .map(|level| level.as_str().to_owned())
                    .collect(),
            });
        }
    }
    models.sort_by(|a, b| {
        (a.provider_id.as_str(), a.model_id.as_str())
            .cmp(&(b.provider_id.as_str(), b.model_id.as_str()))
    });
    Ok(EffortsFile {
        source_url: source_url.to_owned(),
        source_date,
        models,
    })
}

/// The canonical text of `reasoning_efforts.json`: two-space indent, LF, final newline, models
/// sorted by provider and model, and each model's levels in their standard order.
///
/// # Errors
///
/// [`CatalogError::Json`] when the document cannot be serialized.
pub fn render_efforts_json(file: &EffortsFile) -> Result<String, CatalogError> {
    let mut models = file.models.clone();
    models.sort_by(|a, b| {
        (a.provider_id.as_str(), a.model_id.as_str())
            .cmp(&(b.provider_id.as_str(), b.model_id.as_str()))
    });
    for model in &mut models {
        model.efforts.sort_by_key(|name| {
            ReasoningEffort::parse(name).map_or(255, |level| {
                ReasoningEffort::ALL
                    .iter()
                    .position(|candidate| *candidate == level)
                    .unwrap_or(255)
            })
        });
        model.efforts.dedup();
    }
    let file = EffortsFile {
        source_url: file.source_url.clone(),
        source_date: file.source_date,
        models,
    };
    let mut text = serde_json::to_string_pretty(&file).map_err(CatalogError::Json)?;
    text.push('\n');
    Ok(text)
}

/// Every `(provider_id, model_id)` the compiled catalog file and the overrides hold.
///
/// # Errors
///
/// [`CatalogError`] when either file is malformed.
pub fn known_model_keys(
    models_json: &str,
    overrides_toml: &str,
) -> Result<BTreeSet<(String, String)>, CatalogError> {
    let file = parse_models_file(models_json)?;
    let overrides = parse_overrides_file(overrides_toml)?;
    let mut keys: BTreeSet<(String, String)> = file
        .models
        .into_iter()
        .map(|model| (model.provider_id, model.model_id))
        .collect();
    for entry in overrides {
        keys.insert((entry.provider_id, entry.model_id));
    }
    Ok(keys)
}

/// Validates and parses `reasoning_efforts.json`.
fn parse_efforts_file(efforts_json: &str) -> Result<EffortsFile, CatalogError> {
    let file: EffortsFile = serde_json::from_str(efforts_json).map_err(CatalogError::Json)?;
    let mut previous: Option<(&str, &str)> = None;
    for model in &file.models {
        let key = (model.provider_id.as_str(), model.model_id.as_str());
        if previous == Some(key) {
            return Err(CatalogError::DuplicateModel {
                provider_id: model.provider_id.clone(),
                model_id: model.model_id.clone(),
            });
        }
        if previous.is_some_and(|previous| previous > key) {
            return Err(CatalogError::Invalid(
                "reasoning_efforts.json must be sorted by provider_id and model_id".to_owned(),
            ));
        }
        if model.efforts.is_empty() {
            return Err(CatalogError::Invalid(format!(
                "reasoning_efforts.json has an empty effort list for {}/{}",
                model.provider_id, model.model_id
            )));
        }
        for name in &model.efforts {
            if ReasoningEffort::parse(name).is_none() {
                return Err(CatalogError::Invalid(format!(
                    "reasoning_efforts.json names the unknown level {name} for {}/{}",
                    model.provider_id, model.model_id
                )));
            }
        }
        previous = Some(key);
    }
    Ok(file)
}

/// Parses and validates the three committed catalog files.
///
/// # Errors
///
/// [`CatalogError`] when a file is malformed, a model is duplicated or out of order, a limit is
/// out of range, an override is duplicated, or an alias is invalid, names a provider a built-in
/// alias cannot use, names a model the catalog does not hold, or lacks a supported provider.
pub fn validate_catalog_files(
    models_json: &str,
    overrides_toml: &str,
    aliases_toml: &str,
    efforts_json: &str,
) -> Result<Catalog, CatalogError> {
    let file = parse_models_file(models_json)?;
    let overrides = parse_overrides_file(overrides_toml)?;
    let efforts = parse_efforts_file(efforts_json)?;
    let mut merged: BTreeSet<(String, String)> = file
        .models
        .iter()
        .map(|model| (model.provider_id.clone(), model.model_id.clone()))
        .collect();
    for entry in &overrides {
        merged.insert((entry.provider_id.clone(), entry.model_id.clone()));
    }
    let aliases = parse_aliases_file(aliases_toml, &merged)?;
    Ok(Catalog {
        source_date: file.source_date,
        models: file.models,
        overrides,
        aliases,
        efforts,
    })
}

/// Parses `models.json` and enforces that its models are sorted and unique.
fn parse_models_file(models_json: &str) -> Result<CatalogFile, CatalogError> {
    let file: CatalogFile = serde_json::from_str(models_json).map_err(CatalogError::Json)?;
    let mut previous: Option<(&str, &str)> = None;
    for model in &file.models {
        let key = (model.provider_id.as_str(), model.model_id.as_str());
        if previous == Some(key) {
            return Err(CatalogError::DuplicateModel {
                provider_id: model.provider_id.clone(),
                model_id: model.model_id.clone(),
            });
        }
        if previous.is_some_and(|previous| previous > key) {
            return Err(CatalogError::Invalid(
                "models.json must be sorted by provider_id and model_id".to_owned(),
            ));
        }
        previous = Some(key);
    }
    Ok(file)
}

/// Parses `overrides.toml` and refuses duplicate or out-of-range entries.
fn parse_overrides_file(overrides_toml: &str) -> Result<Vec<OverrideEntry>, CatalogError> {
    let overrides_file: OverridesFile =
        toml::from_str(overrides_toml).map_err(CatalogError::Toml)?;
    let mut overrides = Vec::with_capacity(overrides_file.overrides.len());
    let mut keys: BTreeSet<(String, String)> = BTreeSet::new();
    for entry in overrides_file.overrides {
        if entry.provider_id.is_empty() {
            return Err(CatalogError::Invalid(
                "an override needs a provider id".to_owned(),
            ));
        }
        let model_id = clean_model_id(&entry.model_id).map_err(CatalogError::InvalidModelId)?;
        if entry
            .display_name
            .as_deref()
            .is_some_and(|name| name.trim().is_empty())
        {
            return Err(CatalogError::Invalid(
                "a display name must not be blank".to_owned(),
            ));
        }
        let entry = OverrideEntry {
            model_id: model_id.to_owned(),
            ..entry
        };
        validate_limits(
            &entry.provider_id,
            &entry.model_id,
            &ModelCapabilities {
                context_window: entry.context_window,
                max_output_tokens: entry.max_output_tokens,
                ..ModelCapabilities::default()
            },
        )?;
        if let Some(levels) = &entry.reasoning_efforts {
            for level in levels {
                if ReasoningEffort::parse(level).is_none() {
                    return Err(CatalogError::Invalid(format!(
                        "the override for {}/{} names the unknown level {level}",
                        entry.provider_id, entry.model_id
                    )));
                }
            }
        }
        let key = (entry.provider_id.clone(), entry.model_id.clone());
        if !keys.insert(key) {
            return Err(CatalogError::Invalid(format!(
                "the override for {}/{} appears twice",
                entry.provider_id, entry.model_id
            )));
        }
        overrides.push(entry);
    }
    Ok(overrides)
}

/// Parses `aliases.toml` and validates every built-in alias against the merged catalog.
fn parse_aliases_file(
    aliases_toml: &str,
    merged: &BTreeSet<(String, String)>,
) -> Result<Vec<BuiltInAlias>, CatalogError> {
    let aliases_file: AliasesFile = toml::from_str(aliases_toml).map_err(CatalogError::Toml)?;
    let mut aliases = Vec::with_capacity(aliases_file.aliases.len());
    let mut seen_aliases: BTreeSet<String> = BTreeSet::new();
    for alias in aliases_file.aliases {
        let name = clean_alias(&alias.alias)
            .map_err(|error| CatalogError::Invalid(format!("invalid alias: {}", error.reason())))?
            .to_owned();
        if !seen_aliases.insert(name.clone()) {
            return Err(CatalogError::Invalid(format!(
                "the alias {name} appears twice"
            )));
        }
        if alias.steps.is_empty() {
            return Err(CatalogError::Invalid(format!(
                "the alias {name} has no steps"
            )));
        }
        for step in &alias.steps {
            validate_alias_step(&name, step, merged)?;
        }
        aliases.push(alias);
    }
    for required in ["auto", "coder"] {
        let Some(alias) = aliases.iter().find(|alias| alias.alias == required) else {
            return Err(CatalogError::Invalid(format!(
                "the built-in alias {required} is missing"
            )));
        };
        for provider in SUPPORTED_CATALOG_PROVIDERS {
            if !alias.steps.iter().any(|step| step.provider_id == *provider) {
                return Err(CatalogError::Invalid(format!(
                    "the built-in alias {required} has no step for {provider}"
                )));
            }
        }
    }
    Ok(aliases)
}

fn validate_alias_step(
    name: &str,
    step: &BuiltInStep,
    merged: &BTreeSet<(String, String)>,
) -> Result<(), CatalogError> {
    if step.provider_id.is_empty() {
        return Err(CatalogError::Invalid(format!(
            "the alias {name} names a step without a provider"
        )));
    }
    let model_id = clean_model_id(&step.model_id).map_err(CatalogError::InvalidModelId)?;
    if step.provider_id == "custom"
        || step.provider_id == "ollama"
        || EXPERIMENTAL_PROVIDERS.contains(&step.provider_id.as_str())
    {
        return Err(CatalogError::Invalid(format!(
            "the alias {name} names a provider that cannot be built in: {}",
            step.provider_id
        )));
    }
    if model_id != step.model_id {
        return Err(CatalogError::Invalid(format!(
            "the alias {name} names {}/{model_id} with spaces around it",
            step.provider_id
        )));
    }
    if !merged.contains(&(step.provider_id.clone(), model_id.to_owned())) {
        return Err(CatalogError::Invalid(format!(
            "the alias {name} names {}/{model_id}, which the catalog does not hold",
            step.provider_id
        )));
    }
    Ok(())
}

/// The compiled-in model catalog, its overrides and the built-in aliases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalog {
    source_date: Date,
    models: Vec<CatalogModel>,
    overrides: Vec<OverrideEntry>,
    aliases: Vec<BuiltInAlias>,
    efforts: EffortsFile,
}

impl Catalog {
    /// Parses the compiled-in `backend/catalog/` files.
    ///
    /// # Errors
    ///
    /// [`CatalogError`] when the committed files break a rule.
    pub fn compiled() -> Result<Self, CatalogError> {
        validate_catalog_files(
            include_str!("../../../catalog/models.json"),
            include_str!("../../../catalog/overrides.toml"),
            include_str!("../../../catalog/aliases.toml"),
            include_str!("../../../catalog/reasoning_efforts.json"),
        )
    }

    /// A catalog from its parts, for tests.
    #[must_use]
    pub fn from_parts(
        source_date: Date,
        models: Vec<CatalogModel>,
        overrides: Vec<OverrideEntry>,
        aliases: Vec<BuiltInAlias>,
        efforts: EffortsFile,
    ) -> Self {
        Self {
            source_date,
            models,
            overrides,
            aliases,
            efforts,
        }
    }

    /// The built-in aliases in file order.
    #[must_use]
    pub fn built_in_aliases(&self) -> &[BuiltInAlias] {
        &self.aliases
    }

    /// The built-in alias `alias`.
    #[must_use]
    pub fn built_in_alias(&self, alias: &str) -> Option<&BuiltInAlias> {
        self.aliases.iter().find(|entry| entry.alias == alias)
    }

    /// The merged models: the compiled catalog with the overrides applied, plus override-only
    /// models, ordered by provider and model.
    #[must_use]
    pub fn merged_models(&self) -> Vec<CatalogModel> {
        let mut merged: BTreeMap<(String, String), CatalogModel> = self
            .models
            .iter()
            .map(|model| {
                (
                    (model.provider_id.clone(), model.model_id.clone()),
                    model.clone(),
                )
            })
            .collect();
        let mut override_levels: BTreeSet<(String, String)> = BTreeSet::new();
        for entry in &self.overrides {
            let key = (entry.provider_id.clone(), entry.model_id.clone());
            let model = merged.entry(key.clone()).or_insert_with(|| CatalogModel {
                provider_id: entry.provider_id.clone(),
                model_id: entry.model_id.clone(),
                display_name: None,
                capabilities: ModelCapabilities::default(),
            });
            if let Some(name) = &entry.display_name {
                model.display_name = Some(name.clone());
            }
            let capabilities = &mut model.capabilities;
            if entry.vision.is_some() {
                capabilities.vision = entry.vision;
            }
            if entry.documents.is_some() {
                capabilities.documents = entry.documents;
            }
            if entry.tools.is_some() {
                capabilities.tools = entry.tools;
            }
            if entry.json_schema.is_some() {
                capabilities.json_schema = entry.json_schema;
            }
            if entry.reasoning.is_some() {
                capabilities.reasoning = entry.reasoning;
            }
            if let Some(levels) = &entry.reasoning_efforts {
                override_levels.insert(key);
                capabilities.reasoning_efforts = Some(
                    levels
                        .iter()
                        .filter_map(|level| ReasoningEffort::parse(level))
                        .collect(),
                );
            }
            if entry.context_window.is_some() {
                capabilities.context_window = entry.context_window;
            }
            if entry.max_output_tokens.is_some() {
                capabilities.max_output_tokens = entry.max_output_tokens;
            }
        }
        // The dated extract fills the levels that no override set, override-only models included.
        for extracted in &self.efforts.models {
            let key = (extracted.provider_id.clone(), extracted.model_id.clone());
            if override_levels.contains(&key) {
                continue;
            }
            if let Some(model) = merged.get_mut(&key) {
                model.capabilities.reasoning_efforts = Some(
                    extracted
                        .efforts
                        .iter()
                        .filter_map(|level| ReasoningEffort::parse(level))
                        .collect(),
                );
            }
        }
        merged.into_values().collect()
    }

    /// Syncs the catalog into the `models` table in one transaction under the catalog's advisory
    /// lock. When the table is empty or holds no newer date than this catalog, it upserts the
    /// merged compiled catalog; when a newer refresh is stored, it only applies the overrides.
    ///
    /// # Errors
    ///
    /// [`RouterError`] when the database fails.
    #[tracing::instrument(skip_all)]
    pub async fn sync(&self, pool: &PgPool) -> Result<(), RouterError> {
        let mut tx = pool.begin().await.map_err(DataError::from)?;
        models::lock_catalog(&mut tx).await?;
        let newest = models::max_source_date(&mut tx).await?;
        let overwrite = newest.is_none_or(|date| date <= self.source_date);
        if overwrite {
            let merged = self.merged_models();
            let inputs: Vec<CatalogModelInput<'_>> = merged
                .iter()
                .map(|model| CatalogModelInput {
                    provider_id: &model.provider_id,
                    model_id: &model.model_id,
                    display_name: model.display_name.as_deref(),
                    capabilities: &model.capabilities,
                    source_date: self.source_date,
                })
                .collect();
            models::replace_compiled(&mut tx, &inputs, self.source_date).await?;
        } else {
            let override_levels: BTreeSet<(String, String)> = self
                .overrides
                .iter()
                .filter(|entry| entry.reasoning_efforts.is_some())
                .map(|entry| (entry.provider_id.clone(), entry.model_id.clone()))
                .collect();
            let extract: Vec<(String, String, Vec<ReasoningEffort>)> = self
                .efforts
                .models
                .iter()
                .filter(|model| {
                    !override_levels.contains(&(model.provider_id.clone(), model.model_id.clone()))
                })
                .map(|model| {
                    (
                        model.provider_id.clone(),
                        model.model_id.clone(),
                        model
                            .efforts
                            .iter()
                            .filter_map(|level| ReasoningEffort::parse(level))
                            .collect(),
                    )
                })
                .collect();
            let parsed: Vec<Option<Vec<ReasoningEffort>>> = self
                .overrides
                .iter()
                .map(|entry| {
                    entry.reasoning_efforts.as_ref().map(|levels| {
                        levels
                            .iter()
                            .filter_map(|level| ReasoningEffort::parse(level))
                            .collect()
                    })
                })
                .collect();
            let overrides: Vec<ModelOverrideInput<'_>> = self
                .overrides
                .iter()
                .zip(&parsed)
                .map(|(entry, efforts)| ModelOverrideInput {
                    provider_id: &entry.provider_id,
                    model_id: &entry.model_id,
                    display_name: entry.display_name.as_deref(),
                    vision: entry.vision,
                    documents: entry.documents,
                    tools: entry.tools,
                    json_schema: entry.json_schema,
                    reasoning: entry.reasoning,
                    reasoning_efforts: efforts.as_deref(),
                    context_window: entry.context_window,
                    max_output_tokens: entry.max_output_tokens,
                })
                .collect();
            models::apply_overrides(&mut tx, &overrides, self.source_date).await?;
            let inputs: Vec<models::ModelEffortsInput<'_>> = extract
                .iter()
                .map(
                    |(provider_id, model_id, efforts)| models::ModelEffortsInput {
                        provider_id,
                        model_id,
                        efforts,
                    },
                )
                .collect();
            models::apply_efforts(&mut tx, &inputs).await?;
        }
        tx.commit().await.map_err(DataError::from)?;
        Ok(())
    }
}
