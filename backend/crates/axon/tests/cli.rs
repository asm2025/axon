#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::process::Command;

fn axon() -> Command {
    Command::new(env!("CARGO_BIN_EXE_axon"))
}

fn expected_features() -> &'static str {
    if cfg!(all(feature = "server", feature = "cli")) {
        "server, cli"
    } else if cfg!(feature = "server") {
        "server"
    } else if cfg!(feature = "cli") {
        "cli"
    } else {
        "none"
    }
}

#[test]
fn version_prints_version_and_features() {
    let out = axon().arg("--version").output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!(
            "axon {} (features: {})\n",
            env!("CARGO_PKG_VERSION"),
            expected_features()
        )
    );
}

#[test]
fn no_arguments_prints_help_and_exits_2() {
    let out = axon().output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("Usage: axon"), "{text}");
}

#[cfg(feature = "cli")]
#[test]
fn help_describes_the_client_commands() {
    let out = axon().arg("--help").output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    for (name, about) in [
        ("login", "Sign in to a server"),
        (
            "logout",
            "Clear the stored session and revoke the refresh token where possible",
        ),
        ("whoami", "Show the signed-in user, role, status and teams"),
        (
            "status",
            "Show the server URL, probes, auth mode and signed-in identity",
        ),
        ("tokens", "Manage gateway tokens"),
    ] {
        let line = text
            .lines()
            .find(|line| line.split_whitespace().next() == Some(name))
            .unwrap();
        assert!(line.ends_with(about), "{line}");
    }
}

#[test]
fn unknown_argument_exits_2() {
    for arg in ["--bogus", "frobnicate"] {
        let out = axon().arg(arg).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{arg}");
    }
}

#[cfg(feature = "server")]
#[test]
fn serve_refuses_an_unknown_environment() {
    let out = axon()
        .arg("serve")
        .env("AXON_ENV", "staging")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with("error: "), "{stderr}");
    assert!(stderr.contains("AXON_ENV"), "{stderr}");
}

#[cfg(feature = "server")]
#[test]
fn serve_refuses_an_unknown_role() {
    let out = clean_axon("serve")
        .env("AXON_ROLE", "both")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("AXON_ROLE"), "{stderr}");
}

/// The command with a clean environment: no `AXON_*` variable of the developer's, so neither a
/// dev server on 44410 nor the vault file (`AXON_SECRETS_FILE`) decides the result. `PATH` and
/// `SystemRoot` stay, which Windows needs for its sockets. What is set is what a complete
/// development configuration needs (`axon-config`'s `tests/common::base_vars`).
#[cfg(feature = "server")]
fn clean_axon(subcommand: &str) -> Command {
    let mut command = axon();
    command.arg(subcommand).env_clear();
    for name in ["PATH", "SystemRoot"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    for (name, value) in [
        ("AXON_ENV", "development"),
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
    ] {
        command.env(name, value);
    }
    command
}

#[cfg(feature = "server")]
#[test]
fn healthcheck_fails_when_nothing_listens() {
    // A port that was free a moment ago.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };

    let out = clean_axon("healthcheck")
        .env("AXON__SERVER__API_BIND", format!("127.0.0.1:{port}"))
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with("error: "), "{stderr}");
    // It got as far as the connection: the configuration loaded, and nothing answered.
    assert!(stderr.contains("cannot connect"), "{stderr}");
}

#[cfg(feature = "server")]
#[test]
fn healthcheck_succeeds_when_something_answers() {
    use std::io::{Read as _, Write as _};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 1024];
        let read = stream.read(&mut request).unwrap();
        assert!(request[..read].starts_with(b"GET /health "));
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 15\r\nconnection: close\r\n\r\n{\"status\":\"ok\"}")
            .unwrap();
    });

    let out = clean_axon("healthcheck")
        .env("AXON__SERVER__API_BIND", format!("127.0.0.1:{port}"))
        .output()
        .unwrap();

    server.join().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(not(feature = "server"))]
#[test]
fn the_cli_build_has_no_serve() {
    for subcommand in ["serve", "healthcheck"] {
        let out = axon().arg(subcommand).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{subcommand}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(&format!(
                "error: '{subcommand}' requires the 'server' feature, which this build does not include"
            )),
            "{stderr}"
        );
    }
}

#[cfg(not(feature = "cli"))]
#[test]
fn client_commands_need_the_cli_feature() {
    let cases: &[(&[&str], &str)] = &[
        (&["login"], "login"),
        (&["login", "--server", "https://x"], "login"),
        (&["logout"], "logout"),
        (&["whoami"], "whoami"),
        (&["status"], "status"),
        (&["tokens"], "tokens"),
        (&["tokens", "list", "--json"], "tokens"),
    ];
    for (args, name) in cases {
        let out = axon().args(*args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(&format!(
                "error: '{name}' requires the 'cli' feature, which this build does not include"
            )),
            "{args:?}: {stderr}"
        );
    }
}

#[cfg(feature = "cli")]
mod cli {
    use std::io::{BufRead as _, BufReader, Read as _};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use axon_cli::store::file::InsecureFileStore;
    use axon_cli::store::lock::FileLock;
    use axon_client::{StoredSession, TokenStore, Url};
    use secrecy::SecretString;
    use serde_json::{Value, json};
    use tempfile::TempDir;
    use time::OffsetDateTime;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    const SECRET: &str = "axk_abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG";

    fn isolated_axon(temp: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_axon"));
        command.env_clear();
        for name in ["PATH", "SystemRoot"] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        for name in ["APPDATA", "XDG_CONFIG_HOME", "HOME"] {
            command.env(name, temp);
        }
        command
    }

    fn config_root(temp: &Path) -> PathBuf {
        #[cfg(target_os = "macos")]
        {
            temp.join("Library/Application Support/axon")
        }
        #[cfg(not(target_os = "macos"))]
        {
            temp.join("axon")
        }
    }

    fn me_body() -> Value {
        json!({
            "user": {
                "id": "0190e8a0-0000-7000-8000-000000000001",
                "display_name": "Local admin",
                "email": null,
                "email_verified": false,
                "role": "admin",
                "status": "active",
                "last_seen_at": null,
                "created_at": "2026-01-01T00:00:00Z",
            },
            "teams": [],
            "account_url": null,
        })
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

    async fn seed_file_session(temp: &Path, server: &str, session: StoredSession) -> PathBuf {
        let url = Url::parse(server).unwrap();
        let hash = axon_cli::config::server_key(&url);
        let root = config_root(temp);
        let session_path = root.join("sessions").join(format!("{hash}.json"));
        let lock_path = root.join("locks").join(format!("{hash}.lock"));
        let store = InsecureFileStore::new(session_path.clone(), FileLock::new(lock_path));
        store.save(&session).await.unwrap();
        session_path
    }

    #[tokio::test]
    async fn tokens_create_stdout_contains_only_plain_token() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/tokens"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "token": {
                    "id": "0190e8a0-0000-7000-8000-000000000201",
                    "name": "ci",
                    "prefix": "axk_abcdefgh",
                    "created_at": "2026-01-01T00:00:00Z",
                },
                "secret": SECRET,
            })))
            .mount(&server)
            .await;
        let temp = TempDir::new().unwrap();
        seed_file_session(
            temp.path(),
            &server.uri(),
            StoredSession::ApiKey {
                key: SecretString::from("local-key"),
            },
        )
        .await;

        let out = isolated_axon(temp.path())
            .args(["tokens", "create", "ci", "--server", &server.uri()])
            .output()
            .unwrap();

        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!("{SECRET}\n")
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("Save this token now"), "{stderr}");
    }

    #[derive(Default)]
    struct RefreshState {
        accepted: Vec<String>,
        reuses: usize,
    }

    struct RefreshResponder {
        state: Arc<Mutex<RefreshState>>,
    }

    impl Respond for RefreshResponder {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let body = String::from_utf8_lossy(&request.body);
            let token = body
                .split('&')
                .find_map(|pair| pair.strip_prefix("refresh_token="))
                .unwrap_or_default()
                .to_owned();
            let mut state = self.state.lock().unwrap();
            if state.accepted.contains(&token) {
                state.reuses += 1;
                return ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_grant"}));
            }
            state.accepted.push(token);
            ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "access-2",
                "token_type": "Bearer",
                "expires_in": 300,
                "refresh_token": "refresh-2",
            }))
        }
    }

    struct SpawnedProcess {
        child: Child,
        warnings: mpsc::Receiver<()>,
        stderr: std::thread::JoinHandle<String>,
        stdout: std::thread::JoinHandle<String>,
    }

    fn spawn_whoami(server_uri: &str, temp: &Path) -> SpawnedProcess {
        let mut command = isolated_axon(temp);
        command
            .args(["whoami", "--server", server_uri])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let stderr_pipe = child.stderr.take().unwrap();
        let stdout_pipe = child.stdout.take().unwrap();
        let (sender, warnings) = mpsc::channel();
        let stderr = std::thread::spawn(move || {
            let mut collected = String::new();
            for line in BufReader::new(stderr_pipe).lines() {
                let line = line.unwrap();
                if line.contains("Warning: using insecure file session store") {
                    let _ = sender.send(());
                }
                collected.push_str(&line);
                collected.push('\n');
            }
            collected
        });
        let stdout = std::thread::spawn(move || {
            let mut text = String::new();
            BufReader::new(stdout_pipe)
                .read_to_string(&mut text)
                .unwrap();
            text
        });
        SpawnedProcess {
            child,
            warnings,
            stderr,
            stdout,
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_real_axon_processes_share_one_refresh() {
        let server = MockServer::start().await;
        let base = server.uri();
        let refresh_state = Arc::new(Mutex::new(RefreshState::default()));
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "issuer": base,
                "token_endpoint": format!("{base}/token"),
                "device_authorization_endpoint": format!("{base}/device_authorization"),
                "authorization_endpoint": format!("{base}/authorize"),
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(RefreshResponder {
                state: Arc::clone(&refresh_state),
            })
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(ResponseTemplate::new(200).set_body_json(oidc_auth_config(&base)))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .respond_with(ResponseTemplate::new(200).set_body_json(me_body()))
            .mount(&server)
            .await;

        let temp = TempDir::new().unwrap();
        let session_path = seed_file_session(
            temp.path(),
            &base,
            StoredSession::Oidc {
                issuer: base.clone(),
                access_token: SecretString::from("expired-access"),
                expires_at: Some(OffsetDateTime::UNIX_EPOCH),
                refresh_token: Some(SecretString::from("refresh-1")),
            },
        )
        .await;
        let url = Url::parse(&base).unwrap();
        let hash = axon_cli::config::server_key(&url);
        let lock = FileLock::new(
            config_root(temp.path())
                .join("locks")
                .join(format!("{hash}.lock")),
        );
        let guard = lock.lock().await.unwrap();
        let _ = session_path;

        let mut first = spawn_whoami(&base, temp.path());
        let mut second = spawn_whoami(&base, temp.path());
        first
            .warnings
            .recv_timeout(Duration::from_secs(5))
            .expect("the first process printed its insecure-store warning");
        second
            .warnings
            .recv_timeout(Duration::from_secs(5))
            .expect("the second process printed its insecure-store warning");
        std::thread::sleep(Duration::from_millis(300));
        assert!(first.child.try_wait().unwrap().is_none());
        assert!(second.child.try_wait().unwrap().is_none());
        {
            let state = refresh_state.lock().unwrap();
            assert!(state.accepted.is_empty(), "{:?}", state.accepted);
            assert_eq!(state.reuses, 0);
        }

        drop(guard);
        let first_status = first.child.wait().unwrap();
        let second_status = second.child.wait().unwrap();
        let first_stderr = first.stderr.join().unwrap();
        let second_stderr = second.stderr.join().unwrap();
        let first_stdout = first.stdout.join().unwrap();
        let second_stdout = second.stdout.join().unwrap();
        assert!(first_status.success(), "{first_stderr}");
        assert!(second_status.success(), "{second_stderr}");
        assert!(first_stdout.contains("Local admin"), "{first_stdout}");
        assert!(second_stdout.contains("Local admin"), "{second_stdout}");
        let state = refresh_state.lock().unwrap();
        assert_eq!(state.accepted, ["refresh-1"]);
        assert_eq!(state.reuses, 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn login_refuses_without_a_secret_service() {
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let temp = TempDir::new().unwrap();
        let out = isolated_axon(temp.path())
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .args(["login", "--server", &format!("http://127.0.0.1:{port}")])
            .output()
            .unwrap();

        assert_eq!(out.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("--insecure-file-store"), "{stderr}");
        assert!(!stderr.contains("cannot connect"), "{stderr}");
    }
}
