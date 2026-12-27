//! What the CLI integration tests share: an in-process API over a loopback socket, a runner that
//! executes commands against a temporary config folder and a fake keyring, and sign-in helpers.

use std::collections::HashMap;
use std::io::{self, Cursor, Write};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axon_api::testkit::{TestApp, TestOptions};
use axon_cli::args::CliCommand;
use axon_cli::config::{CliPaths, canonical_url_string};
use axon_cli::env::OpenBrowser;
use axon_cli::error::ExitStatus;
use axon_cli::store::keyring::{BackendError, SecretBackend};
use axon_cli::{CliEnv, execute};
use axon_client::{AxonClient, ClientKind, MemoryStore, OidcClient, Session, Url};
use axon_core::SystemClock;
use axon_http::testkit::test_options;
use secrecy::SecretString;
use serde_json::json;
use sqlx::PgPool;
use tempfile::TempDir;
use time::OffsetDateTime;
use tokio::task::JoinHandle;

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

/// A fake keyring shared by the commands of one test.
#[derive(Default)]
pub struct FakeKeyring {
    entries: Mutex<HashMap<String, Vec<u8>>>,
    writes: Mutex<Vec<String>>,
    write_count: AtomicUsize,
    fail_at: Mutex<Option<(usize, BackendError)>>,
}

impl FakeKeyring {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn fail_write_on(&self, offset: usize, error: BackendError) {
        let current = self.write_count.load(Ordering::SeqCst);
        *self.fail_at.lock().unwrap() = Some((current + offset, error));
    }

    pub fn raw_for_suffix(&self, suffix: &str) -> Option<Vec<u8>> {
        self.entries
            .lock()
            .unwrap()
            .iter()
            .find(|(account, _)| account.ends_with(suffix))
            .map(|(_, secret)| secret.clone())
    }

    pub fn entries(&self) -> HashMap<String, Vec<u8>> {
        self.entries.lock().unwrap().clone()
    }

    pub fn stored_refresh_token(&self) -> Option<String> {
        let raw = self.raw_for_suffix("#primary")?;
        let value: serde_json::Value = serde_json::from_slice(&raw).ok()?;
        value.get("t")?.as_str().map(str::to_owned)
    }
}

impl SecretBackend for FakeKeyring {
    fn get_secret(&self, account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        Ok(self.entries.lock().unwrap().get(account).cloned())
    }

    fn set_secret(&self, account: &str, secret: &[u8]) -> Result<(), BackendError> {
        let count = self.write_count.fetch_add(1, Ordering::SeqCst) + 1;
        self.writes.lock().unwrap().push(
            account
                .rsplit_once('#')
                .map_or_else(|| account.to_owned(), |(_, suffix)| format!("#{suffix}")),
        );
        let failure = self.fail_at.lock().unwrap().clone();
        if let Some((at, error)) = failure
            && at == count
        {
            *self.fail_at.lock().unwrap() = None;
            return Err(error);
        }
        self.entries
            .lock()
            .unwrap()
            .insert(account.to_owned(), secret.to_vec());
        Ok(())
    }

    fn delete_secret(&self, account: &str) -> Result<(), BackendError> {
        self.entries.lock().unwrap().remove(account);
        Ok(())
    }
}

/// Options for one command run.
#[derive(Default)]
pub struct RunOptions {
    stdin: Option<String>,
    stdin_is_tty: bool,
    prompt: String,
    browser: Option<OpenBrowser>,
}

impl RunOptions {
    pub fn stdin(mut self, input: &str) -> Self {
        self.stdin = Some(input.to_owned());
        self.stdin_is_tty = false;
        self
    }

    pub fn stdin_is_tty(mut self, is_tty: bool) -> Self {
        self.stdin_is_tty = is_tty;
        self
    }

    pub fn prompt(mut self, secret: &str) -> Self {
        secret.clone_into(&mut self.prompt);
        self
    }
}

#[derive(Debug)]
pub struct Outcome {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

/// Runs commands against one temporary config folder and one fake keyring.
#[derive(Clone)]
pub struct Runner {
    dir: Arc<TempDir>,
    keyring: Arc<FakeKeyring>,
    server: Url,
}

impl Runner {
    pub fn new(server: &Url, keyring: Arc<FakeKeyring>) -> Self {
        Self {
            dir: Arc::new(TempDir::new().unwrap()),
            keyring,
            server: server.clone(),
        }
    }

    pub fn paths(&self) -> CliPaths {
        CliPaths::with_root(self.dir.path().to_path_buf())
    }

    pub async fn run(&self, command: CliCommand) -> Outcome {
        self.run_with(command, RunOptions::default()).await
    }

    pub async fn run_with(&self, command: CliCommand, options: RunOptions) -> Outcome {
        let stdout = Buffer::default();
        let stderr = Buffer::default();
        let prompt = options.prompt;
        let prompt_secret = Arc::new(move |_prompt: &str| Ok(SecretString::from(prompt.clone())));
        let browser = options
            .browser
            .unwrap_or_else(|| Arc::new(|_: &Url| Ok(())));
        let keyring: Arc<dyn SecretBackend> = self.keyring.clone();
        let mut env = CliEnv {
            stdout: Box::new(stdout.clone()),
            stderr: Box::new(stderr.clone()),
            stdin: options
                .stdin
                .map(|text| Box::new(Cursor::new(text)) as Box<dyn std::io::BufRead + Send>),
            stdin_is_tty: options.stdin_is_tty,
            stdout_is_tty: false,
            stderr_is_tty: false,
            axon_server: Some(canonical_url_string(&self.server)),
            no_color: None,
            colorterm: None,
            paths: self.paths(),
            http_options: test_options(),
            clock: Arc::new(SystemClock),
            prompt_secret,
            open_browser: browser,
            keyring,
            store_override: None,
            ansi_supported: true,
        };
        let status = execute(command, &mut env).await;
        let _ = env.flush();
        Outcome {
            status,
            stdout: stdout.text(),
            stderr: stderr.text(),
        }
    }
}

/// A running `TestApp` served on a loopback port, with the client that talks to it.
pub struct Served {
    pub app: TestApp,
    pub client: AxonClient,
    pub base: Url,
    task: JoinHandle<()>,
}

impl Drop for Served {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub async fn serve(pool: PgPool, options: TestOptions) -> Served {
    let app = TestApp::start(pool, options).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app.router.clone();
    let task = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    let base = Url::parse(&format!("http://{addr}")).unwrap();
    let client = AxonClient::new(base.clone(), &test_options()).unwrap();
    Served {
        app,
        client,
        base,
        task,
    }
}

pub fn prepare_sign_in(served: &Served, subject: &str, email: Option<&str>) {
    served.app.clock.set(OffsetDateTime::now_utc());
    let mut claims = json!({ "sub": subject, "name": subject });
    if let Some(email) = email {
        claims["email"] = json!(email);
        claims["email_verified"] = json!(true);
    }
    served.app.issuer.set_userinfo(subject, claims);
}

pub async fn signed_in(
    served: &Served,
    subject: &str,
    email: Option<&str>,
) -> Session<MemoryStore> {
    prepare_sign_in(served, subject, email);
    let oidc = OidcClient::discover(&served.client, ClientKind::Cli)
        .await
        .unwrap();
    let tokens = oidc
        .device(|code| {
            assert!(served.app.issuer.approve_device(&code.user_code, subject));
        })
        .await
        .unwrap();
    let session = Session::new(
        served.client.clone(),
        MemoryStore::default(),
        ClientKind::Cli,
    );
    session.sign_in_with_tokens(tokens).await.unwrap();
    session
}

/// Runs a login command while a fake browser approves the device code at `served`'s issuer.
pub async fn login_with_approval(
    served: &Served,
    runner: &Runner,
    subject: &str,
    command: CliCommand,
    options: RunOptions,
) -> Outcome {
    let (sender, receiver) = tokio::sync::oneshot::channel::<String>();
    let sender = Arc::new(Mutex::new(Some(sender)));
    let browser: OpenBrowser = Arc::new(move |url: &Url| {
        if let Some(sender) = sender.lock().unwrap().take() {
            let _ = sender.send(url.to_string());
        }
        Ok(())
    });
    let options = RunOptions {
        browser: Some(browser),
        ..options
    };
    let run = runner.run_with(command, options);
    let approve = async {
        let opened = receiver.await.expect("the browser hook was called");
        let url = Url::parse(&opened).unwrap();
        let code = url
            .query_pairs()
            .find_map(|(name, value)| (name == "user_code").then(|| value.into_owned()))
            .expect("the verification URL carries user_code");
        assert!(served.app.issuer.approve_device(&code, subject));
    };
    let (outcome, ()) = tokio::join!(run, approve);
    outcome
}
