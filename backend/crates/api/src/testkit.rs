//! The test kit of this crate, behind feature `testkit`: a complete API over a database, a test
//! identity provider that signs its tokens, and a way to send it requests in process. The tests of
//! this crate and of the crates above it (the client, the server) use it.
//!
//! The feature also mounts four test routes, as plain axum routes outside the `OpenAPI` document:
//! `GET /v1/testkit/whoami`, `GET /api/v1/testkit/teams/{id}/scope`, `GET /api/v1/testkit/scope`
//! (the owner of the personal scope) and `GET /testkit/outside-authentication` (a route that reads
//! the principal without being behind authentication).

use std::collections::BTreeMap;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axon_auth::oidc::{OidcDiscovery, OidcVerifier, VerifierConfig};
use axon_auth::testkit::{auth_settings, t0, test_client};
use axon_auth::{AuthContext, AuthError, ListenerHandle, PrincipalCache, spawn_listener};
use axon_config::{
    AllowedHost, BuildProfile, Environment, RateLimit, RateLimitSettings, Settings, load,
};
use axon_core::wire::User;
use axon_core::{Clock as _, ManualClock, SystemIdGenerator};
use axon_crypto::Keyring;
use axon_data::DataError;
use axon_data::audit::AuditLog;
use axon_data::user_changes::UserChanges;
use axon_router::{Catalog, ProviderRegistry, RouterError};
use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderValue, Method, Request, StatusCode, header};
use axum::routing::get;
use ipnet::IpNet;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt as _;
use url::Url;

use crate::error::ApiError;
use crate::state::ApiState;
use crate::usage::UsageWriterHandle;
use crate::{
    ApiBuildError, ApiParts, GatewayAuth, RateLimiters, Scope, TeamOwner, TeamScope, router,
};

/// There for the tests of crates that may not depend on `axon-auth` (a local key, for example for
/// a server in `oidc` mode).
pub use axon_auth::testkit::LOCAL_KEY;
pub use axon_auth::testkit::TestIssuer;
/// There for the tests of crates that may not depend on `axon-config` (`TestOptions::mode`).
pub use axon_config::AuthMode;
/// There for the tests of crates that may not depend on `axon-data` (the migrator of `#[sqlx::test]`).
pub use axon_data::MIGRATOR;
pub use axum::http::HeaderMap;

/// The committed config directory.
const CONFIG_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../config");

/// A limit that no test reaches: a million a minute, and a burst as large.
const HIGH: NonZeroU32 = match NonZeroU32::new(1_000_000) {
    Some(limit) => limit,
    None => NonZeroU32::MIN,
};

/// The address and port a request comes from unless the test names a peer.
const DEFAULT_PEER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 40_000);

/// How long [`TestApp::call_until`] waits for a status, and how often it asks.
const UNTIL_TIMEOUT: Duration = Duration::from_secs(2);
const UNTIL_STEP: Duration = Duration::from_millis(20);

/// Why the test kit could not start an API.
#[derive(Debug, thiserror::Error)]
pub enum TestkitError {
    #[error("the test identity provider failed")]
    Issuer(#[from] axon_auth::testkit::TestkitError),
    #[error("the test settings are not valid")]
    Settings,
    #[error("cannot build the test HTTP client")]
    HttpClient,
    #[error("the verifier cannot load the signing keys of the test issuer")]
    Keys,
    #[error("authentication cannot start")]
    Auth(#[from] AuthError),
    #[error("cannot listen to user changes")]
    Listen(#[source] DataError),
    #[error("the router cannot be built")]
    Router(#[from] ApiBuildError),
    #[error("the master keys are not valid")]
    Keyring,
    #[error("the providers cannot be synced")]
    Providers(#[from] RouterError),
    #[error("the model catalog is not valid")]
    Catalog,
}

/// What a test chooses about the API it starts.
#[derive(Clone)]
pub struct TestOptions {
    pub mode: AuthMode,
    pub environment: Environment,
    pub rate_limit: RateLimitSettings,
    /// The `auth.bootstrap.admin_email` rule.
    pub bootstrap_email: Option<String>,
    pub trusted_proxies: Vec<IpNet>,
    pub web_url: Option<Url>,
    pub public_url: Option<Url>,
    /// `auth.oidc.scopes`, when the test wants other scopes than the test kit's defaults.
    pub oidc_scopes: Option<Vec<String>>,
    /// How long `/ready` keeps its answer: zero (every probe checks) unless the test is about the
    /// cache, so that a test that flips the state of the app sees it at the next probe.
    pub ready_ttl: Duration,
    /// The providers the test API registers; empty when the test registers none.
    pub registry: Option<Arc<ProviderRegistry>>,
    /// `gateway.allowed_private_hosts`: hosts the address rule permits for custom keys.
    pub allowed_private_hosts: Vec<AllowedHost>,
    /// The catalog the test API syncs and serves; `None` uses the compiled catalog.
    pub catalog: Option<Arc<Catalog>>,
    /// `gateway.max_body_bytes`, when the test wants a smaller body limit.
    pub max_body_bytes: Option<usize>,
    /// `gateway.max_concurrent_calls`, when the test wants a smaller open-call limit.
    pub max_concurrent_calls: Option<NonZeroU32>,
    /// The SSE keep-alive interval, when the test wants it faster than 15 s.
    pub keep_alive_interval: Option<Duration>,
    /// How long the gateway waits for a request body, when the test wants it shorter than 120 s.
    pub body_read_timeout: Option<Duration>,
    /// `gateway.total_timeout`, when the test wants a shorter whole-call limit. The other time
    /// limits are lowered to keep the rules of `axon-config`.
    pub total_timeout: Option<Duration>,
}

impl Default for TestOptions {
    /// `oidc` mode in `development`, limits too high to trip, `https://web.test` as the web URL.
    fn default() -> Self {
        let high = RateLimit {
            per_minute: HIGH,
            burst: HIGH,
        };
        Self {
            mode: AuthMode::Oidc,
            environment: Environment::Development,
            rate_limit: RateLimitSettings {
                ip: high.clone(),
                provisioning: high.clone(),
                user: high,
            },
            bootstrap_email: None,
            trusted_proxies: Vec::new(),
            web_url: Url::parse("https://web.test").ok(),
            public_url: None,
            oidc_scopes: None,
            ready_ttl: Duration::ZERO,
            registry: None,
            allowed_private_hosts: Vec::new(),
            catalog: None,
            max_body_bytes: None,
            max_concurrent_calls: None,
            keep_alive_interval: None,
            body_read_timeout: None,
            total_timeout: None,
        }
    }
}

// Manual `Debug` so the registry prints a placeholder instead of every descriptor; update this
// when a field is added to [`TestOptions`].
impl fmt::Debug for TestOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestOptions")
            .field("mode", &self.mode)
            .field("environment", &self.environment)
            .field("rate_limit", &self.rate_limit)
            .field("bootstrap_email", &self.bootstrap_email)
            .field("trusted_proxies", &self.trusted_proxies)
            .field("web_url", &self.web_url)
            .field("public_url", &self.public_url)
            .field("oidc_scopes", &self.oidc_scopes)
            .field("ready_ttl", &self.ready_ttl)
            .field("registry", &self.registry.as_ref().map(|_| "<registry>"))
            .field("allowed_private_hosts", &self.allowed_private_hosts)
            .field("catalog", &self.catalog.as_ref().map(|_| "<catalog>"))
            .field("max_body_bytes", &self.max_body_bytes)
            .field("max_concurrent_calls", &self.max_concurrent_calls)
            .field("keep_alive_interval", &self.keep_alive_interval)
            .field("body_read_timeout", &self.body_read_timeout)
            .field("total_timeout", &self.total_timeout)
            .finish()
    }
}

/// What the API answered.
#[derive(Clone, Debug)]
pub struct TestResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    /// The JSON body; `Null` for an empty one, and the text for a body that is not JSON.
    pub body: Value,
}

/// A running API: its router, the database it works on, the test issuer that signs its tokens and
/// the clock it reads.
pub struct TestApp {
    pub router: Router,
    pub pool: PgPool,
    pub issuer: TestIssuer,
    pub clock: Arc<ManualClock>,
    pub limiters: RateLimiters,
    pub cache: Arc<axon_auth::PrincipalCache>,
    usage_writer: UsageWriterHandle,
    mode: AuthMode,
    /// The `LISTEN` task, which ends with the app.
    listener: Option<ListenerHandle>,
}

impl TestApp {
    /// An API over `pool` (which holds the migrated schema): the verifier has loaded the keys of
    /// the issuer, the clock stands at [`t0`] and the user-change listener runs. In `api_key` mode
    /// the local key is the one `axon_auth::testkit::auth_settings` gives.
    ///
    /// # Errors
    ///
    /// [`TestkitError`] when a part cannot start.
    pub async fn start(pool: PgPool, options: TestOptions) -> Result<Self, TestkitError> {
        let issuer = TestIssuer::start().await?;
        let mut settings = development_settings()?;
        apply_gateway_options(&mut settings, &options);
        settings.auth = auth_settings(&issuer.issuer(), options.mode)?;
        settings.auth.bootstrap.admin_email = options.bootstrap_email;
        settings.rate_limit = options.rate_limit;
        settings.server.trusted_proxies = options.trusted_proxies;
        settings.server.web_url = options.web_url.clone();
        settings.server.public_url = options.public_url.clone();
        if let Some(scopes) = options.oidc_scopes.clone() {
            settings.auth.oidc.scopes = scopes;
        }
        settings.gateway.allowed_private_hosts = options.allowed_private_hosts.clone();
        let keyring =
            Arc::new(Keyring::from_settings(&settings.crypto).map_err(|_| TestkitError::Keyring)?);
        let registry = options
            .registry
            .clone()
            .unwrap_or_else(|| Arc::new(ProviderRegistry::new()));
        let catalog = match options.catalog.clone() {
            Some(catalog) => catalog,
            None => Arc::new(Catalog::compiled().map_err(|_| TestkitError::Catalog)?),
        };
        catalog.sync(&pool).await.map_err(TestkitError::Providers)?;

        let clock = Arc::new(ManualClock::new(t0()));
        let ids = Arc::new(SystemIdGenerator);
        let ctx = AuthContext {
            pool: pool.clone(),
            clock: clock.clone(),
            ids: ids.clone(),
            audit: Arc::new(AuditLog::new(ids)),
            settings: Arc::new(settings.auth.clone()),
        };
        let cache = Arc::new(PrincipalCache::new(
            settings.auth.principal_cache_ttl,
            clock.clone(),
        ));
        let oidc = match options.mode {
            AuthMode::Oidc => {
                let config = VerifierConfig::from_settings(&settings.auth.oidc)
                    .ok_or(TestkitError::Settings)?;
                let http = test_client().map_err(|_| TestkitError::HttpClient)?;
                let discovery = Arc::new(OidcDiscovery::new(http, &issuer.issuer()));
                let verifier =
                    Arc::new(OidcVerifier::new(config, discovery.clone(), clock.clone()));
                verifier.refresh().await.map_err(|_| TestkitError::Keys)?;
                Some((verifier, discovery))
            }
            AuthMode::ApiKey => None,
        };
        let mut parts = ApiParts::start(
            Arc::new(settings),
            options.environment,
            ctx,
            cache.clone(),
            oidc,
            keyring,
            registry,
            catalog,
        )
        .await?;
        let changes = UserChanges::listen(&pool)
            .await
            .map_err(TestkitError::Listen)?;
        let listener = spawn_listener(changes, cache.clone());
        parts.listener = Some(listener.watch());
        parts.ready_ttl = options.ready_ttl;
        if let Some(interval) = options.keep_alive_interval {
            parts.keep_alive_interval = interval;
        }
        if let Some(timeout) = options.body_read_timeout {
            parts.body_read_timeout = timeout;
        }
        parts.admin_providers.sync().await?;
        let api = router(parts)?;
        Ok(Self {
            router: api.router,
            pool,
            issuer,
            clock,
            limiters: api.limiters,
            usage_writer: api.usage_writer,
            cache,
            mode: options.mode,
            listener: Some(listener),
        })
    }

    /// Waits until every usage event recorded so far is written to the database, while the app
    /// still lives.
    pub async fn flush_usage(&self) {
        self.usage_writer.flush().await;
    }

    /// The local key in `api_key` mode, `None` in `oidc` mode.
    #[must_use]
    pub fn local_key(&self) -> Option<&str> {
        match self.mode {
            AuthMode::ApiKey => Some(LOCAL_KEY),
            AuthMode::Oidc => None,
        }
    }

    /// An access token of the test issuer for `subject`, issued at the time of the app's clock, so
    /// that a test that moves the clock still signs in. With an `email` it states it, with the
    /// verification flag `verified`. It always states a name, so that a sign-in asks no userinfo.
    ///
    /// # Errors
    ///
    /// [`TestkitError::Issuer`] when the token cannot be signed.
    pub fn token(
        &self,
        subject: &str,
        email: Option<&str>,
        verified: bool,
    ) -> Result<String, TestkitError> {
        let mut token = self
            .issuer
            .token(subject)
            .at(self.clock.now())
            .claim("name", json!(subject));
        if let Some(email) = email {
            token = token
                .claim("email", json!(email))
                .claim("email_verified", json!(verified));
        }
        Ok(token.sign()?)
    }

    /// Stops the user-change listener and waits for it, as the server does before it closes the
    /// pool.
    pub async fn stop_listener(&mut self) {
        if let Some(listener) = self.listener.take() {
            listener.stop().await;
        }
    }

    /// Sends `method path` from `127.0.0.1:40000`, with `bearer` as `Authorization: Bearer` and
    /// `body` as JSON.
    pub async fn call(
        &self,
        method: Method,
        path: &str,
        bearer: Option<&str>,
        body: Option<Value>,
    ) -> TestResponse {
        let mut builder = Request::builder().method(method).uri(path);
        if let Some(token) = bearer {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let request = match body {
            Some(body) => builder
                .header(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/json"),
                )
                .body(Body::from(body.to_string())),
            None => builder.body(Body::empty()),
        };
        match request {
            Ok(request) => self.send(DEFAULT_PEER, request).await,
            Err(_) => TestResponse {
                status: StatusCode::BAD_REQUEST,
                headers: HeaderMap::new(),
                body: json!("the test built an invalid request"),
            },
        }
    }

    /// Sends `request` as if it came from `peer`.
    pub async fn call_from(&self, peer: IpAddr, request: Request<Body>) -> TestResponse {
        self.send(SocketAddr::new(peer, DEFAULT_PEER.port()), request)
            .await
    }

    /// Repeats [`TestApp::call`] every 20 ms until the status is `expected`, for up to 2 s, and
    /// returns the last answer, so that the assertion that follows reports what came back. The
    /// services evict a changed user from the principal cache through a notification, so a request
    /// right after an approval, a disabling or a deletion may still see the cached principal.
    pub async fn call_until(
        &self,
        expected: StatusCode,
        method: Method,
        path: &str,
        bearer: Option<&str>,
        body: Option<Value>,
    ) -> TestResponse {
        self.call_until_body(
            |response| response.status == expected,
            method,
            path,
            bearer,
            body,
        )
        .await
    }

    /// Like [`TestApp::call_until`], and waits for `done` to hold of the answer instead of for a
    /// status: for a change that the status alone cannot tell, such as the user a 200 names once the
    /// cached principal of a deleted user has gone and the same token has signed in again.
    pub async fn call_until_body(
        &self,
        done: impl Fn(&TestResponse) -> bool,
        method: Method,
        path: &str,
        bearer: Option<&str>,
        body: Option<Value>,
    ) -> TestResponse {
        let started = Instant::now();
        loop {
            let response = self.call(method.clone(), path, bearer, body.clone()).await;
            if done(&response) || started.elapsed() >= UNTIL_TIMEOUT {
                return response;
            }
            tokio::time::sleep(UNTIL_STEP).await;
        }
    }

    /// Sends `request` as if it came from `peer` and returns the response with its body unread.
    pub async fn send_raw(
        &self,
        peer: SocketAddr,
        mut request: Request<Body>,
    ) -> axum::response::Response {
        request.extensions_mut().insert(ConnectInfo(peer));
        match self.router.clone().oneshot(request).await {
            Ok(response) => response,
            Err(never) => match never {},
        }
    }

    async fn send(&self, peer: SocketAddr, request: Request<Body>) -> TestResponse {
        let response = self.send_raw(peer, request).await;
        let (parts, body) = response.into_parts();
        let bytes = axum::body::to_bytes(body, usize::MAX)
            .await
            .unwrap_or_default();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
        };
        TestResponse {
            status: parts.status,
            headers: parts.headers,
            body,
        }
    }
}

/// Applies the gateway overrides of `options` to `settings`, lowering the other time limits with a
/// shorter `total_timeout` so that the rules of `axon-config` still hold.
fn apply_gateway_options(settings: &mut Settings, options: &TestOptions) {
    if let Some(bytes) = options.max_body_bytes {
        settings.gateway.max_body_bytes = bytes;
    }
    if let Some(calls) = options.max_concurrent_calls {
        settings.gateway.max_concurrent_calls = calls;
    }
    if let Some(total) = options.total_timeout {
        settings.gateway.total_timeout = total;
        settings.gateway.first_answer_timeout = settings.gateway.first_answer_timeout.min(total);
        let half = total / 2;
        settings.gateway.first_byte_timeout = settings.gateway.first_byte_timeout.min(half);
        for provider in settings.providers.values_mut() {
            if let Some(limit) = &mut provider.first_byte_timeout {
                *limit = (*limit).min(half);
            }
        }
    }
}

/// `router` under the same layers as the real ones, for the tests of the crates above to add
/// routes of their own to.
pub fn with_outer_layers(router: Router) -> Router {
    crate::layers::common_layers(router)
}

/// The development settings of the committed config directory, with test credentials.
fn development_settings() -> Result<Settings, TestkitError> {
    let vars: BTreeMap<String, String> = [
        ("AXON_ENV", "development"),
        ("AXON_CONFIG_DIR", CONFIG_DIR),
        ("AXON__DATABASE__USERNAME", "axon"),
        ("AXON__DATABASE__PASSWORD", "test-password"),
        (
            "AXON__CRYPTO__KEYS",
            "v1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        ),
        ("AXON__SERVER__TLS__ENABLED", "false"),
        ("AXON__HTTP__EXTRA_CA_FILES", ""),
        ("AXON__AUTH__OIDC__AUDIENCES", "axon-api"),
        ("AXON__AUTH__OIDC__WEB_CLIENT_ID", "axon-web"),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .collect();
    load(&vars, BuildProfile::Debug)
        .map(|loaded| loaded.settings)
        .map_err(|_| TestkitError::Settings)
}

/// The test routes of `/api/v1`, behind authentication.
pub(crate) fn api_routes() -> Router<ApiState> {
    Router::new()
        .route("/testkit/teams/{id}/scope", get(team_scope))
        .route("/testkit/scope", get(personal_scope))
}

/// A test route that reads the principal and sits outside authentication, which is a fault of the
/// route: the extractor answers 500 `internal`.
pub(crate) fn outside_routes() -> Router<ApiState> {
    Router::new().route("/testkit/outside-authentication", get(personal_scope))
}

/// The test routes of `/v1`, behind authentication.
pub(crate) fn gateway_routes() -> Router<ApiState> {
    Router::new().route("/testkit/whoami", get(whoami))
}

/// The owner of a team scope: the route needs the owner role.
async fn team_scope(team: TeamScope<TeamOwner>) -> Json<Value> {
    Json(json!({ "owner": team.0.owner() }))
}

/// The owner of the personal scope: the id of the active user.
async fn personal_scope(scope: Scope) -> Json<Value> {
    Json(json!({ "owner": scope.0.owner() }))
}

/// The user a gateway request was authenticated as, and the owner it acts for.
#[derive(serde::Serialize)]
struct GatewayWhoami {
    #[serde(flatten)]
    user: User,
    owner: axon_core::OwnerId,
    is_personal: bool,
}

async fn whoami(
    State(state): State<ApiState>,
    GatewayAuth { principal, scope }: GatewayAuth,
) -> Result<Json<GatewayWhoami>, ApiError> {
    let found = state.parts().users.me(&principal).await?;
    Ok(Json(GatewayWhoami {
        user: crate::convert::user(&found.user),
        owner: scope.owner(),
        is_personal: scope.is_personal(),
    }))
}
