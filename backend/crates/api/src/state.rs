//! What the handlers share: the parts the server builds, and what readiness looks at.

use std::sync::Arc;
use std::time::Duration;

use axon_auth::oidc::{OidcDiscovery, OidcVerifier};
use axon_auth::{Authenticator, ListenerWatch, Teams, Tokens, Users};
use axon_config::{Environment, Settings};
use axon_core::wire::ErrorCode;
use axum::extract::FromRef;
use sqlx::{Connection as _, PgPool};

use crate::error::ApiError;

/// How long a database that does not answer a ping may take before the service is not ready.
const PING_TIMEOUT: Duration = Duration::from_secs(2);

/// What a client waits before it asks `/ready` again.
const NOT_READY_RETRY: Duration = Duration::from_secs(5);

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
}

/// The state of the API router. Cloning it shares the parts.
#[derive(Clone)]
pub(crate) struct ApiState(Arc<ApiParts>);

impl ApiState {
    pub(crate) fn new(parts: ApiParts) -> Self {
        Self(Arc::new(parts))
    }
}

impl FromRef<ApiState> for Readiness {
    fn from_ref(state: &ApiState) -> Self {
        Self::new(
            state.0.pool.clone(),
            state.0.verifier.clone(),
            state.0.listener.clone(),
        )
    }
}

/// What `/ready` asks: whether this process can serve a request now.
#[derive(Clone)]
pub struct Readiness {
    pool: PgPool,
    verifier: Option<Arc<OidcVerifier>>,
    listener: Option<ListenerWatch>,
}

impl Readiness {
    /// Readiness of a process that has `pool`, and, when it holds them, the verifier of access tokens
    /// and the watch on the user-change listener.
    #[must_use]
    pub const fn new(
        pool: PgPool,
        verifier: Option<Arc<OidcVerifier>>,
        listener: Option<ListenerWatch>,
    ) -> Self {
        Self {
            pool,
            verifier,
            listener,
        }
    }

    /// Whether the pool gives a connection that answers a ping within two seconds, the verifier (when
    /// there is one) has loaded its keys, and the listener (when there is one) still runs.
    ///
    /// # Errors
    ///
    /// 503 `service_unavailable` with `Retry-After: 5` when any of them does not hold.
    pub async fn check(&self) -> Result<(), ApiError> {
        let not_ready =
            || ApiError::new(ErrorCode::ServiceUnavailable).with_retry_after(NOT_READY_RETRY);
        let ping = async {
            let mut connection = self.pool.acquire().await.ok()?;
            connection.ping().await.ok()
        };
        if !matches!(tokio::time::timeout(PING_TIMEOUT, ping).await, Ok(Some(()))) {
            return Err(not_ready());
        }
        if self
            .verifier
            .as_ref()
            .is_some_and(|verifier| !verifier.is_ready())
        {
            return Err(not_ready());
        }
        if self
            .listener
            .as_ref()
            .is_some_and(|listener| !listener.is_running())
        {
            return Err(not_ready());
        }
        Ok(())
    }
}
