//! What the tests of several areas share.

use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axon_auth::testkit::auth_settings;
use axon_config::{AuthMode, BuildProfile, Environment, Settings, load};
use axon_data::worker_tasks::{self, TaskOutcome};
use axon_http::header::HeaderMap;
use axon_http::{HttpClient, Method, StatusCode, Url, read_text};
use axon_server::worker::{TaskReport, TaskSpec};
use axon_server::{Role, ServerConfig};
use serde_json::Value;
use sqlx::PgPool;
use tokio::time::{sleep, timeout};
use tracing::Level;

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
/// without a subscriber would then cache `never` for a span or an event that another thread's
/// capture wants. With this one registered next to the capture's own there are always two.
static ALWAYS_REGISTERED: OnceLock<tracing::Dispatch> = OnceLock::new();

/// Installs a subscriber at `TRACE` for the current thread, until the guard drops. Spawned tasks
/// are seen only on a current-thread runtime.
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

/// How the last run of the task `name` ended, when one has.
pub async fn last_outcome(pool: &PgPool, name: &str) -> Option<TaskOutcome> {
    let mut connection = pool.acquire().await.unwrap();
    worker_tasks::get(&mut connection, name)
        .await
        .unwrap()
        .and_then(|row| row.last_outcome)
}

/// Sets its flag when dropped: the future of a tick holds one, so the flag says that the tick was
/// dropped, as an aborted task's future is.
pub struct DropFlag(Arc<AtomicBool>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// A task whose tick never ends, and the flags that say it began and that its future was dropped.
pub fn never_ending(
    name: &'static str,
    interval: Duration,
) -> (TaskSpec, Arc<AtomicBool>, Arc<AtomicBool>) {
    let started = Arc::new(AtomicBool::new(false));
    let dropped = Arc::new(AtomicBool::new(false));
    let (began, gone) = (Arc::clone(&started), Arc::clone(&dropped));
    let task = TaskSpec {
        name,
        interval,
        run: Arc::new(move || {
            let (began, gone) = (Arc::clone(&began), Arc::clone(&gone));
            Box::pin(async move {
                let _flag = DropFlag(gone);
                began.store(true, Ordering::SeqCst);
                std::future::pending::<()>().await;
                Ok(TaskReport::default())
            })
        }),
    };
    (task, started, dropped)
}

/// Waits, for up to two seconds, until `flag` is set, and says whether it was.
pub async fn is_set_soon(flag: &AtomicBool) -> bool {
    timeout(Duration::from_secs(2), async {
        while !flag.load(Ordering::SeqCst) {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .is_ok()
}

/// The committed config directory.
const CONFIG_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../config");

/// The development settings of the committed config directory, with test credentials, both
/// listeners on `127.0.0.1` at a port the system chooses, and the auth settings of the test kit
/// (the local key `LOCAL_KEY` in `api_key` mode; `http://127.0.0.1:1`, where nothing listens, as
/// the issuer). `extra` are more `AXON__…` variables.
pub fn settings(mode: AuthMode, extra: &[(&str, &str)]) -> Settings {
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
        ("AXON__SERVER__API_BIND", "127.0.0.1:0"),
        ("AXON__SERVER__WORKER_BIND", "127.0.0.1:0"),
        ("AXON__HTTP__EXTRA_CA_FILES", ""),
        ("AXON__AUTH__OIDC__AUDIENCES", "axon-api"),
        ("AXON__AUTH__OIDC__WEB_CLIENT_ID", "axon-web"),
    ]
    .into_iter()
    .chain(extra.iter().copied())
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .collect();
    let mut settings = load(&vars, BuildProfile::Debug).unwrap().settings;
    settings.auth = auth_settings("http://127.0.0.1:1", mode).unwrap();
    settings
}

/// `settings` in `development` for `role`.
pub fn config(role: Role, settings: Settings) -> ServerConfig {
    ServerConfig {
        environment: Environment::Development,
        settings,
        role,
    }
}

/// A port nothing listens on: it was free a moment ago.
pub fn unused_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// What a request got back.
pub struct Answer {
    pub status: StatusCode,
    pub headers: HeaderMap,
    /// The JSON body; `Null` when it is empty or not JSON.
    pub body: Value,
}

/// `GET url`, with `bearer` as the credential.
pub async fn get(client: &HttpClient, url: &str, bearer: Option<&str>) -> Answer {
    get_with(client, url, bearer, &[]).await
}

/// `GET url` with more headers.
pub async fn get_with(
    client: &HttpClient,
    url: &str,
    bearer: Option<&str>,
    headers: &[(&str, &str)],
) -> Answer {
    let mut request = client.request(Method::GET, Url::parse(url).unwrap());
    if let Some(token) = bearer {
        request = request.bearer_auth(token);
    }
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = client.send(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let text = read_text(response).await.unwrap();
    Answer {
        status,
        headers,
        body: serde_json::from_str(&text).unwrap_or(Value::Null),
    }
}
