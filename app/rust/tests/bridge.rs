//! Integration tests of the bridge against the in-process API and test issuer.

use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use axon_api::testkit::{AuthMode, LOCAL_KEY, TestApp, TestOptions};
use axon_app_bridge::testkit::{
    MemoryBackend, TestBackend, TestSessionConfig, create_session as create_test_session,
};
use axon_app_bridge::{ApiError, ApiErrorKind, AxonSession, BridgeRevocation, StorageError};
use axon_client::Url;
use axon_core::wire::{ErrorCode, UserRole};
use axum::Router;
use serde_json::{Value, json};
use sqlx::PgPool;
use tempfile::tempdir;
use time::OffsetDateTime;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;

struct Served {
    app: TestApp,
    base: String,
    task: JoinHandle<()>,
}

impl Drop for Served {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(pool: PgPool, options: TestOptions) -> Served {
    let app = TestApp::start(pool, options).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router: Router = app.router.clone();
    let task = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    Served {
        app,
        base: format!("http://{addr}"),
        task,
    }
}

fn prepare_sign_in(served: &Served, subject: &str) {
    served.app.clock.set(OffsetDateTime::now_utc());
    served
        .app
        .issuer
        .set_userinfo(subject, json!({ "sub": subject, "name": subject }));
}

#[derive(Clone, Default)]
struct SharedBackend {
    entries: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    fail_sets: Arc<AtomicBool>,
}

impl SharedBackend {
    fn new() -> Self {
        Self::default()
    }

    fn fail_sets(&self, fail: bool) {
        self.fail_sets.store(fail, Ordering::SeqCst);
    }

    fn is_empty(&self) -> bool {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }
}

impl TestBackend for SharedBackend {
    fn get_secret<'a>(
        &'a self,
        key: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + 'a>> {
        let entries = Arc::clone(&self.entries);
        let key = key.to_owned();
        Box::pin(async move {
            Ok(entries
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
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
        let fail = Arc::clone(&self.fail_sets);
        let key = key.to_owned();
        let value = value.to_vec();
        Box::pin(async move {
            if fail.load(Ordering::SeqCst) {
                return Err(StorageError::Set);
            }
            entries
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, value);
            Ok(())
        })
    }

    fn delete_secret<'a>(
        &'a self,
        key: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), StorageError>> + Send + 'a>> {
        let entries = Arc::clone(&self.entries);
        let key = key.to_owned();
        Box::pin(async move {
            entries
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&key);
            Ok(())
        })
    }
}

fn bridge_session(
    served: &Served,
    env: &str,
    backend: Arc<dyn TestBackend>,
    support_dir: &Path,
) -> AxonSession {
    let mut config = TestSessionConfig::new(env, &served.base, support_dir.to_path_buf(), backend);
    config.http_options = axon_http::testkit::test_options();
    create_test_session(config).expect("the bridge session builds")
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

async fn send_path(port: u16, path_and_query: &str) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let request =
        format!("GET {path_and_query} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut buffer = [0_u8; 1024];
    let _ = stream.read(&mut buffer).await;
}

async fn desktop_sign_in(
    session: &AxonSession,
    served: &Served,
    subject: &str,
) -> Result<(), ApiError> {
    let start = session.start_desktop_pkce().await?;
    let redirect = query_param(&start.authorization_url, "redirect_uri");
    let client_id = query_param(&start.authorization_url, "client_id");
    let state = query_param(&start.authorization_url, "state");
    let challenge = query_param(&start.authorization_url, "code_challenge");
    let code = served
        .app
        .issuer
        .authorization_code(subject, &client_id, &redirect, &challenge);
    let port = port_of(&redirect);
    let wait = session.wait_desktop_pkce(start.pending_id);
    let path = format!("/auth/callback?code={code}&state={state}");
    let send = send_path(port, &path);
    let (result, ()) = tokio::join!(wait, send);
    result
}

async fn mobile_sign_in(
    session: &AxonSession,
    served: &Served,
    subject: &str,
    redirect_uri: &str,
) -> Result<(), ApiError> {
    let start = session.start_mobile_pkce(redirect_uri.to_owned()).await?;
    let client_id = query_param(&start.authorization_url, "client_id");
    let state = query_param(&start.authorization_url, "state");
    let challenge = query_param(&start.authorization_url, "code_challenge");
    let code = served
        .app
        .issuer
        .authorization_code(subject, &client_id, redirect_uri, &challenge);
    let callback = format!("{redirect_uri}?code={code}&state={state}");
    session
        .complete_mobile_pkce(start.pending_id, callback)
        .await
}

async fn logout_redirect(
    session: &AxonSession,
    end_session_url: &str,
    pending_id: &str,
    state: Option<&str>,
    mobile: bool,
) -> Result<(), ApiError> {
    if mobile {
        let logout_uri = query_param(end_session_url, "post_logout_redirect_uri");
        let callback = match state {
            Some(state) => format!("{logout_uri}?state={state}"),
            None => logout_uri,
        };
        session.complete_mobile_logout(pending_id.to_owned(), callback)
    } else {
        let redirect = query_param(end_session_url, "post_logout_redirect_uri");
        let port = port_of(&redirect);
        let path = match state {
            Some(state) => format!("/auth/logout?state={state}"),
            None => "/auth/logout".to_owned(),
        };
        let wait = session.wait_desktop_logout(pending_id.to_owned());
        let send = send_path(port, &path);
        let (result, ()) = tokio::join!(wait, send);
        result
    }
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn desktop_loopback_pkce_sign_in_me_and_sign_out_revokes_token(pool: PgPool) {
    let served = serve(pool, TestOptions::default()).await;
    prepare_sign_in(&served, "alice");
    let backend = Arc::new(SharedBackend::new());
    let dir = tempdir().unwrap();
    let session = bridge_session(
        &served,
        "development",
        Arc::clone(&backend) as Arc<dyn TestBackend>,
        dir.path(),
    );

    desktop_sign_in(&session, &served, "alice").await.unwrap();
    let me = session.me().await.unwrap();
    assert_eq!(me.user.display_name, "alice");

    let result = session.sign_out(None).await.unwrap();
    assert!(result.was_signed_in);
    assert_eq!(result.revocation, BridgeRevocation::Revoked);
    assert!(result.end_session_url.is_some());
    assert_ne!(served.app.issuer.revoked_tokens().len(), 0);
    assert!(!session.is_signed_in().await.unwrap());
    if let Some(pending_id) = result.logout_pending_id {
        session.cancel_desktop_logout(pending_id).unwrap();
    }
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn mobile_pkce_sign_in_with_private_use_scheme_and_state_mismatch_rejection(pool: PgPool) {
    let served = serve(pool, TestOptions::default()).await;
    prepare_sign_in(&served, "bob");
    let backend = Arc::new(SharedBackend::new());
    let dir = tempdir().unwrap();
    let session = bridge_session(
        &served,
        "development",
        Arc::clone(&backend) as Arc<dyn TestBackend>,
        dir.path(),
    );
    let redirect_uri = "io.github.asm2025.axon.dev:/auth/callback";

    mobile_sign_in(&session, &served, "bob", redirect_uri)
        .await
        .unwrap();
    let me = session.me().await.unwrap();
    assert_eq!(me.user.display_name, "bob");

    let start = session
        .start_mobile_pkce(redirect_uri.to_owned())
        .await
        .unwrap();
    let client_id = query_param(&start.authorization_url, "client_id");
    let challenge = query_param(&start.authorization_url, "code_challenge");
    let code = served
        .app
        .issuer
        .authorization_code("bob", &client_id, redirect_uri, &challenge);
    let error = session
        .complete_mobile_pkce(
            start.pending_id,
            format!("{redirect_uri}?code={code}&state=wrong-state"),
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind, ApiErrorKind::SignIn);
    assert_eq!(session.me().await.unwrap().user.display_name, "bob");
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn logout_redirect_with_wrong_or_missing_state_is_refused(pool: PgPool) {
    let served = serve(pool, TestOptions::default()).await;
    prepare_sign_in(&served, "alice");
    let backend = Arc::new(SharedBackend::new());
    let dir = tempdir().unwrap();
    let session = bridge_session(
        &served,
        "development",
        Arc::clone(&backend) as Arc<dyn TestBackend>,
        dir.path(),
    );
    let callback_uri = "io.github.asm2025.axon.dev:/auth/callback";
    let logout_uri = "io.github.asm2025.axon.dev:/auth/logout";

    for (mobile, state) in [
        (false, Some("wrong")),
        (false, None),
        (true, Some("wrong")),
        (true, None),
    ] {
        if mobile {
            mobile_sign_in(&session, &served, "alice", callback_uri)
                .await
                .unwrap();
        } else {
            desktop_sign_in(&session, &served, "alice").await.unwrap();
        }
        let before = served.app.issuer.revoked_tokens().len();
        let result = session
            .sign_out(mobile.then(|| logout_uri.to_owned()))
            .await
            .unwrap();
        assert_eq!(served.app.issuer.revoked_tokens().len(), before + 1);
        let end_session_url = result.end_session_url.expect("an end-session URL");
        let pending_id = result.logout_pending_id.expect("a logout pending id");
        let error = logout_redirect(&session, &end_session_url, &pending_id, state, mobile)
            .await
            .unwrap_err();
        assert_eq!(error.kind, ApiErrorKind::SignIn);
        assert!(!session.is_signed_in().await.unwrap());
    }

    for mobile in [false, true] {
        if mobile {
            mobile_sign_in(&session, &served, "alice", callback_uri)
                .await
                .unwrap();
        } else {
            desktop_sign_in(&session, &served, "alice").await.unwrap();
        }
        let before = served.app.issuer.revoked_tokens().len();
        let result = session
            .sign_out(mobile.then(|| logout_uri.to_owned()))
            .await
            .unwrap();
        assert_eq!(served.app.issuer.revoked_tokens().len(), before + 1);
        let end_session_url = result.end_session_url.expect("an end-session URL");
        let pending_id = result.logout_pending_id.expect("a logout pending id");
        let state = query_param(&end_session_url, "state");
        logout_redirect(
            &session,
            &end_session_url,
            &pending_id,
            Some(&state),
            mobile,
        )
        .await
        .unwrap();
        assert!(!session.is_signed_in().await.unwrap());
    }
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn api_key_sign_in_validates_before_saving_and_rejects_wrong_key(pool: PgPool) {
    let served = serve(
        pool,
        TestOptions {
            mode: AuthMode::ApiKey,
            ..TestOptions::default()
        },
    )
    .await;
    let backend = Arc::new(SharedBackend::new());
    let dir = tempdir().unwrap();
    let session = bridge_session(
        &served,
        "development",
        Arc::clone(&backend) as Arc<dyn TestBackend>,
        dir.path(),
    );

    let wrong = format!("{}x", &LOCAL_KEY[..LOCAL_KEY.len() - 1]);
    let error = session.sign_in_with_api_key(wrong).await.unwrap_err();
    assert_eq!(error.kind, ApiErrorKind::Problem);
    assert_eq!(error.code, Some(ErrorCode::Unauthenticated));
    assert!(!session.is_signed_in().await.unwrap());
    assert!(backend.is_empty());

    session
        .sign_in_with_api_key(LOCAL_KEY.to_owned())
        .await
        .unwrap();
    let me = session.me().await.unwrap();
    assert_eq!(me.user.display_name, "Local admin");
    assert_eq!(me.user.role, UserRole::Admin);
    assert!(session.is_signed_in().await.unwrap());
    assert!(!backend.is_empty());
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn failed_save_after_oidc_sign_in_revokes_the_new_refresh_token(pool: PgPool) {
    let served = serve(pool, TestOptions::default()).await;
    prepare_sign_in(&served, "carol");
    let backend = Arc::new(SharedBackend::new());
    backend.fail_sets(true);
    let dir = tempdir().unwrap();
    let session = bridge_session(
        &served,
        "development",
        Arc::clone(&backend) as Arc<dyn TestBackend>,
        dir.path(),
    );
    let callback_uri = "io.github.asm2025.axon.dev:/auth/callback";

    let error = mobile_sign_in(&session, &served, "carol", callback_uri)
        .await
        .unwrap_err();
    assert_eq!(error.kind, ApiErrorKind::Storage);
    assert_eq!(served.app.issuer.revoked_tokens().len(), 1);
    assert!(!session.is_signed_in().await.unwrap());
    assert!(backend.is_empty());
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn two_sessions_sharing_store_and_file_lock_refresh_once(pool: PgPool) {
    let served = serve(pool, TestOptions::default()).await;
    prepare_sign_in(&served, "alice");
    let backend = Arc::new(MemoryBackend::new());
    let dir = tempdir().unwrap();
    let callback_uri = "io.github.asm2025.axon.dev:/auth/callback";

    let setup = bridge_session(
        &served,
        "development",
        Arc::clone(&backend) as Arc<dyn TestBackend>,
        dir.path(),
    );
    mobile_sign_in(&setup, &served, "alice", callback_uri)
        .await
        .unwrap();
    drop(setup);

    let entries = backend.entries();
    let (access_key, access_bytes) = entries
        .iter()
        .find(|(key, _)| key.ends_with("#access"))
        .expect("an access entry");
    let mut access: Value = serde_json::from_slice(access_bytes).unwrap();
    access["e"] = json!(0);
    backend.insert(access_key, serde_json::to_vec(&access).unwrap());

    let first = bridge_session(
        &served,
        "development",
        Arc::clone(&backend) as Arc<dyn TestBackend>,
        dir.path(),
    );
    let second = bridge_session(
        &served,
        "development",
        Arc::clone(&backend) as Arc<dyn TestBackend>,
        dir.path(),
    );

    let (first_me, second_me) = tokio::join!(first.me(), second.me());

    assert_eq!(first_me.unwrap().user.display_name, "alice");
    assert_eq!(second_me.unwrap().user.display_name, "alice");
    assert_eq!(served.app.issuer.refresh_tokens_accepted().len(), 1);
    assert_eq!(served.app.issuer.refresh_reuse_attempts(), 0);
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn create_and_list_team_token_through_bridge(pool: PgPool) {
    let served = serve(
        pool,
        TestOptions {
            mode: AuthMode::ApiKey,
            ..TestOptions::default()
        },
    )
    .await;
    let backend = Arc::new(SharedBackend::new());
    let dir = tempdir().unwrap();
    let session = bridge_session(
        &served,
        "development",
        Arc::clone(&backend) as Arc<dyn TestBackend>,
        dir.path(),
    );
    session
        .sign_in_with_api_key(LOCAL_KEY.to_owned())
        .await
        .unwrap();
    let team = session.create_team("Platform".to_owned()).await.unwrap();

    let personal = session
        .create_token("personal".to_owned(), None, None)
        .await
        .unwrap();
    assert_eq!(personal.token.team_id, None);
    assert_eq!(personal.token.team_name, None);
    let created = session
        .create_token("team".to_owned(), Some(team.id.clone()), None)
        .await
        .unwrap();
    assert_eq!(created.token.team_id, Some(team.id.clone()));
    assert_eq!(created.token.team_name, Some(team.name.clone()));

    let tokens = session.tokens().await.unwrap();
    let personal_listed = tokens
        .iter()
        .find(|token| token.id == personal.token.id)
        .unwrap();
    assert_eq!(personal_listed.team_id, None);
    assert_eq!(personal_listed.team_name, None);
    let listed = tokens
        .iter()
        .find(|token| token.id == created.token.id)
        .unwrap();
    assert_eq!(listed.team_id, Some(team.id.clone()));
    assert_eq!(listed.team_name, Some(team.name.clone()));

    let invalid = session
        .create_token("bad".to_owned(), Some("not-an-id".to_owned()), None)
        .await
        .unwrap_err();
    assert_eq!(invalid.kind, ApiErrorKind::Internal);
    assert_eq!(invalid.status, None);
    let missing = "0190e8a0-0000-7000-8000-000000000999".to_owned();
    let non_member = session
        .create_token("non-member".to_owned(), Some(missing), None)
        .await
        .unwrap_err();
    assert_eq!(non_member.kind, ApiErrorKind::Problem);
    assert_eq!(non_member.code, Some(ErrorCode::NotFound));
}
