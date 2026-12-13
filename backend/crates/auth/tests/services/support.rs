//! What the service tests share.

use std::io;
use std::sync::{Arc, Mutex, OnceLock};

use axon_auth::codes::generate_gateway_token;
use axon_auth::oidc::{JwksSource, OidcDiscovery, OidcVerifier, VerifierConfig};
use axon_auth::testkit::{StaticJwks, TestIssuer, auth_settings, t0};
use axon_auth::{
    AuthContext, AuthError, Authenticator, Credential, MAX_LIVE_TOKENS, Principal, PrincipalCache,
    RouteGroup,
};
use axon_config::{AuthMode, AuthSettings};
use axon_core::{
    GatewayTokenId, ManualClock, SequentialIdGenerator, SystemIdGenerator, UserId, UserRole,
    UserStatus,
};
use axon_data::audit::AuditLog;
use axon_data::tokens::{self, NewToken, TokenInsert};
use axon_data::users::{self, NewUser, Profile, UserRow};
use axon_http::testkit::test_client;
use jsonwebtoken::jwk::JwkSet;
use secrecy::SecretString;
use sqlx::PgPool;
use time::OffsetDateTime;
use tracing::Dispatch;
use tracing::subscriber::{DefaultGuard, NoSubscriber};

/// The issuer of [`user`]'s rows.
pub const ISSUER: &str = "https://issuer.test";

/// What the services work with: `pool`, a clock that stands at [`t0`], ids in order and `settings`.
pub fn context(pool: &PgPool, settings: AuthSettings) -> AuthContext {
    let ids = Arc::new(SequentialIdGenerator::new());
    AuthContext {
        pool: pool.clone(),
        clock: Arc::new(ManualClock::new(t0())),
        ids: ids.clone(),
        audit: Arc::new(AuditLog::new(ids)),
        settings: Arc::new(settings),
    }
}

/// Inserts a user and commits: issuer [`ISSUER`], subject and display name `name`, email
/// `<name>@example.test`.
pub async fn user(pool: &PgPool, name: &str, role: UserRole, status: UserStatus) -> UserRow {
    let user = NewUser {
        id: UserId::generate(&SystemIdGenerator),
        issuer: ISSUER.to_owned(),
        subject: name.to_owned(),
        profile: Profile {
            email: Some(format!("{name}@example.test")),
            email_verified: false,
            display_name: name.to_owned(),
        },
        role,
        status,
    };
    let mut tx = pool.begin().await.unwrap();
    let row = users::insert(&mut tx, &user).await.unwrap().unwrap();
    tx.commit().await.unwrap();
    row
}

/// A deployment under test: its context, the clock behind it, the cache of its one process and the
/// authenticator on top.
pub struct Started {
    pub ctx: AuthContext,
    pub clock: ManualClock,
    pub cache: Arc<PrincipalCache>,
    pub auth: Authenticator,
}

impl Started {
    pub async fn call(&self, secret: &str, group: RouteGroup) -> Result<Principal, AuthError> {
        self.auth.authenticate(&credential(secret), group).await
    }
}

pub fn credential(secret: &str) -> Credential {
    Credential::new(SecretString::from(secret))
}

/// The context of a deployment on its own clock, with unique ids: several deployments of one test
/// share the database.
fn deployment_context(pool: &PgPool, settings: AuthSettings) -> (AuthContext, ManualClock) {
    let clock = ManualClock::new(t0());
    let mut ctx = context(pool, settings);
    ctx.clock = Arc::new(clock.clone());
    ctx.ids = Arc::new(SystemIdGenerator);
    ctx.audit = Arc::new(AuditLog::new(ctx.ids.clone()));
    (ctx, clock)
}

fn new_cache(ctx: &AuthContext) -> Arc<PrincipalCache> {
    Arc::new(PrincipalCache::new(
        ctx.settings.principal_cache_ttl,
        Arc::clone(&ctx.clock),
    ))
}

/// A deployment in `api_key` mode, with [`LOCAL_KEY`](axon_auth::testkit::LOCAL_KEY) as its key.
pub async fn start_api_key(pool: &PgPool) -> Started {
    let settings = auth_settings(ISSUER, AuthMode::ApiKey).unwrap();
    let (ctx, clock) = deployment_context(pool, settings);
    let cache = new_cache(&ctx);
    let auth = Authenticator::start(ctx.clone(), Arc::clone(&cache), None)
        .await
        .unwrap();
    Started {
        ctx,
        clock,
        cache,
        auth,
    }
}

/// A deployment in `oidc` mode that trusts `https://issuer.test`, the issuer of [`user`]'s rows. Its
/// verifier holds no keys and its provider is never asked: only gateway tokens and credentials that
/// fail to parse are used with it.
pub async fn start_oidc(pool: &PgPool) -> Started {
    let settings = auth_settings(ISSUER, AuthMode::Oidc).unwrap();
    let source = Arc::new(StaticJwks::new(JwkSet { keys: Vec::new() }));
    start_oidc_with(pool, settings, source, ISSUER).await
}

/// A deployment in `oidc` mode on the test `issuer`, whose keys its verifier has loaded.
pub async fn start_oidc_on(pool: &PgPool, issuer: &TestIssuer) -> Started {
    let settings = auth_settings(&issuer.issuer(), AuthMode::Oidc).unwrap();
    let source = Arc::new(OidcDiscovery::new(test_client().unwrap(), &issuer.issuer()));
    start_oidc_with(pool, settings, source, &issuer.issuer()).await
}

async fn start_oidc_with(
    pool: &PgPool,
    settings: AuthSettings,
    source: Arc<dyn JwksSource>,
    issuer: &str,
) -> Started {
    let (ctx, clock) = deployment_context(pool, settings);
    let cache = new_cache(&ctx);
    // Userinfo is asked of the real provider, if at all.
    let discovery = Arc::new(OidcDiscovery::new(test_client().unwrap(), issuer));
    let config = VerifierConfig::from_settings(&ctx.settings.oidc).unwrap();
    let verifier = Arc::new(OidcVerifier::new(config, source, Arc::clone(&ctx.clock)));
    verifier.refresh().await.unwrap();
    let auth = Authenticator::start(ctx.clone(), Arc::clone(&cache), Some((verifier, discovery)))
        .await
        .unwrap();
    Started {
        ctx,
        clock,
        cache,
        auth,
    }
}

/// A gateway token for `user`, inserted directly: it works whatever the owner's status, and an
/// owner that is not active could not make one.
pub async fn grant_token(pool: &PgPool, user: UserId) -> SecretString {
    let generated = generate_gateway_token().unwrap();
    let new = NewToken {
        id: GatewayTokenId::generate(&SystemIdGenerator),
        user_id: user,
        name: "granted",
        prefix: &generated.prefix,
        hash: &generated.hash,
        expires_at: None,
    };
    let mut tx = pool.begin().await.unwrap();
    let inserted = tokens::insert_capped(&mut tx, &new, MAX_LIVE_TOKENS, t0())
        .await
        .unwrap();
    assert!(matches!(inserted, TokenInsert::Inserted(_)));
    tx.commit().await.unwrap();
    generated.token
}

/// The `last_used_at` of the token `id`.
pub async fn last_used(pool: &PgPool, id: GatewayTokenId) -> Option<OffsetDateTime> {
    sqlx::query_scalar("SELECT last_used_at FROM gateway_tokens WHERE id = $1")
        .bind(id.as_uuid())
        .fetch_one(pool)
        .await
        .unwrap()
}

/// What the subscriber of [`capture_logs`] wrote.
#[derive(Clone)]
pub struct LogBuffer(Arc<Captured>);

struct Captured {
    bytes: Mutex<Vec<u8>>,
}

impl LogBuffer {
    pub fn contents(&self) -> String {
        String::from_utf8_lossy(&self.0.bytes.lock().unwrap()).into_owned()
    }
}

impl io::Write for LogBuffer {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.0.bytes.lock().unwrap().extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A dispatcher that is registered for the life of the process, and never enabled.
///
/// While only one dispatcher is registered, `tracing` works out the interest of a callsite that a
/// thread reaches for the first time from that thread's own subscriber alone. A test thread
/// without a subscriber would then cache `never` for a span or an event that another thread's
/// capture wants. With this one registered next to the capture's own there are always two.
static ALWAYS_REGISTERED: OnceLock<Dispatch> = OnceLock::new();

/// Everything this thread logs, at `trace` level, from every target, through `tracing` or `log`,
/// until the guard is dropped. The tests run on a current-thread runtime, so this is everything
/// they do.
pub fn capture_logs() -> (DefaultGuard, LogBuffer) {
    ALWAYS_REGISTERED.get_or_init(|| Dispatch::new(NoSubscriber::new()));
    // Hands the records of `log` to the subscriber of the thread. The mock server, which logs whole
    // requests, is a test double and not what is under test. The first test to get here installs
    // the bridge, so the others get an error.
    let _ = tracing_log::LogTracer::builder()
        .ignore_crate("wiremock")
        .init();
    let buffer = LogBuffer(Arc::new(Captured {
        bytes: Mutex::new(Vec::new()),
    }));
    let writer = buffer.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    (tracing::subscriber::set_default(subscriber), buffer)
}
