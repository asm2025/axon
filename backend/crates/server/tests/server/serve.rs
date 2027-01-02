//! The server composed: the roles, TLS, the identity provider that is down, the admin check, the
//! shutdown deadline and the healthcheck. The router is the one a release builds: `axon-api`
//! without its `testkit` feature.

use std::io::{Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant, SystemTime};

use axon_auth::testkit::LOCAL_KEY;
use axon_config::{AuthMode, Environment};
use axon_core::gateway::{Content, FinishReason, StreamEvent, TokenUsage};
use axon_data::{providers, worker_tasks};
use axon_http::testkit::{capture_logs, test_client, test_options};
use axon_http::{HttpClient, Method, StatusCode, Url};
use axon_router::ProviderRegistry;
use axon_router::testkit::{
    CallOutcome, CallStep, FakeProvider, api_key, optional_secret_with_notice,
};
use axon_server::{Role, Running, ServerConfig, check_health, start, start_with_registry};
use axum::http::Version;
use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose, SanType,
};
use sqlx::PgPool;
use tempfile::TempDir;

use crate::support::{config, get, get_with, is_set_soon, never_ending, settings, unused_port};

/// The header of a token that names the key `k`: the keys cannot be loaded, so nothing else of the
/// token is read.
const JWT: &str = "eyJhbGciOiJSUzI1NiIsImtpZCI6ImsifQ.e30.c2ln";

async fn up(pool: &PgPool, role: Role, mode: AuthMode) -> Running {
    start(config(role, settings(mode, &[])), pool.clone(), Vec::new())
        .await
        .unwrap()
}

fn url(addr: Option<SocketAddr>, path: &str) -> String {
    format!("http://{}{path}", addr.unwrap())
}

async fn has_task_row(pool: &PgPool, name: &str) -> bool {
    let mut connection = pool.acquire().await.unwrap();
    worker_tasks::get(&mut connection, name)
        .await
        .unwrap()
        .is_some()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn role_all_serves_both_ports(pool: PgPool) {
    let running = up(&pool, Role::All, AuthMode::ApiKey).await;
    let client = test_client().unwrap();

    for addr in [running.api_addr(), running.worker_addr()] {
        let answer = get(&client, &url(addr, "/health"), None).await;
        assert_eq!(answer.status, StatusCode::OK);
    }
    // The real router, built without the `testkit` feature, serves its routes.
    let me = get(
        &client,
        &url(running.api_addr(), "/api/v1/me"),
        Some(LOCAL_KEY),
    )
    .await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.body);
    let refused = get(&client, &url(running.api_addr(), "/api/v1/me"), None).await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    let gateway = get(&client, &url(running.api_addr(), "/v1/nothing"), None).await;
    assert_eq!(gateway.status, StatusCode::NOT_FOUND);
    // The test routes of `axon-api` answer this key with 200 when they are mounted. They are when
    // one `cargo test` run builds `axon-api`'s own tests too, which turns `testkit` on for the
    // library these tests link: run `cargo test -p axon-server` on its own.
    let test_route = get(
        &client,
        &url(running.api_addr(), "/v1/testkit/whoami"),
        Some(LOCAL_KEY),
    )
    .await;
    assert_eq!(
        test_route.status,
        StatusCode::NOT_FOUND,
        "the server serves the testkit routes: run `cargo test -p axon-server` alone"
    );
    assert!(has_task_row(&pool, "audit_retention").await);
    assert!(has_task_row(&pool, "secrets_rewrap").await);

    running.shutdown().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn role_api_runs_no_worker(pool: PgPool) {
    let running = up(&pool, Role::Api, AuthMode::ApiKey).await;
    let client = test_client().unwrap();

    assert!(running.worker_addr().is_none());
    let health = get(&client, &url(running.api_addr(), "/health"), None).await;
    assert_eq!(health.status, StatusCode::OK);
    let ready = get(&client, &url(running.api_addr(), "/ready"), None).await;
    assert_eq!(ready.status, StatusCode::OK);
    assert!(!has_task_row(&pool, "audit_retention").await);
    assert!(!has_task_row(&pool, "secrets_rewrap").await);

    running.shutdown().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn role_worker_serves_no_api(pool: PgPool) {
    let running = up(&pool, Role::Worker, AuthMode::ApiKey).await;
    let client = test_client().unwrap();

    assert!(running.api_addr().is_none());
    let ready = get(&client, &url(running.worker_addr(), "/ready"), None).await;
    assert_eq!(ready.status, StatusCode::OK);
    assert_eq!(ready.body["status"], "ok");
    // The worker port serves no API route.
    let api_route = get(
        &client,
        &url(running.worker_addr(), "/api/v1/auth/config"),
        None,
    )
    .await;
    assert_eq!(api_route.status, StatusCode::NOT_FOUND);
    assert!(has_task_row(&pool, "audit_retention").await);
    assert!(has_task_row(&pool, "secrets_rewrap").await);

    running.shutdown().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn invalid_crypto_keys_fails_the_boot(pool: PgPool) {
    const SENTINEL: &str = "v1:SENTINEL_SECRET_KEY_MATERIAL_XYZ";

    for role in [Role::All, Role::Api, Role::Worker] {
        let settings = settings(AuthMode::ApiKey, &[("AXON__CRYPTO__KEYS", SENTINEL)]);
        let error = start(config(role, settings), pool.clone(), Vec::new())
            .await
            .err()
            .unwrap();
        let text = format!("{error:#}");
        assert!(text.contains("crypto.keys"), "{role}: {text}");
        assert!(!text.contains("SENTINEL"), "{role}: {text}");
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn startup_syncs_registered_providers_and_serves_admin_providers(pool: PgPool) {
    let mut registry = ProviderRegistry::new();
    registry
        .register(Arc::new(FakeProvider::new(api_key())))
        .unwrap();
    registry
        .register(Arc::new(FakeProvider::new(optional_secret_with_notice())))
        .unwrap();
    let registry = Arc::new(registry);
    let running = start_with_registry(
        config(Role::All, settings(AuthMode::ApiKey, &[])),
        pool.clone(),
        registry,
        Vec::new(),
    )
    .await
    .unwrap();

    // Startup sync wrote the registered providers to the table: new rows start enabled unless
    // experimental.
    let mut connection = pool.acquire().await.unwrap();
    let rows = providers::list(&mut connection).await.unwrap();
    let row = |id: &str| {
        rows.iter()
            .find(|row| row.id == id)
            .unwrap_or_else(|| panic!("no providers row for {id}"))
    };
    assert!(row("groq").enabled);
    assert!(!row("groq").experimental);
    assert!(!row("aihorde").enabled);
    assert!(row("aihorde").experimental);

    let client = test_client().unwrap();
    let listed = get(
        &client,
        &url(running.api_addr(), "/api/v1/admin/providers"),
        Some(LOCAL_KEY),
    )
    .await;
    assert_eq!(listed.status, StatusCode::OK, "{:?}", listed.body);
    let items = listed.body.as_array().unwrap();
    assert_eq!(items.len(), 2, "{:?}", listed.body);
    assert_eq!(items[0]["id"], "aihorde");
    assert_eq!(items[0]["enabled"], false);
    assert_eq!(items[0]["experimental"], true);
    assert_eq!(items[1]["id"], "groq");
    assert_eq!(items[1]["enabled"], true);
    assert_eq!(items[1]["experimental"], false);

    running.shutdown().await;
}

/// A CA, and a server certificate it signed for `localhost` and the IP `127.0.0.1`, written to
/// `dir` as `ca.pem`, `server.pem` and `server.key`.
fn write_certificates(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
    const DAY: Duration = Duration::from_hours(24);
    let validity = |params: &mut CertificateParams| {
        params.not_before = (SystemTime::now() - DAY).into();
        params.not_after = (SystemTime::now() + 30 * DAY).into();
    };

    let mut ca_params = CertificateParams::new(Vec::new()).unwrap();
    ca_params
        .distinguished_name
        .push(DnType::CommonName, "axon test CA");
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    validity(&mut ca_params);
    let ca = CertifiedIssuer::self_signed(ca_params, KeyPair::generate().unwrap()).unwrap();

    let mut leaf_params = CertificateParams::new(Vec::new()).unwrap();
    leaf_params
        .distinguished_name
        .push(DnType::CommonName, "axon test server");
    leaf_params.subject_alt_names = vec![
        SanType::DnsName("localhost".try_into().unwrap()),
        SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST)),
    ];
    leaf_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    validity(&mut leaf_params);
    let leaf_key = KeyPair::generate().unwrap();
    let leaf = leaf_params.signed_by(&leaf_key, &ca).unwrap();

    let files = (
        dir.join("ca.pem"),
        dir.join("server.pem"),
        dir.join("server.key"),
    );
    std::fs::write(&files.0, ca.pem()).unwrap();
    std::fs::write(&files.1, leaf.pem()).unwrap();
    std::fs::write(&files.2, leaf_key.serialize_pem()).unwrap();
    files
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn tls_serves_https(pool: PgPool) {
    let dir = TempDir::new().unwrap();
    let (ca, cert, key) = write_certificates(dir.path());
    let settings = settings(
        AuthMode::ApiKey,
        &[
            ("AXON__SERVER__TLS__ENABLED", "true"),
            ("AXON__SERVER__TLS__CERT_PATH", cert.to_str().unwrap()),
            ("AXON__SERVER__TLS__KEY_PATH", key.to_str().unwrap()),
        ],
    );
    let running = start(config(Role::All, settings), pool.clone(), Vec::new())
        .await
        .unwrap();

    // `127.0.0.1`, not `localhost`: Windows resolves that to `::1` first, where nothing listens.
    let mut options = test_options();
    options.extra_ca_files = vec![ca];
    let client = HttpClient::new(&options).unwrap();
    for addr in [running.api_addr(), running.worker_addr()] {
        let url = Url::parse(&format!("https://{}/health", addr.unwrap())).unwrap();
        let response = client.send(client.request(Method::GET, url)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.version(), Version::HTTP_2);
    }

    running.shutdown().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn http2_request_headers_over_the_limit_are_refused(pool: PgPool) {
    let dir = TempDir::new().unwrap();
    let (ca, cert, key) = write_certificates(dir.path());
    let settings = settings(
        AuthMode::ApiKey,
        &[
            ("AXON__SERVER__TLS__ENABLED", "true"),
            ("AXON__SERVER__TLS__CERT_PATH", cert.to_str().unwrap()),
            ("AXON__SERVER__TLS__KEY_PATH", key.to_str().unwrap()),
        ],
    );
    let running = start(config(Role::All, settings), pool, Vec::new())
        .await
        .unwrap();
    let mut options = test_options();
    options.extra_ca_files = vec![ca];
    let client = HttpClient::new(&options).unwrap();
    let url = Url::parse(&format!("https://{}/health", running.api_addr().unwrap())).unwrap();
    let big = "a".repeat(70_000);

    let oversized = client
        .send(
            client
                .request(Method::GET, url.clone())
                .header("x-big", big.as_str()),
        )
        .await;

    assert!(
        !matches!(&oversized, Ok(response) if response.status() == StatusCode::OK),
        "an oversized HTTP/2 header was accepted: {:?}",
        oversized.as_ref().map(axon_http::Response::status)
    );
    let ok = client.send(client.request(Method::GET, url)).await.unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
    assert_eq!(ok.version(), Version::HTTP_2);
    running.shutdown().await;
}

/// The error of a boot that serves TLS from `cert` and `key`.
async fn tls_boot_error(pool: PgPool, cert: &Path, key: &Path) -> String {
    let settings = settings(
        AuthMode::ApiKey,
        &[
            ("AXON__SERVER__TLS__ENABLED", "true"),
            ("AXON__SERVER__TLS__CERT_PATH", cert.to_str().unwrap()),
            ("AXON__SERVER__TLS__KEY_PATH", key.to_str().unwrap()),
        ],
    );
    let error = start(config(Role::All, settings), pool, Vec::new())
        .await
        .err()
        .unwrap();
    format!("{error:#}")
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_bad_tls_file_fails_the_boot(pool: PgPool) {
    let dir = TempDir::new().unwrap();
    let (_, cert, _) = write_certificates(dir.path());

    // The certificate where the key belongs: the message names the key's path.
    let wrong = dir.path().join("certificate-as-key.pem");
    std::fs::copy(&cert, &wrong).unwrap();
    let text = tls_boot_error(pool.clone(), &cert, &wrong).await;
    assert!(text.contains("certificate-as-key.pem"), "{text}");

    // A key that is not the certificate's: the message names both paths.
    let other = dir.path().join("other.key");
    std::fs::write(&other, KeyPair::generate().unwrap().serialize_pem()).unwrap();
    let text = tls_boot_error(pool, &cert, &other).await;
    assert!(text.contains("other.key"), "{text}");
    assert!(text.contains("server.pem"), "{text}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn boots_without_the_identity_provider(pool: PgPool) {
    let mut settings = settings(AuthMode::Oidc, &[]);
    settings.auth.oidc.issuer = Url::parse(&format!("http://127.0.0.1:{}", unused_port())).ok();
    let running = start(config(Role::Api, settings), pool.clone(), Vec::new())
        .await
        .unwrap();
    let client = test_client().unwrap();

    let ready = get(&client, &url(running.api_addr(), "/ready"), None).await;
    assert_eq!(ready.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(ready.headers.contains_key("retry-after"));
    let signed_in = get(&client, &url(running.api_addr(), "/api/v1/me"), Some(JWT)).await;
    assert_eq!(signed_in.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(signed_in.headers.contains_key("retry-after"));
    // Not an authentication failure: the keys are what is missing.
    assert_eq!(signed_in.body["code"], "service_unavailable");
    // The process itself is alive.
    let health = get(&client, &url(running.api_addr(), "/health"), None).await;
    assert_eq!(health.status, StatusCode::OK);

    running.shutdown().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_admin_check_refuses_production_without_an_admin(pool: PgPool) {
    let config = ServerConfig {
        environment: Environment::Production,
        settings: settings(AuthMode::Oidc, &[]),
        role: Role::All,
    };

    let error = start(config, pool, Vec::new()).await.err().unwrap();

    let text = format!("{error:#}");
    assert!(text.contains("no active admin exists"), "{text}");
    assert!(text.contains("auth.bootstrap"), "{text}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_port_in_use_fails_the_boot(pool: PgPool) {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let bind = format!("127.0.0.1:{port}");
    let settings = settings(AuthMode::ApiKey, &[("AXON__SERVER__API_BIND", &bind)]);

    let error = start(config(Role::All, settings), pool, Vec::new())
        .await
        .err()
        .unwrap();

    assert!(format!("{error:#}").contains(&bind), "{error:#}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn shutdown_is_bounded(pool: PgPool) {
    let mut settings = settings(AuthMode::ApiKey, &[]);
    settings.server.shutdown_timeout = Duration::from_secs(1);
    let (task, started, dropped) = never_ending("stuck", Duration::from_secs(60));
    let running = start(config(Role::Worker, settings), pool, vec![task])
        .await
        .unwrap();
    assert!(is_set_soon(&started).await, "the tick did not begin");

    let began = Instant::now();
    running.shutdown().await;

    assert!(
        began.elapsed() < Duration::from_secs(2),
        "shutdown took {:?}",
        began.elapsed()
    );
    // Aborted, not left running behind the process.
    assert!(is_set_soon(&dropped).await, "the tick was left running");
}

/// Shuts a worker down that holds a connection of `pool` as long as it runs, and says how long
/// that took. The timeout is 1 s.
async fn shutdown_time_holding_a_connection(
    pool: PgPool,
    tasks: Vec<axon_server::worker::TaskSpec>,
    running_tick: Option<&AtomicBool>,
) -> Duration {
    let mut settings = settings(AuthMode::ApiKey, &[]);
    settings.server.shutdown_timeout = Duration::from_secs(1);
    let running = start(config(Role::Worker, settings), pool.clone(), tasks)
        .await
        .unwrap();
    if let Some(started) = running_tick {
        assert!(is_set_soon(started).await, "the tick did not begin");
    }
    // Closing the pool waits for every connection to come back, and this one never does.
    let held = pool.acquire().await.unwrap();

    let began = Instant::now();
    running.shutdown().await;
    let took = began.elapsed();
    drop(held);
    took
}

/// The step that closes the pool is held up by a connection that is not returned, and abandoned at
/// the deadline.
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn shutdown_is_bounded_with_a_slow_body(pool: PgPool) {
    let mut settings = settings(AuthMode::ApiKey, &[]);
    settings.server.shutdown_timeout = Duration::from_secs(1);
    let running = start(config(Role::Api, settings), pool, Vec::new())
        .await
        .unwrap();
    let addr = running.api_addr().unwrap();
    let mut stream = TcpStream::connect(addr).unwrap();
    let head = format!(
        "POST /api/v1/tokens HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {LOCAL_KEY}\r\n\
         Content-Type: application/json\r\nContent-Length: 100\r\n\r\n{{\"name\":\""
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.flush().unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;

    let began = Instant::now();
    running.shutdown().await;

    assert!(
        began.elapsed() < Duration::from_secs(2),
        "shutdown took {:?} with a slow body",
        began.elapsed()
    );
    drop(stream);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn shutdown_abandons_a_connection_that_is_not_returned(pool: PgPool) {
    let took = shutdown_time_holding_a_connection(pool, Vec::new(), None).await;

    assert!(
        took >= Duration::from_millis(900),
        "the pool closed in {took:?} with a connection out"
    );
    assert!(
        took < Duration::from_millis(1_600),
        "shutdown took {took:?}"
    );
}

/// The deadline is one for the whole shutdown. A tick that never ends holds the worker's step to
/// the deadline, and a connection that is never returned holds the closing of the pool (see the test
/// above): if each step had a timeout of its own, the two would take twice as long.
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn shutdown_shares_one_deadline(pool: PgPool) {
    let (task, started, dropped) = never_ending("stuck", Duration::from_secs(60));
    let took = shutdown_time_holding_a_connection(pool, vec![task], Some(&started)).await;

    assert!(
        took >= Duration::from_millis(900),
        "shutdown took {took:?}, less than its steps are held for"
    );
    assert!(
        took < Duration::from_millis(1_600),
        "shutdown took {took:?}, more than the one timeout of 1 s"
    );
    assert!(is_set_soon(&dropped).await, "the tick was left running");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_healthy_server_reports_no_listener_failure(pool: PgPool) {
    let mut running = up(&pool, Role::All, AuthMode::ApiKey).await;

    let failure = tokio::time::timeout(Duration::from_millis(200), running.failure()).await;

    assert!(failure.is_err(), "a listener reported a failure");
    running.shutdown().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn healthcheck_reaches_its_role(pool: PgPool) {
    let running = up(&pool, Role::All, AuthMode::ApiKey).await;
    let mut server = settings(AuthMode::ApiKey, &[]).server;
    server.api_bind = running.api_addr().unwrap();
    server.worker_bind = running.worker_addr().unwrap();

    for role in [Role::All, Role::Api, Role::Worker] {
        check_health(&server, role).await.unwrap();
    }

    // The port of the role is the one that is asked: the worker's has nothing behind it here.
    let mut elsewhere = server.clone();
    elsewhere.worker_bind = SocketAddr::from(([127, 0, 0, 1], unused_port()));
    check_health(&elsewhere, Role::All).await.unwrap();
    assert!(check_health(&elsewhere, Role::Worker).await.is_err());

    let mut tls = server.clone();
    tls.tls.enabled = true;
    let error = check_health(&tls, Role::All).await.unwrap_err();
    assert!(error.to_string().contains("container"), "{error:#}");

    running.shutdown().await;
}

#[tokio::test]
async fn healthcheck_fails_when_nothing_listens() {
    let mut server = settings(AuthMode::ApiKey, &[]).server;
    server.api_bind = SocketAddr::from(([127, 0, 0, 1], unused_port()));

    assert!(check_health(&server, Role::All).await.is_err());
}

/// The listeners carry the peer address, so that the client IP is the peer's and not the one every
/// request without it is keyed as (`0.0.0.0`). A peer that is a trusted proxy is believed about the
/// client it forwards; without `ConnectInfo` no peer is trusted, and the second client below would
/// share the first one's quota.
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_api_sees_the_peer_address(pool: PgPool) {
    let mut settings = settings(AuthMode::ApiKey, &[]);
    settings.server.trusted_proxies = vec!["127.0.0.1/32".parse().unwrap()];
    // One request a minute for each client, with no burst beyond it.
    settings.rate_limit.ip.per_minute = NonZeroU32::MIN;
    settings.rate_limit.ip.burst = NonZeroU32::MIN;
    let running = start(config(Role::Api, settings), pool, Vec::new())
        .await
        .unwrap();
    let client = test_client().unwrap();
    let path = url(running.api_addr(), "/api/v1/auth/config");
    let from = |client_ip: &'static str| [("x-forwarded-for", client_ip)];

    let first = get_with(&client, &path, None, &from("203.0.113.1")).await;
    let second = get_with(&client, &path, None, &from("203.0.113.2")).await;
    let again = get_with(&client, &path, None, &from("203.0.113.1")).await;

    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(second.status, StatusCode::OK, "the peer was not trusted");
    assert_eq!(again.status, StatusCode::TOO_MANY_REQUESTS);
    // And an untrusted forwarded address is the proxy's own quota: it is spent by now.
    let direct = get(&client, &path, None).await;
    assert_eq!(direct.status, StatusCode::OK);
    let direct_again = get(&client, &path, None).await;
    assert_eq!(direct_again.status, StatusCode::TOO_MANY_REQUESTS);

    running.shutdown().await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn startup_syncs_compiled_catalog_without_downgrading_newer_rows(pool: PgPool) {
    use axon_core::gateway::ModelCapabilities;
    use axon_data::models::{self, CatalogModelInput};
    use time::{Date, Month};

    let newer_date = Date::from_calendar_date(2099, Month::January, 1).unwrap();
    let capabilities = ModelCapabilities::default();
    let mut tx = pool.begin().await.unwrap();
    models::lock_catalog(&mut tx).await.unwrap();
    models::replace_compiled(
        &mut tx,
        &[CatalogModelInput {
            provider_id: "groq",
            model_id: "newer",
            display_name: Some("Newer"),
            capabilities: &capabilities,
            source_date: newer_date,
        }],
        newer_date,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let running = up(&pool, Role::All, AuthMode::ApiKey).await;
    let mut connection = pool.acquire().await.unwrap();
    assert_eq!(
        models::max_source_date(&mut connection).await.unwrap(),
        Some(newer_date)
    );
    let row = models::get(&mut connection, "groq", "newer")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.source_date, newer_date);
    assert_eq!(row.display_name.as_deref(), Some("Newer"));
    assert!(
        models::get(&mut connection, "abacus", "route-llm")
            .await
            .unwrap()
            .is_some(),
        "the overrides apply on top of the newer rows"
    );
    drop(connection);
    running.shutdown().await;
}

fn quick_stream() -> CallOutcome {
    CallOutcome::events(vec![
        Ok(StreamEvent::Start {
            id: Some("resp-1".to_owned()),
            model: Some("m1".to_owned()),
        }),
        Ok(StreamEvent::TextDelta {
            text: Content::new("ok"),
            opaque: None,
        }),
        Ok(StreamEvent::Usage(TokenUsage {
            input_tokens: 3,
            output_tokens: 1,
            cached_input_tokens: 0,
            cache_creation_input_tokens: 0,
            reasoning_tokens: None,
            estimated: false,
        })),
        Ok(StreamEvent::Finish {
            reason: FinishReason::Stop,
        }),
    ])
}

async fn post_json(
    client: &HttpClient,
    url: &str,
    bearer: &str,
    body: serde_json::Value,
) -> crate::support::Answer {
    let request = client
        .request(Method::POST, Url::parse(url).unwrap())
        .bearer_auth(bearer)
        .json(&body);
    let response = client.send(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let text = axon_http::read_text(response).await.unwrap();
    crate::support::Answer {
        status,
        headers,
        body: serde_json::from_str(&text).unwrap_or(serde_json::Value::Null),
    }
}

async fn save_groq_key(client: &HttpClient, addr: SocketAddr) {
    let key = post_json(
        client,
        &url(Some(addr), "/api/v1/keys"),
        LOCAL_KEY,
        serde_json::json!({
            "provider_id": "groq",
            "label": "groq",
            "secret": "sk-test-groq-key"
        }),
    )
    .await;
    assert_eq!(key.status, StatusCode::CREATED, "{:?}", key.body);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn shutdown_drains_pending_usage_events_before_closing_pool(pool: PgPool) {
    let groq = Arc::new(FakeProvider::new(api_key()));
    groq.set_call_outcome(quick_stream());
    let mut registry = ProviderRegistry::new();
    registry.register(groq).unwrap();
    let running = start_with_registry(
        config(Role::Api, settings(AuthMode::ApiKey, &[])),
        pool.clone(),
        Arc::new(registry),
        Vec::new(),
    )
    .await
    .unwrap();
    let addr = running.api_addr().unwrap();
    let client = test_client().unwrap();
    save_groq_key(&client, addr).await;
    let answer = post_json(
        &client,
        &url(Some(addr), "/v1/chat/completions"),
        LOCAL_KEY,
        serde_json::json!({
            "model": "groq/m1",
            "messages": [{ "role": "user", "content": "hi" }]
        }),
    )
    .await;
    assert_eq!(answer.status, StatusCode::OK, "{:?}", answer.body);

    let observer = sqlx::postgres::PgPoolOptions::new()
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    running.shutdown().await;

    let rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM usage_events WHERE requested_model = 'groq/m1' AND outcome = 'succeeded'",
    )
    .fetch_one(&observer)
    .await
    .unwrap();
    assert_eq!(
        rows, 1,
        "the usage event was not drained before the pool closed"
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn shutdown_records_an_open_stream_as_canceled(pool: PgPool) {
    let groq = Arc::new(FakeProvider::new(api_key()));
    groq.set_call_outcome(CallOutcome::Stream {
        steps: vec![
            CallStep::Event(Ok(StreamEvent::Start {
                id: None,
                model: None,
            })),
            CallStep::Event(Ok(StreamEvent::TextDelta {
                text: Content::new("first"),
                opaque: None,
            })),
            CallStep::Hang,
        ],
        rate_limit: None,
        dropped_params: Vec::new(),
    });
    let mut registry = ProviderRegistry::new();
    registry.register(groq).unwrap();
    let mut settings = settings(AuthMode::ApiKey, &[]);
    settings.server.shutdown_timeout = Duration::from_secs(2);
    let running = start_with_registry(
        config(Role::Api, settings),
        pool.clone(),
        Arc::new(registry),
        Vec::new(),
    )
    .await
    .unwrap();
    let addr = running.api_addr().unwrap();
    let client = test_client().unwrap();
    save_groq_key(&client, addr).await;

    let body = r#"{"model":"groq/m1","messages":[{"role":"user","content":"hi"}],"stream":true}"#;
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let request = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {LOCAL_KEY}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    stream.flush().unwrap();
    // Read on a thread of its own so that the test's runtime still drives the server; the clone
    // goes away after the first chunk while `stream` keeps the connection open.
    let reader = stream.try_clone().unwrap();
    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
    let reader_handle = std::thread::spawn(move || {
        let mut reader = reader;
        let mut seen = String::new();
        let mut buffer = [0_u8; 1024];
        let mut how = "ok";
        while !seen.contains("first") {
            match reader.read(&mut buffer) {
                Ok(0) => {
                    how = "eof";
                    break;
                }
                Ok(read) => seen.push_str(&String::from_utf8_lossy(&buffer[..read])),
                Err(error) => {
                    let _ = error;
                    how = "err";
                    break;
                }
            }
        }
        let _ = seen_tx.send((seen, how));
    });
    let (seen, how) = match tokio::time::timeout(Duration::from_secs(4), seen_rx).await {
        Ok(Ok(value)) => value,
        _ => (String::new(), "timeout"),
    };
    assert!(
        seen.contains("first"),
        "the stream did not start: {seen:?} {how}"
    );

    let observer = sqlx::postgres::PgPoolOptions::new()
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let (buffer, _guard) = capture_logs();
    let began = Instant::now();
    running.shutdown().await;
    let took = began.elapsed();
    drop(stream);
    let _ = reader_handle.join();

    assert!(took < Duration::from_secs(3), "shutdown took {took:?}");
    let outcome: Option<String> = sqlx::query_scalar(
        "SELECT outcome FROM usage_events WHERE requested_model = 'groq/m1' ORDER BY occurred_at DESC LIMIT 1",
    )
    .fetch_optional(&observer)
    .await
    .unwrap();
    assert_eq!(outcome.as_deref(), Some("canceled"));
    let log = buffer.text();
    assert!(!log.contains("abandoned"), "{log}");
}

#[cfg(all(feature = "provider-generic", feature = "provider-groq"))]
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn compiled_providers_sync_and_serve_chat_completions_through_custom_key(pool: PgPool) {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let stream = concat!(
        "data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":1700000000,\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\"},\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":1700000000,\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":1700000000,\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":2,\"completion_tokens\":1,\"total_tokens\":3}}\n\n",
        "data: [DONE]\n\n"
    );
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(stream),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "object": "list",
            "data": [{ "id": "m", "object": "model", "created": 0, "owned_by": "custom" }]
        })))
        .mount(&server)
        .await;

    let mut settings = settings(AuthMode::ApiKey, &[]);
    settings.gateway.allowed_private_hosts = vec!["127.0.0.1".parse().unwrap()];
    let running = start(config(Role::Api, settings), pool.clone(), Vec::new())
        .await
        .unwrap();
    let mut connection = pool.acquire().await.unwrap();
    let rows = providers::list(&mut connection).await.unwrap();
    let synced: std::collections::BTreeSet<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(
        synced,
        std::collections::BTreeSet::from([
            "abacus",
            "cerebras",
            "custom",
            "deepseek",
            "fireworks",
            "groq",
            "mistral",
            "together",
        ])
    );
    drop(connection);

    let addr = running.api_addr().unwrap();
    let client = test_client().unwrap();
    let base_url = format!("{}/v1", server.uri());
    let key = post_json(
        &client,
        &url(Some(addr), "/api/v1/keys"),
        LOCAL_KEY,
        serde_json::json!({
            "provider_id": "custom",
            "label": "local",
            "config": { "base_url": base_url }
        }),
    )
    .await;
    assert_eq!(key.status, StatusCode::CREATED, "{:?}", key.body);

    let models = get(&client, &url(Some(addr), "/v1/models"), Some(LOCAL_KEY)).await;
    assert_eq!(models.status, StatusCode::OK, "{:?}", models.body);
    let ids: Vec<&str> = models.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["id"].as_str())
        .collect();
    assert!(ids.contains(&"custom/m"), "{ids:?}");

    let request = client
        .request(
            Method::POST,
            Url::parse(&url(Some(addr), "/v1/chat/completions")).unwrap(),
        )
        .bearer_auth(LOCAL_KEY)
        .json(&serde_json::json!({
            "model": "custom/m",
            "messages": [{ "role": "user", "content": "hi" }],
            "stream": true,
            "stream_options": { "include_usage": true }
        }));
    let response = client.send(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = axon_http::read_text(response).await.unwrap();
    assert!(text.contains("\"content\":\"hi\""), "{text}");
    assert!(text.contains("[DONE]"), "{text}");

    running.shutdown().await;
}
