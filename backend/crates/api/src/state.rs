//! What the handlers share: the parts the server builds, and what readiness looks at.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axon_auth::oidc::{OidcDiscovery, OidcVerifier};
use axon_auth::{
    AuthContext, AuthError, Authenticator, ListenerWatch, PrincipalCache, Teams, Tokens, Users,
};
use axon_config::{AddressPolicy, Environment, Settings};
use axon_core::wire::ErrorCode;
use axon_core::{Clock, IdGenerator};
use axon_crypto::Keyring;
use axon_keys::KeyStore;
use axon_router::{
    AdminProviders, Catalog, CircuitBreaker, GatewayRouter, ModelCatalog, ProviderKeys,
    ProviderRegistry, RateLimitTracker, Routes, RoutingOptions,
};
use axum::extract::FromRef;
use sqlx::{Connection as _, PgPool};
use tokio::sync::Mutex;

use crate::error::{ApiError, UNAVAILABLE_RETRY};
use crate::layers::RateLimiters;
use crate::layers::concurrency::ConcurrencyTracker;
use crate::usage::UsageRecorder;

/// How long a database that does not answer a ping may take before the service is not ready.
const PING_TIMEOUT: Duration = Duration::from_secs(2);

/// How long the gateway waits for a silent provider before sending an SSE keep-alive.
pub const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(15);

/// How long the gateway waits for a request body to arrive before answering 504.
pub const BODY_READ_TIMEOUT: Duration = Duration::from_secs(120);

/// How long an answer of `/ready`, ready or not, is kept: the probes are not rate limited, so this
/// is what bounds the pool connections they take to one a second.
pub const READY_TTL: Duration = Duration::from_secs(1);

/// Everything [`router`](crate::router) needs, built by the server (or a test).
pub struct ApiParts {
    pub settings: Arc<Settings>,
    pub environment: Environment,
    pub pool: PgPool,
    pub authenticator: Arc<Authenticator>,
    pub users: Users,
    pub teams: Teams,
    pub tokens: Tokens,
    /// The provider keys of personal and team owners.
    pub provider_keys: ProviderKeys,
    /// The admin view of the registered providers.
    pub admin_providers: AdminProviders,
    /// The saved routes and built-in aliases of personal and team owners.
    pub routes: Routes,
    /// The model catalog service and per-key model cache.
    pub models: ModelCatalog,
    /// The gateway routing engine.
    pub gateway_router: GatewayRouter,
    /// The clock of the services.
    pub clock: Arc<dyn Clock>,
    /// The id generator of the services.
    pub ids: Arc<dyn IdGenerator>,
    /// The verifier of access tokens: `Some` in `oidc` mode.
    pub verifier: Option<Arc<OidcVerifier>>,
    /// The identity provider's discovery document: `Some` in `oidc` mode.
    pub discovery: Option<Arc<OidcDiscovery>>,
    /// The `LISTEN` task that evicts changed users from the principal cache.
    pub listener: Option<ListenerWatch>,
    /// How long an answer of `/ready` is kept ([`READY_TTL`]; a test that flips the state of the
    /// process between two probes uses zero).
    pub ready_ttl: Duration,
    /// How long the gateway waits for a silent provider before sending an SSE keep-alive.
    pub keep_alive_interval: Duration,
    /// How long the gateway waits for a request body to arrive.
    pub body_read_timeout: Duration,
}

impl ApiParts {
    /// The parts of an API over one authentication context: starts the authenticator on `cache`
    /// and `oidc` (the verifier and discovery, `Some` in `oidc` mode), and builds the services on
    /// `ctx`, sealing provider keys under `keyring` and checking them through `registry`. The pool
    /// is the context's. No user-change listener is watched and `/ready` answers are kept for
    /// [`READY_TTL`]; set `listener` and `ready_ttl` to change that.
    ///
    /// # Errors
    ///
    /// What [`Authenticator::start`] refuses: `oidc` mode without a verifier or an issuer.
    #[expect(
        clippy::too_many_arguments,
        reason = "the services the server builds at startup are passed in directly"
    )]
    pub async fn start(
        settings: Arc<Settings>,
        environment: Environment,
        ctx: AuthContext,
        cache: Arc<PrincipalCache>,
        oidc: Option<(Arc<OidcVerifier>, Arc<OidcDiscovery>)>,
        keyring: Arc<Keyring>,
        registry: Arc<ProviderRegistry>,
        catalog: Arc<Catalog>,
    ) -> Result<Self, AuthError> {
        let authenticator = Authenticator::start(ctx.clone(), cache, oidc.clone()).await?;
        let (verifier, discovery) = oidc.unzip();
        let pool = ctx.pool.clone();
        let store = KeyStore::new(
            pool.clone(),
            keyring,
            ctx.ids.clone(),
            ctx.clock.clone(),
            ctx.audit.clone(),
        );
        let address_policy = AddressPolicy::new(settings.gateway.allowed_private_hosts.clone());
        let provider_keys = ProviderKeys::new(
            store.clone(),
            Arc::clone(&registry),
            pool.clone(),
            ctx.clock.clone(),
            address_policy,
        );
        let models = ModelCatalog::new(
            pool.clone(),
            Arc::clone(&registry),
            store.clone(),
            ctx.clock.clone(),
        );
        let circuits = CircuitBreaker::new(ctx.clock.clone());
        let limits = RateLimitTracker::new(ctx.clock.clone());
        let routes = Routes::new(
            pool.clone(),
            store.clone(),
            Arc::clone(&registry),
            ctx.ids.clone(),
            Arc::clone(&catalog),
        );
        let options = RoutingOptions::from_settings(&settings.gateway, &settings.providers);
        let gateway_router = GatewayRouter::new(
            pool.clone(),
            store,
            Arc::clone(&registry),
            Arc::clone(&catalog),
            models.clone(),
            circuits,
            limits,
            options,
        );
        let admin_providers = AdminProviders::new(pool.clone(), registry, ctx.audit.clone());
        let clock = ctx.clock.clone();
        let ids = ctx.ids.clone();
        Ok(Self {
            settings,
            environment,
            pool,
            authenticator: Arc::new(authenticator),
            users: Users::new(ctx.clone()),
            teams: Teams::new(ctx.clone()),
            tokens: Tokens::new(ctx),
            provider_keys,
            admin_providers,
            routes,
            models,
            gateway_router,
            clock,
            ids,
            verifier,
            discovery,
            listener: None,
            ready_ttl: READY_TTL,
            keep_alive_interval: KEEP_ALIVE_INTERVAL,
            body_read_timeout: BODY_READ_TIMEOUT,
        })
    }
}

/// The state of the API router: the parts, the rate limiters that authentication asks for the
/// sign-ins of new subjects, the open-call counter and the usage recorder. Cloning it shares all.
#[derive(Clone)]
pub(crate) struct ApiState {
    parts: Arc<ApiParts>,
    limiters: RateLimiters,
    readiness: Readiness,
    concurrency: ConcurrencyTracker,
    usage: UsageRecorder,
}

impl ApiState {
    pub(crate) fn new(
        parts: ApiParts,
        limiters: RateLimiters,
        concurrency: ConcurrencyTracker,
        usage: UsageRecorder,
    ) -> Self {
        let readiness = Readiness::new(
            parts.pool.clone(),
            parts.verifier.clone(),
            parts.listener.clone(),
            parts.ready_ttl,
        );
        Self {
            parts: Arc::new(parts),
            limiters,
            readiness,
            concurrency,
            usage,
        }
    }

    pub(crate) fn parts(&self) -> &ApiParts {
        &self.parts
    }

    pub(crate) const fn limiters(&self) -> &RateLimiters {
        &self.limiters
    }

    /// The open-call counter of the gateway front doors.
    pub(crate) const fn concurrency(&self) -> &ConcurrencyTracker {
        &self.concurrency
    }

    /// The usage recorder of the gateway front doors.
    pub(crate) const fn usage(&self) -> &UsageRecorder {
        &self.usage
    }
}

impl FromRef<ApiState> for Readiness {
    /// The one `Readiness` of the router, so that every request shares its cached answer.
    fn from_ref(state: &ApiState) -> Self {
        state.readiness.clone()
    }
}

/// What `/ready` asks: whether this process can serve a request now. Cloning it shares the answer
/// it keeps.
#[derive(Clone)]
pub struct Readiness {
    inner: Arc<Inner>,
}

struct Inner {
    pool: PgPool,
    verifier: Option<Arc<OidcVerifier>>,
    listener: Option<ListenerWatch>,
    ttl: Duration,
    /// When the last check ended and what it found. The lock is held for the whole check, so a
    /// flood of probes shares one check at a time instead of each taking a pool connection.
    last: Mutex<Option<(Instant, bool)>>,
}

impl Readiness {
    /// Readiness of a process that has `pool`, and, when it holds them, the verifier of access tokens
    /// and the watch on the user-change listener; an answer is kept for `ttl`.
    #[must_use]
    pub fn new(
        pool: PgPool,
        verifier: Option<Arc<OidcVerifier>>,
        listener: Option<ListenerWatch>,
        ttl: Duration,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                pool,
                verifier,
                listener,
                ttl,
                last: Mutex::new(None),
            }),
        }
    }

    /// Whether the pool gives a connection that answers a ping within two seconds, the verifier (when
    /// there is one) has loaded its keys, and the listener (when there is one) still runs.
    ///
    /// The answer, ready or not, is kept for the `ttl` of [`Readiness::new`], and only one check
    /// runs at a time: callers that arrive meanwhile wait for it and share its answer.
    ///
    /// # Errors
    ///
    /// 503 `service_unavailable` with `Retry-After: 5` when any of them does not hold.
    pub async fn check(&self) -> Result<(), ApiError> {
        let mut last = self.inner.last.lock().await;
        let ready = match *last {
            Some((at, ready)) if at.elapsed() < self.inner.ttl => ready,
            _ => {
                let ready = self.probe().await;
                *last = Some((Instant::now(), ready));
                ready
            }
        };
        if ready {
            Ok(())
        } else {
            Err(ApiError::new(ErrorCode::ServiceUnavailable).with_retry_after(UNAVAILABLE_RETRY))
        }
    }

    async fn probe(&self) -> bool {
        let inner = &self.inner;
        let ping = async {
            let mut connection = inner.pool.acquire().await.ok()?;
            connection.ping().await.ok()
        };
        if !matches!(tokio::time::timeout(PING_TIMEOUT, ping).await, Ok(Some(()))) {
            return false;
        }
        inner
            .verifier
            .as_ref()
            .is_none_or(|verifier| verifier.is_ready())
            && inner
                .listener
                .as_ref()
                .is_none_or(ListenerWatch::is_running)
    }
}
