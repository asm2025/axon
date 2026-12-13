//! What the tests of this binary share. Until the test kit of Task 6, it builds `ApiParts` by hand
//! from `axon_auth::testkit` and a `PgPool`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axon_api::ApiParts;
use axon_auth::oidc::{OidcDiscovery, OidcVerifier, VerifierConfig};
use axon_auth::testkit::{StaticJwks, auth_settings};
use axon_auth::{AuthContext, Authenticator, PrincipalCache, Teams, Tokens, Users};
use axon_config::{AuthMode, BuildProfile, Settings, load};
use axon_core::{SystemClock, SystemIdGenerator};
use axon_data::audit::AuditLog;
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt as _;
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt as _;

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
        axon_http::testkit::test_client().unwrap(),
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
