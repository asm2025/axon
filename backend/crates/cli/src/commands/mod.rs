//! The five client commands and the helpers they share.

pub mod login;
pub mod logout;
pub mod status;
pub mod tokens;
pub mod whoami;

use std::path::Path;

use axon_client::{AxonClient, ClientKind, Session, Url};

use crate::config::CliConfig;
use crate::env::CliEnv;
use crate::error::CliError;
use crate::output::Palette;
use crate::store::{CliStore, OpenedStore, StorePurpose, open_store};

pub(crate) fn emit_insecure_warning(
    env: &mut CliEnv,
    palette: Palette,
    path: &Path,
) -> Result<(), CliError> {
    env.write_stderr(&format!(
        "{}\n",
        palette.warning(&format!(
            "▲ Warning: using insecure file session store at {}",
            path.display()
        ))
    ))
}

pub(crate) fn client_for(server: &Url, env: &CliEnv) -> Result<AxonClient, CliError> {
    Ok(AxonClient::new(server.clone(), &env.http_options)?)
}

pub(crate) fn session_for(client: AxonClient, store: CliStore, env: &CliEnv) -> Session<CliStore> {
    Session::new(client, store, ClientKind::Cli).with_clock(env.clock.clone())
}

pub(crate) async fn open_for_use(
    env: &mut CliEnv,
    server: &Url,
    config: &CliConfig,
) -> Result<Option<OpenedStore>, CliError> {
    let opened = if let Some(store) = env.store_override.clone() {
        Some(OpenedStore {
            store,
            insecure_warning_path: None,
        })
    } else {
        open_store(&env.paths, server, StorePurpose::Use, env.keyring.clone()).await?
    };
    if let Some(path) = opened
        .as_ref()
        .and_then(|opened| opened.insecure_warning_path.clone())
    {
        let palette = env.palette_for_stderr(config);
        emit_insecure_warning(env, palette, &path)?;
    }
    Ok(opened)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::io::{self, Cursor, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use axon_api::testkit::LOCAL_KEY;
    use axon_client::{StoredSession, TokenStore, Url};
    use axon_core::ManualClock;
    use axon_http::testkit::test_options;
    use secrecy::{ExposeSecret, SecretString};
    use serde_json::{Value, json};
    use tempfile::tempdir;
    use time::OffsetDateTime;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use crate::args::{
        CliCommand, LoginArgs, LogoutArgs, StatusArgs, TokensCommand, TokensCreateArgs,
        TokensRevokeArgs,
    };
    use crate::config::{CliConfig, CliPaths, canonical_url_string, server_key};
    use crate::env::CliEnv;
    use crate::error::ExitStatus;
    use crate::execute;
    use crate::store::file::InsecureFileStore;
    use crate::store::keyring::{
        BackendError, FakeKeyring, KeyringStore, NoKeyringBackend, SecretBackend, access_account,
    };
    use crate::store::lock::FileLock;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Buffer {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct Harness {
        env: CliEnv,
        stdout: Buffer,
        stderr: Buffer,
        prompt_calls: Arc<AtomicUsize>,
        _dir: tempfile::TempDir,
        server: Url,
    }

    impl Harness {
        fn new(backend: Arc<dyn SecretBackend>, server: &str) -> Self {
            let dir = tempdir().unwrap();
            let stdout = Buffer::default();
            let stderr = Buffer::default();
            let prompt_response = Arc::new(Mutex::new(String::new()));
            let prompt_calls = Arc::new(AtomicUsize::new(0));
            let server_url = Url::parse(server).unwrap();
            let prompt_response_env = prompt_response.clone();
            let prompt_calls_env = prompt_calls.clone();
            let browser_env = Arc::new(Mutex::new(Vec::new()));
            let env = CliEnv {
                stdout: Box::new(stdout.clone()),
                stderr: Box::new(stderr.clone()),
                stdin: None,
                stdin_is_tty: false,
                stdout_is_tty: false,
                stderr_is_tty: false,
                axon_server: Some(canonical_url_string(&server_url)),
                no_color: None,
                colorterm: None,
                paths: CliPaths::with_root(dir.path().to_path_buf()),
                http_options: test_options(),
                clock: Arc::new(ManualClock::new(
                    OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(1_767_225_600),
                )),
                prompt_secret: Arc::new(move |_prompt: &str| {
                    prompt_calls_env.fetch_add(1, Ordering::SeqCst);
                    Ok(SecretString::from(
                        prompt_response_env.lock().unwrap().clone(),
                    ))
                }),
                open_browser: Arc::new(move |url: &Url| {
                    browser_env.lock().unwrap().push(url.to_string());
                    Ok(())
                }),
                keyring: backend,
                store_override: None,
                ansi_supported: true,
            };
            Self {
                env,
                stdout,
                stderr,
                prompt_calls,
                _dir: dir,
                server: server_url,
            }
        }

        fn with_stdin(mut self, input: &str) -> Self {
            self.env.stdin = Some(Box::new(Cursor::new(input.to_owned())));
            self
        }

        fn with_stdin_tty(mut self, tty: bool) -> Self {
            self.env.stdin_is_tty = tty;
            self
        }

        fn stdout_text(&self) -> String {
            self.stdout.text()
        }

        fn stderr_text(&self) -> String {
            self.stderr.text()
        }

        fn paths(&self) -> &CliPaths {
            &self.env.paths
        }
    }

    fn me_body(display_name: &str, role: &str, status: &str) -> Value {
        json!({
            "user": {
                "id": "0190e8a0-0000-7000-8000-000000000001",
                "display_name": display_name,
                "email": null,
                "email_verified": false,
                "role": role,
                "status": status,
                "last_seen_at": null,
                "created_at": "2026-01-01T00:00:00Z",
            },
            "teams": [],
            "account_url": null,
        })
    }

    fn active_me() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(me_body("alice", "member", "active"))
    }

    fn problem(status: u16, title: &str, code: &str) -> ResponseTemplate {
        let body = json!({
            "type": format!("urn:axon:problem:{code}"),
            "title": title,
            "status": status,
            "code": code,
        });
        ResponseTemplate::new(status).set_body_raw(body.to_string(), "application/problem+json")
    }

    fn oidc_auth_config(issuer: &str) -> Value {
        json!({
            "mode": "oidc",
            "web_url": "https://web.example",
            "oidc": {
                "issuer": issuer,
                "audiences": ["axon-test"],
                "scopes": ["openid", "profile", "email", "offline_access"],
                "web_client_id": "axon-test-web",
                "app_client_id": "axon-test-app",
                "cli_client_id": "axon-test-cli",
            },
        })
    }

    async fn oidc_provider_server(me: ResponseTemplate) -> MockServer {
        oidc_provider_server_with_tokens(
            me,
            json!({
                "access_token": "access-new",
                "token_type": "Bearer",
                "expires_in": 300,
                "refresh_token": "refresh-new",
            }),
        )
        .await
    }

    async fn oidc_provider_server_with_tokens(me: ResponseTemplate, tokens: Value) -> MockServer {
        let server = MockServer::start().await;
        let base = server.uri();
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(ResponseTemplate::new(200).set_body_json(oidc_auth_config(&base)))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "issuer": base,
                "token_endpoint": format!("{base}/token"),
                "device_authorization_endpoint": format!("{base}/device_authorization"),
                "authorization_endpoint": format!("{base}/authorize"),
                "revocation_endpoint": format!("{base}/revoke"),
                "end_session_endpoint": format!("{base}/end_session"),
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/device_authorization"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "device_code": "device-1",
                "user_code": "USERCODE",
                "verification_uri": format!("{base}/device"),
                "verification_uri_complete": format!("{base}/device?user_code=USERCODE"),
                "expires_in": 600,
                "interval": 0,
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(tokens))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/revoke"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .respond_with(me)
            .mount(&server)
            .await;
        server
    }

    async fn logout_servers() -> (MockServer, MockServer) {
        let idp = MockServer::start().await;
        let idp_base = idp.uri();
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "issuer": idp_base,
                "token_endpoint": format!("{idp_base}/token"),
                "device_authorization_endpoint": format!("{idp_base}/device_authorization"),
                "authorization_endpoint": format!("{idp_base}/authorize"),
                "revocation_endpoint": format!("{idp_base}/revoke"),
                "end_session_endpoint": format!("{idp_base}/end_session"),
            })))
            .mount(&idp)
            .await;
        Mock::given(method("POST"))
            .and(path("/revoke"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&idp)
            .await;
        let api = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(ResponseTemplate::new(200).set_body_json(oidc_auth_config(&idp_base)))
            .mount(&api)
            .await;
        (api, idp)
    }

    async fn revoked_tokens(server: &MockServer) -> BTreeSet<String> {
        server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|request| request.url.path() == "/revoke")
            .filter_map(|request| {
                url::form_urlencoded::parse(&request.body)
                    .find(|(name, _)| name == "token")
                    .map(|(_, value)| value.into_owned())
            })
            .collect()
    }

    fn oidc_session(issuer: &str, access: &str, refresh: &str) -> StoredSession {
        StoredSession::Oidc {
            issuer: issuer.to_owned(),
            access_token: SecretString::from(access),
            expires_at: Some(OffsetDateTime::UNIX_EPOCH + time::Duration::hours(2)),
            refresh_token: Some(SecretString::from(refresh)),
        }
    }

    fn file_session_path(h: &Harness) -> std::path::PathBuf {
        h.paths().insecure_session_file(&server_key(&h.server))
    }

    async fn seed_file_session(h: &Harness, issuer: &str, refresh: &str) {
        let hash = server_key(&h.server);
        let store = InsecureFileStore::new(
            h.paths().insecure_session_file(&hash),
            FileLock::new(h.paths().lock_file(&hash)),
        );
        store
            .save(&oidc_session(issuer, "seed-file-access", refresh))
            .await
            .unwrap();
    }

    async fn seed_keyring_session(
        h: &Harness,
        fake: &Arc<FakeKeyring>,
        issuer: &str,
        refresh: &str,
    ) {
        let hash = server_key(&h.server);
        let store = KeyringStore::new(
            fake.clone(),
            &h.server,
            FileLock::new(h.paths().lock_file(&hash)),
        );
        store
            .save(&oidc_session(issuer, "seed-keyring-access", refresh))
            .await
            .unwrap();
    }

    fn login_command() -> CliCommand {
        CliCommand::Login(LoginArgs {
            server: None,
            api_key_stdin: false,
            no_browser: false,
            insecure_file_store: false,
        })
    }

    fn logout_command() -> CliCommand {
        CliCommand::Logout(LogoutArgs {
            server: None,
            json: false,
        })
    }

    #[tokio::test]
    async fn api_key_non_tty_without_stdin_flag_exits_2() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"mode": "api_key"})))
            .mount(&server)
            .await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake, &server.uri()).with_stdin_tty(false);

        let status = execute(login_command(), &mut h.env).await;

        assert_eq!(status, ExitStatus::Usage);
        assert_eq!(h.prompt_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn api_key_stdin_flag_in_oidc_mode_exits_2() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(ResponseTemplate::new(200).set_body_json(oidc_auth_config(&server.uri())))
            .mount(&server)
            .await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake, &server.uri()).with_stdin("key");
        let command = CliCommand::Login(LoginArgs {
            server: None,
            api_key_stdin: true,
            no_browser: true,
            insecure_file_store: false,
        });

        let status = execute(command, &mut h.env).await;

        assert_eq!(status, ExitStatus::Usage);
    }

    #[tokio::test]
    async fn tokens_create_rejects_zero_or_overflowing_expires_with_exit_2() {
        let server = MockServer::start().await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake, &server.uri());

        for expires in [0, u32::MAX] {
            let command = CliCommand::Tokens {
                command: TokensCommand::Create(TokensCreateArgs {
                    name: "ci".to_owned(),
                    team: None,
                    expires: Some(expires),
                    server: None,
                    json: false,
                }),
            };
            let status = execute(command, &mut h.env).await;
            assert_eq!(status, ExitStatus::Usage, "expires {expires}");
        }
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "a request was sent"
        );
    }

    #[tokio::test]
    async fn tokens_revoke_rejects_invalid_uuid_with_exit_2() {
        let server = MockServer::start().await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake, &server.uri());
        let command = CliCommand::Tokens {
            command: TokensCommand::Revoke(TokensRevokeArgs {
                id: "not-a-uuid".to_owned(),
                server: None,
                json: false,
            }),
        };

        let status = execute(command, &mut h.env).await;

        assert_eq!(status, ExitStatus::Usage);
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn login_refuses_empty_api_key_with_exit_2() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"mode": "api_key"})))
            .mount(&server)
            .await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake, &server.uri()).with_stdin("  \r\n");
        let command = CliCommand::Login(LoginArgs {
            server: None,
            api_key_stdin: true,
            no_browser: true,
            insecure_file_store: false,
        });

        let status = execute(command, &mut h.env).await;

        assert_eq!(status, ExitStatus::Usage);
        let me_requests = server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|request| request.url.path() == "/api/v1/me")
            .count();
        assert_eq!(me_requests, 0);
    }

    #[tokio::test]
    async fn api_key_from_stdin_is_trimmed() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"mode": "api_key"})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .and(header("authorization", format!("Bearer {LOCAL_KEY}")))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(me_body("local", "admin", "active")),
            )
            .expect(1)
            .mount(&server)
            .await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h =
            Harness::new(fake.clone(), &server.uri()).with_stdin(&format!("{LOCAL_KEY}\r\n"));
        let command = CliCommand::Login(LoginArgs {
            server: None,
            api_key_stdin: true,
            no_browser: true,
            insecure_file_store: false,
        });

        let status = execute(command, &mut h.env).await;

        assert_eq!(status, ExitStatus::Ok);
        let hash = server_key(&h.server);
        let store = KeyringStore::new(fake, &h.server, FileLock::new(h.paths().lock_file(&hash)));
        let Some(StoredSession::ApiKey { key }) = store.load().await.unwrap() else {
            panic!("the API key session was not stored");
        };
        assert_eq!(key.expose_secret(), LOCAL_KEY);
        assert!(h.stdout_text().contains("local"), "{}", h.stdout_text());
    }

    #[tokio::test]
    async fn login_probes_the_store_before_any_request() {
        let server = MockServer::start().await;
        let missing: Arc<dyn SecretBackend> =
            Arc::new(NoKeyringBackend::new(BackendError::NoStorage));
        let mut h = Harness::new(missing, &server.uri());
        let status = execute(login_command(), &mut h.env).await;
        assert_eq!(status, ExitStatus::Failure);

        let locked = Arc::new(FakeKeyring::new());
        locked.fail_writes_for_suffix("", BackendError::Locked);
        let backend: Arc<dyn SecretBackend> = locked;
        let mut h = Harness::new(backend, &server.uri());
        let status = execute(login_command(), &mut h.env).await;
        assert_eq!(status, ExitStatus::Failure);

        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "a request was sent before the store probe"
        );
    }

    #[tokio::test]
    async fn logout_clears_file_and_keyring_sessions() {
        let (api, idp) = logout_servers().await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake.clone(), &api.uri());
        seed_file_session(&h, &idp.uri(), "file-refresh").await;
        seed_keyring_session(&h, &fake, &idp.uri(), "keyring-refresh").await;

        let status = execute(logout_command(), &mut h.env).await;

        assert_eq!(status, ExitStatus::Ok);
        assert!(!file_session_path(&h).exists());
        assert!(fake.entries().is_empty());
        let revoked = revoked_tokens(&idp).await;
        assert!(revoked.contains("file-refresh"), "{revoked:?}");
        assert!(revoked.contains("keyring-refresh"), "{revoked:?}");
        assert!(h.stdout_text().contains("revoked"), "{}", h.stdout_text());

        let missing: Arc<dyn SecretBackend> =
            Arc::new(NoKeyringBackend::new(BackendError::NoStorage));
        let mut h = Harness::new(missing, &api.uri());
        seed_file_session(&h, &idp.uri(), "only-file-refresh").await;
        let status = execute(logout_command(), &mut h.env).await;
        assert_eq!(status, ExitStatus::Ok);
        assert!(!file_session_path(&h).exists());
        assert!(revoked_tokens(&idp).await.contains("only-file-refresh"));
    }

    #[tokio::test]
    async fn logout_clears_the_file_when_the_keyring_is_locked() {
        let (api, idp) = logout_servers().await;
        let backend: Arc<dyn SecretBackend> = Arc::new(NoKeyringBackend::new(BackendError::Locked));
        let mut h = Harness::new(backend, &api.uri());
        seed_file_session(&h, &idp.uri(), "locked-file-refresh").await;

        let status = execute(logout_command(), &mut h.env).await;

        assert_eq!(status, ExitStatus::Failure);
        assert!(!file_session_path(&h).exists());
        assert!(revoked_tokens(&idp).await.contains("locked-file-refresh"));
        assert!(h.stdout_text().contains("revoked"), "{}", h.stdout_text());
        assert!(
            h.stderr_text().contains("keyring is locked"),
            "{}",
            h.stderr_text()
        );
    }

    #[tokio::test]
    async fn logout_when_not_signed_in_exits_0() {
        let server = MockServer::start().await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake, &server.uri());
        let status = execute(logout_command(), &mut h.env).await;
        assert_eq!(status, ExitStatus::Ok);
        assert!(
            h.stdout_text().contains("Not signed in"),
            "{}",
            h.stdout_text()
        );

        let missing: Arc<dyn SecretBackend> =
            Arc::new(NoKeyringBackend::new(BackendError::NoStorage));
        let mut h = Harness::new(missing, &server.uri());
        let status = execute(logout_command(), &mut h.env).await;
        assert_eq!(status, ExitStatus::Ok);
        assert!(
            h.stdout_text().contains("Not signed in"),
            "{}",
            h.stdout_text()
        );
    }

    #[tokio::test]
    async fn keyring_login_removes_the_insecure_file() {
        let server = oidc_provider_server(active_me()).await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake.clone(), &server.uri());
        seed_file_session(&h, &server.uri(), "old-file-refresh").await;

        let status = execute(login_command(), &mut h.env).await;

        assert_eq!(status, ExitStatus::Ok);
        assert!(!file_session_path(&h).exists());
        let hash = server_key(&h.server);
        let store = KeyringStore::new(fake, &h.server, FileLock::new(h.paths().lock_file(&hash)));
        let Some(StoredSession::Oidc {
            refresh_token: Some(refresh),
            ..
        }) = store.load().await.unwrap()
        else {
            panic!("the keyring session was not stored");
        };
        assert_eq!(refresh.expose_secret(), "refresh-new");
    }

    #[tokio::test]
    async fn login_never_revokes_the_session_it_replaces() {
        let server = oidc_provider_server(active_me()).await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake.clone(), &server.uri());
        seed_keyring_session(&h, &fake, &server.uri(), "old-keyring-refresh").await;

        let status = execute(login_command(), &mut h.env).await;

        assert_eq!(status, ExitStatus::Ok);
        assert!(revoked_tokens(&server).await.is_empty());

        let server = oidc_provider_server(active_me()).await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake, &server.uri());
        seed_file_session(&h, &server.uri(), "old-file-refresh").await;

        let status = execute(login_command(), &mut h.env).await;

        assert_eq!(status, ExitStatus::Ok);
        assert!(!file_session_path(&h).exists());
        assert!(revoked_tokens(&server).await.is_empty());
    }

    #[tokio::test]
    async fn login_undoes_a_session_it_cannot_save() {
        let server = oidc_provider_server(active_me()).await;
        let fake = Arc::new(FakeKeyring::new());
        fake.fail_writes_for_suffix("#access", BackendError::TooLong);
        let mut h = Harness::new(fake.clone(), &server.uri());

        let status = execute(login_command(), &mut h.env).await;

        assert_eq!(status, ExitStatus::Failure);
        assert!(fake.entries().is_empty(), "{:?}", fake.entries());
        assert!(revoked_tokens(&server).await.contains("refresh-new"));

        let server = oidc_provider_server(active_me()).await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake.clone(), &server.uri());
        seed_keyring_session(&h, &fake, &server.uri(), "old-refresh").await;
        fake.fail_writes_for_suffix("#primary", BackendError::Other("primary failed".to_owned()));

        let status = execute(login_command(), &mut h.env).await;

        assert_eq!(status, ExitStatus::Failure);
        let revoked = revoked_tokens(&server).await;
        assert!(revoked.contains("refresh-new"), "{revoked:?}");
        assert!(!revoked.contains("old-refresh"), "{revoked:?}");
        let hash = server_key(&h.server);
        let store = KeyringStore::new(fake, &h.server, FileLock::new(h.paths().lock_file(&hash)));
        let Some(StoredSession::Oidc {
            refresh_token: Some(refresh),
            ..
        }) = store.load().await.unwrap()
        else {
            panic!("the earlier session was lost");
        };
        assert_eq!(refresh.expose_secret(), "old-refresh");
    }

    #[tokio::test]
    async fn login_fails_when_the_server_refuses_the_token() {
        let server =
            oidc_provider_server(problem(401, "Authentication required", "unauthenticated")).await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake.clone(), &server.uri());

        let status = execute(login_command(), &mut h.env).await;

        assert_eq!(status, ExitStatus::Failure);
        assert!(fake.entries().is_empty(), "{:?}", fake.entries());
        assert!(revoked_tokens(&server).await.contains("refresh-new"));
    }

    #[tokio::test]
    async fn refused_login_keeps_the_default_server_and_the_file_session() {
        let server =
            oidc_provider_server(problem(403, "Account disabled", "account_disabled")).await;
        let mut h = Harness::new(Arc::new(FakeKeyring::new()), &server.uri());
        CliConfig::save_server(h.paths(), "https://old.example.com").unwrap();
        seed_file_session(&h, &server.uri(), "old-file-refresh").await;
        let command = CliCommand::Login(LoginArgs {
            server: Some(server.uri()),
            api_key_stdin: false,
            no_browser: true,
            insecure_file_store: false,
        });

        let status = execute(command, &mut h.env).await;

        assert_eq!(status, ExitStatus::Failure);
        let config = CliConfig::load(h.paths()).unwrap();
        assert_eq!(config.server.as_deref(), Some("https://old.example.com"));
        assert!(file_session_path(&h).exists());
    }

    #[tokio::test]
    async fn login_with_an_unreadable_profile_still_replaces_the_file_and_the_server() {
        let server =
            oidc_provider_server(problem(503, "Service unavailable", "service_unavailable")).await;
        let mut h = Harness::new(Arc::new(FakeKeyring::new()), &server.uri());
        seed_file_session(&h, &server.uri(), "old-file-refresh").await;

        let status = execute(login_command(), &mut h.env).await;

        assert_eq!(status, ExitStatus::Ok);
        let config = CliConfig::load(h.paths()).unwrap();
        assert_eq!(config.server, Some(canonical_url_string(&h.server)));
        assert!(!file_session_path(&h).exists());
    }

    #[tokio::test]
    async fn failed_login_over_an_unusable_access_entry_leaves_nothing() {
        for corrupt in [false, true] {
            let server = oidc_provider_server(active_me()).await;
            let fake = Arc::new(FakeKeyring::new());
            let mut h = Harness::new(fake.clone(), &server.uri());
            seed_keyring_session(&h, &fake, "https://other-issuer.example", "old-refresh").await;
            if corrupt {
                fake.set_raw(&access_account(&h.server), b"not json");
            }
            fake.fail_writes_for_suffix("#access", BackendError::TooLong);

            let status = execute(login_command(), &mut h.env).await;

            assert_eq!(status, ExitStatus::Failure);
            let left: Vec<String> = fake.entries().into_keys().collect();
            assert!(left.is_empty(), "corrupt {corrupt}: {left:?}");
            assert!(revoked_tokens(&server).await.contains("refresh-new"));
        }
    }

    #[tokio::test]
    async fn logout_after_a_failed_one_still_revokes() {
        let (server, idp) = logout_servers().await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake.clone(), &server.uri());
        seed_keyring_session(&h, &fake, &idp.uri(), "keyring-refresh").await;
        fake.fail_deletes_for_suffix("#access", BackendError::Locked);

        assert_eq!(
            execute(logout_command(), &mut h.env).await,
            ExitStatus::Failure
        );
        assert!(revoked_tokens(&idp).await.is_empty());

        fake.allow_deletes();
        assert_eq!(execute(logout_command(), &mut h.env).await, ExitStatus::Ok);
        assert!(fake.entries().is_empty());
        assert!(revoked_tokens(&idp).await.contains("keyring-refresh"));
    }

    #[tokio::test]
    async fn logout_removes_the_leftover_of_an_interrupted_first_save() {
        let (server, _idp) = logout_servers().await;
        let mut h = Harness::new(Arc::new(FakeKeyring::new()), &server.uri());
        let path = file_session_path(&h);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        let leftover = path.with_file_name(format!(".{name}.4242.0.17.tmp"));
        std::fs::write(&leftover, b"secret").unwrap();

        let status = execute(logout_command(), &mut h.env).await;

        assert_eq!(status, ExitStatus::Ok);
        assert!(!leftover.exists());
    }

    #[tokio::test]
    async fn status_with_a_locked_keyring_reports_the_server() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/health"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"status": "ok"})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/ready"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"status": "ok"})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(ResponseTemplate::new(200).set_body_json(oidc_auth_config(&server.uri())))
            .mount(&server)
            .await;
        let backend: Arc<dyn SecretBackend> = Arc::new(NoKeyringBackend::new(BackendError::Locked));
        let mut h = Harness::new(backend, &server.uri());
        let command = CliCommand::Status(StatusArgs {
            server: None,
            json: true,
        });

        let status = execute(command, &mut h.env).await;

        assert_eq!(status, ExitStatus::Ok);
        let value: Value = serde_json::from_str(&h.stdout_text()).unwrap();
        assert_eq!(value["health"], "ok");
        assert_eq!(value["ready"], "ok");
        assert!(value["signed_in"].is_null(), "{value}");
        assert_eq!(value["identity_note"], "keyring locked");
    }

    #[tokio::test]
    async fn login_of_a_disabled_user_exits_1_and_keeps_no_session() {
        let server =
            oidc_provider_server(problem(403, "Account disabled", "account_disabled")).await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake.clone(), &server.uri());

        let status = execute(login_command(), &mut h.env).await;

        assert_eq!(status, ExitStatus::Failure);
        assert!(fake.entries().is_empty(), "{:?}", fake.entries());
        assert!(revoked_tokens(&server).await.contains("refresh-new"));
    }

    #[tokio::test]
    async fn login_keeps_the_session_when_the_profile_cannot_be_read() {
        let server =
            oidc_provider_server(problem(503, "Service unavailable", "service_unavailable")).await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake.clone(), &server.uri());

        let status = execute(login_command(), &mut h.env).await;

        assert_eq!(status, ExitStatus::Ok);
        assert!(
            h.stderr_text().contains('▲') && h.stderr_text().contains("profile"),
            "{}",
            h.stderr_text()
        );
        let hash = server_key(&h.server);
        let store = KeyringStore::new(fake, &h.server, FileLock::new(h.paths().lock_file(&hash)));
        let Some(StoredSession::Oidc {
            refresh_token: Some(refresh),
            ..
        }) = store.load().await.unwrap()
        else {
            panic!("the session was not kept");
        };
        assert_eq!(refresh.expose_secret(), "refresh-new");
    }

    #[tokio::test]
    async fn login_keeps_the_session_on_an_unexpected_5xx_or_429() {
        for status_code in [429_u16, 503_u16] {
            let server = oidc_provider_server(
                ResponseTemplate::new(status_code).set_body_raw("proxy page", "text/html"),
            )
            .await;
            let fake = Arc::new(FakeKeyring::new());
            let mut h = Harness::new(fake.clone(), &server.uri());

            let status = execute(login_command(), &mut h.env).await;

            assert_eq!(status, ExitStatus::Ok, "{status_code}: {}", h.stderr_text());
            assert!(
                h.stderr_text().contains('▲') && h.stderr_text().contains("profile"),
                "{status_code}: {}",
                h.stderr_text()
            );
            assert!(!fake.entries().is_empty(), "{status_code}");
        }
    }

    #[tokio::test]
    async fn login_undoes_partial_entries_without_a_refresh_token_and_for_api_key() {
        let server = oidc_provider_server_with_tokens(
            active_me(),
            json!({
                "access_token": "access-new",
                "token_type": "Bearer",
                "expires_in": 300,
            }),
        )
        .await;
        let fake = Arc::new(FakeKeyring::new());
        fake.fail_writes_for_suffix("#access", BackendError::Other("access failed".to_owned()));
        let mut h = Harness::new(fake.clone(), &server.uri());
        let status = execute(login_command(), &mut h.env).await;
        assert_eq!(status, ExitStatus::Failure);
        assert!(fake.entries().is_empty(), "{:?}", fake.entries());

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"mode": "api_key"})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(me_body("local", "admin", "active")),
            )
            .mount(&server)
            .await;
        let fake = Arc::new(FakeKeyring::new());
        fake.fail_deletes_for_suffix("#access", BackendError::Other("delete failed".to_owned()));
        let mut h = Harness::new(fake.clone(), &server.uri()).with_stdin(LOCAL_KEY);
        let command = CliCommand::Login(LoginArgs {
            server: None,
            api_key_stdin: true,
            no_browser: true,
            insecure_file_store: false,
        });
        let status = execute(command, &mut h.env).await;
        assert_eq!(status, ExitStatus::Failure);
        assert!(fake.entries().is_empty(), "{:?}", fake.entries());
    }

    #[tokio::test]
    async fn login_rolls_back_when_insecure_file_removal_fails() {
        let server = oidc_provider_server(active_me()).await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake.clone(), &server.uri());
        let hash = server_key(&h.server);
        std::fs::create_dir_all(h.paths().insecure_session_file(&hash)).unwrap();

        let status = execute(login_command(), &mut h.env).await;

        assert_eq!(status, ExitStatus::Failure);
        assert!(fake.entries().is_empty(), "{:?}", fake.entries());
        assert!(revoked_tokens(&server).await.contains("refresh-new"));
    }

    #[tokio::test]
    async fn status_reports_bad_json_probe_as_unavailable() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/health"))
            .respond_with(ResponseTemplate::new(200).set_body_raw("not json", "application/json"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/ready"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"status": "ok"})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"mode": "api_key"})))
            .mount(&server)
            .await;
        let fake = Arc::new(FakeKeyring::new());
        let mut h = Harness::new(fake, &server.uri());
        let command = CliCommand::Status(StatusArgs {
            server: None,
            json: true,
        });

        let status = execute(command, &mut h.env).await;

        assert_eq!(status, ExitStatus::Failure);
        let value: Value = serde_json::from_str(&h.stdout_text()).unwrap();
        assert_eq!(value["health"], "unavailable");
        assert_eq!(value["ready"], "ok");
    }
}
