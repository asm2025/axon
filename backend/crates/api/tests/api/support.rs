//! What the tests of this binary share: `TestApp` helpers for the tests that run on a database,
//! and, for those that need no database or a settings value of their own, `ApiParts` built by hand
//! from `axon_auth::testkit` and a `PgPool`.

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use std::num::NonZeroU32;

use axon_api::ApiParts;
use axon_api::testkit::{TestApp, TestOptions, TestResponse};
use axon_auth::oidc::{OidcDiscovery, OidcVerifier, VerifierConfig};
use axon_auth::testkit::{StaticJwks, auth_settings};
use axon_auth::{AuthContext, Authenticator, Principal, PrincipalCache, Teams, Tokens, Users};
use axon_config::{AuthMode, BuildProfile, RateLimit, Settings, load};
use axon_core::{SystemClock, SystemIdGenerator, UserStatus};
use axon_data::audit::AuditLog;
use axon_data::users::{self, UserRow};
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::BodyExt as _;
use secrecy::ExposeSecret as _;
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt as _;
use tracing::Level;

/// The issuer of the test settings; nothing is ever asked of it.
const ISSUER: &str = "https://issuer.test";

/// The committed config directory.
const CONFIG_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../config");

/// The development settings with test credentials, in `oidc` mode on [`ISSUER`].
pub fn settings() -> Settings {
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
    let mut settings = load(&vars, BuildProfile::Debug).unwrap().settings;
    settings.auth = auth_settings(ISSUER, AuthMode::Oidc).unwrap();
    settings
}

/// A pool whose database is not there: every connection attempt fails within a second.
pub fn unreachable_pool() -> PgPool {
    PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(1))
        .connect_lazy("postgres://127.0.0.1:1/none")
        .unwrap()
}

/// The parts of an API in `oidc` mode over `pool`. The verifier has loaded its (empty) key set when
/// `keys_loaded`, and has not otherwise.
pub async fn parts(pool: PgPool, keys_loaded: bool) -> ApiParts {
    let settings = settings();
    let ids = Arc::new(SystemIdGenerator);
    let ctx = AuthContext {
        pool: pool.clone(),
        clock: Arc::new(SystemClock),
        ids: ids.clone(),
        audit: Arc::new(AuditLog::new(ids)),
        settings: Arc::new(settings.auth.clone()),
    };
    let config = VerifierConfig::from_settings(&settings.auth.oidc).unwrap();
    let source = Arc::new(StaticJwks::new(
        serde_json::from_value(json!({ "keys": [] })).unwrap(),
    ));
    let verifier = Arc::new(OidcVerifier::new(config, source, ctx.clock.clone()));
    if keys_loaded {
        verifier.refresh().await.unwrap();
    }
    let discovery = Arc::new(OidcDiscovery::new(
        axon_auth::testkit::test_client().unwrap(),
        ISSUER,
    ));
    let cache = Arc::new(PrincipalCache::new(
        settings.auth.principal_cache_ttl,
        ctx.clock.clone(),
    ));
    let authenticator = Authenticator::start(
        ctx.clone(),
        cache,
        Some((verifier.clone(), discovery.clone())),
    )
    .await
    .unwrap();
    ApiParts {
        settings: Arc::new(settings),
        environment: axon_config::Environment::Development,
        pool,
        authenticator: Arc::new(authenticator),
        users: Users::new(ctx.clone()),
        teams: Teams::new(ctx.clone()),
        tokens: Tokens::new(ctx),
        verifier: Some(verifier),
        discovery: Some(discovery),
        listener: None,
        ready_ttl: Duration::ZERO,
    }
}

/// What `router` answers to `request`.
pub struct Answer {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Answer {
    /// The body as JSON.
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    /// A header's value.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(|value| value.to_str().unwrap())
    }
}

pub async fn send(router: &Router, request: Request<Body>) -> Answer {
    let response = router.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    Answer {
        status: parts.status,
        headers: parts.headers,
        body: bytes.to_vec(),
    }
}

/// A `GET` of `uri`, with `x-request-id` as the request-id layer will have set it.
pub fn get(uri: &str) -> Request<Body> {
    request("GET", uri)
}

pub fn request(method: &str, uri: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("x-request-id", "test-request")
        .body(Body::empty())
        .unwrap()
}

/// An API over `pool` with `options`.
pub async fn start(pool: PgPool, options: TestOptions) -> TestApp {
    TestApp::start(pool, options).await.unwrap()
}

/// `method path` as `bearer`, with `body` as JSON: [`TestApp::call`] with a bearer that is always
/// there.
pub async fn call_as(
    app: &TestApp,
    method: Method,
    path: &str,
    bearer: &str,
    body: Option<Value>,
) -> TestResponse {
    app.call(method, path, Some(bearer), body).await
}

/// A limit of `per_minute` requests a minute with room for `burst` at once.
pub fn limit(per_minute: u32, burst: u32) -> RateLimit {
    RateLimit {
        per_minute: NonZeroU32::new(per_minute).unwrap(),
        burst: NonZeroU32::new(burst).unwrap(),
    }
}

/// The stored user of `subject` at the test issuer.
pub async fn row(app: &TestApp, subject: &str) -> Option<UserRow> {
    let mut connection = app.pool.acquire().await.unwrap();
    users::find_by_subject(&mut connection, &app.issuer.issuer(), subject)
        .await
        .unwrap()
}

/// Signs `subject` in, which makes it a pending user, and returns its access token.
pub async fn sign_in(app: &TestApp, subject: &str) -> String {
    let email = format!("{subject}@example.test");
    let token = app.token(subject, Some(&email), true).unwrap();
    let answer = app
        .call(axum::http::Method::GET, "/api/v1/me", Some(&token), None)
        .await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    token
}

/// Makes the user of `subject` active, for a user that signed in already, and forgets the cached
/// principal at once, rather than waiting for the notification.
pub async fn activate(app: &TestApp, subject: &str) -> UserRow {
    let found = row(app, subject).await.unwrap();
    let mut tx = app.pool.begin().await.unwrap();
    let active = users::set_status(&mut tx, found.id, UserStatus::Active)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    app.cache.evict(active.id);
    active
}

/// A user that signed in and is active, with its access token.
pub async fn active_user(app: &TestApp, subject: &str) -> (UserRow, String) {
    let token = sign_in(app, subject).await;
    (activate(app, subject).await, token)
}

/// The services' context over the app's database and clock.
pub fn context(app: &TestApp) -> AuthContext {
    let mode = if app.local_key().is_some() {
        AuthMode::ApiKey
    } else {
        AuthMode::Oidc
    };
    let ids = Arc::new(SystemIdGenerator);
    AuthContext {
        pool: app.pool.clone(),
        clock: app.clock.clone(),
        ids: ids.clone(),
        audit: Arc::new(AuditLog::new(ids)),
        settings: Arc::new(auth_settings(&app.issuer.issuer(), mode).unwrap()),
    }
}

/// A gateway token of `user`, made by the service.
pub async fn gateway_token(app: &TestApp, user: &UserRow) -> String {
    let created = Tokens::new(context(app))
        .create(&Principal::from(user), "test", None)
        .await
        .unwrap();
    created.token.expose_secret().to_owned()
}

/// A `method` request for `uri` with the given headers.
pub fn with_headers(method: &str, uri: &str, headers: &[(&str, &str)]) -> Request<Body> {
    let mut request = request(method, uri);
    for (name, value) in headers {
        request.headers_mut().insert(
            axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
            value.parse().unwrap(),
        );
    }
    request
}

/// A `tracing` writer into memory.
#[derive(Clone, Default)]
pub struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Buffer {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl io::Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A dispatcher that is registered for the life of the process, and never enabled.
///
/// While only one dispatcher is registered, `tracing` works out the interest of a callsite that a
/// thread reaches for the first time from that thread's own subscriber alone. A test thread
/// without a subscriber (most of them) would then cache `never` for a span or an event that
/// another thread's [`capture`] wants, and the line would lose its span or vanish. With this one
/// registered next to the capture's own there are always two, and every callsite is judged by all.
static ALWAYS_REGISTERED: OnceLock<tracing::Dispatch> = OnceLock::new();

/// Installs a subscriber at `TRACE` for the current thread, until the guard drops.
pub fn capture() -> (Buffer, tracing::subscriber::DefaultGuard) {
    ALWAYS_REGISTERED
        .get_or_init(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::new()));
    let buffer = Buffer::default();
    let writer = buffer.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    (buffer, tracing::subscriber::set_default(subscriber))
}
