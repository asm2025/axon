//! The model catalog service: the catalog table, Ollama, and the per-key model cache.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axon_core::gateway::ModelCapabilities;
use axon_core::{Clock, KeyStatus, OwnerScope, ProviderCredentialId};
use axon_data::credentials::CredentialRow;
use axon_data::models as models_repo;
use axon_data::{DataError, providers};
use axon_keys::{KeyStore, KeysError};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::sync::watch;

use crate::error::RouterError;
use crate::keys::KEY_CHECK_TIMEOUT;
use crate::provider::{OpenedCredential, Provider, ProviderError, ProviderModel};
use crate::registry::ProviderRegistry;
use crate::routes::Routes;

/// How long a listed model cache is kept.
const CACHE_TTL: time::Duration = time::Duration::minutes(5);
/// The most credential model lists kept.
const MAX_CACHE_ENTRIES: usize = 512;
/// How long a failed Ollama listing is remembered.
const OLLAMA_FAILURE_HOLD: time::Duration = time::Duration::seconds(30);
/// The provider id of Ollama.
const OLLAMA: &str = "ollama";
/// The message for a provider that is not registered or not enabled.
const PROVIDER_UNAVAILABLE: &str = "the provider is not available";
/// How long the gateway model list waits for a custom host to list its models.
const GATEWAY_LIST_TIMEOUT: Duration = Duration::from_secs(2);

/// One entry of the gateway model list: an alias or a concrete `provider/model`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatewayModelEntry {
    /// The id a client sends as `model`.
    pub id: String,
    /// The name shown to a user.
    pub display_name: Option<String>,
    /// The owner: `axon` for an alias, or the provider id.
    pub owned_by: String,
    /// Whether this entry is an alias (saved or built in).
    pub is_alias: bool,
}

/// A model shown by the catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogModelView {
    /// The id of the provider.
    pub provider_id: String,
    /// The model's id at its provider.
    pub model_id: String,
    /// The name shown to a user.
    pub display_name: Option<String>,
    /// What the model can do, or `None` when nothing is known of it.
    pub capabilities: Option<ModelCapabilities>,
}

/// A failure of a shared model listing, cloneable for every waiting caller.
#[derive(Clone, Debug)]
enum SharedFailure {
    ProviderAuthFailed,
    ProviderFailed,
    ProviderTimeout,
    RateLimited { retry_after: Option<Duration> },
    NotFound,
    Unavailable,
    Internal(String),
}

impl SharedFailure {
    fn into_router(self) -> RouterError {
        match self {
            Self::ProviderAuthFailed => RouterError::ProviderAuthFailed,
            Self::ProviderFailed => RouterError::ProviderFailed,
            Self::ProviderTimeout => RouterError::ProviderTimeout,
            Self::RateLimited { retry_after } => RouterError::RateLimited { retry_after },
            Self::NotFound => RouterError::NotFound,
            Self::Unavailable => RouterError::Unavailable,
            Self::Internal(message) => RouterError::Internal(Box::new(SharedError(message))),
        }
    }

    fn from_data(error: &DataError) -> Self {
        if error.is_unavailable() {
            Self::Unavailable
        } else {
            Self::Internal(error.to_string())
        }
    }

    fn from_keys(error: KeysError) -> Self {
        match error {
            KeysError::NotFound => Self::NotFound,
            KeysError::Unavailable | KeysError::Busy => Self::Unavailable,
            other => Self::Internal(other.to_string()),
        }
    }
}

#[derive(Debug)]
struct SharedError(String);

impl fmt::Display for SharedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SharedError {}

type SharedOutcome = Result<Vec<CatalogModelView>, SharedFailure>;
type CacheKey = (ProviderCredentialId, i64);

struct CacheEntry {
    fetched_at: OffsetDateTime,
    models: Vec<CatalogModelView>,
}

struct Inflight {
    sender: watch::Sender<Option<SharedOutcome>>,
}

#[derive(Default)]
struct OllamaState {
    models: Option<Vec<CatalogModelView>>,
    fetched_at: Option<OffsetDateTime>,
    failed_at: Option<OffsetDateTime>,
}

#[derive(Default)]
struct State {
    cache: HashMap<CacheKey, CacheEntry>,
    inflight: HashMap<CacheKey, Inflight>,
    ollama: OllamaState,
    custom_failures: HashMap<CacheKey, OffsetDateTime>,
}

/// The model catalog over the database, the registered providers and the Ollama cache.
#[derive(Clone)]
pub struct ModelCatalog {
    pool: PgPool,
    registry: Arc<ProviderRegistry>,
    keys: KeyStore,
    clock: Arc<dyn Clock>,
    list_timeout: Duration,
    state: Arc<Mutex<State>>,
    ollama_listing: Arc<tokio::sync::Mutex<()>>,
}

impl ModelCatalog {
    /// A catalog over `pool` and `registry`, reading keys through `keys` and time from `clock`.
    #[must_use]
    pub fn new(
        pool: PgPool,
        registry: Arc<ProviderRegistry>,
        keys: KeyStore,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            pool,
            registry,
            keys,
            clock,
            list_timeout: KEY_CHECK_TIMEOUT,
            state: Arc::new(Mutex::new(State::default())),
            ollama_listing: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    /// A copy of this catalog with another limit for one provider listing. For tests.
    #[must_use]
    pub fn with_list_timeout(mut self, timeout: Duration) -> Self {
        self.list_timeout = timeout;
        self
    }

    /// The catalog models of enabled providers, merged with Ollama's cached models when Ollama is
    /// registered and enabled. A failed Ollama listing is remembered for 30 s and answered with
    /// its last good list, or none.
    ///
    /// # Errors
    ///
    /// [`RouterError`] when the database fails.
    #[tracing::instrument(skip_all)]
    pub async fn list_catalog(&self) -> Result<Vec<CatalogModelView>, RouterError> {
        let mut merged: BTreeMap<(String, String), CatalogModelView> = BTreeMap::new();
        for view in self.database_models().await? {
            merged.insert((view.provider_id.clone(), view.model_id.clone()), view);
        }
        if self.ollama_available().await? {
            for model in self.ollama_models().await {
                let key = (model.provider_id.clone(), model.model_id.clone());
                match merged.get_mut(&key) {
                    Some(existing) => {
                        if let Some(display_name) = &model.display_name {
                            existing.display_name = Some(display_name.clone());
                        }
                        existing.capabilities = match (model.capabilities, existing.capabilities) {
                            (Some(ollama), Some(catalog)) => Some(ollama.or(catalog)),
                            (Some(ollama), None) => Some(ollama),
                            (None, catalog) => catalog,
                        };
                    }
                    None => {
                        merged.insert(key, model);
                    }
                }
            }
        }
        Ok(merged.into_values().collect())
    }

    /// The models the key `key_id` can reach, cached for 5 minutes by key id and revision. A key
    /// whose row is `auth_failed` answers `ProviderAuthFailed` at once without a provider call.
    ///
    /// # Errors
    ///
    /// [`RouterError::Validation`] when the provider is not registered or not enabled,
    /// [`RouterError::Forbidden`] for a `personal_only` provider on a team scope,
    /// [`RouterError::ProviderAuthFailed`] when the provider refused the key, and the provider
    /// errors mapped to [`RouterError::ProviderFailed`], [`RouterError::ProviderTimeout`] and
    /// [`RouterError::RateLimited`].
    #[tracing::instrument(skip_all)]
    pub async fn list_for_key(
        &self,
        scope: OwnerScope,
        key_id: ProviderCredentialId,
    ) -> Result<Vec<CatalogModelView>, RouterError> {
        let row = self.keys.get(scope, key_id).await?;
        let provider = self
            .registry
            .get(&row.provider_id)
            .cloned()
            .ok_or(RouterError::Validation(PROVIDER_UNAVAILABLE))?;
        let descriptor = provider.descriptor().clone();
        if descriptor.personal_only && !scope.is_personal() {
            return Err(RouterError::Forbidden);
        }
        {
            let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
            let enabled = providers::get(&mut conn, &row.provider_id)
                .await?
                .is_some_and(|provider| provider.enabled);
            if !enabled {
                return Err(RouterError::Validation(PROVIDER_UNAVAILABLE));
            }
        }
        if row.status == KeyStatus::AuthFailed {
            return Err(RouterError::ProviderAuthFailed);
        }
        let cache_key = (key_id, row.revision);
        loop {
            let role = {
                let now = self.clock.now();
                let mut state = lock(&self.state);
                if let Some(entry) = state.cache.get(&cache_key)
                    && now < entry.fetched_at + CACHE_TTL
                {
                    return Ok(entry.models.clone());
                }
                if let Some(inflight) = state.inflight.get(&cache_key) {
                    Role::Follower(inflight.sender.subscribe())
                } else {
                    let (sender, _) = watch::channel(None);
                    state.inflight.insert(
                        cache_key,
                        Inflight {
                            sender: sender.clone(),
                        },
                    );
                    Role::Leader {
                        sender,
                        guard: InflightGuard {
                            state: Arc::clone(&self.state),
                            key: cache_key,
                            active: true,
                        },
                    }
                }
            };
            match role {
                Role::Follower(mut receiver) => {
                    let outcome = receiver.wait_for(Option::is_some).await;
                    let Ok(value) = outcome else {
                        continue;
                    };
                    let outcome: Option<SharedOutcome> = (*value).clone();
                    drop(value);
                    if let Some(outcome) = outcome {
                        return outcome.map_err(SharedFailure::into_router);
                    }
                }
                Role::Leader { sender, mut guard } => {
                    let (outcome, opened_revision) =
                        self.fetch_key_models(scope, key_id, &row, provider).await;
                    {
                        let mut state = lock(&self.state);
                        state.inflight.remove(&cache_key);
                        guard.active = false;
                        if let (Ok(models), Some(revision)) = (&outcome, opened_revision) {
                            let now = self.clock.now();
                            state
                                .cache
                                .retain(|_, entry| now < entry.fetched_at + CACHE_TTL);
                            state.cache.insert(
                                (key_id, revision),
                                CacheEntry {
                                    fetched_at: now,
                                    models: models.clone(),
                                },
                            );
                            enforce_cache_cap(&mut state.cache);
                            // The host answers again, so the gateway list need not skip it.
                            state.custom_failures.remove(&(key_id, revision));
                        }
                        sender.send_replace(Some(outcome.clone()));
                    }
                    return outcome.map_err(SharedFailure::into_router);
                }
            }
        }
    }

    /// The capabilities of a model from the catalog table, or from the cached Ollama list; never
    /// asks a provider. `None` when neither knows the model.
    ///
    /// # Errors
    ///
    /// [`RouterError`] when the database fails.
    #[tracing::instrument(skip_all)]
    pub async fn lookup_capabilities(
        &self,
        provider_id: &str,
        model_id: &str,
    ) -> Result<Option<ModelCapabilities>, RouterError> {
        let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
        if let Some(row) = models_repo::get(&mut conn, provider_id, model_id).await? {
            return Ok(Some(row.capabilities));
        }
        drop(conn);
        if provider_id == OLLAMA {
            let state = lock(&self.state);
            if let Some(models) = &state.ollama.models
                && let Some(model) = models.iter().find(|model| model.model_id == model_id)
            {
                return Ok(Some(model.capabilities.unwrap_or_default()));
            }
        }
        Ok(None)
    }

    /// The gateway model list for `scope`: its aliases and the concrete models of every provider
    /// it can use. A custom host that does not answer delays the list once and is remembered as
    /// failed for 30 s.
    ///
    /// # Errors
    ///
    /// [`RouterError`] when the database fails.
    #[tracing::instrument(skip_all)]
    pub async fn list_for_gateway(
        &self,
        scope: OwnerScope,
        routes: &Routes,
    ) -> Result<Vec<GatewayModelEntry>, RouterError> {
        let listed = routes.list(scope).await?;
        let provider_rows = {
            let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
            providers::list(&mut conn).await?
        };
        let enabled: std::collections::BTreeSet<String> = provider_rows
            .into_iter()
            .filter(|row| row.enabled)
            .map(|row| row.id)
            .collect();
        let owner_providers = self.keys.providers_with_keys(scope).await?;
        let usable: std::collections::BTreeSet<String> = self
            .registry
            .descriptors()
            .filter(|descriptor| {
                enabled.contains(descriptor.id)
                    && (!descriptor.personal_only || scope.is_personal())
                    && (descriptor.key_fields.is_empty() || owner_providers.contains(descriptor.id))
            })
            .map(|descriptor| descriptor.id.to_owned())
            .collect();

        let mut aliases: Vec<GatewayModelEntry> = listed
            .into_iter()
            .filter(|route| !route.built_in || !route.steps.is_empty())
            .map(|route| GatewayModelEntry {
                id: route.alias,
                display_name: None,
                owned_by: "axon".to_owned(),
                is_alias: true,
            })
            .collect();
        aliases.sort_by(|a, b| a.id.cmp(&b.id));

        let mut models: BTreeMap<String, GatewayModelEntry> = BTreeMap::new();
        for model in self.list_catalog().await? {
            if !usable.contains(&model.provider_id) {
                continue;
            }
            let id = format!("{}/{}", model.provider_id, model.model_id);
            models.insert(
                id.clone(),
                GatewayModelEntry {
                    id,
                    display_name: model.display_name,
                    owned_by: model.provider_id,
                    is_alias: false,
                },
            );
        }

        if usable.contains("custom")
            && let Some(row) = self
                .keys
                .get_default(scope, "custom")
                .await
                .map_err(SharedFailure::from_keys)
                .map_err(SharedFailure::into_router)?
            && row.status != KeyStatus::AuthFailed
        {
            let cache_key = (row.id, row.revision);
            let now = self.clock.now();
            let held = {
                let state = lock(&self.state);
                state
                    .custom_failures
                    .get(&cache_key)
                    .is_some_and(|failed_at| now < *failed_at + OLLAMA_FAILURE_HOLD)
            };
            if !held {
                match tokio::time::timeout(GATEWAY_LIST_TIMEOUT, self.list_for_key(scope, row.id))
                    .await
                {
                    Ok(Ok(listed)) => {
                        for model in listed {
                            let id = format!("custom/{}", model.model_id);
                            models.insert(
                                id.clone(),
                                GatewayModelEntry {
                                    id,
                                    display_name: model.display_name,
                                    owned_by: "custom".to_owned(),
                                    is_alias: false,
                                },
                            );
                        }
                    }
                    failed => {
                        if let Ok(Err(error)) = failed {
                            tracing::debug!(error = %error, "custom model listing failed");
                        }
                        // The hold counts from now, not from before the wait.
                        let now = self.clock.now();
                        hold_failure(&mut lock(&self.state).custom_failures, cache_key, now);
                    }
                }
            }
        }

        let mut entries = aliases;
        entries.extend(models.into_values());
        Ok(entries)
    }

    async fn database_models(&self) -> Result<Vec<CatalogModelView>, RouterError> {
        let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
        let rows = models_repo::list_for_enabled_providers(&mut conn).await?;
        Ok(rows
            .into_iter()
            .map(|row| CatalogModelView {
                provider_id: row.provider_id,
                model_id: row.model_id,
                display_name: row.display_name,
                capabilities: Some(row.capabilities),
            })
            .collect())
    }

    async fn ollama_available(&self) -> Result<bool, RouterError> {
        if self.registry.get(OLLAMA).is_none() {
            return Ok(false);
        }
        let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
        let row = providers::get(&mut conn, OLLAMA).await?;
        Ok(row.is_some_and(|row| row.enabled))
    }

    /// The Ollama list held now, or `None` when Ollama must be asked. It is empty after a recent
    /// failure without an earlier list.
    fn held_ollama_models(&self) -> Option<Vec<CatalogModelView>> {
        let now = self.clock.now();
        let state = lock(&self.state);
        let ollama = &state.ollama;
        let fresh = ollama
            .fetched_at
            .is_some_and(|fetched_at| now < fetched_at + CACHE_TTL);
        let failed = ollama
            .failed_at
            .is_some_and(|failed_at| now < failed_at + OLLAMA_FAILURE_HOLD);
        (fresh || failed).then(|| ollama.models.clone().unwrap_or_default())
    }

    async fn ollama_models(&self) -> Vec<CatalogModelView> {
        if let Some(held) = self.held_ollama_models() {
            return held;
        }
        // One caller asks Ollama; the others wait and then read what it got, a failure included.
        // A canceled caller frees the lock, and the next one asks.
        let _listing = self.ollama_listing.lock().await;
        if let Some(held) = self.held_ollama_models() {
            return held;
        }
        let Some(provider) = self.registry.get(OLLAMA).cloned() else {
            return Vec::new();
        };
        let credential = OpenedCredential {
            secret: None,
            config: BTreeMap::new(),
        };
        let result = match tokio::time::timeout(
            self.list_timeout,
            provider.list_models(&credential),
        )
        .await
        {
            Ok(Ok(models)) => Ok(models),
            Ok(Err(error)) => {
                tracing::warn!(provider_id = OLLAMA, error = %error, "cannot list provider models");
                Err(())
            }
            Err(_) => {
                tracing::warn!(provider_id = OLLAMA, "listing provider models timed out");
                Err(())
            }
        };
        let now = self.clock.now();
        let mut state = lock(&self.state);
        if let Ok(models) = result {
            let views: Vec<CatalogModelView> = models
                .into_iter()
                .map(|model| CatalogModelView {
                    provider_id: OLLAMA.to_owned(),
                    model_id: model.id,
                    display_name: model.display_name,
                    capabilities: model.capabilities,
                })
                .collect();
            state.ollama.models = Some(views.clone());
            state.ollama.fetched_at = Some(now);
            state.ollama.failed_at = None;
            views
        } else {
            state.ollama.failed_at = Some(now);
            state.ollama.models.clone().unwrap_or_default()
        }
    }

    async fn fetch_key_models(
        &self,
        scope: OwnerScope,
        key_id: ProviderCredentialId,
        row: &CredentialRow,
        provider: Arc<dyn Provider>,
    ) -> (SharedOutcome, Option<i64>) {
        let opened = match self.keys.open(scope, key_id).await {
            Ok(opened) => opened,
            Err(error) => return (Err(SharedFailure::from_keys(error)), None),
        };
        let revision = opened.row.revision;
        let credential = OpenedCredential {
            secret: opened.secret,
            config: opened.row.config.clone(),
        };
        let models = match tokio::time::timeout(
            self.list_timeout,
            provider.list_models(&credential),
        )
        .await
        {
            Err(_) => return (Err(SharedFailure::ProviderTimeout), Some(revision)),
            Ok(Ok(models)) => models,
            Ok(Err(error)) => {
                let failure = self.provider_failure(scope, key_id, revision, error).await;
                return (Err(failure), Some(revision));
            }
        };
        let catalog = match self.catalog_for_provider(&row.provider_id).await {
            Ok(catalog) => catalog,
            Err(error) => return (Err(SharedFailure::from_data(&error)), Some(revision)),
        };
        let mut views = Vec::with_capacity(models.len());
        for ProviderModel {
            id,
            display_name,
            capabilities,
        } in models
        {
            let known = catalog.get(&id);
            let display_name =
                display_name.or_else(|| known.and_then(|model| model.display_name.clone()));
            let catalog_capabilities = known.and_then(|model| model.capabilities);
            let capabilities = match (capabilities, catalog_capabilities) {
                (Some(provider_caps), Some(catalog_caps)) => Some(provider_caps.or(catalog_caps)),
                (Some(provider_caps), None) => Some(provider_caps),
                (None, Some(catalog_caps)) => Some(catalog_caps),
                (None, None) => None,
            };
            views.push(CatalogModelView {
                provider_id: row.provider_id.clone(),
                model_id: id,
                display_name,
                capabilities,
            });
        }
        views.sort_by(|a, b| a.model_id.cmp(&b.model_id));
        (Ok(views), Some(revision))
    }

    async fn provider_failure(
        &self,
        scope: OwnerScope,
        key_id: ProviderCredentialId,
        revision: i64,
        error: ProviderError,
    ) -> SharedFailure {
        match error {
            ProviderError::AuthFailed { .. } => {
                if let Err(error) = self.keys.mark_auth_failed(scope, key_id, revision).await {
                    tracing::warn!(error = %error, "cannot mark a provider key as failed");
                }
                SharedFailure::ProviderAuthFailed
            }
            ProviderError::Timeout => SharedFailure::ProviderTimeout,
            ProviderError::RateLimited { retry_after, .. } => {
                SharedFailure::RateLimited { retry_after }
            }
            ProviderError::Transient { .. }
            | ProviderError::ModelNotFound
            | ProviderError::ContextLengthExceeded
            | ProviderError::Rejected { .. }
            | ProviderError::AnswerTooLarge => SharedFailure::ProviderFailed,
        }
    }

    async fn catalog_for_provider(
        &self,
        provider_id: &str,
    ) -> Result<BTreeMap<String, CatalogModelView>, DataError> {
        let mut conn = self.pool.acquire().await.map_err(DataError::from)?;
        let rows = models_repo::list_for_enabled_providers(&mut conn).await?;
        let mut catalog = BTreeMap::new();
        for row in rows {
            if row.provider_id == provider_id {
                catalog.insert(
                    row.model_id.clone(),
                    CatalogModelView {
                        provider_id: row.provider_id,
                        model_id: row.model_id,
                        display_name: row.display_name,
                        capabilities: Some(row.capabilities),
                    },
                );
            }
        }
        Ok(catalog)
    }
}

enum Role {
    Follower(watch::Receiver<Option<SharedOutcome>>),
    Leader {
        sender: watch::Sender<Option<SharedOutcome>>,
        guard: InflightGuard,
    },
}

struct InflightGuard {
    state: Arc<Mutex<State>>,
    key: CacheKey,
    active: bool,
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        if self.active {
            lock(&self.state).inflight.remove(&self.key);
        }
    }
}

fn enforce_cache_cap(cache: &mut HashMap<CacheKey, CacheEntry>) {
    while cache.len() > MAX_CACHE_ENTRIES {
        let oldest = cache
            .iter()
            .min_by_key(|(_, entry)| entry.fetched_at)
            .map(|(key, _)| *key);
        let Some(oldest) = oldest else {
            break;
        };
        cache.remove(&oldest);
    }
}

/// Remembers that the list of `key` failed at `now`, for [`OLLAMA_FAILURE_HOLD`]. At the cap, the
/// oldest failure is forgotten first.
fn hold_failure(
    failures: &mut HashMap<CacheKey, OffsetDateTime>,
    key: CacheKey,
    now: OffsetDateTime,
) {
    failures.insert(key, now);
    failures.retain(|_, at| now < *at + OLLAMA_FAILURE_HOLD);
    while failures.len() > MAX_CACHE_ENTRIES {
        let oldest = failures
            .iter()
            .min_by_key(|(_, at)| **at)
            .map(|(key, _)| *key);
        let Some(oldest) = oldest else {
            break;
        };
        failures.remove(&oldest);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_failures_expire_and_stay_under_the_cap() {
        let start = OffsetDateTime::UNIX_EPOCH;
        let id = "00000000-0000-0000-0000-000000000000"
            .parse::<ProviderCredentialId>()
            .unwrap();
        let mut failures = HashMap::new();
        for revision in 0..=i64::try_from(MAX_CACHE_ENTRIES).unwrap() {
            let at = start + time::Duration::milliseconds(revision);
            hold_failure(&mut failures, (id, revision), at);
        }
        assert_eq!(failures.len(), MAX_CACHE_ENTRIES);
        assert!(!failures.contains_key(&(id, 0)), "the oldest goes first");

        hold_failure(&mut failures, (id, -1), start + OLLAMA_FAILURE_HOLD * 2);
        assert_eq!(failures.len(), 1);
    }
}
