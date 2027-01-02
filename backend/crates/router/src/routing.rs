//! The routing engine: model names, capability checks, the skip table, fallback, time limits and
//! the first-chunk commit boundary.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::error::Error as StdError;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use axon_config::{GatewaySettings, ProviderSettings};
use axon_core::gateway::{
    CollectError, Content, EffortChoice, GatewayRequest, GatewayResponse, MissingCapability,
    ModelCapabilities, PART_OVERHEAD_BYTES, ReasoningEfforts, RequestedEffort, StreamCollector,
    StreamEvent, missing_capabilities,
};
use axon_core::{
    KeyStatus, OwnerId, OwnerScope, ProviderCredentialId, clean_alias, clean_model_id,
};
use axon_data::{DataError, providers, routes as routes_repo};
use axon_keys::{KeyStore, KeysError, OpenedKey};
use futures_core::Stream;
use secrecy::SecretString;
use sqlx::PgPool;
use tokio::time::Instant;

use crate::catalog::Catalog;
use crate::error::RouterError;
use crate::health::{CallPermit, CircuitBreaker, KeyIdentity, RateLimitTracker};
use crate::models::ModelCatalog;
use crate::provider::{
    BoxFuture, OpenedCredential, Provider, ProviderCall, ProviderError, ProviderStream,
};
use crate::registry::ProviderRegistry;

/// axon's own bound on the bytes of a collected answer or of the events held before the first
/// content. Not a setting.
pub const MAX_COLLECTED_BYTES: usize = 32 * 1024 * 1024;

/// How long a collected answer waits after `Finish` for the usage and the end of the stream.
pub const TRAILING_USAGE_WAIT: Duration = Duration::from_secs(2);

/// Whether the owner has an active session of a provider, as Kaggle needs.
pub trait SessionAvailability: Send + Sync {
    /// Whether `owner` has an active session of `provider_id`.
    fn has_active_session<'a>(
        &'a self,
        owner: OwnerId,
        provider_id: &'a str,
    ) -> BoxFuture<'a, Result<bool, RouterError>>;
}

/// The default session check: no provider has an active session.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoActiveSessions;

impl SessionAvailability for NoActiveSessions {
    fn has_active_session<'a>(
        &'a self,
        _owner: OwnerId,
        _provider_id: &'a str,
    ) -> BoxFuture<'a, Result<bool, RouterError>> {
        Box::pin(async { Ok(false) })
    }
}

/// The time and size limits of the router.
#[derive(Clone, Debug)]
pub struct RoutingOptions {
    pub first_byte_timeout: Duration,
    pub provider_first_byte_timeouts: BTreeMap<String, Duration>,
    pub first_answer_timeout: Duration,
    pub idle_timeout: Duration,
    pub total_timeout: Duration,
    pub max_collected_bytes: usize,
}

impl RoutingOptions {
    /// The options of `gateway` and the per-provider overrides.
    #[must_use]
    pub fn from_settings(
        gateway: &GatewaySettings,
        providers: &BTreeMap<String, ProviderSettings>,
    ) -> Self {
        Self {
            first_byte_timeout: gateway.first_byte_timeout,
            provider_first_byte_timeouts: providers
                .iter()
                .filter_map(|(id, settings)| {
                    settings
                        .first_byte_timeout
                        .map(|timeout| (id.clone(), timeout))
                })
                .collect(),
            first_answer_timeout: gateway.first_answer_timeout,
            idle_timeout: gateway.idle_timeout,
            total_timeout: gateway.total_timeout,
            max_collected_bytes: MAX_COLLECTED_BYTES,
        }
    }
}

/// Why a step was skipped or failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttemptReason {
    UnknownProvider,
    PersonalOnly,
    ProviderDisabled,
    NoKey,
    KeyAuthFailed { status: Option<u16> },
    CapabilityUnsupported(MissingCapability),
    ContextTooSmall,
    NoActiveSession,
    CircuitOpen,
    RateLimited,
    ModelNotFound,
    ProviderFailed { status: Option<u16> },
    ProviderTimeout,
    StreamError,
}

impl AttemptReason {
    /// The stable `snake_case` spelling used in problem attempt lists.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::UnknownProvider => "unknown_provider",
            Self::PersonalOnly => "personal_only",
            Self::ProviderDisabled => "provider_disabled",
            Self::NoKey => "no_key",
            Self::KeyAuthFailed { .. } => "key_auth_failed",
            Self::CapabilityUnsupported(_) => "capability_unsupported",
            Self::ContextTooSmall => "context_too_small",
            Self::NoActiveSession => "no_active_session",
            Self::CircuitOpen => "circuit_open",
            Self::RateLimited => "rate_limited",
            Self::ModelNotFound => "model_not_found",
            Self::ProviderFailed { .. } => "provider_failed",
            Self::ProviderTimeout => "provider_timeout",
            Self::StreamError => "stream_error",
        }
    }
}

/// One step the router skipped or tried.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepAttempt {
    pub provider_id: String,
    pub model_id: String,
    pub tried: bool,
    pub reason: AttemptReason,
    pub retry_after: Option<Duration>,
}

impl StepAttempt {
    /// The `X-Gateway-Attempts` token of this step, or `None` when it was not tried.
    #[must_use]
    pub fn header_token(&self) -> Option<String> {
        if !self.tried {
            return None;
        }
        let outcome = match &self.reason {
            AttemptReason::RateLimited => "429".to_owned(),
            AttemptReason::ModelNotFound => "404".to_owned(),
            AttemptReason::KeyAuthFailed {
                status: Some(status),
            }
            | AttemptReason::ProviderFailed {
                status: Some(status),
            } => status.to_string(),
            AttemptReason::ProviderFailed { status: None } => "connect".to_owned(),
            AttemptReason::ProviderTimeout => "timeout".to_owned(),
            AttemptReason::StreamError => "error".to_owned(),
            _ => return None,
        };
        Some(format!(
            "{}/{};{outcome}",
            header_text(&self.provider_id),
            header_text(&self.model_id)
        ))
    }
}

/// The `X-Gateway-Attempts` value of the tried steps before the serving step, or `None` when no
/// step was tried.
#[must_use]
pub fn format_attempts_header(attempts: &[StepAttempt]) -> Option<String> {
    let tokens: Vec<String> = attempts
        .iter()
        .filter_map(StepAttempt::header_token)
        .collect();
    (!tokens.is_empty()).then(|| tokens.join(","))
}

/// Percent-encodes every byte outside visible ASCII, and `%`, `,` and `;`, for an `X-Gateway-*`
/// header value that can hold any model id.
#[must_use]
pub fn header_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if (0x21..=0x7E).contains(&byte) && !matches!(byte, b'%' | b',' | b';') {
            out.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// A counter of the steps a call has tried, shared with the caller so the count survives a call
/// that is dropped halfway.
#[derive(Clone, Debug, Default)]
pub struct RouteProgress(Arc<AtomicU32>);

impl RouteProgress {
    /// How many steps have been tried so far.
    #[must_use]
    pub fn steps_tried(&self) -> u32 {
        self.0.load(Ordering::SeqCst)
    }

    fn record_step(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A served stream.
pub struct RoutedStream {
    pub provider_id: String,
    pub model_id: String,
    pub attempts: Vec<StepAttempt>,
    pub stream: ProviderStream,
    pub dropped_params: Vec<String>,
    pub ttft: Duration,
}

/// A served collected answer.
pub struct RoutedResponse {
    pub provider_id: String,
    pub model_id: String,
    pub attempts: Vec<StepAttempt>,
    pub response: GatewayResponse,
    pub dropped_params: Vec<String>,
    pub ttft: Option<Duration>,
}

/// What a route returned.
pub enum RouteResult {
    Streamed(RoutedStream),
    Collected(RoutedResponse),
}

/// Why a route failed. Its `Display` and `Debug` never show a provider's rejected message.
pub enum RouteError {
    ModelNotFound,
    Forbidden,
    ProviderAuthFailed,
    CapabilityUnsupported {
        capability: MissingCapability,
    },
    NoCapableProvider {
        attempts: Vec<StepAttempt>,
        retry_after: Option<Duration>,
        should_retry: bool,
    },
    RateLimited {
        retry_after: Option<Duration>,
    },
    ProviderFailed,
    ProviderTimeout,
    ContextLengthExceeded,
    InvalidEffort,
    ProviderRejected {
        message: axon_core::gateway::Content,
    },
    AnswerTooLarge,
    Unavailable,
    Internal(Box<dyn StdError + Send + Sync>),
}

impl fmt::Display for RouteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ModelNotFound => f.write_str("the model was not found"),
            Self::Forbidden => f.write_str("not allowed"),
            Self::ProviderAuthFailed => f.write_str("the provider refused the key"),
            Self::CapabilityUnsupported { capability } => {
                write!(f, "the model lacks the capability {}", capability.as_str())
            }
            Self::NoCapableProvider { .. } => f.write_str("no capable provider can serve the call"),
            Self::RateLimited { .. } => f.write_str("the provider rate limited the call"),
            Self::ProviderFailed => f.write_str("the provider request failed"),
            Self::ProviderTimeout => f.write_str("the provider timed out"),
            Self::ContextLengthExceeded => f.write_str("the request exceeds the context length"),
            Self::InvalidEffort => {
                f.write_str("the reasoning effort is not supported by this model")
            }
            Self::ProviderRejected { .. } => f.write_str("the provider rejected the request"),
            Self::AnswerTooLarge => f.write_str("the answer is too large"),
            Self::Unavailable => f.write_str("the service is unavailable"),
            Self::Internal(_) => f.write_str("the request failed"),
        }
    }
}

impl fmt::Debug for RouteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ModelNotFound => f.write_str("ModelNotFound"),
            Self::Forbidden => f.write_str("Forbidden"),
            Self::ProviderAuthFailed => f.write_str("ProviderAuthFailed"),
            Self::CapabilityUnsupported { capability } => f
                .debug_struct("CapabilityUnsupported")
                .field("capability", capability)
                .finish(),
            Self::NoCapableProvider {
                attempts,
                retry_after,
                should_retry,
            } => f
                .debug_struct("NoCapableProvider")
                .field("attempts", attempts)
                .field("retry_after", retry_after)
                .field("should_retry", should_retry)
                .finish(),
            Self::RateLimited { retry_after } => f
                .debug_struct("RateLimited")
                .field("retry_after", retry_after)
                .finish(),
            Self::ProviderFailed => f.write_str("ProviderFailed"),
            Self::ProviderTimeout => f.write_str("ProviderTimeout"),
            Self::ContextLengthExceeded => f.write_str("ContextLengthExceeded"),
            Self::InvalidEffort => f.write_str("InvalidEffort"),
            Self::ProviderRejected { .. } => f
                .debug_struct("ProviderRejected")
                .field("message", &"[REDACTED]")
                .finish(),
            Self::AnswerTooLarge => f.write_str("AnswerTooLarge"),
            Self::Unavailable => f.write_str("Unavailable"),
            Self::Internal(_) => f.write_str("Internal"),
        }
    }
}

impl StdError for RouteError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Internal(source) => Some(source.as_ref()),
            _ => None,
        }
    }
}

/// The gateway router over the key store, providers, catalog, health state and settings.
#[derive(Clone)]
pub struct GatewayRouter {
    pool: PgPool,
    keys: KeyStore,
    registry: Arc<ProviderRegistry>,
    catalog: Arc<Catalog>,
    models: ModelCatalog,
    circuits: CircuitBreaker,
    limits: RateLimitTracker,
    options: RoutingOptions,
    sessions: Arc<dyn SessionAvailability>,
}

struct Deadlines {
    start: Instant,
    search: Instant,
    total: Instant,
}

#[expect(
    clippy::struct_field_names,
    reason = "the fields name the provider, the model and the credential of the step"
)]
struct RouteStepSpec {
    provider_id: String,
    model_id: String,
    credential_id: Option<ProviderCredentialId>,
}

struct Resolved {
    concrete: bool,
    steps: Vec<RouteStepSpec>,
}

struct SkipInfo {
    reason: AttemptReason,
    retry_after: Option<Duration>,
    missing: Option<BTreeSet<MissingCapability>>,
}

struct PreparedStep {
    provider: Arc<dyn Provider>,
    credential: OpenedCredential,
    credential_id: Option<ProviderCredentialId>,
    revision: Option<i64>,
    key_identity: KeyIdentity,
    permit: CallPermit,
    effort: EffortChoice,
}

enum Prepared {
    Skipped(SkipInfo),
    Ready(PreparedStep),
}

#[expect(
    clippy::large_enum_variant,
    reason = "the opened variant carries the opened key and permit directly"
)]
enum OpenStep {
    Opened(OpenedKey, CallPermit),
    Skipped(AttemptReason),
    Fatal(RouteError),
}

struct FailedStep {
    reason: AttemptReason,
    retry_after: Option<Duration>,
    concrete_error: RouteError,
}

enum StepSuccess {
    Streamed {
        provider_id: String,
        model_id: String,
        stream: ProviderStream,
        dropped_params: Vec<String>,
        ttft: Duration,
    },
    Collected {
        provider_id: String,
        model_id: String,
        response: GatewayResponse,
        dropped_params: Vec<String>,
        ttft: Option<Duration>,
    },
}

enum StepAttemptOutcome {
    Served(StepSuccess),
    Fallback(FailedStep),
    LateFailure(FailedStep),
    Stop(RouteError),
    SearchTimeout,
}

#[derive(Debug)]
enum WaitError {
    Timeout,
    Provider(ProviderError),
    StreamError,
}

enum CollectedOutcome {
    Complete {
        response: GatewayResponse,
        first_content_at: Option<Instant>,
    },
    Provider {
        error: ProviderError,
        after_search: bool,
    },
    StreamError {
        after_search: bool,
    },
    TooLarge,
    FirstTimeout {
        cut_by_search: bool,
    },
    IdleTimeout {
        after_search: bool,
    },
    TotalTimeout,
}

impl GatewayRouter {
    /// A router over the given services and options.
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "the router takes its services and options"
    )]
    pub fn new(
        pool: PgPool,
        keys: KeyStore,
        registry: Arc<ProviderRegistry>,
        catalog: Arc<Catalog>,
        models: ModelCatalog,
        circuits: CircuitBreaker,
        limits: RateLimitTracker,
        options: RoutingOptions,
    ) -> Self {
        Self {
            pool,
            keys,
            registry,
            catalog,
            models,
            circuits,
            limits,
            options,
            sessions: Arc::new(NoActiveSessions),
        }
    }

    /// A copy of this router with `sessions` as the session check.
    #[must_use]
    pub fn with_sessions(mut self, sessions: Arc<dyn SessionAvailability>) -> Self {
        self.sessions = sessions;
        self
    }

    async fn resolve(
        &self,
        scope: OwnerScope,
        model_name: &str,
        enabled: &BTreeSet<String>,
    ) -> Result<Resolved, RouteError> {
        if let Some((provider_id, model_part)) = model_name.split_once('/') {
            if provider_id.is_empty() {
                return Err(RouteError::ModelNotFound);
            }
            let model_id = clean_model_id(model_part).map_err(|_| RouteError::ModelNotFound)?;
            return Ok(Resolved {
                concrete: true,
                steps: vec![RouteStepSpec {
                    provider_id: provider_id.to_owned(),
                    model_id: model_id.to_owned(),
                    credential_id: None,
                }],
            });
        }
        let alias = clean_alias(model_name).map_err(|_| RouteError::ModelNotFound)?;
        let owner = scope.owner();
        let saved = {
            let mut conn = self
                .pool
                .acquire()
                .await
                .map_err(DataError::from)
                .map_err(route_error_from_data)?;
            routes_repo::find_by_alias(&mut conn, owner, alias)
                .await
                .map_err(route_error_from_data)?
        };
        let steps: Vec<RouteStepSpec> = if let Some(saved) = saved {
            saved
                .steps
                .into_iter()
                .map(|step| RouteStepSpec {
                    provider_id: step.provider_id,
                    model_id: step.model_id,
                    credential_id: step.credential_id,
                })
                .collect()
        } else {
            let Some(built_in) = self.catalog.built_in_alias(alias) else {
                return Err(RouteError::ModelNotFound);
            };
            let owner_providers = self
                .keys
                .providers_with_keys(scope)
                .await
                .map_err(route_error_from_keys)?;
            built_in
                .steps
                .iter()
                .filter(|step| step.usable(&self.registry, scope, enabled, &owner_providers))
                .map(|step| RouteStepSpec {
                    provider_id: step.provider_id.clone(),
                    model_id: step.model_id.clone(),
                    credential_id: None,
                })
                .collect()
        };
        // Providers that need a session (Kaggle) always run last.
        let mut regular = Vec::new();
        let mut session = Vec::new();
        for step in steps {
            let needs_session = self
                .registry
                .get(&step.provider_id)
                .is_some_and(|provider| provider.descriptor().requires_session);
            if needs_session {
                session.push(step);
            } else {
                regular.push(step);
            }
        }
        regular.extend(session);
        Ok(Resolved {
            concrete: false,
            steps: regular,
        })
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the skip table runs in one place, row by row"
    )]
    async fn prepare_step(
        &self,
        scope: OwnerScope,
        step: &RouteStepSpec,
        required: &axon_core::gateway::RequiredCapabilities,
        requested_effort: Option<&RequestedEffort>,
        concrete: bool,
        enabled: &BTreeSet<String>,
    ) -> Result<Prepared, RouteError> {
        let Some(provider) = self.registry.get(&step.provider_id).cloned() else {
            return Ok(Prepared::Skipped(SkipInfo {
                reason: AttemptReason::UnknownProvider,
                retry_after: None,
                missing: None,
            }));
        };
        let descriptor = provider.descriptor().clone();
        if descriptor.personal_only && !scope.is_personal() {
            return Ok(Prepared::Skipped(SkipInfo {
                reason: AttemptReason::PersonalOnly,
                retry_after: None,
                missing: None,
            }));
        }
        if !enabled.contains(&step.provider_id) {
            return Ok(Prepared::Skipped(SkipInfo {
                reason: AttemptReason::ProviderDisabled,
                retry_after: None,
                missing: None,
            }));
        }
        let mut key_row = None;
        let key_identity = if descriptor.key_fields.is_empty() {
            KeyIdentity::Keyless {
                owner: scope.owner(),
                provider_id: step.provider_id.clone(),
            }
        } else {
            let row = if let Some(credential_id) = step.credential_id {
                named_key_outcome(self.keys.get(scope, credential_id).await)?
            } else {
                self.keys
                    .get_default(scope, &step.provider_id)
                    .await
                    .map_err(route_error_from_keys)?
            };
            let Some(row) = row.filter(|row| row.provider_id == step.provider_id) else {
                return Ok(Prepared::Skipped(SkipInfo {
                    reason: AttemptReason::NoKey,
                    retry_after: None,
                    missing: None,
                }));
            };
            if row.status == KeyStatus::AuthFailed {
                return Ok(Prepared::Skipped(SkipInfo {
                    reason: AttemptReason::KeyAuthFailed { status: None },
                    retry_after: None,
                    missing: None,
                }));
            }
            let identity = KeyIdentity::Credential {
                id: row.id,
                revision: row.revision,
            };
            key_row = Some(row);
            identity
        };
        let model_caps = self
            .models
            .lookup_capabilities(&step.provider_id, &step.model_id)
            .await
            .map_err(route_error_from_router)?;
        let missing = missing_capabilities(required, model_caps.as_ref(), &descriptor.capabilities);
        if let Some(first) = missing.iter().next() {
            return Ok(Prepared::Skipped(SkipInfo {
                reason: AttemptReason::CapabilityUnsupported(first.clone()),
                retry_after: None,
                missing: Some(missing),
            }));
        }
        if !concrete
            && let Some(capabilities) = model_caps
            && let Some(window) = capabilities.context_window
            && required.estimated_input_tokens > u64::from(window)
        {
            return Ok(Prepared::Skipped(SkipInfo {
                reason: AttemptReason::ContextTooSmall,
                retry_after: None,
                missing: None,
            }));
        }
        if descriptor.requires_session {
            let available = self
                .sessions
                .has_active_session(scope.owner(), &step.provider_id)
                .await
                .map_err(route_error_from_router)?;
            if !available {
                return Ok(Prepared::Skipped(SkipInfo {
                    reason: AttemptReason::NoActiveSession,
                    retry_after: None,
                    missing: None,
                }));
            }
        }
        let permit = match self.circuits.admit(&key_identity, &step.model_id) {
            Ok(permit) => permit,
            Err(wait) => {
                return Ok(Prepared::Skipped(SkipInfo {
                    reason: AttemptReason::CircuitOpen,
                    retry_after: Some(wait),
                    missing: None,
                }));
            }
        };
        if let Some(wait) = self.limits.wait_for(&key_identity) {
            drop(permit);
            return Ok(Prepared::Skipped(SkipInfo {
                reason: AttemptReason::RateLimited,
                retry_after: Some(wait),
                missing: None,
            }));
        }
        let mut dictionary: Option<axon_core::gateway::EffortMap> = None;
        let (credential, credential_id, revision, key_identity, permit) = if let Some(row) = key_row
        {
            let opened = self.keys.open(scope, row.id).await;
            match finish_open(opened, permit) {
                OpenStep::Opened(opened, permit) => {
                    dictionary = opened.row.settings.efforts_for(&step.model_id).cloned();
                    let credential = OpenedCredential {
                        secret: opened.secret,
                        config: opened.row.config.clone(),
                    };
                    let revision = opened.row.revision;
                    let credential_id = Some(opened.row.id);
                    // The key can have been rotated since its row was read.
                    let key_identity = KeyIdentity::Credential {
                        id: opened.row.id,
                        revision,
                    };
                    (
                        credential,
                        credential_id,
                        Some(revision),
                        key_identity,
                        permit,
                    )
                }
                OpenStep::Skipped(reason) => {
                    return Ok(Prepared::Skipped(SkipInfo {
                        reason,
                        retry_after: None,
                        missing: None,
                    }));
                }
                OpenStep::Fatal(error) => return Err(error),
            }
        } else {
            (
                OpenedCredential {
                    secret: None,
                    config: BTreeMap::new(),
                },
                None,
                None,
                key_identity,
                permit,
            )
        };
        let effort = choose_effort(
            requested_effort,
            concrete,
            descriptor.capabilities.any_effort_value,
            model_caps,
            dictionary.as_ref(),
        )?;
        Ok(Prepared::Ready(PreparedStep {
            provider,
            credential,
            credential_id,
            revision,
            key_identity,
            permit,
            effort,
        }))
    }

    /// Routes `request` for `scope`.
    ///
    /// # Errors
    ///
    /// [`RouteError`] with the concrete or alias failure of the call.
    pub async fn route(
        &self,
        scope: OwnerScope,
        request: &GatewayRequest,
    ) -> Result<RouteResult, RouteError> {
        self.route_recorded(scope, request, &RouteProgress::default())
            .await
    }

    /// Routes `request` for `scope`, counting every tried step in `progress`.
    ///
    /// # Errors
    ///
    /// [`RouteError`] with the concrete or alias failure of the call.
    #[tracing::instrument(skip_all)]
    #[expect(
        clippy::too_many_lines,
        reason = "the routing loop and its shared-capability rule run in one place"
    )]
    pub async fn route_recorded(
        &self,
        scope: OwnerScope,
        request: &GatewayRequest,
        progress: &RouteProgress,
    ) -> Result<RouteResult, RouteError> {
        let start = Instant::now();
        let provider_rows = {
            let mut conn = self
                .pool
                .acquire()
                .await
                .map_err(DataError::from)
                .map_err(route_error_from_data)?;
            providers::list(&mut conn)
                .await
                .map_err(route_error_from_data)?
        };
        let enabled: BTreeSet<String> = provider_rows
            .into_iter()
            .filter(|row| row.enabled)
            .map(|row| row.id)
            .collect();
        let resolved = self.resolve(scope, &request.model, &enabled).await?;
        let required = request.required_capabilities();
        let deadlines = Deadlines {
            start,
            search: start + self.options.first_answer_timeout,
            total: start + self.options.total_timeout,
        };
        if !resolved.concrete && resolved.steps.is_empty() {
            return Err(RouteError::NoCapableProvider {
                attempts: Vec::new(),
                retry_after: None,
                should_retry: false,
            });
        }
        let mut attempts: Vec<StepAttempt> = Vec::new();
        let mut all_skipped_capability = !resolved.concrete;
        let mut missing_sets: Vec<BTreeSet<MissingCapability>> = Vec::new();
        for (index, step) in resolved.steps.iter().enumerate() {
            let steps_left = index + 1 < resolved.steps.len();
            if Instant::now() >= deadlines.search {
                return Err(RouteError::ProviderTimeout);
            }
            let requested_effort = request.reasoning.as_ref().and_then(|r| r.effort.as_ref());
            let prepared = self
                .prepare_step(
                    scope,
                    step,
                    &required,
                    requested_effort,
                    resolved.concrete,
                    &enabled,
                )
                .await?;
            let prepared = match prepared {
                Prepared::Skipped(skip) => {
                    let attempt = StepAttempt {
                        provider_id: step.provider_id.clone(),
                        model_id: step.model_id.clone(),
                        tried: false,
                        reason: skip.reason.clone(),
                        retry_after: skip.retry_after,
                    };
                    if resolved.concrete {
                        return Err(concrete_skip_error(attempt, skip));
                    }
                    if matches!(skip.reason, AttemptReason::CapabilityUnsupported(_))
                        && let Some(missing) = skip.missing
                    {
                        missing_sets.push(missing);
                    } else {
                        all_skipped_capability = false;
                    }
                    attempts.push(attempt);
                    continue;
                }
                Prepared::Ready(prepared) => prepared,
            };
            let outcome = self
                .attempt_step(scope, request, step, prepared, &deadlines, progress)
                .await;
            match outcome {
                StepAttemptOutcome::Served(success) => {
                    return Ok(match success {
                        StepSuccess::Streamed {
                            provider_id,
                            model_id,
                            stream,
                            dropped_params,
                            ttft,
                        } => RouteResult::Streamed(RoutedStream {
                            provider_id,
                            model_id,
                            attempts,
                            stream,
                            dropped_params: sorted_params(dropped_params),
                            ttft,
                        }),
                        StepSuccess::Collected {
                            provider_id,
                            model_id,
                            response,
                            dropped_params,
                            ttft,
                        } => RouteResult::Collected(RoutedResponse {
                            provider_id,
                            model_id,
                            attempts,
                            response,
                            dropped_params: sorted_params(dropped_params),
                            ttft,
                        }),
                    });
                }
                StepAttemptOutcome::Fallback(failed) => {
                    if resolved.concrete {
                        return Err(failed.concrete_error);
                    }
                    all_skipped_capability = false;
                    attempts.push(StepAttempt {
                        provider_id: step.provider_id.clone(),
                        model_id: step.model_id.clone(),
                        tried: true,
                        reason: failed.reason,
                        retry_after: failed.retry_after,
                    });
                }
                StepAttemptOutcome::LateFailure(failed) => {
                    if resolved.concrete {
                        return Err(failed.concrete_error);
                    }
                    all_skipped_capability = false;
                    attempts.push(StepAttempt {
                        provider_id: step.provider_id.clone(),
                        model_id: step.model_id.clone(),
                        tried: true,
                        reason: failed.reason,
                        retry_after: failed.retry_after,
                    });
                    if steps_left {
                        return Err(RouteError::ProviderTimeout);
                    }
                    break;
                }
                StepAttemptOutcome::Stop(error) => return Err(error),
                StepAttemptOutcome::SearchTimeout => return Err(RouteError::ProviderTimeout),
            }
        }
        if all_skipped_capability && !missing_sets.is_empty() {
            let mut iter = missing_sets.iter();
            if let Some(first) = iter.next() {
                let intersection = iter.fold(first.clone(), |acc, set| {
                    acc.intersection(set).cloned().collect()
                });
                if let Some(capability) = intersection.into_iter().next() {
                    return Err(RouteError::CapabilityUnsupported { capability });
                }
            }
        }
        Err(no_capable_provider(attempts))
    }

    async fn attempt_step(
        &self,
        scope: OwnerScope,
        request: &GatewayRequest,
        step: &RouteStepSpec,
        prepared: PreparedStep,
        deadlines: &Deadlines,
        progress: &RouteProgress,
    ) -> StepAttemptOutcome {
        let PreparedStep {
            provider,
            credential,
            credential_id,
            revision,
            key_identity,
            permit,
            effort,
        } = prepared;
        let step_start = Instant::now();
        if step_start >= deadlines.search {
            drop(permit);
            return StepAttemptOutcome::SearchTimeout;
        }
        let step_first_byte = self
            .options
            .provider_first_byte_timeouts
            .get(&step.provider_id)
            .copied()
            .unwrap_or(self.options.first_byte_timeout);
        let own_deadline = step_start + step_first_byte;
        let call_deadline = own_deadline.min(deadlines.search);
        let cut_by_search = deadlines.search < own_deadline;

        let redactor = Redactor::new(credential.secret.clone());
        progress.record_step();
        let call = provider.call(request, &step.model_id, &credential, &effort);
        let call = match tokio::time::timeout_at(call_deadline, call).await {
            Err(_) => {
                if cut_by_search {
                    drop(permit);
                    return StepAttemptOutcome::SearchTimeout;
                }
                permit.transient_failure();
                return StepAttemptOutcome::Fallback(FailedStep {
                    reason: AttemptReason::ProviderTimeout,
                    retry_after: None,
                    concrete_error: RouteError::ProviderTimeout,
                });
            }
            Ok(Err(error)) => {
                return self
                    .settle_failure(
                        scope,
                        credential_id,
                        revision,
                        &key_identity,
                        permit,
                        redactor.redact_error(error),
                        false,
                    )
                    .await;
            }
            Ok(Ok(call)) => call,
        };
        let ProviderCall {
            stream,
            rate_limit,
            dropped_params,
        } = call;
        let stream = redactor.redact_stream(stream);
        if let Some(window) = rate_limit {
            self.limits.record_window(key_identity.clone(), window);
        }
        if request.stream {
            self.stream_attempt(
                scope,
                step,
                credential_id,
                revision,
                &key_identity,
                permit,
                stream,
                dropped_params,
                call_deadline,
                cut_by_search,
                deadlines,
            )
            .await
        } else {
            self.collect_attempt(
                scope,
                step,
                credential_id,
                revision,
                &key_identity,
                permit,
                stream,
                dropped_params,
                call_deadline,
                cut_by_search,
                deadlines,
            )
            .await
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the step's identity, deadlines and permit are needed at its commit boundary"
    )]
    async fn stream_attempt(
        &self,
        scope: OwnerScope,
        step: &RouteStepSpec,
        credential_id: Option<ProviderCredentialId>,
        revision: Option<i64>,
        key_identity: &KeyIdentity,
        permit: CallPermit,
        stream: ProviderStream,
        dropped_params: Vec<String>,
        call_deadline: Instant,
        cut_by_search: bool,
        deadlines: &Deadlines,
    ) -> StepAttemptOutcome {
        match await_first_chunk(stream, call_deadline, self.options.max_collected_bytes).await {
            Err(WaitError::Timeout) => {
                if cut_by_search {
                    drop(permit);
                    StepAttemptOutcome::SearchTimeout
                } else {
                    permit.transient_failure();
                    StepAttemptOutcome::Fallback(FailedStep {
                        reason: AttemptReason::ProviderTimeout,
                        retry_after: None,
                        concrete_error: RouteError::ProviderTimeout,
                    })
                }
            }
            Err(WaitError::Provider(error)) => {
                self.settle_failure(
                    scope,
                    credential_id,
                    revision,
                    key_identity,
                    permit,
                    error,
                    false,
                )
                .await
            }
            Err(WaitError::StreamError) => {
                let failed = settle_stream_error(permit);
                StepAttemptOutcome::Fallback(failed)
            }
            Ok((held, live)) => {
                permit.answered();
                let ttft = deadlines.start.elapsed();
                let wrapped =
                    wrap_live_stream(held, live, self.options.idle_timeout, deadlines.total);
                StepAttemptOutcome::Served(StepSuccess::Streamed {
                    provider_id: step.provider_id.clone(),
                    model_id: step.model_id.clone(),
                    stream: wrapped,
                    dropped_params,
                    ttft,
                })
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the step's identity, deadlines and permit are needed at its commit boundary"
    )]
    async fn collect_attempt(
        &self,
        scope: OwnerScope,
        step: &RouteStepSpec,
        credential_id: Option<ProviderCredentialId>,
        revision: Option<i64>,
        key_identity: &KeyIdentity,
        mut permit: CallPermit,
        stream: ProviderStream,
        dropped_params: Vec<String>,
        call_deadline: Instant,
        cut_by_search: bool,
        deadlines: &Deadlines,
    ) -> StepAttemptOutcome {
        let limits = AnswerLimits {
            first: call_deadline,
            cut_by_search,
            search: deadlines.search,
            total: deadlines.total,
            idle_timeout: self.options.idle_timeout,
            max_bytes: self.options.max_collected_bytes,
        };
        match collect_response(stream, &limits, || permit.content_started()).await {
            CollectedOutcome::Complete {
                response,
                first_content_at,
            } => {
                permit.answered();
                let ttft = first_content_at.map(|at| at.saturating_duration_since(deadlines.start));
                StepAttemptOutcome::Served(StepSuccess::Collected {
                    provider_id: step.provider_id.clone(),
                    model_id: step.model_id.clone(),
                    response,
                    dropped_params,
                    ttft,
                })
            }
            CollectedOutcome::TooLarge => {
                permit.answered();
                StepAttemptOutcome::Stop(RouteError::AnswerTooLarge)
            }
            CollectedOutcome::Provider {
                error,
                after_search,
            } => {
                self.settle_failure(
                    scope,
                    credential_id,
                    revision,
                    key_identity,
                    permit,
                    error,
                    after_search,
                )
                .await
            }
            CollectedOutcome::StreamError { after_search } => {
                let failed = settle_stream_error(permit);
                late_or_fallback(failed, after_search)
            }
            CollectedOutcome::FirstTimeout { cut_by_search } => {
                if cut_by_search {
                    drop(permit);
                    StepAttemptOutcome::SearchTimeout
                } else {
                    permit.transient_failure();
                    StepAttemptOutcome::Fallback(FailedStep {
                        reason: AttemptReason::ProviderTimeout,
                        retry_after: None,
                        concrete_error: RouteError::ProviderTimeout,
                    })
                }
            }
            CollectedOutcome::IdleTimeout { after_search } => {
                permit.transient_failure();
                let failed = FailedStep {
                    reason: AttemptReason::ProviderTimeout,
                    retry_after: None,
                    concrete_error: RouteError::ProviderTimeout,
                };
                late_or_fallback(failed, after_search)
            }
            CollectedOutcome::TotalTimeout => {
                permit.transient_failure();
                StepAttemptOutcome::Stop(RouteError::ProviderTimeout)
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "settling a failure needs the key it belongs to and its status"
    )]
    async fn settle_failure(
        &self,
        scope: OwnerScope,
        credential_id: Option<ProviderCredentialId>,
        revision: Option<i64>,
        key_identity: &KeyIdentity,
        permit: CallPermit,
        error: ProviderError,
        after_search: bool,
    ) -> StepAttemptOutcome {
        match error {
            ProviderError::Transient {
                status,
                retry_after,
            } => {
                permit.transient_failure();
                late_or_fallback(
                    FailedStep {
                        reason: AttemptReason::ProviderFailed { status },
                        retry_after,
                        concrete_error: RouteError::ProviderFailed,
                    },
                    after_search,
                )
            }
            ProviderError::Timeout => {
                permit.transient_failure();
                late_or_fallback(
                    FailedStep {
                        reason: AttemptReason::ProviderTimeout,
                        retry_after: None,
                        concrete_error: RouteError::ProviderTimeout,
                    },
                    after_search,
                )
            }
            ProviderError::AuthFailed { status } => {
                permit.answered();
                if let (Some(credential_id), Some(revision)) = (credential_id, revision)
                    && let Err(error) = self
                        .keys
                        .mark_auth_failed(scope, credential_id, revision)
                        .await
                {
                    tracing::warn!(error = %error, "cannot mark a provider key as failed");
                }
                late_or_fallback(
                    FailedStep {
                        reason: AttemptReason::KeyAuthFailed {
                            status: Some(status),
                        },
                        retry_after: None,
                        concrete_error: RouteError::ProviderAuthFailed,
                    },
                    after_search,
                )
            }
            ProviderError::RateLimited {
                retry_after,
                rate_limit,
            } => {
                permit.answered();
                self.limits
                    .record_rate_limited(key_identity.clone(), retry_after, rate_limit);
                // Without a `Retry-After` the window can still tell how long the limit holds.
                let retry_after = retry_after.or_else(|| self.limits.wait_for(key_identity));
                late_or_fallback(
                    FailedStep {
                        reason: AttemptReason::RateLimited,
                        retry_after,
                        concrete_error: RouteError::RateLimited { retry_after },
                    },
                    after_search,
                )
            }
            ProviderError::ModelNotFound => {
                permit.answered();
                late_or_fallback(
                    FailedStep {
                        reason: AttemptReason::ModelNotFound,
                        retry_after: None,
                        concrete_error: RouteError::ModelNotFound,
                    },
                    after_search,
                )
            }
            ProviderError::ContextLengthExceeded => {
                permit.answered();
                StepAttemptOutcome::Stop(RouteError::ContextLengthExceeded)
            }
            ProviderError::Rejected { message } => {
                permit.answered();
                StepAttemptOutcome::Stop(RouteError::ProviderRejected { message })
            }
            ProviderError::AnswerTooLarge => {
                permit.answered();
                StepAttemptOutcome::Stop(RouteError::AnswerTooLarge)
            }
        }
    }
}

/// Chooses the effort a step sends: the model's levels when known, the provider's own table when
/// unknown, and a dropped setting or an invalid value as the request and scope require.
fn choose_effort(
    requested: Option<&RequestedEffort>,
    concrete: bool,
    any_effort_value: bool,
    capabilities: Option<ModelCapabilities>,
    dictionary: Option<&axon_core::gateway::EffortMap>,
) -> Result<EffortChoice, RouteError> {
    let Some(requested) = requested else {
        return Ok(EffortChoice::Unset);
    };
    if let Some(dictionary) = dictionary {
        if let Some(value) = dictionary.resolve(requested) {
            return Ok(EffortChoice::Value(value));
        }
        return match requested {
            RequestedEffort::Other(value) if any_effort_value => {
                Ok(EffortChoice::Value(value.clone()))
            }
            RequestedEffort::Other(_) if concrete => Err(RouteError::InvalidEffort),
            RequestedEffort::Level(_) | RequestedEffort::Other(_) => Ok(EffortChoice::Dropped),
        };
    }
    let levels = match capabilities {
        Some(capabilities) if capabilities.reasoning == Some(false) => {
            Some(ReasoningEfforts::EMPTY)
        }
        Some(capabilities) => capabilities.reasoning_efforts,
        None => None,
    };
    match requested {
        RequestedEffort::Level(level) => Ok(match levels {
            Some(levels) => levels
                .choose(*level)
                .map_or(EffortChoice::Dropped, EffortChoice::Level),
            None => EffortChoice::Unknown(*level),
        }),
        RequestedEffort::Other(value) if any_effort_value => Ok(EffortChoice::Value(value.clone())),
        RequestedEffort::Other(_) if concrete => Err(RouteError::InvalidEffort),
        RequestedEffort::Other(_) => Ok(EffortChoice::Dropped),
    }
}

fn late_or_fallback(failed: FailedStep, after_search: bool) -> StepAttemptOutcome {
    if after_search {
        StepAttemptOutcome::LateFailure(failed)
    } else {
        StepAttemptOutcome::Fallback(failed)
    }
}

fn settle_stream_error(permit: CallPermit) -> FailedStep {
    permit.transient_failure();
    FailedStep {
        reason: AttemptReason::StreamError,
        retry_after: None,
        concrete_error: RouteError::ProviderFailed,
    }
}

fn concrete_skip_error(attempt: StepAttempt, skip: SkipInfo) -> RouteError {
    match skip.reason {
        AttemptReason::UnknownProvider => RouteError::ModelNotFound,
        AttemptReason::PersonalOnly => RouteError::Forbidden,
        AttemptReason::KeyAuthFailed { .. } => RouteError::ProviderAuthFailed,
        AttemptReason::CapabilityUnsupported(capability) => {
            let capability = skip
                .missing
                .and_then(|set| set.into_iter().next())
                .unwrap_or(capability);
            RouteError::CapabilityUnsupported { capability }
        }
        AttemptReason::RateLimited => RouteError::RateLimited {
            retry_after: skip.retry_after,
        },
        _ => no_capable_provider(vec![attempt]),
    }
}

fn no_capable_provider(attempts: Vec<StepAttempt>) -> RouteError {
    let should_retry = attempts.iter().any(|attempt| {
        matches!(
            attempt.reason,
            AttemptReason::CircuitOpen
                | AttemptReason::RateLimited
                | AttemptReason::ProviderFailed { .. }
                | AttemptReason::ProviderTimeout
                | AttemptReason::StreamError
        )
    });
    let retry_after = if should_retry {
        let min_wait = attempts
            .iter()
            .filter_map(|attempt| attempt.retry_after)
            .min();
        Some(min_wait.unwrap_or(Duration::from_secs(1)))
    } else {
        None
    };
    RouteError::NoCapableProvider {
        attempts,
        retry_after,
        should_retry,
    }
}

fn finish_open(result: Result<OpenedKey, KeysError>, permit: CallPermit) -> OpenStep {
    match result {
        Ok(opened) if opened.row.status == KeyStatus::AuthFailed => {
            drop(permit);
            OpenStep::Skipped(AttemptReason::KeyAuthFailed { status: None })
        }
        Ok(opened) => OpenStep::Opened(opened, permit),
        Err(KeysError::NotFound) => {
            drop(permit);
            OpenStep::Skipped(AttemptReason::NoKey)
        }
        Err(error) => {
            drop(permit);
            OpenStep::Fatal(route_error_from_keys(error))
        }
    }
}

fn named_key_outcome(
    result: Result<axon_data::credentials::CredentialRow, KeysError>,
) -> Result<Option<axon_data::credentials::CredentialRow>, RouteError> {
    match result {
        Ok(row) => Ok(Some(row)),
        Err(KeysError::NotFound) => Ok(None),
        Err(error) => Err(route_error_from_keys(error)),
    }
}

fn route_error_from_data(error: DataError) -> RouteError {
    if error.is_unavailable() {
        RouteError::Unavailable
    } else {
        RouteError::Internal(Box::new(error))
    }
}

fn route_error_from_keys(error: KeysError) -> RouteError {
    match error {
        KeysError::Unavailable | KeysError::Busy => RouteError::Unavailable,
        other => RouteError::Internal(Box::new(other)),
    }
}

fn route_error_from_router(error: RouterError) -> RouteError {
    match error {
        RouterError::Unavailable | RouterError::Busy => RouteError::Unavailable,
        other => RouteError::Internal(Box::new(other)),
    }
}

fn opaque_bytes(opaque: Option<&axon_core::gateway::OpaqueState>) -> usize {
    opaque.map_or(0, |state| state.provider.len() + state.value.len())
}

fn held_event_bytes(event: &StreamEvent) -> usize {
    PART_OVERHEAD_BYTES
        + match event {
            StreamEvent::Start { id, model } => {
                id.as_ref().map_or(0, String::len) + model.as_ref().map_or(0, String::len)
            }
            StreamEvent::TextDelta { text, opaque } => text.len() + opaque_bytes(opaque.as_ref()),
            StreamEvent::ReasoningDelta { text, opaque, .. } => {
                text.len() + opaque_bytes(opaque.as_ref())
            }
            StreamEvent::ToolCallStart {
                id,
                name,
                namespace,
                opaque,
                ..
            } => {
                id.len()
                    + name.len()
                    + namespace.as_ref().map_or(0, String::len)
                    + opaque_bytes(opaque.as_ref())
            }
            StreamEvent::ToolCallDelta {
                arguments_delta, ..
            } => arguments_delta.len(),
            StreamEvent::Usage(_) | StreamEvent::Finish { .. } => 0,
            StreamEvent::Error { code, message } => code.len() + message.len(),
        }
}

async fn await_first_chunk(
    mut stream: ProviderStream,
    deadline: Instant,
    max_bytes: usize,
) -> Result<(Vec<StreamEvent>, ProviderStream), WaitError> {
    let mut held = Vec::new();
    let mut bytes = 0usize;
    loop {
        match tokio::time::timeout_at(deadline, stream.next()).await {
            Err(_) => return Err(WaitError::Timeout),
            Ok(None | Some(Ok(StreamEvent::Error { .. }))) => return Err(WaitError::StreamError),
            Ok(Some(Err(error))) => return Err(WaitError::Provider(error)),
            Ok(Some(Ok(event))) => {
                let starts_content = event.is_content_start();
                let commits = starts_content || matches!(event, StreamEvent::Finish { .. });
                bytes = bytes.saturating_add(held_event_bytes(&event));
                if bytes > max_bytes && !(commits && starts_content) {
                    return Err(WaitError::StreamError);
                }
                held.push(event);
                if commits {
                    return Ok((held, stream));
                }
            }
        }
    }
}

struct TimedStream {
    buffered: VecDeque<StreamEvent>,
    live: ProviderStream,
    idle_timeout: Duration,
    total_deadline: Instant,
    sleep: Pin<Box<tokio::time::Sleep>>,
    /// Whether `sleep` runs for the provider's next event. It starts when the provider has nothing
    /// ready, so the time a slow reader takes never counts as the provider's silence.
    waiting: bool,
    /// Whether the answer finished or already reported its failure. A stream that ends before that
    /// was cut off.
    concluded: bool,
    ended: bool,
}

impl TimedStream {
    fn time_out(&mut self) -> Poll<Option<Result<StreamEvent, ProviderError>>> {
        self.ended = true;
        Poll::Ready(Some(Err(ProviderError::Timeout)))
    }

    /// Passes on `item`. An answer that was cut off ends with an error, so it never looks complete.
    fn pass(
        &mut self,
        item: Option<Result<StreamEvent, ProviderError>>,
    ) -> Poll<Option<Result<StreamEvent, ProviderError>>> {
        match &item {
            Some(Ok(StreamEvent::Finish { .. } | StreamEvent::Error { .. }) | Err(_)) => {
                self.concluded = true;
            }
            Some(Ok(_)) => {}
            None => {
                self.ended = true;
                if !self.concluded {
                    return Poll::Ready(Some(Err(ProviderError::Transient {
                        status: None,
                        retry_after: None,
                    })));
                }
            }
        }
        Poll::Ready(item)
    }
}

impl Stream for TimedStream {
    type Item = Result<StreamEvent, ProviderError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if this.ended {
            return Poll::Ready(None);
        }
        if let Some(event) = this.buffered.pop_front() {
            return this.pass(Some(Ok(event)));
        }
        let now = Instant::now();
        if now >= this.total_deadline {
            return this.time_out();
        }
        match Pin::new(&mut this.live).poll_next(cx) {
            Poll::Ready(item) => {
                this.waiting = false;
                this.pass(item)
            }
            Poll::Pending => {
                if !this.waiting {
                    let deadline = (now + this.idle_timeout).min(this.total_deadline);
                    this.sleep.as_mut().reset(deadline);
                    this.waiting = true;
                }
                if this.sleep.as_mut().poll(cx).is_ready() {
                    return this.time_out();
                }
                Poll::Pending
            }
        }
    }
}

fn wrap_live_stream(
    buffered: Vec<StreamEvent>,
    live: ProviderStream,
    idle_timeout: Duration,
    total_deadline: Instant,
) -> ProviderStream {
    ProviderStream::new(TimedStream {
        buffered: buffered.into(),
        live,
        idle_timeout,
        total_deadline,
        sleep: Box::pin(tokio::time::sleep_until(total_deadline)),
        waiting: false,
        concluded: false,
        ended: false,
    })
}

/// The limits of one collected answer.
struct AnswerLimits {
    /// When the first content must have arrived.
    first: Instant,
    /// Whether the search for a step, and not the step's own limit, set `first`.
    cut_by_search: bool,
    search: Instant,
    total: Instant,
    idle_timeout: Duration,
    max_bytes: usize,
}

/// Collects the whole answer, and calls `on_content` at its first content.
async fn collect_response(
    mut stream: ProviderStream,
    limits: &AnswerLimits,
    mut on_content: impl FnMut(),
) -> CollectedOutcome {
    let mut collector = StreamCollector::new(limits.max_bytes);
    let mut started = false;
    let mut first_content_at = None;
    loop {
        let now = Instant::now();
        let deadline = if started {
            (now + limits.idle_timeout).min(limits.total)
        } else {
            limits.first
        };
        match tokio::time::timeout_at(deadline, stream.next()).await {
            Err(_) => {
                let now = Instant::now();
                if started {
                    if now >= limits.total {
                        return CollectedOutcome::TotalTimeout;
                    }
                    return CollectedOutcome::IdleTimeout {
                        after_search: now >= limits.search,
                    };
                }
                return CollectedOutcome::FirstTimeout {
                    cut_by_search: limits.cut_by_search,
                };
            }
            Ok(None) => {
                let after_search = started && Instant::now() >= limits.search;
                return CollectedOutcome::StreamError { after_search };
            }
            Ok(Some(Err(error))) => {
                let after_search = started && Instant::now() >= limits.search;
                return CollectedOutcome::Provider {
                    error,
                    after_search,
                };
            }
            Ok(Some(Ok(event))) => {
                let content_start = event.is_content_start();
                let is_finish = matches!(event, StreamEvent::Finish { .. });
                match collector.push(event) {
                    Ok(()) => {
                        if content_start && !started {
                            started = true;
                            first_content_at = Some(Instant::now());
                            on_content();
                        }
                        if is_finish {
                            let deadline = (Instant::now() + TRAILING_USAGE_WAIT).min(limits.total);
                            collect_trailing_usage(&mut stream, &mut collector, deadline).await;
                            return match collector.finish() {
                                Ok(response) => CollectedOutcome::Complete {
                                    response,
                                    first_content_at,
                                },
                                Err(_) => CollectedOutcome::StreamError {
                                    after_search: false,
                                },
                            };
                        }
                    }
                    Err(CollectError::TooLarge { .. }) => return CollectedOutcome::TooLarge,
                    Err(
                        CollectError::StreamError { .. }
                        | CollectError::UnknownToolCall { .. }
                        | CollectError::Incomplete,
                    ) => {
                        let after_search = started && Instant::now() >= limits.search;
                        return CollectedOutcome::StreamError { after_search };
                    }
                }
            }
        }
    }
}

/// Collects the usage that OpenAI-compatible services send after `Finish`. The answer is complete
/// by then, so whatever else the stream sends is ignored, and its end or an error ends the wait.
async fn collect_trailing_usage(
    stream: &mut ProviderStream,
    collector: &mut StreamCollector,
    deadline: Instant,
) {
    while Instant::now() < deadline
        && let Ok(Some(Ok(event))) = tokio::time::timeout_at(deadline, stream.next()).await
    {
        if matches!(event, StreamEvent::Usage(_)) {
            let _ = collector.push(event);
            return;
        }
    }
}

/// Replaces the secret of the opened key in provider messages with `[REDACTED]`.
struct Redactor(Option<SecretString>);

impl Redactor {
    fn new(secret: Option<SecretString>) -> Self {
        Self(secret)
    }

    fn text(&self, text: &str) -> String {
        use secrecy::ExposeSecret as _;
        match &self.0 {
            Some(secret) if !secret.expose_secret().is_empty() => {
                text.replace(secret.expose_secret(), "[REDACTED]")
            }
            _ => text.to_owned(),
        }
    }

    fn redact_error(&self, error: ProviderError) -> ProviderError {
        match error {
            ProviderError::Rejected { message } => ProviderError::Rejected {
                message: Content::new(self.text(message.as_str())),
            },
            other => other,
        }
    }

    fn redact_stream(&self, stream: ProviderStream) -> ProviderStream {
        if self.0.as_ref().is_none_or(|secret| {
            use secrecy::ExposeSecret as _;
            secret.expose_secret().is_empty()
        }) {
            return stream;
        }
        ProviderStream::new(RedactingStream {
            inner: stream,
            redactor: Self(self.0.clone()),
        })
    }
}

struct RedactingStream {
    inner: ProviderStream,
    redactor: Redactor,
}

impl Stream for RedactingStream {
    type Item = Result<StreamEvent, ProviderError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        match Pin::new(&mut self.inner).poll_next(cx) {
            Poll::Ready(Some(Err(error))) => {
                Poll::Ready(Some(Err(self.redactor.redact_error(error))))
            }
            other => other,
        }
    }
}

/// Sorts and deduplicates the dropped request parameter names.
fn sorted_params(mut params: Vec<String>) -> Vec<String> {
    params.sort();
    params.dedup();
    params
}

#[cfg(test)]
mod tests {
    use super::*;
    use axon_core::gateway::{Content, FinishReason, ToolCallStartKind};

    struct VecStream {
        items: VecDeque<Result<StreamEvent, ProviderError>>,
        delay: Option<Duration>,
        sleep: Option<Pin<Box<tokio::time::Sleep>>>,
    }

    impl VecStream {
        fn new(items: Vec<Result<StreamEvent, ProviderError>>) -> Self {
            Self {
                items: items.into(),
                delay: None,
                sleep: None,
            }
        }
        fn timed(items: Vec<Result<StreamEvent, ProviderError>>, delay: Duration) -> Self {
            Self {
                items: items.into(),
                delay: Some(delay),
                sleep: None,
            }
        }
    }

    impl Stream for VecStream {
        type Item = Result<StreamEvent, ProviderError>;

        fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            let this = &mut *self;
            if let Some(delay) = this.delay {
                if this.sleep.is_none() {
                    this.sleep = Some(Box::pin(tokio::time::sleep(delay)));
                }
                if let Some(sleep) = &mut this.sleep
                    && sleep.as_mut().poll(cx).is_pending()
                {
                    return Poll::Pending;
                }
                this.sleep = None;
            }
            Poll::Ready(this.items.pop_front())
        }
    }

    struct SilenceStream {
        items: VecDeque<Result<StreamEvent, ProviderError>>,
    }

    impl Stream for SilenceStream {
        type Item = Result<StreamEvent, ProviderError>;

        fn poll_next(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            match self.items.pop_front() {
                Some(item) => Poll::Ready(Some(item)),
                None => Poll::Pending,
            }
        }
    }

    struct RepeatStream {
        event: StreamEvent,
    }

    impl Stream for RepeatStream {
        type Item = Result<StreamEvent, ProviderError>;

        fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            Poll::Ready(Some(Ok(self.event.clone())))
        }
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "test event helpers build stream items"
    )]
    fn text_event(text: &str) -> Result<StreamEvent, ProviderError> {
        Ok(StreamEvent::TextDelta {
            text: Content::new(text),
            opaque: None,
        })
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "test event helpers build stream items"
    )]
    fn finish_event() -> Result<StreamEvent, ProviderError> {
        Ok(StreamEvent::Finish {
            reason: FinishReason::Stop,
        })
    }

    #[tokio::test(start_paused = true)]
    #[expect(
        clippy::too_many_lines,
        reason = "one test covers both the collected and the streamed limits"
    )]
    async fn idle_and_total_timeouts_bound_a_started_answer() {
        let now = Instant::now();
        // Collected: silence after TextDelta ends at idle_timeout.
        let stream = ProviderStream::new(SilenceStream {
            items: vec![text_event("hi")].into(),
        });
        let outcome = collect_response(
            stream,
            &AnswerLimits {
                first: now + Duration::from_secs(10),
                cut_by_search: false,
                search: now + Duration::from_secs(30),
                total: now + Duration::from_secs(30),
                idle_timeout: Duration::from_secs(1),
                max_bytes: 1024,
            },
            || {},
        )
        .await;
        assert!(matches!(
            outcome,
            CollectedOutcome::IdleTimeout {
                after_search: false
            }
        ));

        // An answer that keeps sending past first_answer_timeout completes.
        let mut items = vec![text_event("a")];
        for _ in 0..30 {
            items.push(text_event("b"));
        }
        items.push(finish_event());
        let stream = ProviderStream::new(VecStream::timed(items, Duration::from_millis(50)));
        let outcome = collect_response(
            stream,
            &AnswerLimits {
                first: now + Duration::from_secs(10),
                cut_by_search: false,
                search: now + Duration::from_millis(100),
                total: now + Duration::from_secs(30),
                idle_timeout: Duration::from_millis(100),
                max_bytes: 1_000_000,
            },
            || {},
        )
        .await;
        assert!(matches!(outcome, CollectedOutcome::Complete { .. }));

        // One that never finishes ends at total_timeout.
        let mut items = Vec::new();
        for _ in 0..1000 {
            items.push(text_event("x"));
        }
        let stream = ProviderStream::new(VecStream::timed(items, Duration::from_millis(50)));
        let outcome = collect_response(
            stream,
            &AnswerLimits {
                first: now + Duration::from_secs(10),
                cut_by_search: false,
                search: now + Duration::from_secs(1),
                total: now + Duration::from_millis(500),
                idle_timeout: Duration::from_millis(100),
                max_bytes: 1_000_000,
            },
            || {},
        )
        .await;
        assert!(matches!(outcome, CollectedOutcome::TotalTimeout));

        // Streamed: silence after the first content yields Timeout once and then ends.
        let live = ProviderStream::new(SilenceStream {
            items: VecDeque::new(),
        });
        let mut stream = wrap_live_stream(
            vec![StreamEvent::TextDelta {
                text: Content::new("hi"),
                opaque: None,
            }],
            live,
            Duration::from_millis(100),
            Instant::now() + Duration::from_secs(10),
        );
        assert!(matches!(
            stream.next().await,
            Some(Ok(StreamEvent::TextDelta { .. }))
        ));
        assert!(matches!(
            stream.next().await,
            Some(Err(ProviderError::Timeout))
        ));
        assert!(stream.next().await.is_none());

        // A stream that keeps sending is cut at total_timeout.
        let items = (0..100).map(|_| text_event("x")).collect::<Vec<_>>();
        let live = ProviderStream::new(VecStream::timed(items, Duration::from_millis(50)));
        let mut stream = wrap_live_stream(
            vec![StreamEvent::TextDelta {
                text: Content::new("hi"),
                opaque: None,
            }],
            live,
            Duration::from_millis(100),
            Instant::now() + Duration::from_millis(300),
        );
        let mut ended = false;
        let mut timeouts = 0;
        while let Some(item) = stream.next().await {
            match item {
                Ok(_) => {}
                Err(ProviderError::Timeout) => {
                    timeouts += 1;
                    ended = true;
                }
                Err(other) => panic!("unexpected error: {other:?}"),
            }
        }
        assert!(ended);
        assert_eq!(timeouts, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn finished_answer_does_not_wait_for_a_silent_stream() {
        let now = Instant::now();
        let stream = ProviderStream::new(SilenceStream {
            items: vec![text_event("hi"), finish_event()].into(),
        });
        let outcome = collect_response(
            stream,
            &AnswerLimits {
                first: now + Duration::from_secs(10),
                cut_by_search: false,
                search: now + Duration::from_secs(30),
                total: now + Duration::from_mins(15),
                idle_timeout: Duration::from_mins(2),
                max_bytes: 1024,
            },
            || {},
        )
        .await;
        assert!(matches!(outcome, CollectedOutcome::Complete { .. }));
        assert_eq!(now.elapsed(), TRAILING_USAGE_WAIT);
    }

    #[tokio::test(start_paused = true)]
    async fn usage_after_the_finish_ends_the_wait() {
        fn usage(output: u64) -> StreamEvent {
            StreamEvent::Usage(axon_core::gateway::TokenUsage {
                input_tokens: 1,
                output_tokens: output,
                cached_input_tokens: 0,
                cache_creation_input_tokens: 0,
                reasoning_tokens: None,
                estimated: false,
            })
        }
        let limits = |now: Instant| AnswerLimits {
            first: now + Duration::from_secs(10),
            cut_by_search: false,
            search: now + Duration::from_secs(30),
            total: now + Duration::from_mins(15),
            idle_timeout: Duration::from_mins(2),
            max_bytes: 1024,
        };
        // Finish, Usage, then silence: completes at once with that usage.
        let now = Instant::now();
        let stream = ProviderStream::new(SilenceStream {
            items: vec![text_event("hi"), finish_event(), Ok(usage(2))].into(),
        });
        let outcome = collect_response(stream, &limits(now), || {}).await;
        let CollectedOutcome::Complete { response, .. } = outcome else {
            panic!("expected complete");
        };
        assert_eq!(response.usage.expect("usage").output_tokens, 2);
        assert_eq!(now.elapsed(), Duration::ZERO);

        // Usage, Finish, Usage: keeps the last one.
        let now = Instant::now();
        let stream = ProviderStream::new(SilenceStream {
            items: vec![text_event("hi"), Ok(usage(1)), finish_event(), Ok(usage(4))].into(),
        });
        let outcome = collect_response(stream, &limits(now), || {}).await;
        let CollectedOutcome::Complete { response, .. } = outcome else {
            panic!("expected complete");
        };
        assert_eq!(response.usage.expect("usage").output_tokens, 4);
        assert_eq!(now.elapsed(), Duration::ZERO);

        // Finish, Finish, Usage: an event in between does not hide the usage.
        let now = Instant::now();
        let stream = ProviderStream::new(SilenceStream {
            items: vec![
                text_event("hi"),
                finish_event(),
                finish_event(),
                Ok(usage(3)),
            ]
            .into(),
        });
        let outcome = collect_response(stream, &limits(now), || {}).await;
        let CollectedOutcome::Complete { response, .. } = outcome else {
            panic!("expected complete");
        };
        assert_eq!(response.usage.expect("usage").output_tokens, 3);
        assert_eq!(now.elapsed(), Duration::ZERO);

        // Usage, Finish, then silence: completes after TRAILING_USAGE_WAIT with the first one.
        let now = Instant::now();
        let stream = ProviderStream::new(SilenceStream {
            items: vec![text_event("hi"), Ok(usage(1)), finish_event()].into(),
        });
        let outcome = collect_response(stream, &limits(now), || {}).await;
        let CollectedOutcome::Complete { response, .. } = outcome else {
            panic!("expected complete");
        };
        assert_eq!(response.usage.expect("usage").output_tokens, 1);
        assert_eq!(now.elapsed(), TRAILING_USAGE_WAIT);
    }

    /// What is left of a live stream of `items` after its first content, "hi".
    async fn after_first_content(
        items: Vec<Result<StreamEvent, ProviderError>>,
    ) -> Vec<Result<StreamEvent, ProviderError>> {
        let mut stream = wrap_live_stream(
            vec![text_event("hi").unwrap()],
            ProviderStream::new(VecStream::new(items)),
            Duration::from_secs(10),
            Instant::now() + Duration::from_secs(30),
        );
        assert_eq!(stream.next().await, Some(text_event("hi")));
        let mut rest = Vec::new();
        while let Some(item) = stream.next().await {
            rest.push(item);
        }
        assert!(stream.next().await.is_none(), "the stream stays ended");
        rest
    }

    #[tokio::test]
    async fn streamed_answer_cut_off_before_its_finish_ends_with_one_error() {
        assert_eq!(
            after_first_content(vec![text_event("half an ans")]).await,
            [
                text_event("half an ans"),
                Err(ProviderError::Transient {
                    status: None,
                    retry_after: None,
                }),
            ]
        );
    }

    #[tokio::test]
    async fn streamed_answer_that_finished_or_failed_gets_no_second_error() {
        let usage = Ok(StreamEvent::Usage(axon_core::gateway::TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
            cached_input_tokens: 0,
            cache_creation_input_tokens: 0,
            reasoning_tokens: None,
            estimated: false,
        }));
        let reported = Ok(StreamEvent::Error {
            code: "server_error".into(),
            message: Content::new("internal"),
        });
        for items in [
            vec![finish_event()],
            vec![finish_event(), usage],
            vec![reported],
            vec![Err(ProviderError::Timeout)],
        ] {
            assert_eq!(after_first_content(items.clone()).await, items);
        }

        // The finish can be among the events held back before the stream was served.
        let mut stream = wrap_live_stream(
            vec![finish_event().unwrap()],
            ProviderStream::empty(),
            Duration::from_secs(10),
            Instant::now() + Duration::from_secs(30),
        );
        assert_eq!(stream.next().await, Some(finish_event()));
        assert!(stream.next().await.is_none());
    }

    #[test]
    fn key_deleted_before_it_is_opened_is_no_key() {
        let manual = axon_core::ManualClock::new(
            time::OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap(),
        );
        let breaker = CircuitBreaker::new(Arc::new(manual));
        let key = KeyIdentity::Credential {
            id: "00000000-0000-7000-8000-000000000001".parse().unwrap(),
            revision: 1,
        };
        // Simulate a trial permit that is then skipped because the key was deleted.
        let permit = breaker.admit(&key, "m").unwrap();
        match finish_open(Err(KeysError::NotFound), permit) {
            OpenStep::Skipped(AttemptReason::NoKey) => {}
            _ => panic!("expected NoKey"),
        }
        assert_eq!(breaker.entry_count(), 0);
        assert!(breaker.admit(&key, "m").is_ok());
    }

    #[tokio::test]
    async fn held_events_are_bounded() {
        let now = Instant::now();
        for event in [
            StreamEvent::TextDelta {
                text: Content::new(""),
                opaque: None,
            },
            StreamEvent::Usage(axon_core::gateway::TokenUsage {
                input_tokens: 0,
                output_tokens: 0,
                cached_input_tokens: 0,
                cache_creation_input_tokens: 0,
                reasoning_tokens: None,
                estimated: false,
            }),
        ] {
            let stream = ProviderStream::new(RepeatStream { event });
            let error = await_first_chunk(stream, now + Duration::from_secs(30), 1024).await;
            assert!(matches!(error, Err(WaitError::StreamError)));
        }

        let stream = ProviderStream::new(VecStream::new(vec![
            Ok(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text_event("hi"),
        ]));
        let (held, _live) = await_first_chunk(stream, now + Duration::from_secs(30), 1024)
            .await
            .expect("first chunk");
        assert_eq!(held.len(), 2);
        assert!(matches!(held[0], StreamEvent::Start { .. }));
        assert!(matches!(held[1], StreamEvent::TextDelta { .. }));
        let stream = ProviderStream::new(VecStream::new(vec![
            Ok(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text_event("hi"),
            Ok(StreamEvent::ToolCallStart {
                index: 0,
                id: "call".into(),
                name: "read".into(),
                namespace: None,
                kind: ToolCallStartKind::Function,
                opaque: None,
            }),
        ]));
        let (held, mut live) = await_first_chunk(stream, now + Duration::from_secs(30), 1024)
            .await
            .expect("first chunk");
        assert_eq!(held.len(), 2, "the tool call starts the content live");
        assert!(matches!(
            live.next().await,
            Some(Ok(StreamEvent::ToolCallStart { .. }))
        ));
    }

    #[test]
    fn deleted_named_credential_is_no_key() {
        assert!(matches!(
            named_key_outcome(Err(KeysError::NotFound)),
            Ok(None)
        ));
        assert!(matches!(
            named_key_outcome(Err(KeysError::Unavailable)),
            Err(RouteError::Unavailable)
        ));
    }
}
