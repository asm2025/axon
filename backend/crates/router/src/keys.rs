//! The key service: validates inputs against the provider descriptor, runs `check_key` outside any
//! database transaction, and applies the revision guard and the patch secret rules.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axon_config::AddressPolicy;
use axon_core::gateway::{EffortMap, EffortValue, KeySettings, ModelSettings, valid_effort_name};
use axon_core::{Clock, KeyStatus, OwnerScope, ProviderCredentialId, clean_model_id, clean_name};
use axon_data::DataError;
use axon_data::credentials::{CheckResult, CredentialRow};
use axon_data::providers;
use axon_keys::{CreateStoredKey, KeyStore, OpenedKey, UpdateStoredKey};
use secrecy::{ExposeSecret, SecretString};
use sqlx::PgPool;
use time::OffsetDateTime;
use tracing::instrument;

use crate::error::RouterError;
use crate::provider::{
    KeyFieldKind, OpenedCredential, Provider, ProviderDescriptor, ProviderError,
};
use crate::registry::ProviderRegistry;

/// The limit of one `check_key` call. It is well under the 30 s limit of `/api/v1`.
pub const KEY_CHECK_TIMEOUT: Duration = Duration::from_secs(10);

const PROVIDER_UNAVAILABLE: &str = "the provider is not available";
const UNKNOWN_FIELD: &str = "a key field is not recognized";
const INVALID_FIELD_VALUE: &str = "a key field value is not valid";
const MISSING_FIELD: &str = "a required key field is missing";
const INVALID_SECRET: &str = "the key secret is not valid";
const UNEXPECTED_SECRET: &str = "the provider takes no secret";
const NO_KEY_FIELDS: &str = "the provider takes no key";
const NOTICE_REQUIRED: &str = "the provider's notice must be accepted";
const SECRET_REQUIRED: &str = "the secret is required for this change";
const SECRET_WITHOUT_CHANGE: &str = "a new secret needs the field that requires it";
const PATCH_EMPTY: &str = "the patch changes nothing";
const REFUSED: &str = "the provider refused the key";

const MAX_CONFIG_CHARS: usize = 2048;
const MAX_SECRET_CHARS: usize = 4096;

/// The input of [`ProviderKeys::create`].
pub struct CreateKeyInput<'a> {
    /// The provider the key is for.
    pub provider_id: &'a str,
    /// The owner's name for the key.
    pub label: &'a str,
    /// The secret, when the provider takes one.
    pub secret: Option<&'a SecretString>,
    /// The non-secret fields.
    pub config: &'a BTreeMap<String, String>,
    /// The settings of the key.
    pub settings: Option<&'a KeySettings>,
    /// Whether the owner accepted the provider's notice.
    pub accept_notice: bool,
}

/// The input of [`ProviderKeys::update`]; a field left out stays as it is.
pub struct UpdateKeyInput<'a> {
    /// A new label.
    pub label: Option<&'a str>,
    /// Whether the key becomes the default.
    pub is_default: Option<bool>,
    /// The non-secret fields, replacing the stored ones.
    pub config: Option<&'a BTreeMap<String, String>>,
    /// The settings of the key, replacing the stored ones; `{}` clears them.
    pub settings: Option<&'a KeySettings>,
    /// A new secret, only alongside a change that requires one.
    pub secret: Option<&'a SecretString>,
}

/// The key service over a [`KeyStore`] and the registered providers.
#[derive(Clone)]
pub struct ProviderKeys {
    keys: KeyStore,
    registry: Arc<ProviderRegistry>,
    pool: PgPool,
    clock: Arc<dyn Clock>,
    address_policy: AddressPolicy,
    check_timeout: Duration,
}

impl ProviderKeys {
    /// A service over `keys`, checking through `registry` and reading provider state from `pool`.
    #[must_use]
    pub fn new(
        keys: KeyStore,
        registry: Arc<ProviderRegistry>,
        pool: PgPool,
        clock: Arc<dyn Clock>,
        address_policy: AddressPolicy,
    ) -> Self {
        Self {
            keys,
            registry,
            pool,
            clock,
            address_policy,
            check_timeout: KEY_CHECK_TIMEOUT,
        }
    }

    /// A copy of this service with another limit for one `check_key` call. For tests.
    #[must_use]
    pub fn with_check_timeout(mut self, timeout: Duration) -> Self {
        self.check_timeout = timeout;
        self
    }

    /// The keys of `scope`'s owner.
    ///
    /// # Errors
    ///
    /// As [`KeyStore::list`].
    #[instrument(skip_all)]
    pub async fn list(&self, scope: OwnerScope) -> Result<Vec<CredentialRow>, RouterError> {
        Ok(self.keys.list(scope).await?)
    }

    /// The key `id` of `scope`'s owner.
    ///
    /// # Errors
    ///
    /// As [`KeyStore::get`].
    #[instrument(skip_all)]
    pub async fn get(
        &self,
        scope: OwnerScope,
        id: ProviderCredentialId,
    ) -> Result<CredentialRow, RouterError> {
        Ok(self.keys.get(scope, id).await?)
    }

    /// Creates a key of `scope`'s owner, after checking it against its provider.
    ///
    /// # Errors
    ///
    /// [`RouterError::Validation`] for bad input or a key the provider refuses,
    /// [`RouterError::Forbidden`] for a `personal_only` provider on a team scope, and as
    /// [`KeyStore::create`].
    #[instrument(skip_all)]
    pub async fn create(
        &self,
        scope: OwnerScope,
        input: &CreateKeyInput<'_>,
    ) -> Result<CredentialRow, RouterError> {
        let label = clean_name(input.label)?;
        let settings = input
            .settings
            .map(validate_settings)
            .transpose()?
            .unwrap_or_default();
        let (provider, descriptor) = self.available_provider(input.provider_id).await?;
        ensure_scope_allows(scope, &descriptor)?;
        if descriptor.key_fields.is_empty() {
            return Err(RouterError::Validation(NO_KEY_FIELDS));
        }
        if descriptor.notice.is_some() && !input.accept_notice {
            return Err(RouterError::Validation(NOTICE_REQUIRED));
        }
        let config = normalize_config(&descriptor, input.config, &self.address_policy)?;
        let secret = validate_secret(&descriptor, input.secret)?;
        let credential = OpenedCredential {
            secret: secret.clone(),
            config: config.clone(),
        };
        let now = self.clock.now();
        let result = self.run_check(&provider, &credential).await;
        let (status, checked_at) = save_outcome(&result, now)?;
        let notice_accepted_at =
            (descriptor.notice.is_some() && input.accept_notice).then_some(now);
        let stored = self
            .keys
            .create(
                scope,
                &CreateStoredKey {
                    provider_id: input.provider_id,
                    label,
                    secret: secret.as_ref(),
                    config: &config,
                    settings: &settings,
                    status,
                    checked_at,
                    notice_accepted_at,
                },
            )
            .await?;
        Ok(stored)
    }

    /// Applies `input` to the key `id` of `scope`'s owner.
    ///
    /// # Errors
    ///
    /// [`RouterError::Validation`] for bad input or a key the provider refuses,
    /// [`RouterError::Conflict`] when the key changed since it was read, and as
    /// [`KeyStore::update`].
    #[instrument(skip_all)]
    pub async fn update(
        &self,
        scope: OwnerScope,
        id: ProviderCredentialId,
        input: &UpdateKeyInput<'_>,
    ) -> Result<CredentialRow, RouterError> {
        if input.label.is_none()
            && input.is_default.is_none()
            && input.config.is_none()
            && input.settings.is_none()
            && input.secret.is_none()
        {
            return Err(RouterError::Validation(PATCH_EMPTY));
        }
        let label = input.label.map(clean_name).transpose()?;
        let settings = input.settings.map(validate_settings).transpose()?;
        let row = self.keys.get(scope, id).await?;
        let provider_plan = if input.config.is_none() && input.secret.is_none() {
            None
        } else if let Some(provider) = self.registry.get(&row.provider_id).cloned() {
            let descriptor = provider.descriptor().clone();
            let plan = plan_patch(&descriptor, &row, input, &self.address_policy)?;
            Some((provider, descriptor, plan))
        } else if input.secret.is_some() || input.config.is_some_and(|config| config != &row.config)
        {
            return Err(RouterError::Validation(PROVIDER_UNAVAILABLE));
        } else {
            None
        };
        let (sent_config, new_secret, status, checked_at) = match provider_plan {
            Some((provider, descriptor, plan)) => {
                if plan.sent_config.is_some() || plan.new_secret.is_some() {
                    ensure_scope_allows(scope, &descriptor)?;
                    self.ensure_provider_enabled(&row.provider_id).await?;
                }
                if plan.needs_check {
                    let config = plan
                        .sent_config
                        .clone()
                        .unwrap_or_else(|| row.config.clone());
                    let credential = if let Some(secret) = &plan.new_secret {
                        OpenedCredential {
                            secret: Some(secret.clone()),
                            config,
                        }
                    } else if row.has_secret {
                        let opened = self.keys.open(scope, id).await?;
                        OpenedCredential {
                            secret: opened.secret,
                            config,
                        }
                    } else {
                        OpenedCredential {
                            secret: None,
                            config,
                        }
                    };
                    let now = self.clock.now();
                    let result = self.run_check(&provider, &credential).await;
                    let (status, checked_at) = save_outcome(&result, now)?;
                    (
                        plan.sent_config,
                        plan.new_secret,
                        Some(status),
                        Some(checked_at),
                    )
                } else {
                    (plan.sent_config, plan.new_secret, None, None)
                }
            }
            None => (None, None, None, None),
        };
        let settings = settings.filter(|settings| *settings != row.settings);
        let is_default = input
            .is_default
            .filter(|enabled| *enabled != row.is_default);
        if label.is_none()
            && is_default.is_none()
            && sent_config.is_none()
            && new_secret.is_none()
            && settings.is_none()
        {
            return Ok(row);
        }
        let expected_revision =
            (sent_config.is_some() || new_secret.is_some()).then_some(row.revision);
        let stored = self
            .keys
            .update(
                scope,
                id,
                &UpdateStoredKey {
                    label,
                    is_default,
                    config: sent_config.as_ref(),
                    settings: settings.as_ref(),
                    secret: new_secret.as_ref(),
                    status,
                    checked_at,
                    expected_revision,
                },
            )
            .await?;
        Ok(stored)
    }

    /// Replaces the secret of the key `id` of `scope`'s owner after checking it.
    ///
    /// # Errors
    ///
    /// [`RouterError::Validation`] for a refused key or bad secret,
    /// [`RouterError::Conflict`] when the key changed since it was read, and as
    /// [`KeyStore::rotate`].
    #[instrument(skip_all)]
    pub async fn rotate(
        &self,
        scope: OwnerScope,
        id: ProviderCredentialId,
        secret: &SecretString,
    ) -> Result<CredentialRow, RouterError> {
        let row = self.keys.get(scope, id).await?;
        let (provider, descriptor) = self.available_provider(&row.provider_id).await?;
        ensure_scope_allows(scope, &descriptor)?;
        let Some(secret) = validate_secret(&descriptor, Some(secret))? else {
            return Err(RouterError::Validation(UNEXPECTED_SECRET));
        };
        let credential = OpenedCredential {
            secret: Some(secret.clone()),
            config: row.config.clone(),
        };
        let now = self.clock.now();
        let result = self.run_check(&provider, &credential).await;
        let (status, checked_at) = save_outcome(&result, now)?;
        let stored = self
            .keys
            .rotate(scope, id, row.revision, &secret, status, checked_at)
            .await?;
        Ok(stored)
    }

    /// Checks the key `id` of `scope`'s owner and saves the result.
    ///
    /// # Errors
    ///
    /// [`RouterError::Validation`] when the provider is unavailable, [`RouterError::Conflict`] when
    /// the key changed since it was read or a check that started later was saved, and as
    /// [`KeyStore::open`].
    #[instrument(skip_all)]
    pub async fn check(
        &self,
        scope: OwnerScope,
        id: ProviderCredentialId,
    ) -> Result<CredentialRow, RouterError> {
        let row = self.keys.get(scope, id).await?;
        let (provider, descriptor) = self.available_provider(&row.provider_id).await?;
        ensure_scope_allows(scope, &descriptor)?;
        let OpenedKey {
            row: opened_row,
            secret,
        } = self.keys.open(scope, id).await?;
        let credential = OpenedCredential {
            secret,
            config: opened_row.config.clone(),
        };
        // The start, not the end: of two overlapping checks, the one that started last counts.
        let checked_at = self.clock.now();
        let result = self.run_check(&provider, &credential).await;
        let check = CheckResult {
            expected_revision: opened_row.revision,
            previous_checked_at: opened_row.checked_at,
            status: check_route_status(&result),
            checked_at,
        };
        let stored = self.keys.set_status(scope, id, &check).await?;
        Ok(stored)
    }

    /// Deletes the key `id` of `scope`'s owner. It works whatever the provider's state is.
    ///
    /// # Errors
    ///
    /// As [`KeyStore::delete`].
    #[instrument(skip_all)]
    pub async fn delete(
        &self,
        scope: OwnerScope,
        id: ProviderCredentialId,
    ) -> Result<CredentialRow, RouterError> {
        Ok(self.keys.delete(scope, id).await?)
    }

    async fn available_provider(
        &self,
        provider_id: &str,
    ) -> Result<(Arc<dyn Provider>, ProviderDescriptor), RouterError> {
        let provider = self
            .registry
            .get(provider_id)
            .cloned()
            .ok_or(RouterError::Validation(PROVIDER_UNAVAILABLE))?;
        let descriptor = provider.descriptor().clone();
        self.ensure_provider_enabled(provider_id).await?;
        Ok((provider, descriptor))
    }

    async fn ensure_provider_enabled(&self, provider_id: &str) -> Result<(), RouterError> {
        let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
        let row = providers::get(&mut conn, provider_id).await?;
        if row.is_some_and(|row| row.enabled) {
            Ok(())
        } else {
            Err(RouterError::Validation(PROVIDER_UNAVAILABLE))
        }
    }

    async fn run_check(
        &self,
        provider: &Arc<dyn Provider>,
        credential: &OpenedCredential,
    ) -> Result<(), ProviderError> {
        match tokio::time::timeout(self.check_timeout, provider.check_key(credential)).await {
            Ok(result) => result,
            Err(_) => Err(ProviderError::Timeout),
        }
    }
}

fn ensure_scope_allows(
    scope: OwnerScope,
    descriptor: &ProviderDescriptor,
) -> Result<(), RouterError> {
    if descriptor.personal_only && !scope.is_personal() {
        Err(RouterError::Forbidden)
    } else {
        Ok(())
    }
}

/// Validates and normalizes the settings of a key: names and value texts are trimmed, bounds are
/// enforced, and unknown shapes are refused with fixed text that never quotes a value.
fn validate_settings(settings: &KeySettings) -> Result<KeySettings, RouterError> {
    if settings.models.len() > 200 {
        return Err(RouterError::Validation(
            "a key can define settings for at most 200 models",
        ));
    }
    let mut models = BTreeMap::new();
    for (model_id, model) in &settings.models {
        let model_id = clean_model_id(model_id)?;
        if models.contains_key(model_id) {
            return Err(RouterError::Validation(
                "a model id in the key settings appears twice",
            ));
        }
        models.insert(
            model_id.to_owned(),
            ModelSettings {
                reasoning_efforts: model
                    .reasoning_efforts
                    .as_ref()
                    .map(validate_effort_map)
                    .transpose()?,
            },
        );
    }
    Ok(KeySettings {
        reasoning_efforts: settings
            .reasoning_efforts
            .as_ref()
            .map(validate_effort_map)
            .transpose()?,
        models,
    })
}

fn validate_effort_map(map: &EffortMap) -> Result<EffortMap, RouterError> {
    if map.len() > 32 {
        return Err(RouterError::Validation(
            "a reasoning effort dictionary takes at most 32 levels",
        ));
    }
    let mut out = BTreeMap::new();
    for (name, value) in map.iter() {
        let trimmed = name.trim();
        if !valid_effort_name(trimmed) || trimmed.chars().count() > 64 {
            return Err(RouterError::Validation(
                "a reasoning effort level name is not valid",
            ));
        }
        if out.contains_key(trimmed) {
            return Err(RouterError::Validation(
                "a reasoning effort level name appears twice",
            ));
        }
        let value = match value {
            Some(EffortValue::Text(text)) => {
                let trimmed = text.trim();
                if !valid_effort_name(trimmed) || trimmed.chars().count() > 64 {
                    return Err(RouterError::Validation(
                        "a reasoning effort value is not valid",
                    ));
                }
                Some(EffortValue::Text(trimmed.to_owned()))
            }
            Some(EffortValue::Number(number)) => Some(EffortValue::Number(number.clone())),
            Some(EffortValue::Bool(value)) => Some(EffortValue::Bool(*value)),
            None => None,
        };
        out.insert(trimmed.to_owned(), value);
    }
    Ok(EffortMap(out))
}

/// What a patch sends after validation and the guard checks.
struct PatchPlan {
    /// The non-secret fields to write, when they changed. A config equal to the stored one counts
    /// as not sent.
    sent_config: Option<BTreeMap<String, String>>,
    /// The trimmed new secret, when one is sent.
    new_secret: Option<SecretString>,
    /// Whether the patch checks the key again.
    needs_check: bool,
}

/// Validates a patch's fields and refuses a secret sent without the field that requires it, or a
/// change of that field on a key with a secret and no new secret.
fn plan_patch(
    descriptor: &ProviderDescriptor,
    row: &CredentialRow,
    input: &UpdateKeyInput<'_>,
    policy: &AddressPolicy,
) -> Result<PatchPlan, RouterError> {
    let new_config = match input.config {
        Some(config) => Some(normalize_config(descriptor, config, policy)?),
        None => None,
    };
    let new_secret = match input.secret {
        Some(secret) => {
            let Some(trimmed) = validate_secret(descriptor, Some(secret))? else {
                return Err(RouterError::Validation(UNEXPECTED_SECRET));
            };
            Some(trimmed)
        }
        None => None,
    };
    let config_changed = new_config
        .as_ref()
        .is_some_and(|config| config != &row.config);
    let sent_config = if config_changed { new_config } else { None };
    let mut recheck = false;
    let mut require_secret = false;
    if let Some(config) = &sent_config {
        for field in &descriptor.key_fields {
            if config.get(field.name) != row.config.get(field.name) {
                recheck |= field.recheck_on_change;
                require_secret |= field.require_secret_on_change;
            }
        }
    }
    if input.secret.is_some() && !require_secret {
        return Err(RouterError::Validation(SECRET_WITHOUT_CHANGE));
    }
    if require_secret && row.has_secret && new_secret.is_none() {
        return Err(RouterError::Validation(SECRET_REQUIRED));
    }
    Ok(PatchPlan {
        sent_config,
        needs_check: new_secret.is_some() || recheck,
        new_secret,
    })
}

/// Normalizes and validates `config` against `descriptor` and `policy`.
fn normalize_config(
    descriptor: &ProviderDescriptor,
    config: &BTreeMap<String, String>,
    policy: &AddressPolicy,
) -> Result<BTreeMap<String, String>, RouterError> {
    let mut normalized = BTreeMap::new();
    for (name, value) in config {
        let Some(field) = descriptor
            .key_fields
            .iter()
            .find(|field| field.name == name.as_str())
        else {
            return Err(RouterError::Validation(UNKNOWN_FIELD));
        };
        if field.kind == KeyFieldKind::Secret {
            return Err(RouterError::Validation(UNKNOWN_FIELD));
        }
        let trimmed = value.trim();
        if !is_valid_value(trimmed, MAX_CONFIG_CHARS) {
            return Err(RouterError::Validation(INVALID_FIELD_VALUE));
        }
        if field.kind == KeyFieldKind::Url {
            let url = url::Url::parse(trimmed)
                .map_err(|_| RouterError::Validation(INVALID_FIELD_VALUE))?;
            policy
                .check_base_url(&url)
                .map_err(|_| RouterError::Validation(INVALID_FIELD_VALUE))?;
        }
        normalized.insert(name.clone(), trimmed.to_owned());
    }
    for field in &descriptor.key_fields {
        if field.kind != KeyFieldKind::Secret
            && field.required
            && !normalized.contains_key(field.name)
        {
            return Err(RouterError::Validation(MISSING_FIELD));
        }
    }
    Ok(normalized)
}

/// Validates and trims `secret` against `descriptor`.
fn validate_secret(
    descriptor: &ProviderDescriptor,
    secret: Option<&SecretString>,
) -> Result<Option<SecretString>, RouterError> {
    let spec = descriptor
        .key_fields
        .iter()
        .find(|field| field.kind == KeyFieldKind::Secret);
    let Some(secret) = secret else {
        if spec.is_some_and(|field| field.required) {
            return Err(RouterError::Validation(MISSING_FIELD));
        }
        return Ok(None);
    };
    if spec.is_none() {
        return Err(RouterError::Validation(UNEXPECTED_SECRET));
    }
    let trimmed = secret.expose_secret().trim();
    if !is_valid_value(trimmed, MAX_SECRET_CHARS) {
        return Err(RouterError::Validation(INVALID_SECRET));
    }
    Ok(Some(SecretString::from(trimmed.to_owned())))
}

fn is_valid_value(value: &str, max_chars: usize) -> bool {
    !value.is_empty() && value.chars().count() <= max_chars && !value.chars().any(char::is_control)
}

/// Maps the result of a check on create, rotate or a re-checking patch to what is stored. A
/// refused key fails the write; an unreachable provider stores the key as unchecked.
fn save_outcome(
    result: &Result<(), ProviderError>,
    now: OffsetDateTime,
) -> Result<(KeyStatus, Option<OffsetDateTime>), RouterError> {
    match result {
        Ok(()) => Ok((KeyStatus::Valid, Some(now))),
        Err(ProviderError::AuthFailed { .. } | ProviderError::Rejected { .. }) => {
            Err(RouterError::Validation(REFUSED))
        }
        Err(_) => Ok((KeyStatus::Unchecked, None)),
    }
}

/// Maps the result of a check on an existing key to the status it stores.
fn check_route_status(result: &Result<(), ProviderError>) -> KeyStatus {
    match result {
        Ok(()) => KeyStatus::Valid,
        Err(ProviderError::AuthFailed { .. } | ProviderError::Rejected { .. }) => {
            KeyStatus::AuthFailed
        }
        Err(_) => KeyStatus::Unchecked,
    }
}
