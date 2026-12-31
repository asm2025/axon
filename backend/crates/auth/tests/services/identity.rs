//! OIDC sign-in: provisioning, the profile, bootstrap and the gates, against the test issuer.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axon_auth::oidc::{OidcDiscovery, OidcVerifier, VerifierConfig};
use axon_auth::testkit::{TestIssuer, TokenBuilder, auth_settings, t0};
use axon_auth::{
    AuthContext, AuthError, Authenticator, Credential, Principal, PrincipalCache, RouteGroup,
    StartupError, Unauthenticated, startup_admin_check,
};
use axon_config::{AuthMode, AuthSettings, Environment, UserinfoMode};
use axon_core::{Clock as _, ManualClock, SystemIdGenerator, UserId, UserRole, UserStatus};
use axon_data::audit::AuditLog;
use axon_data::users::{self, NewUser, Profile, UserRow};
use axon_data::{LOCAL_ISSUER, LOCAL_SUBJECT};
use axon_http::testkit::test_client;
use secrecy::SecretString;
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::support;

/// What the services work with, on `clock`. Its ids are unique and in order across the deployments
/// that one test starts over the same database.
fn context(pool: &PgPool, settings: AuthSettings, clock: &ManualClock) -> AuthContext {
    let mut ctx = support::context(pool, settings);
    ctx.clock = Arc::new(clock.clone());
    ctx.ids = Arc::new(SystemIdGenerator);
    ctx.audit = Arc::new(AuditLog::new(ctx.ids.clone()));
    ctx
}

/// One process of a deployment: a verifier with its keys loaded, a cache and an authenticator.
struct Process {
    cache: Arc<PrincipalCache>,
    auth: Authenticator,
}

impl Process {
    async fn start(ctx: &AuthContext, issuer: &TestIssuer) -> Self {
        let cache = Arc::new(PrincipalCache::new(
            ctx.settings.principal_cache_ttl,
            Arc::clone(&ctx.clock),
        ));
        let oidc = oidc(ctx, issuer).await;
        let auth = Authenticator::start(ctx.clone(), Arc::clone(&cache), Some(oidc))
            .await
            .unwrap();
        Self { cache, auth }
    }

    async fn call(&self, token: &str, group: RouteGroup) -> Result<Principal, AuthError> {
        self.auth
            .authenticate(&credential(token), group)
            .await
            .map(|auth| auth.principal)
    }
}

async fn oidc(ctx: &AuthContext, issuer: &TestIssuer) -> (Arc<OidcVerifier>, Arc<OidcDiscovery>) {
    let discovery = Arc::new(OidcDiscovery::new(test_client().unwrap(), &issuer.issuer()));
    let config = VerifierConfig::from_settings(&ctx.settings.oidc).unwrap();
    let verifier = Arc::new(OidcVerifier::new(
        config,
        discovery.clone(),
        Arc::clone(&ctx.clock),
    ));
    verifier.refresh().await.unwrap();
    (verifier, discovery)
}

fn credential(token: &str) -> Credential {
    Credential::new(SecretString::from(token))
}

/// A deployment in `oidc` mode: its identity provider, its clock and one process.
struct Deployment {
    issuer: TestIssuer,
    ctx: AuthContext,
    clock: ManualClock,
    process: Process,
}

impl Deployment {
    async fn start(pool: &PgPool) -> Self {
        Self::with(pool, |_| {}).await
    }

    /// With the test settings as `change` leaves them.
    async fn with(pool: &PgPool, change: impl FnOnce(&mut AuthSettings)) -> Self {
        let issuer = TestIssuer::start().await.unwrap();
        let mut settings = auth_settings(&issuer.issuer(), AuthMode::Oidc).unwrap();
        change(&mut settings);
        let clock = ManualClock::new(t0());
        let ctx = context(pool, settings, &clock);
        let process = Process::start(&ctx, &issuer).await;
        Self {
            issuer,
            ctx,
            clock,
            process,
        }
    }

    /// A token for `subject`, issued now.
    fn token(&self, subject: &str) -> TokenBuilder {
        self.issuer.token(subject).at(self.clock.now())
    }

    /// A token for `subject` with all three profile claims.
    fn complete_token(&self, subject: &str, email: &str, verified: bool) -> TokenBuilder {
        self.token(subject)
            .claim("email", json!(email))
            .claim("email_verified", json!(verified))
            .claim("name", json!(subject))
    }

    async fn call(&self, token: TokenBuilder, group: RouteGroup) -> Result<Principal, AuthError> {
        self.process.call(&token.sign().unwrap(), group).await
    }

    async fn sign_in(&self, token: TokenBuilder) -> Principal {
        self.call(token, RouteGroup::Api).await.unwrap()
    }

    /// Moves the clock past the lifetime of what the cache holds.
    fn expire_the_cache(&self) {
        self.clock.advance(time::Duration::seconds(301));
    }

    async fn row(&self, subject: &str) -> UserRow {
        find(&self.ctx.pool, &self.issuer.issuer(), subject)
            .await
            .unwrap()
    }
}

async fn find(pool: &PgPool, issuer: &str, subject: &str) -> Option<UserRow> {
    let mut conn = pool.acquire().await.unwrap();
    users::find_by_subject(&mut conn, issuer, subject)
        .await
        .unwrap()
}

/// How many `users` and `owners` rows there are, the tombstone's among them.
async fn counts(pool: &PgPool) -> (i64, i64) {
    sqlx::query_as("SELECT (SELECT count(*) FROM users), (SELECT count(*) FROM owners)")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// The audit events, oldest first: kind, user and details.
async fn events(pool: &PgPool) -> Vec<(String, Uuid, Value)> {
    sqlx::query_as("SELECT kind, subject_user_id, details FROM audit_log ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

fn event(kind: &str, user: UserId, details: Value) -> (String, Uuid, Value) {
    (kind.to_owned(), user.as_uuid(), details)
}

/// Waits until a statement in this test's database waits for a lock.
async fn blocked(pool: &PgPool) {
    timeout(Duration::from_secs(5), async {
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_stat_activity
                 WHERE datname = current_database() AND wait_event_type = 'Lock'",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            if waiting > 0 {
                break;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("nothing waited for a lock within 5 s");
}

async fn set_status(pool: &PgPool, id: UserId, status: UserStatus) {
    let mut tx = pool.begin().await.unwrap();
    users::set_status(&mut tx, id, status)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
}

async fn active_admins(pool: &PgPool) -> i64 {
    let mut conn = pool.acquire().await.unwrap();
    users::count_active_admins(&mut conn, false).await.unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn first_sign_in_provisions_a_pending_member(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;

    let token = deployment
        .token("alice")
        .claim("email", json!("alice@example.test"))
        .claim("email_verified", json!(true))
        .claim("name", json!("Alice Liddell"));
    let principal = deployment.sign_in(token).await;

    assert_eq!(counts(&pool).await, (2, 2));
    let row = deployment.row("alice").await;
    assert_eq!(principal, Principal::from(&row));
    assert_eq!(row.issuer, deployment.issuer.issuer());
    assert!(!row.issuer.ends_with('/'));
    assert_eq!(row.email.as_deref(), Some("alice@example.test"));
    assert!(row.email_verified);
    assert_eq!(row.display_name, "Alice Liddell");
    assert_eq!(row.role, UserRole::Member);
    assert_eq!(row.status, UserStatus::Pending);
    assert_eq!(row.last_seen_at, Some(t0()));
    assert_eq!(
        events(&pool).await,
        [event(
            "user_provisioned",
            row.id,
            json!({"status": "pending"})
        )]
    );
    assert_eq!(deployment.process.cache.len(), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_gate_is_asked_only_for_an_unknown_subject(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    let asked = AtomicUsize::new(0);
    let gate = || {
        asked.fetch_add(1, Ordering::SeqCst);
        Ok(())
    };
    let call = |token: String, group: RouteGroup| {
        let auth = &deployment.process.auth;
        let gate = &gate;
        async move {
            auth.authenticate_gated(&credential(&token), group, gate)
                .await
                .map(|authenticated| authenticated.principal)
        }
    };
    let alice = || deployment.token("alice").sign().unwrap();

    // A new subject: asked once.
    call(alice(), RouteGroup::Api).await.unwrap();
    assert_eq!(asked.load(Ordering::SeqCst), 1);

    // The same subject, cached: not asked.
    call(alice(), RouteGroup::Api).await.unwrap();
    assert_eq!(asked.load(Ordering::SeqCst), 1);

    // Known to the database but not cached: not asked, and still answered.
    deployment.process.cache.clear();
    let principal = call(alice(), RouteGroup::Api).await.unwrap();
    assert_eq!(principal.user_id, deployment.row("alice").await.id);
    assert_eq!(asked.load(Ordering::SeqCst), 1);

    // A gateway token and a malformed JWT never reach it.
    let gateway = format!("axk_{}", "A".repeat(43));
    assert!(matches!(
        call(gateway, RouteGroup::Gateway).await,
        Err(AuthError::Unauthenticated(Unauthenticated::UnknownToken))
    ));
    assert!(matches!(
        call("not.a.jwt".to_owned(), RouteGroup::Api).await,
        Err(AuthError::Unauthenticated(Unauthenticated::Malformed))
    ));
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_refused_gate_provisions_nobody(pool: PgPool) {
    let deployment = Deployment::with(&pool, |settings| {
        settings.oidc.userinfo = UserinfoMode::Always;
    })
    .await;
    let token = deployment.token("alice").sign().unwrap();
    let refuse = || Err(Duration::from_secs(7));

    let refused = deployment
        .process
        .auth
        .authenticate_gated(&credential(&token), RouteGroup::Api, &refuse)
        .await;

    assert!(matches!(
        refused,
        Err(AuthError::RateLimited { retry_after }) if retry_after == Duration::from_secs(7)
    ));
    assert_eq!(
        find(&pool, &deployment.issuer.issuer(), "alice").await,
        None
    );
    assert_eq!(counts(&pool).await, (1, 1));
    assert_eq!(deployment.issuer.userinfo_requests(), 0);
    assert!(deployment.process.cache.is_empty());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn claims_that_cannot_be_stored_are_dropped(pool: PgPool) {
    let deployment = Deployment::with(&pool, |settings| {
        settings.oidc.userinfo = UserinfoMode::Never;
    })
    .await;

    // Postgres refuses NUL in `text`: the sign-in succeeds without those claims instead of failing
    // on every request.
    let token = deployment
        .token("alice")
        .claim("email", json!("alice\u{0}@example.test"))
        .claim("email_verified", json!(true))
        .claim("name", json!("Al\u{0}ice"))
        .claim("preferred_username", json!("x".repeat(321)));
    let principal = deployment.sign_in(token).await;

    let row = deployment.row("alice").await;
    assert_eq!(principal, Principal::from(&row));
    assert_eq!(row.email, None);
    assert_eq!(row.display_name, "alice");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn concurrent_first_sign_ins_create_one_user(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    let mut processes = Vec::new();
    for _ in 0..8 {
        processes.push(Process::start(&deployment.ctx, &deployment.issuer).await);
    }
    let token = deployment
        .complete_token("alice", "alice@example.test", true)
        .sign()
        .unwrap();

    let mut calls = JoinSet::new();
    for process in processes {
        let token = token.clone();
        calls.spawn(async move { process.call(&token, RouteGroup::Api).await });
    }
    let principals = calls.join_all().await;

    let row = deployment.row("alice").await;
    for principal in principals {
        assert_eq!(principal.unwrap().user_id, row.id);
    }
    assert_eq!(counts(&pool).await, (2, 2));
    assert_eq!(events(&pool).await.len(), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_sign_in_that_loses_the_race_takes_the_winner(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    let mut winner = pool.begin().await.unwrap();
    let inserted = users::insert(
        &mut winner,
        &NewUser {
            id: UserId::generate(&SystemIdGenerator),
            issuer: deployment.issuer.issuer(),
            subject: "alice".to_owned(),
            profile: Profile {
                email: None,
                email_verified: false,
                display_name: "Winner".to_owned(),
            },
            role: UserRole::Member,
            status: UserStatus::Pending,
        },
    )
    .await
    .unwrap()
    .unwrap();

    // It finds no user, then its insert waits for the winner's.
    let loser = deployment.sign_in(deployment.complete_token("alice", "a@example.test", true));
    let commit = async {
        blocked(&pool).await;
        winner.commit().await.unwrap();
    };
    let (principal, ()) = tokio::join!(loser, commit);

    assert_eq!(principal.user_id, inserted.id);
    assert_eq!(principal.display_name, "Winner");
    assert_eq!(counts(&pool).await, (2, 2));
    assert_eq!(events(&pool).await, []);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_user_changed_mid_load_is_not_cached(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    let mut lock = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE users IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *lock)
        .await
        .unwrap();

    let load = deployment.sign_in(deployment.complete_token("alice", "a@example.test", true));
    let evict = async {
        // The load waits in its first query, so its ticket is already taken.
        blocked(&pool).await;
        deployment
            .process
            .cache
            .evict(UserId::generate(&SystemIdGenerator));
        lock.commit().await.unwrap();
    };
    tokio::join!(load, evict);

    assert!(deployment.process.cache.is_empty());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn bootstrap_by_subject_and_by_verified_email(pool: PgPool) {
    let by_subject = Deployment::with(&pool, |settings| {
        settings.bootstrap.admin_subject = Some("root".to_owned());
    })
    .await;
    for other in ["Root", "root2"] {
        let principal = by_subject.sign_in(by_subject.token(other)).await;
        assert_eq!(principal.status, UserStatus::Pending, "{other}");
    }

    // No email is needed.
    let root = by_subject.sign_in(by_subject.token("root")).await;

    assert_eq!(
        (root.role, root.status),
        (UserRole::Admin, UserStatus::Active)
    );
    assert_eq!(by_subject.row("root").await.last_seen_at, Some(t0()));
    let recorded = events(&pool).await;
    assert_eq!(
        recorded[2..],
        [
            event(
                "user_provisioned",
                root.user_id,
                json!({"status": "active"})
            ),
            event("bootstrap_admin_granted", root.user_id, json!({})),
        ]
    );

    // Without that admin, the other rule has its turn.
    set_status(&pool, root.user_id, UserStatus::Disabled).await;
    let by_email = Deployment::with(&pool, |settings| {
        settings.bootstrap.admin_email = Some("Admin@Example.TEST".to_owned());
    })
    .await;
    let unverified = by_email
        .sign_in(by_email.complete_token("admin", "admin@example.test", false))
        .await;
    assert_eq!(
        (unverified.role, unverified.status),
        (UserRole::Member, UserStatus::Pending)
    );

    by_email.expire_the_cache();
    let verified = by_email
        .sign_in(by_email.complete_token("admin", "admin@example.test", true))
        .await;

    assert_eq!(verified.user_id, unverified.user_id);
    assert_eq!(
        (verified.role, verified.status),
        (UserRole::Admin, UserStatus::Active)
    );
    assert_eq!(verified, Principal::from(&by_email.row("admin").await));
    let granted: Vec<_> = events(&pool)
        .await
        .into_iter()
        .filter(|(_, user, _)| *user == verified.user_id.as_uuid())
        .collect();
    assert_eq!(
        granted,
        [
            event(
                "user_provisioned",
                verified.user_id,
                json!({"status": "pending"})
            ),
            event("bootstrap_admin_granted", verified.user_id, json!({})),
        ]
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn bootstrap_only_while_no_admin_exists(pool: PgPool) {
    support::user(&pool, "boss", UserRole::Admin, UserStatus::Active).await;
    let deployment = Deployment::with(&pool, |settings| {
        settings.bootstrap.admin_subject = Some("alice".to_owned());
    })
    .await;

    for _ in 0..2 {
        let principal = deployment.sign_in(deployment.token("alice")).await;
        assert_eq!(
            (principal.role, principal.status),
            (UserRole::Member, UserStatus::Pending)
        );
        // The second sign-in is a miss of a known, pending user.
        deployment.expire_the_cache();
    }

    assert_eq!(active_admins(&pool).await, 1);
    assert_eq!(events(&pool).await.len(), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn concurrent_bootstrap_sign_ins_produce_one_admin(pool: PgPool) {
    let deployment = Deployment::with(&pool, |settings| {
        settings.bootstrap.admin_email = Some("admin@example.test".to_owned());
    })
    .await;
    let other = Process::start(&deployment.ctx, &deployment.issuer).await;
    let token = |subject| {
        deployment
            .complete_token(subject, "admin@example.test", true)
            .sign()
            .unwrap()
    };
    let (first, second) = (token("first"), token("second"));

    let (first, second) = tokio::join!(
        deployment.process.call(&first, RouteGroup::Api),
        other.call(&second, RouteGroup::Api)
    );

    let mut statuses = [first.unwrap().status, second.unwrap().status];
    statuses.sort_by_key(|status| status.as_str());
    assert_eq!(statuses, [UserStatus::Active, UserStatus::Pending]);
    assert_eq!(active_admins(&pool).await, 1);
    let granted = events(&pool)
        .await
        .into_iter()
        .filter(|(kind, _, _)| kind == "bootstrap_admin_granted")
        .count();
    assert_eq!(granted, 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn concurrent_bootstrap_promotions_produce_one_admin(pool: PgPool) {
    let deployment = Deployment::with(&pool, |settings| {
        settings.bootstrap.admin_email = Some("admin@example.test".to_owned());
    })
    .await;
    let other = Process::start(&deployment.ctx, &deployment.issuer).await;
    let subjects = ["first", "second"];
    for subject in subjects {
        deployment
            .sign_in(deployment.complete_token(subject, "admin@example.test", false))
            .await;
    }
    deployment.expire_the_cache();
    let [first, second] = subjects.map(|subject| {
        deployment
            .complete_token(subject, "admin@example.test", true)
            .sign()
            .unwrap()
    });

    let (first, second) = tokio::join!(
        deployment.process.call(&first, RouteGroup::Api),
        other.call(&second, RouteGroup::Api)
    );

    let mut statuses = [first.unwrap().status, second.unwrap().status];
    statuses.sort_by_key(|status| status.as_str());
    assert_eq!(statuses, [UserStatus::Active, UserStatus::Pending]);
    assert_eq!(active_admins(&pool).await, 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn bootstrap_applies_after_a_switch_from_api_key_mode(pool: PgPool) {
    let settings = auth_settings("https://issuer.test", AuthMode::ApiKey).unwrap();
    let ctx = context(&pool, settings, &ManualClock::new(t0()));
    let cache = Arc::new(PrincipalCache::new(
        ctx.settings.principal_cache_ttl,
        Arc::clone(&ctx.clock),
    ));
    Authenticator::start(ctx, cache, None).await.unwrap();
    let local = find(&pool, LOCAL_ISSUER, LOCAL_SUBJECT).await.unwrap();
    assert_eq!(
        (local.role, local.status),
        (UserRole::Admin, UserStatus::Active)
    );

    let deployment = Deployment::with(&pool, |settings| {
        settings.bootstrap.admin_subject = Some("alice".to_owned());
    })
    .await;
    let principal = deployment.sign_in(deployment.token("alice")).await;

    assert_eq!(
        (principal.role, principal.status),
        (UserRole::Admin, UserStatus::Active)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn profile_is_copied_on_every_cache_miss(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    let token = |name: &str| {
        deployment
            .complete_token("alice", "alice@example.test", true)
            .claim("name", json!(name))
    };
    deployment.sign_in(token("Alice")).await;

    deployment.clock.advance(time::Duration::minutes(1));
    let cached = deployment.sign_in(token("Alicia")).await;

    assert_eq!(cached.display_name, "Alice");
    let row = deployment.row("alice").await;
    assert_eq!(row.display_name, "Alice");
    assert_eq!(row.last_seen_at, Some(t0()));

    deployment.expire_the_cache();
    let loaded = deployment.sign_in(token("Alicia")).await;

    assert_eq!(loaded.display_name, "Alicia");
    let row = deployment.row("alice").await;
    assert_eq!(row.display_name, "Alicia");
    assert_eq!(row.last_seen_at, Some(deployment.clock.now()));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn userinfo_fills_missing_claims(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    let issuer = &deployment.issuer;

    // No email in the token.
    issuer.set_userinfo(
        "alice",
        json!({"sub": "alice", "email": "alice@example.test", "email_verified": true}),
    );
    let alice = deployment
        .sign_in(deployment.token("alice").claim("name", json!("Alice")))
        .await;
    assert_eq!(alice.email.as_deref(), Some("alice@example.test"));
    assert!(alice.email_verified);
    assert_eq!(alice.display_name, "Alice");

    // An email, but nothing about its verification.
    issuer.set_userinfo("bob", json!({"sub": "bob", "email_verified": true}));
    let bob = deployment
        .sign_in(
            deployment
                .token("bob")
                .claim("email", json!("bob@example.test"))
                .claim("name", json!("Bob")),
        )
        .await;
    assert_eq!(bob.email.as_deref(), Some("bob@example.test"));
    assert!(bob.email_verified);
    assert_eq!(issuer.userinfo_requests(), 2);

    // A complete token.
    deployment
        .sign_in(deployment.complete_token("carol", "carol@example.test", false))
        .await;
    assert_eq!(issuer.userinfo_requests(), 2);

    // An answer about someone else is not used.
    issuer.set_userinfo(
        "dave",
        json!({"sub": "mallory", "email": "mallory@example.test", "email_verified": true}),
    );
    let dave = deployment.sign_in(deployment.token("dave")).await;
    assert_eq!(dave.email, None);
    assert!(!dave.email_verified);
    assert_eq!(dave.display_name, "dave");
    assert_eq!(issuer.userinfo_requests(), 3);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn userinfo_comes_only_from_the_discovered_endpoint(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    deployment.issuer.set_userinfo(
        "alice",
        json!({"sub": "alice", "email": "alice@example.test", "email_verified": true}),
    );
    let token = deployment
        .token("alice")
        .claim("name", json!("Alice"))
        .claim("userinfo_endpoint", json!("http://127.0.0.1:1/elsewhere"))
        .claim("jku", json!("http://127.0.0.1:1/jwks"));

    let alice = deployment.sign_in(token).await;

    assert_eq!(alice.email.as_deref(), Some("alice@example.test"));
    assert!(alice.email_verified);
    assert_eq!(deployment.issuer.userinfo_requests(), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn userinfo_modes_never_and_always(pool: PgPool) {
    let never = Deployment::with(&pool, |settings| {
        settings.oidc.userinfo = UserinfoMode::Never;
    })
    .await;
    never
        .issuer
        .set_userinfo("alice", json!({"sub": "alice", "email": "a@example.test"}));
    let alice = never.sign_in(never.token("alice")).await;
    assert_eq!(alice.email, None);
    assert_eq!(never.issuer.userinfo_requests(), 0);

    let always = Deployment::with(&pool, |settings| {
        settings.oidc.userinfo = UserinfoMode::Always;
    })
    .await;
    always
        .issuer
        .set_userinfo("bob", json!({"sub": "bob", "name": "Robert"}));
    let bob = always
        .sign_in(always.complete_token("bob", "bob@example.test", true))
        .await;
    assert_eq!(always.issuer.userinfo_requests(), 1);
    // What userinfo returns wins; the rest is the token's.
    assert_eq!(bob.display_name, "Robert");
    assert_eq!(bob.email.as_deref(), Some("bob@example.test"));
    assert!(bob.email_verified);
}

/// The token's `email_verified` is about the token's address, not about another one.
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_verification_does_not_move_to_another_address(pool: PgPool) {
    let deployment = Deployment::with(&pool, |settings| {
        settings.oidc.userinfo = UserinfoMode::Always;
        settings.bootstrap.admin_email = Some("admin@example.test".to_owned());
    })
    .await;
    deployment.issuer.set_userinfo(
        "alice",
        json!({"sub": "alice", "email": "admin@example.test"}),
    );

    let alice = deployment
        .sign_in(deployment.complete_token("alice", "alice@example.test", true))
        .await;

    assert_eq!(alice.email.as_deref(), Some("admin@example.test"));
    assert!(!alice.email_verified);
    assert_eq!(alice.status, UserStatus::Pending);
}

/// A token that states only `email_verified` vouches for no address that userinfo then names.
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_flag_without_an_address_verifies_none(pool: PgPool) {
    let deployment = Deployment::with(&pool, |settings| {
        settings.bootstrap.admin_email = Some("admin@example.test".to_owned());
    })
    .await;
    deployment.issuer.set_userinfo(
        "alice",
        json!({"sub": "alice", "email": "admin@example.test"}),
    );

    let alice = deployment
        .sign_in(
            deployment
                .token("alice")
                .claim("email_verified", json!(true)),
        )
        .await;

    assert_eq!(alice.email.as_deref(), Some("admin@example.test"));
    assert!(!alice.email_verified);
    assert_eq!(
        (alice.role, alice.status),
        (UserRole::Member, UserStatus::Pending)
    );
    assert_eq!(active_admins(&pool).await, 0);

    // What userinfo itself says about the address it names still counts.
    deployment.issuer.set_userinfo(
        "alice",
        json!({"sub": "alice", "email": "admin@example.test", "email_verified": true}),
    );
    deployment.expire_the_cache();
    let alice = deployment
        .sign_in(
            deployment
                .token("alice")
                .claim("email_verified", json!(false)),
        )
        .await;

    assert!(alice.email_verified);
    assert_eq!(alice.status, UserStatus::Active);
}

/// A sign-in during a userinfo outage, after one that stored a verified email and a name.
async fn during_an_outage(deployment: &Deployment, token: TokenBuilder) -> UserRow {
    deployment.expire_the_cache();
    let token = token.at(deployment.clock.now());
    let principal = deployment.sign_in(token).await;
    let row = deployment.row(&principal.subject).await;
    assert_eq!(principal, Principal::from(&row));
    assert_eq!(row.last_seen_at, Some(deployment.clock.now()));
    row
}

/// Signs `alice` in with what only userinfo says.
async fn stored_from_userinfo(deployment: &Deployment) {
    deployment.issuer.set_userinfo(
        "alice",
        json!({
            "sub": "alice",
            "email": "alice@example.test",
            "email_verified": true,
            "name": "Alice Liddell",
        }),
    );
    deployment.sign_in(deployment.token("alice")).await;
}

fn assert_kept(row: &UserRow) {
    assert_eq!(row.email.as_deref(), Some("alice@example.test"));
    assert!(row.email_verified);
    assert_eq!(row.display_name, "Alice Liddell");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_failed_userinfo_keeps_the_stored_profile(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    stored_from_userinfo(&deployment).await;

    deployment.issuer.fail_userinfo(true);
    let token = deployment
        .token("alice")
        .claim("preferred_username", json!("al"));
    assert_kept(&during_an_outage(&deployment, token).await);

    // An answer about another subject counts as none.
    deployment.issuer.fail_userinfo(false);
    deployment.issuer.set_userinfo(
        "alice",
        json!({"sub": "mallory", "email": "mallory@example.test", "name": "Mallory"}),
    );
    let token = deployment.token("alice");
    assert_kept(&during_an_outage(&deployment, token).await);
    assert_eq!(deployment.issuer.userinfo_requests(), 3);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_outage_verifies_no_address(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    stored_from_userinfo(&deployment).await;
    deployment.issuer.fail_userinfo(true);

    // The same address in other letters is still the verified one.
    let token = deployment
        .token("alice")
        .claim("email", json!("Alice@Example.TEST"));
    let row = during_an_outage(&deployment, token).await;
    assert_eq!(row.email.as_deref(), Some("Alice@Example.TEST"));
    assert!(row.email_verified);

    // Another address is not.
    let token = deployment
        .token("alice")
        .claim("email", json!("boss@example.test"));
    let row = during_an_outage(&deployment, token).await;
    assert_eq!(row.email.as_deref(), Some("boss@example.test"));
    assert!(!row.email_verified);

    // A verification without an address says nothing about the stored, unverified one.
    let token = deployment
        .token("alice")
        .claim("email_verified", json!(true));
    let row = during_an_outage(&deployment, token).await;
    assert_eq!(row.email.as_deref(), Some("boss@example.test"));
    assert!(!row.email_verified);
    assert_eq!(row.display_name, "Alice Liddell");
}

/// A sign-in that could not ask userinfo keeps what the row holds when it writes, not what it held
/// when it was first read.
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_outage_does_not_overwrite_a_newer_profile(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    stored_from_userinfo(&deployment).await;
    let stored = deployment.row("alice").await;
    deployment.expire_the_cache();
    deployment.issuer.fail_userinfo(true);
    // Another sign-in, whose userinfo answered, has written but not yet committed.
    let mut newer = pool.begin().await.unwrap();
    let unverified = Profile {
        email: stored.email.clone(),
        email_verified: false,
        display_name: "Alice Hargreaves".to_owned(),
    };
    users::update_profile(&mut newer, stored.id, &unverified, deployment.clock.now())
        .await
        .unwrap()
        .unwrap();

    let outage = deployment.sign_in(deployment.token("alice"));
    let commit = async {
        blocked(&pool).await;
        newer.commit().await.unwrap();
    };
    let (principal, ()) = tokio::join!(outage, commit);

    let row = deployment.row("alice").await;
    assert!(!row.email_verified);
    assert_eq!(row.display_name, "Alice Hargreaves");
    assert_eq!(principal, Principal::from(&row));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_new_user_in_an_outage_is_the_token_alone(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    deployment.issuer.fail_userinfo(true);

    let principal = deployment
        .sign_in(
            deployment
                .token("alice")
                .claim("email", json!("alice@example.test")),
        )
        .await;

    assert_eq!(principal.email.as_deref(), Some("alice@example.test"));
    assert!(!principal.email_verified);
    assert_eq!(principal.display_name, "alice@example.test");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn pending_and_disabled_gates(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    let token = || deployment.complete_token("alice", "alice@example.test", true);

    let pending = deployment.sign_in(token()).await;
    assert_eq!(pending.status, UserStatus::Pending);
    assert!(matches!(
        deployment.call(token(), RouteGroup::Gateway).await,
        Err(AuthError::AccountPending)
    ));

    set_status(&pool, pending.user_id, UserStatus::Active).await;
    deployment.process.cache.evict(pending.user_id);
    let active = deployment.call(token(), RouteGroup::Gateway).await.unwrap();
    assert_eq!(active.status, UserStatus::Active);

    set_status(&pool, pending.user_id, UserStatus::Disabled).await;
    deployment.process.cache.evict(pending.user_id);
    for group in [RouteGroup::Api, RouteGroup::Gateway] {
        let loaded = deployment.call(token(), group).await;
        assert!(
            matches!(loaded, Err(AuthError::AccountDisabled)),
            "{group:?}"
        );
        assert_eq!(deployment.process.cache.len(), 1);
        let row = deployment.row("alice").await;

        deployment.clock.advance(time::Duration::SECOND);
        let hit = deployment.call(token(), group).await;

        assert!(matches!(hit, Err(AuthError::AccountDisabled)), "{group:?}");
        assert_eq!(deployment.process.cache.len(), 1);
        // A hit reads and writes nothing.
        assert_eq!(deployment.row("alice").await, row);
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_deleted_user_returns_pending(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    let token = || deployment.complete_token("alice", "alice@example.test", true);
    let before = deployment.sign_in(token()).await;
    set_status(&pool, before.user_id, UserStatus::Active).await;
    let mut tx = pool.begin().await.unwrap();
    users::delete(&mut tx, before.user_id, t0())
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    deployment.process.cache.evict(before.user_id);

    let after = deployment.sign_in(token()).await;

    assert_ne!(after.user_id, before.user_id);
    assert_eq!(after.status, UserStatus::Pending);
    assert_eq!(counts(&pool).await, (2, 2));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_rejected_token_provisions_nobody(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    let expired = deployment
        .token("alice")
        .expires(t0() - time::Duration::hours(1));

    let refused = deployment.call(expired, RouteGroup::Api).await;

    assert!(matches!(
        refused,
        Err(AuthError::Unauthenticated(Unauthenticated::Expired))
    ));
    assert_eq!(counts(&pool).await, (1, 1));
    assert!(deployment.process.cache.is_empty());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn jwks_not_loaded_is_unavailable(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    let ctx = deployment.ctx.clone();
    let (_, discovery) = oidc(&ctx, &deployment.issuer).await;
    let config = VerifierConfig::from_settings(&ctx.settings.oidc).unwrap();
    let verifier = Arc::new(OidcVerifier::new(
        config,
        discovery.clone(),
        Arc::clone(&ctx.clock),
    ));
    let cache = Arc::new(PrincipalCache::new(
        ctx.settings.principal_cache_ttl,
        Arc::clone(&ctx.clock),
    ));
    let auth = Authenticator::start(ctx, cache, Some((verifier, discovery)))
        .await
        .unwrap();
    let token = deployment.token("alice").sign().unwrap();

    let refused = auth
        .authenticate(&credential(&token), RouteGroup::Api)
        .await
        .map(|authenticated| authenticated.principal);

    assert!(matches!(refused, Err(AuthError::Unavailable)));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn oidc_mode_needs_a_provider(pool: PgPool) {
    let settings = auth_settings("https://issuer.test", AuthMode::Oidc).unwrap();
    let ctx = support::context(&pool, settings);
    let cache = Arc::new(PrincipalCache::new(
        ctx.settings.principal_cache_ttl,
        Arc::clone(&ctx.clock),
    ));

    let refused = Authenticator::start(ctx, cache, None).await;

    assert!(matches!(refused, Err(AuthError::Unavailable)));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn startup_check_refuses_production_without_admin_or_rule(pool: PgPool) {
    let oidc = auth_settings("https://issuer.test", AuthMode::Oidc).unwrap();
    let api_key = auth_settings("https://issuer.test", AuthMode::ApiKey).unwrap();
    let mut by_email = oidc.clone();
    by_email.bootstrap.admin_email = Some("admin@example.test".to_owned());
    let mut by_subject = oidc.clone();
    by_subject.bootstrap.admin_subject = Some("root".to_owned());
    let mut blank = oidc.clone();
    blank.bootstrap.admin_email = Some("  ".to_owned());
    // Neither the local admin nor a disabled one counts.
    let mut tx = pool.begin().await.unwrap();
    users::ensure_local_admin(&mut tx, UserId::generate(&SystemIdGenerator))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    support::user(&pool, "gone", UserRole::Admin, UserStatus::Disabled).await;

    for environment in [Environment::Production, Environment::Qa] {
        for settings in [&oidc, &blank] {
            let refused = startup_admin_check(&pool, settings, environment).await;
            assert!(
                matches!(refused, Err(StartupError::NoAdmin)),
                "{environment:?}: {refused:?}"
            );
        }
        for settings in [&by_email, &by_subject, &api_key] {
            startup_admin_check(&pool, settings, environment)
                .await
                .unwrap();
        }
    }
    startup_admin_check(&pool, &oidc, Environment::Development)
        .await
        .unwrap();

    support::user(&pool, "boss", UserRole::Admin, UserStatus::Active).await;
    startup_admin_check(&pool, &oidc, Environment::Production)
        .await
        .unwrap();

    pool.close().await;
    let unreachable = startup_admin_check(&pool, &oidc, Environment::Production).await;
    assert!(matches!(unreachable, Err(StartupError::Data(_))));
}

/// A change of status that takes the admin lock first wins over a promotion that waits for it.
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_user_disabled_while_promotion_waits_stays_disabled(pool: PgPool) {
    let deployment = Deployment::with(&pool, |settings| {
        settings.bootstrap.admin_email = Some("admin@example.test".to_owned());
    })
    .await;
    let token = |verified| deployment.complete_token("alice", "admin@example.test", verified);
    let pending = deployment.sign_in(token(false)).await;
    deployment.expire_the_cache();
    let mut admin_change = pool.begin().await.unwrap();
    users::lock_admins(&mut admin_change).await.unwrap();

    let promotion = deployment.call(token(true), RouteGroup::Api);
    let disable = async {
        blocked(&pool).await;
        users::set_status(&mut admin_change, pending.user_id, UserStatus::Disabled)
            .await
            .unwrap()
            .unwrap();
        admin_change.commit().await.unwrap();
    };
    let (answer, ()) = tokio::join!(promotion, disable);

    // Not the `pending` user it read before it waited.
    assert!(matches!(answer, Err(AuthError::AccountDisabled)));
    let row = deployment.row("alice").await;
    assert_eq!(
        (row.role, row.status),
        (UserRole::Member, UserStatus::Disabled)
    );

    // Nor is a disabled user promoted at a later sign-in.
    deployment.expire_the_cache();
    let refused = deployment.call(token(true), RouteGroup::Api).await;

    assert!(matches!(refused, Err(AuthError::AccountDisabled)));
    assert_eq!(deployment.row("alice").await.status, UserStatus::Disabled);
    assert_eq!(active_admins(&pool).await, 0);
    assert_eq!(events(&pool).await.len(), 1);
}

/// Another request of the same user promoted them while this one waited for the admin lock.
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_loser_of_a_promotion_answers_with_the_promoted_user(pool: PgPool) {
    let deployment = Deployment::with(&pool, |settings| {
        settings.bootstrap.admin_email = Some("admin@example.test".to_owned());
    })
    .await;
    let token = |verified| deployment.complete_token("alice", "admin@example.test", verified);
    let pending = deployment.sign_in(token(false)).await;
    deployment.expire_the_cache();
    let mut winner = pool.begin().await.unwrap();
    users::lock_admins(&mut winner).await.unwrap();

    let loser = deployment.call(token(true), RouteGroup::Gateway);
    let promote = async {
        blocked(&pool).await;
        users::set_status(&mut winner, pending.user_id, UserStatus::Active)
            .await
            .unwrap()
            .unwrap();
        users::set_role(&mut winner, pending.user_id, UserRole::Admin)
            .await
            .unwrap()
            .unwrap();
        winner.commit().await.unwrap();
    };
    let (answer, ()) = tokio::join!(loser, promote);

    let principal = answer.unwrap();
    assert_eq!(
        (principal.role, principal.status),
        (UserRole::Admin, UserStatus::Active)
    );
}

/// With no userinfo endpoint the token is all the provider says, so what it drops is dropped.
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_provider_without_userinfo_is_the_token_alone(pool: PgPool) {
    let deployment = Deployment::start(&pool).await;
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/.well-known/openid-configuration"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "issuer": server.uri(),
            "jwks_uri": format!("{}/jwks", server.uri()),
        })))
        .mount(&server)
        .await;
    let ctx = deployment.ctx.clone();
    let (verifier, _) = oidc(&ctx, &deployment.issuer).await;
    let bare = Arc::new(OidcDiscovery::new(test_client().unwrap(), &server.uri()));
    let cache = Arc::new(PrincipalCache::new(
        ctx.settings.principal_cache_ttl,
        Arc::clone(&ctx.clock),
    ));
    let auth = Authenticator::start(ctx, cache, Some((verifier, bare)))
        .await
        .unwrap();
    let call = async |token: TokenBuilder| {
        let token = token.sign().unwrap();
        auth.authenticate(&credential(&token), RouteGroup::Api)
            .await
            .unwrap()
            .principal
    };
    let first = call(deployment.complete_token("alice", "alice@example.test", true)).await;
    assert!(first.email_verified);

    deployment.expire_the_cache();
    let after = call(deployment.token("alice")).await;

    assert_eq!(after.email, None);
    assert!(!after.email_verified);
    assert_eq!(after.display_name, "alice");
}
