//! A mock server and a client for it, and a capture of what a test logs, for the tests of this
//! crate and of the crates above it.

use std::io;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use tracing::Level;
use tracing::subscriber::DefaultGuard;
use tracing_subscriber::fmt::MakeWriter;
use wiremock::MockServer;

use crate::{BuildError, HttpClient, HttpOptions, RootSource};

/// Options with the platform certificate store, short timeouts and the user agent `axon-test`.
#[must_use]
pub fn test_options() -> HttpOptions {
    let mut options = HttpOptions::new(RootSource::Native, "axon-test");
    options.connect_timeout = Duration::from_secs(2);
    options.request_timeout = Duration::from_secs(5);
    options
}

/// A client built from `test_options`.
///
/// # Errors
///
/// Returns a `BuildError` when the client cannot be built.
pub fn test_client() -> Result<HttpClient, BuildError> {
    HttpClient::new(&test_options())
}

/// A started `wiremock` server and a client built from `test_options`.
///
/// # Errors
///
/// Returns a `BuildError` when the client cannot be built.
pub async fn mock_server() -> Result<(MockServer, HttpClient), BuildError> {
    let client = test_client()?;
    Ok((MockServer::start().await, client))
}

/// What the subscriber of [`capture_logs`] wrote, shared with the test that reads it.
#[derive(Clone, Debug, Default)]
pub struct LogBuffer(Arc<Mutex<Vec<u8>>>);

impl LogBuffer {
    /// Everything written so far, as text.
    #[must_use]
    pub fn text(&self) -> String {
        let bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

impl io::Write for LogBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for LogBuffer {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// A dispatcher that is registered for the life of the process, and never enabled.
///
/// While only one dispatcher is registered, `tracing` works out the interest of a callsite that a
/// thread reaches for the first time from that thread's own subscriber alone. A test thread
/// without a subscriber (most of them) would then cache `never` for a span or an event that
/// another thread's capture wants, and the line would lose its span or vanish. With this one
/// registered next to the capture's own there are always two, and every callsite is judged by all.
static ALWAYS_REGISTERED: OnceLock<tracing::Dispatch> = OnceLock::new();

/// Everything the current thread logs through `tracing`, at every level, until the guard is
/// dropped. On a current-thread runtime that is everything the test and its tasks log.
#[must_use]
pub fn capture_logs() -> (LogBuffer, DefaultGuard) {
    capture_logs_at(Level::TRACE)
}

/// Everything the current thread logs through `tracing` at `level` or above, until the guard is
/// dropped.
#[must_use]
pub fn capture_logs_at(level: Level) -> (LogBuffer, DefaultGuard) {
    ALWAYS_REGISTERED
        .get_or_init(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::new()));
    let buffer = LogBuffer::default();
    // No colors: the `ansi` feature of `tracing-subscriber`, which `axon-server` enables, turns them
    // on by default in any build that has both, and escape codes split the text the tests look for.
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(level)
        .with_ansi(false)
        .with_writer(buffer.clone())
        .finish();
    (buffer, tracing::subscriber::set_default(subscriber))
}

/// Hands the records of the `log` crate (which `reqwest` writes) to the subscriber of the thread
/// that writes them, so that a capture sees them too. The mock server, which logs whole requests,
/// is a test double and not what is under test, so its records are dropped. The first call installs
/// the bridge for the process; the others change nothing.
pub fn bridge_log_records() {
    // An error only says that a bridge, or another logger, is installed already.
    tracing_log::LogTracer::builder()
        .ignore_crate("wiremock")
        .init()
        .ok();
}
