//! Unit tests of the bridge: errors, DTO conversions, environment isolation, pending waits,
//! cancellation and the storage lock.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axon_client::storage::{canonical_server_url, server_key};
use axon_client::{ClientError, HttpError, StoredSession, TokenStore, Url};
use axon_core::wire::{AuthConfig, AuthMode, ErrorCode, Problem, User, UserRole, UserStatus};
use axon_core::{GatewayTokenId, TeamId, TeamInviteId};
use axon_http::testkit::test_options;
use flutter_rust_bridge::DartFnFuture;
use secrecy::SecretString;
use serde_json::json;
use tempfile::tempdir;
use time::OffsetDateTime;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::api::types::{
    BridgeAuthConfig, BridgeCreatedInvite, BridgeCreatedToken, BridgeInvite, BridgeTeam,
    BridgeTeamMembership, BridgeToken, BridgeUser,
};
use crate::api::{AxonSession, create_session};
use crate::error::{ApiError, ApiErrorKind, StorageError};
use crate::store::{TestBackend, key_prefix, refresh_lock_path, storage_lock_path};
use crate::testkit::{MemoryBackend, TestSessionConfig, create_session as create_test_session};

fn test_backend() -> Arc<dyn TestBackend> {
    Arc::new(MemoryBackend::new())
}

fn session_for(
    api_base: &str,
    backend: Arc<dyn TestBackend>,
    dir: &std::path::Path,
) -> AxonSession {
    let mut config = TestSessionConfig::new("development", api_base, dir.to_path_buf(), backend);
    config.http_options = test_options();
    create_test_session(config).expect("the test session builds")
}

async fn mount_oidc(api: &MockServer, idp: &MockServer) {
    let issuer = idp.uri();
    Mock::given(method("GET"))
        .and(path("/api/v1/auth/config"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "mode": "oidc",
            "web_url": "https://web.test",
            "oidc": {
                "issuer": issuer,
                "audiences": ["axon-test"],
                "scopes": ["openid", "profile", "email", "offline_access"],
                "web_client_id": "axon-test-web",
                "app_client_id": "axon-test-app",
                "cli_client_id": "axon-test-cli",
            },
        })))
        .mount(api)
        .await;
    let base = idp.uri();
    Mock::given(method("GET"))
        .and(path("/.well-known/openid-configuration"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "issuer": base,
            "token_endpoint": format!("{base}/token"),
            "authorization_endpoint": format!("{base}/authorize"),
            "revocation_endpoint": format!("{base}/revoke"),
            "end_session_endpoint": format!("{base}/end_session"),
        })))
        .mount(idp)
        .await;
    Mock::given(method("POST"))
        .and(path("/revoke"))
        .respond_with(ResponseTemplate::new(200))
        .mount(idp)
        .await;
}

fn query_param(url: &str, name: &str) -> String {
    Url::parse(url)
        .unwrap()
        .query_pairs()
        .find(|(key, _)| key == name)
        .map_or_else(
            || panic!("missing query parameter {name}"),
            |(_, value)| value.into_owned(),
        )
}

fn port_of(url: &str) -> u16 {
    Url::parse(url).unwrap().port().unwrap()
}

async fn wait_for_404(port: u16) {
    let started = Instant::now();
    loop {
        if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)).await {
            let request =
                "GET /not-the-callback HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(request.as_bytes()).await;
            let mut response = String::new();
            let _ = stream.read_to_string(&mut response).await;
            if response.contains(" 404 ") {
                return;
            }
        }
        assert!(started.elapsed() < Duration::from_secs(2), "no 404 served");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn wait_until_refused(port: u16) {
    let started = Instant::now();
    loop {
        if TcpStream::connect(("127.0.0.1", port)).await.is_err() {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "port {port} still accepts connections"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn preseed_refresh_only(backend: &MemoryBackend, env: &str, server: &str, issuer: &str) {
    let url = canonical_server_url(server).unwrap();
    let key = format!("{}#primary", key_prefix(env, &url));
    backend.insert(
        &key,
        format!(
            r#"{{"v":1,"k":"oidc","i":{issuer},"t":"refresh-token","a":"deadbeef"}}"#,
            issuer = serde_json::to_string(issuer).unwrap()
        ),
    );
}

#[test]
fn wire_enums_unknown_variants_round_trip_through_bridge() {
    let auth_mode: AuthMode = serde_json::from_str("\"future\"").unwrap();
    assert_eq!(auth_mode, AuthMode::Unknown);
    let config = BridgeAuthConfig::from(AuthConfig {
        mode: auth_mode,
        web_url: None,
        oidc: None,
    });
    assert_eq!(config.mode, AuthMode::Unknown);

    let role: UserRole = serde_json::from_str("\"future\"").unwrap();
    let status: UserStatus = serde_json::from_str("\"future\"").unwrap();
    let user = BridgeUser::from(User {
        id: axon_core::UserId::from_uuid(Uuid::nil()),
        display_name: "alice".to_owned(),
        email: None,
        email_verified: false,
        role,
        status,
        last_seen_at: None,
        created_at: OffsetDateTime::UNIX_EPOCH,
    });
    assert_eq!(user.role, UserRole::Unknown);
    assert_eq!(user.status, UserStatus::Unknown);

    let team_role = axon_core::wire::TeamRole::Unknown;
    let membership = BridgeTeamMembership::from(axon_core::wire::TeamMembership {
        team: axon_core::wire::Team {
            id: TeamId::from_uuid(Uuid::nil()),
            name: "team".to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
        },
        role: team_role,
        invited_by: None,
    });
    assert_eq!(membership.role, axon_core::wire::TeamRole::Unknown);

    let error_code: ErrorCode = serde_json::from_str("\"future\"").unwrap();
    assert_eq!(error_code, ErrorCode::Unknown);
    let error = ApiError::from(ClientError::Api(axon_client::ApiError {
        status: axon_client::StatusCode::BAD_REQUEST,
        problem: Problem {
            kind: "urn:axon:problem:unknown".to_owned(),
            title: "Unknown".to_owned(),
            status: 400,
            code: error_code,
            request_id: None,
            detail: None,
            teams: None,
            capability: None,
            resets_at: None,
            attempts: None,
        },
        retry_after: None,
    }));
    assert_eq!(error.code, Some(ErrorCode::Unknown));
    let _ = (
        BridgeToken::from(axon_core::wire::Token {
            id: GatewayTokenId::from_uuid(Uuid::nil()),
            name: "t".to_owned(),
            prefix: "axk_".to_owned(),
            team_id: None,
            team_name: None,
            expires_at: None,
            last_used_at: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
        }),
        BridgeInvite::from(axon_core::wire::Invite {
            id: TeamInviteId::from_uuid(Uuid::nil()),
            team_id: TeamId::from_uuid(Uuid::nil()),
            email: None,
            created_by: axon_core::UserId::from_uuid(Uuid::nil()),
            expires_at: OffsetDateTime::UNIX_EPOCH,
            created_at: OffsetDateTime::UNIX_EPOCH,
        }),
        BridgeTeam::from(axon_core::wire::Team {
            id: TeamId::from_uuid(Uuid::nil()),
            name: "team".to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
        }),
    );
}

#[test]
fn api_error_maps_problem_network_store_and_redacts_secrets() {
    let team_id = TeamId::from_uuid(Uuid::nil());
    let problem = ApiError::from(ClientError::Api(axon_client::ApiError {
        status: axon_client::StatusCode::CONFLICT,
        problem: Problem {
            kind: "urn:axon:problem:sole_team_owner".to_owned(),
            title: "The user is the sole owner".to_owned(),
            status: 409,
            code: ErrorCode::SoleTeamOwner,
            request_id: Some("req-1".to_owned()),
            detail: Some("Name another owner first.".to_owned()),
            teams: Some(vec![team_id]),
            capability: None,
            resets_at: None,
            attempts: None,
        },
        retry_after: Some(Duration::from_secs(7)),
    }));
    assert_eq!(problem.kind, ApiErrorKind::Problem);
    assert_eq!(problem.code, Some(ErrorCode::SoleTeamOwner));
    assert_eq!(problem.title, "The user is the sole owner");
    assert_eq!(problem.detail.as_deref(), Some("Name another owner first."));
    assert_eq!(problem.request_id.as_deref(), Some("req-1"));
    assert_eq!(problem.status, Some(409));
    assert_eq!(problem.retry_after_secs, Some(7));
    assert_eq!(problem.teams, Some(vec![team_id.to_string()]));

    let network = ApiError::from(ClientError::Http(HttpError::RetryNotAllowed {
        method: axon_http::Method::POST,
    }));
    assert_eq!(network.kind, ApiErrorKind::Network);
    assert_eq!(network.code, None);
    assert!(network.title.contains("could not be reached") || network.title.contains("network"));
    assert!(!format!("{network:?}").contains("secret"));

    let stored = ApiError::from(ClientError::Store(axon_client::StoreError::new(
        StorageError::Get,
    )));
    assert_eq!(stored.kind, ApiErrorKind::Storage);
    assert!(!format!("{stored} {stored:?}").contains("secret"));

    let oauth = ApiError::from(ClientError::OAuth(axon_client::OAuthError {
        code: "access_denied".to_owned(),
        description: Some("super-secret-description".to_owned()),
    }));
    assert_eq!(oauth.kind, ApiErrorKind::SignIn);
    assert!(!format!("{oauth} {oauth:?}").contains("super-secret-description"));

    let mut secret_error = StorageError::Get;
    let _ = &mut secret_error;
    let text = format!("{problem} {problem:?} {stored} {stored:?} {oauth} {oauth:?}");
    for secret in [
        "super-secret-description",
        "Bearer ",
        "refresh-token",
        "api-key",
    ] {
        assert!(!text.contains(secret), "leaked {secret}: {text}");
    }
}

#[test]
fn bridge_created_token_and_invite_debug_redact_secrets() {
    let token = BridgeCreatedToken {
        token: BridgeToken::from(axon_core::wire::Token {
            id: GatewayTokenId::from_uuid(Uuid::nil()),
            name: "ci".to_owned(),
            prefix: "axk_".to_owned(),
            team_id: None,
            team_name: None,
            expires_at: None,
            last_used_at: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
        }),
        secret: "axk_super_secret_token".to_owned(),
    };
    let shown = format!("{token:?}");
    assert!(shown.contains("[REDACTED]"), "{shown}");
    assert!(!shown.contains("axk_super_secret_token"), "{shown}");

    let invite = BridgeCreatedInvite {
        invite: BridgeInvite::from(axon_core::wire::Invite {
            id: TeamInviteId::from_uuid(Uuid::nil()),
            team_id: TeamId::from_uuid(Uuid::nil()),
            email: None,
            created_by: axon_core::UserId::from_uuid(Uuid::nil()),
            expires_at: OffsetDateTime::UNIX_EPOCH,
            created_at: OffsetDateTime::UNIX_EPOCH,
        }),
        code: "invite_super_secret_code".to_owned(),
    };
    let shown = format!("{invite:?}");
    assert!(shown.contains("[REDACTED]"), "{shown}");
    assert!(!shown.contains("invite_super_secret_code"), "{shown}");
}

#[test]
fn env_scoped_storage_keys_isolate_environments() {
    let url = Url::parse("https://axongw.local:44410").unwrap();
    let dir = std::path::Path::new("support");
    let mut prefixes = Vec::new();
    let mut lock_names = Vec::new();
    for env in ["development", "qa", "production"] {
        let prefix = key_prefix(env, &url);
        assert_eq!(prefix, format!("{env}#https://axongw.local:44410"));
        let primary = format!("{prefix}#primary");
        let access = format!("{prefix}#access");
        prefixes.push(prefix);
        assert!(primary.ends_with("#primary"));
        assert!(access.ends_with("#access"));
        let lock = refresh_lock_path(dir, env, &url);
        let name = lock.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.contains(env), "{name}");
        assert!(name.contains(&server_key(&url)), "{name}");
        lock_names.push(lock);
    }
    prefixes.sort();
    prefixes.dedup();
    assert_eq!(prefixes.len(), 3);
    lock_names.sort();
    lock_names.dedup();
    assert_eq!(lock_names.len(), 3);
    assert_eq!(storage_lock_path(dir), dir.join("secure-storage.lock"));
}

#[tokio::test]
async fn cancel_during_wait_closes_loopback_listener() {
    let api = MockServer::start().await;
    let idp = MockServer::start().await;
    mount_oidc(&api, &idp).await;
    let dir = tempdir().unwrap();
    let session = Arc::new(session_for(&api.uri(), test_backend(), dir.path()));

    let start = session.start_desktop_pkce().await.unwrap();
    let redirect = query_param(&start.authorization_url, "redirect_uri");
    let port = port_of(&redirect);
    let wait = {
        let session = Arc::clone(&session);
        let pending_id = start.pending_id.clone();
        tokio::spawn(async move { session.wait_desktop_pkce(pending_id).await })
    };
    wait_for_404(port).await;
    session
        .cancel_desktop_pkce(start.pending_id.clone())
        .unwrap();
    let outcome = tokio::time::timeout(Duration::from_secs(1), wait)
        .await
        .unwrap()
        .unwrap();
    let error = outcome.unwrap_err();
    assert_eq!(error.kind, ApiErrorKind::Canceled);
    wait_until_refused(port).await;
    assert_eq!(session.pending_count(), 0);
}

#[tokio::test]
async fn cancel_during_logout_wait_closes_loopback_listener() {
    let api = MockServer::start().await;
    let idp = MockServer::start().await;
    mount_oidc(&api, &idp).await;
    let dir = tempdir().unwrap();
    let backend = MemoryBackend::new();
    preseed_refresh_only(&backend, "development", &api.uri(), &idp.uri());
    let session = Arc::new(session_for(&api.uri(), Arc::new(backend), dir.path()));

    let result = session.sign_out(None).await.unwrap();
    assert!(result.was_signed_in);
    assert!(result.end_session_url.is_some());
    let pending_id = result.logout_pending_id.expect("a logout pending id");
    let redirect = query_param(
        result.end_session_url.as_deref().unwrap(),
        "post_logout_redirect_uri",
    );
    let port = port_of(&redirect);
    let wait = {
        let session = Arc::clone(&session);
        let pending_id = pending_id.clone();
        tokio::spawn(async move { session.wait_desktop_logout(pending_id).await })
    };
    wait_for_404(port).await;
    session.cancel_desktop_logout(pending_id).unwrap();
    let outcome = tokio::time::timeout(Duration::from_secs(1), wait)
        .await
        .unwrap()
        .unwrap();
    let error = outcome.unwrap_err();
    assert_eq!(error.kind, ApiErrorKind::Canceled);
    wait_until_refused(port).await;
    assert_eq!(session.pending_count(), 0);
}

#[tokio::test]
async fn cancel_before_wait_and_unknown_pending_id_are_harmless() {
    let api = MockServer::start().await;
    let idp = MockServer::start().await;
    mount_oidc(&api, &idp).await;
    let dir = tempdir().unwrap();
    let session = session_for(&api.uri(), test_backend(), dir.path());

    let start = session.start_desktop_pkce().await.unwrap();
    session
        .cancel_desktop_pkce(start.pending_id.clone())
        .unwrap();
    let error = session
        .wait_desktop_pkce(start.pending_id)
        .await
        .unwrap_err();
    assert_eq!(error.kind, ApiErrorKind::Canceled);

    let unknown = Uuid::now_v7().to_string();
    session.cancel_desktop_pkce(unknown.clone()).unwrap();
    session.cancel_desktop_logout(unknown.clone()).unwrap();
    let error = session
        .wait_desktop_pkce(unknown.clone())
        .await
        .unwrap_err();
    assert_eq!(error.kind, ApiErrorKind::Canceled);
    let error = session.wait_desktop_logout(unknown).await.unwrap_err();
    assert_eq!(error.kind, ApiErrorKind::Canceled);
    assert_eq!(session.pending_count(), 0);
}

#[tokio::test]
async fn cancel_mobile_pending_and_local_sign_out_drop_entries() {
    let api = MockServer::start().await;
    let idp = MockServer::start().await;
    mount_oidc(&api, &idp).await;
    let dir = tempdir().unwrap();
    let backend = MemoryBackend::new();
    preseed_refresh_only(&backend, "development", &api.uri(), &idp.uri());
    let session = session_for(&api.uri(), Arc::new(backend), dir.path());

    let redirect = "io.github.asm2025.axon.dev:/auth/callback";
    let start = session
        .start_mobile_pkce(redirect.to_owned())
        .await
        .unwrap();
    assert_eq!(session.pending_count(), 1);
    session
        .cancel_mobile_pkce(start.pending_id.clone())
        .unwrap();
    assert_eq!(session.pending_count(), 0);
    session.cancel_mobile_pkce(start.pending_id).unwrap();

    let signed_out = session
        .sign_out(Some("io.github.asm2025.axon.dev:/auth/logout".to_owned()))
        .await
        .unwrap();
    assert!(signed_out.end_session_url.is_some());
    let pending_id = signed_out
        .logout_pending_id
        .expect("a mobile logout pending id");
    assert_eq!(session.pending_count(), 1);
    session.cancel_mobile_logout(pending_id.clone()).unwrap();
    assert_eq!(session.pending_count(), 0);
    session.cancel_mobile_logout(pending_id).unwrap();
}

#[tokio::test]
async fn sign_out_local_leaves_no_pending_logout() {
    let api = MockServer::start().await;
    let idp = MockServer::start().await;
    mount_oidc(&api, &idp).await;
    let dir = tempdir().unwrap();
    let backend = MemoryBackend::new();
    preseed_refresh_only(&backend, "development", &api.uri(), &idp.uri());
    let session = session_for(&api.uri(), Arc::new(backend), dir.path());

    let result = session.sign_out_local().await.unwrap();
    assert!(result.was_signed_in);
    assert!(result.end_session_url.is_none());
    assert!(result.logout_pending_id.is_none());
    assert_eq!(session.pending_count(), 0);
    assert!(!session.is_signed_in().await.unwrap());
}

#[tokio::test]
async fn sign_out_without_a_logout_port_still_signs_out() {
    let api = MockServer::start().await;
    let idp = MockServer::start().await;
    mount_oidc(&api, &idp).await;
    let dir = tempdir().unwrap();
    let backend = MemoryBackend::new();
    preseed_refresh_only(&backend, "development", &api.uri(), &idp.uri());
    let mut config = TestSessionConfig::new(
        "development",
        &api.uri(),
        dir.path().to_path_buf(),
        Arc::new(backend),
    );
    config.http_options = test_options();
    config.fail_logout_bind = true;
    let session = create_test_session(config).unwrap();

    let result = session.sign_out(None).await.unwrap();
    assert!(result.was_signed_in);
    assert!(result.end_session_url.is_none());
    assert!(result.logout_pending_id.is_none());
    assert!(!session.is_signed_in().await.unwrap());
}

#[tokio::test]
async fn desktop_wait_times_out_and_frees_the_port() {
    let api = MockServer::start().await;
    let idp = MockServer::start().await;
    mount_oidc(&api, &idp).await;
    let dir = tempdir().unwrap();
    let mut config = TestSessionConfig::new(
        "development",
        &api.uri(),
        dir.path().to_path_buf(),
        test_backend(),
    );
    config.http_options = test_options();
    config.sign_in_timeout = Duration::from_millis(50);
    let session = create_test_session(config).unwrap();

    let start = session.start_desktop_pkce().await.unwrap();
    let redirect = query_param(&start.authorization_url, "redirect_uri");
    let port = port_of(&redirect);
    let started = Instant::now();
    let error = session
        .wait_desktop_pkce(start.pending_id)
        .await
        .unwrap_err();
    assert_eq!(error.kind, ApiErrorKind::Timeout);
    assert!(started.elapsed() < Duration::from_secs(2));
    wait_until_refused(port).await;
    assert_eq!(session.pending_count(), 0);
}

#[tokio::test]
async fn failing_storage_callback_returns_storage_error() {
    let dir = tempdir().unwrap();
    let get_secret = |_key: String| -> DartFnFuture<anyhow::Result<Option<String>>> {
        Box::pin(async { Err(anyhow::anyhow!("e=fake-secret-token")) })
    };
    let set_secret = |_key: String, _value: String| -> DartFnFuture<anyhow::Result<()>> {
        Box::pin(async { Ok(()) })
    };
    let delete_secret =
        |_key: String| -> DartFnFuture<anyhow::Result<()>> { Box::pin(async { Ok(()) }) };
    let session = create_session(
        "development".to_owned(),
        "https://axongw.local:44410".to_owned(),
        dir.path().to_string_lossy().into_owned(),
        get_secret,
        set_secret,
        delete_secret,
    )
    .unwrap();
    let error = session.is_signed_in().await.unwrap_err();
    assert_eq!(error.kind, ApiErrorKind::Storage);
    let shown = format!("{error} {error:?}");
    assert!(!shown.contains("fake-secret-token"), "{shown}");
    assert!(!shown.contains("Bearer"), "{shown}");
}

struct FileLikeBackend {
    entries: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    delay: Duration,
}

impl TestBackend for FileLikeBackend {
    fn get_secret<'a>(
        &'a self,
        key: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + 'a>> {
        let entries = Arc::clone(&self.entries);
        let key = key.to_owned();
        Box::pin(async move {
            Ok(entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&key)
                .cloned())
        })
    }

    fn set_secret<'a>(
        &'a self,
        key: &'a str,
        value: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = Result<(), StorageError>> + Send + 'a>> {
        let entries = Arc::clone(&self.entries);
        let key = key.to_owned();
        let value = value.to_vec();
        let delay = self.delay;
        Box::pin(async move {
            let mut snapshot = entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            tokio::time::sleep(delay).await;
            snapshot.insert(key, value);
            *entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = snapshot;
            Ok(())
        })
    }

    fn delete_secret<'a>(
        &'a self,
        key: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), StorageError>> + Send + 'a>> {
        let entries = Arc::clone(&self.entries);
        let key = key.to_owned();
        let delay = self.delay;
        Box::pin(async move {
            let mut snapshot = entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            tokio::time::sleep(delay).await;
            snapshot.remove(&key);
            *entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = snapshot;
            Ok(())
        })
    }
}

#[tokio::test]
async fn storage_lock_serializes_callbacks_across_env_and_server() {
    let dir = tempdir().unwrap();
    let entries = Arc::new(Mutex::new(HashMap::new()));
    let backend: Arc<dyn TestBackend> = Arc::new(FileLikeBackend {
        entries: Arc::clone(&entries),
        delay: Duration::from_millis(1),
    });
    let mut first_config = TestSessionConfig::new(
        "development",
        "https://first.example",
        dir.path().to_path_buf(),
        Arc::clone(&backend),
    );
    first_config.http_options = test_options();
    let mut second_config = TestSessionConfig::new(
        "qa",
        "https://second.example",
        dir.path().to_path_buf(),
        Arc::clone(&backend),
    );
    second_config.http_options = test_options();
    let first = create_test_session(first_config).unwrap();
    let second = create_test_session(second_config).unwrap();
    let first_key = format!(
        "{}#primary",
        key_prefix(
            "development",
            &canonical_server_url("https://first.example").unwrap()
        )
    );
    let second_key = format!(
        "{}#primary",
        key_prefix(
            "qa",
            &canonical_server_url("https://second.example").unwrap()
        )
    );

    for index in 0..50 {
        let left = StoredSession::ApiKey {
            key: SecretString::from(format!("dev-key-{index}")),
        };
        let right = StoredSession::ApiKey {
            key: SecretString::from(format!("qa-key-{index}")),
        };
        let (left_result, right_result) = tokio::join!(
            first.session.store().save(&left),
            second.session.store().save(&right),
        );
        left_result.unwrap();
        right_result.unwrap();
        let entries = entries.lock().unwrap();
        assert!(
            entries.get(&first_key).is_some_and(
                |value| String::from_utf8_lossy(value).contains(&format!("dev-key-{index}"))
            ),
            "development entry lost at {index}"
        );
        assert!(
            entries.get(&second_key).is_some_and(
                |value| String::from_utf8_lossy(value).contains(&format!("qa-key-{index}"))
            ),
            "qa entry lost at {index}"
        );
    }
}

#[test]
#[ignore = "child process helper for storage_lock_excludes_a_second_process"]
fn helper_holds_storage_lock() {
    let Ok(lock_path) = std::env::var("AXON_BRIDGE_LOCK_PATH") else {
        return;
    };
    let ready_path = std::env::var("AXON_BRIDGE_READY_PATH").expect("ready path");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(lock_path)
        .unwrap();
    file.lock().unwrap();
    std::fs::write(ready_path, b"ready").unwrap();
    std::thread::sleep(Duration::from_millis(500));
}

#[tokio::test]
async fn storage_lock_excludes_a_second_process() {
    let dir = tempdir().unwrap();
    let mut config = TestSessionConfig::new(
        "development",
        "https://axongw.local:44410",
        dir.path().to_path_buf(),
        test_backend(),
    );
    config.http_options = test_options();
    let session = create_test_session(config).unwrap();
    let lock_path = storage_lock_path(dir.path());
    let ready_path = dir.path().join("ready");
    let exe = std::env::current_exe().unwrap();
    let mut child = Command::new(exe)
        .arg("--exact")
        .arg("tests::helper_holds_storage_lock")
        .arg("--ignored")
        .arg("--nocapture")
        .env("AXON_BRIDGE_LOCK_PATH", &lock_path)
        .env("AXON_BRIDGE_READY_PATH", &ready_path)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    let started = Instant::now();
    while !ready_path.exists() {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "helper never ready"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let before = Instant::now();
    let mut handle = tokio::spawn(async move { session.is_signed_in().await });
    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut handle)
            .await
            .is_err(),
        "the callback ran while another process held the storage lock"
    );
    let outcome = tokio::time::timeout(Duration::from_secs(4), handle)
        .await
        .expect("the callback waited too long")
        .unwrap();
    assert!(!outcome.unwrap());
    assert!(before.elapsed() >= Duration::from_millis(250));
    let status = child.wait().unwrap();
    assert!(status.success());
}
