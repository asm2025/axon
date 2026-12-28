//! Test-only bridge construction: a custom HTTP client, timeouts and an in-memory storage backend.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use axon_client::storage::canonical_server_url;
use axon_client::{AxonClient, HttpOptions, RootSource};

use crate::api::AxonSession;
use crate::error::{ApiError, StorageError};
use crate::pending::{LOGOUT_TIMEOUT, SIGN_IN_TIMEOUT};
use crate::store::{BridgeBackend, build_store, platform_uses_file_lock};

pub use crate::store::TestBackend;

/// A shared in-memory storage backend for tests.
#[derive(Clone, Default)]
pub struct MemoryBackend {
    entries: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

impl MemoryBackend {
    /// An empty backend.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts `value` under `key`.
    pub fn insert(&self, key: &str, value: impl Into<Vec<u8>>) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_owned(), value.into());
    }

    /// Removes `key`.
    pub fn remove(&self, key: &str) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key);
    }

    /// Reads `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key)
            .cloned()
    }

    /// A snapshot of every entry.
    #[must_use]
    pub fn entries(&self) -> HashMap<String, Vec<u8>> {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Whether the backend is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl TestBackend for MemoryBackend {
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
        let key = key.to_owned();
        let value = value.to_vec();
        Box::pin(async move {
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

/// The options of a test bridge session.
pub struct TestSessionConfig {
    /// The app environment.
    pub env: String,
    /// The server URL.
    pub server_url: String,
    /// The support folder for lock files.
    pub support_dir: PathBuf,
    /// The storage backend.
    pub backend: Arc<dyn TestBackend>,
    /// The HTTP client options.
    pub http_options: HttpOptions,
    /// The desktop sign-in wait timeout.
    pub sign_in_timeout: std::time::Duration,
    /// The desktop sign-out wait timeout.
    pub logout_timeout: std::time::Duration,
    /// Whether binding the logout loopback listener must appear to fail.
    pub fail_logout_bind: bool,
}

impl TestSessionConfig {
    /// A configuration with the standard timeouts and native roots.
    #[must_use]
    pub fn new(
        env: &str,
        server_url: &str,
        support_dir: PathBuf,
        backend: Arc<dyn TestBackend>,
    ) -> Self {
        Self {
            env: env.to_owned(),
            server_url: server_url.to_owned(),
            support_dir,
            backend,
            http_options: HttpOptions::new(RootSource::Native, "axon-bridge-test"),
            sign_in_timeout: SIGN_IN_TIMEOUT,
            logout_timeout: LOGOUT_TIMEOUT,
            fail_logout_bind: false,
        }
    }
}

/// Builds a bridge session from `config`.
///
/// # Errors
///
/// Returns the URL or HTTP client construction error.
pub fn create_session(config: TestSessionConfig) -> Result<AxonSession, ApiError> {
    let url = canonical_server_url(&config.server_url)?;
    let client = AxonClient::new(url.clone(), &config.http_options)?;
    let backend = BridgeBackend::Test(config.backend);
    let store = build_store(
        &config.env,
        &url,
        &config.support_dir,
        backend,
        platform_uses_file_lock(),
    );
    Ok(AxonSession::new(
        client,
        store,
        config.sign_in_timeout,
        config.logout_timeout,
        config.fail_logout_bind,
    ))
}
