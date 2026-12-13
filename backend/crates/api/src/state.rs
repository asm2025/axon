//! What the handlers share: the parts the server builds, and what readiness looks at.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axon_auth::oidc::{OidcDiscovery, OidcVerifier};
use axon_auth::{Authenticator, ListenerWatch, Teams, Tokens, Users};
use axon_config::{Environment, Settings};
use axon_core::wire::ErrorCode;
use axum::extract::FromRef;
use sqlx::{Connection as _, PgPool};
use tokio::sync::Mutex;

use crate::error::ApiError;
use crate::layers::RateLimiters;

/// How long a database that does not answer a ping may take before the service is not ready.
const PING_TIMEOUT: Duration = Duration::from_secs(2);

/// What a client waits before it asks `/ready` again.
const NOT_READY_RETRY: Duration = Duration::from_secs(5);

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
    /// The verifier of access tokens: `Some` in `oidc` mode.
    pub verifier: Option<Arc<OidcVerifier>>,
    /// The identity provider's discovery document: `Some` in `oidc` mode.
    pub discovery: Option<Arc<OidcDiscovery>>,
    /// The `LISTEN` task that evicts changed users from the principal cache.
    pub listener: Option<ListenerWatch>,
    /// How long an answer of `/ready` is kept ([`READY_TTL`]; a test that flips the state of the
    /// process between two probes uses zero).
    pub ready_ttl: Duration,
}

/// The state of the API router: the parts, and the rate limiters that authentication asks for the
/// sign-ins of new subjects. Cloning it shares both.
#[derive(Clone)]
pub(crate) struct ApiState {
    parts: Arc<ApiParts>,
    limiters: RateLimiters,
    readiness: Readiness,
}

impl ApiState {
    pub(crate) fn new(parts: ApiParts, limiters: RateLimiters) -> Self {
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
        }
    }

    pub(crate) fn parts(&self) -> &ApiParts {
        &self.parts
    }

    pub(crate) const fn limiters(&self) -> &RateLimiters {
        &self.limiters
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
            Err(ApiError::new(ErrorCode::ServiceUnavailable).with_retry_after(NOT_READY_RETRY))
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
