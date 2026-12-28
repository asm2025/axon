//! The bridge's token storage: Dart callbacks, the desktop storage lock, per-ENV key prefixes and
//! the platform refresh lock. Tests use a [`TestBackend`] instead of Dart callbacks.

#[cfg(any(test, feature = "testkit"))]
use std::future::Future;
use std::path::{Path, PathBuf};
#[cfg(any(test, feature = "testkit"))]
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

use axon_client::storage::{
    FileLock, FileLockGuard, InProcessLock, RefreshLock, TwoEntryBackend, TwoEntryStore,
    canonical_url_string, server_key,
};
use axon_client::{StoreError, Url};
use flutter_rust_bridge::DartFnFuture;
use tokio::sync::OwnedMutexGuard;

use crate::error::StorageError;

type GetCallback =
    Arc<dyn Fn(String) -> DartFnFuture<anyhow::Result<Option<String>>> + Send + Sync>;
type SetCallback = Arc<dyn Fn(String, String) -> DartFnFuture<anyhow::Result<()>> + Send + Sync>;
type DeleteCallback = Arc<dyn Fn(String) -> DartFnFuture<anyhow::Result<()>> + Send + Sync>;

/// The Dart-facing backend: every storage operation calls one Dart callback and maps an exception
/// to a fixed [`StorageError`], dropping the exception text.
#[derive(Clone)]
pub(crate) struct CallbackBackend {
    get: GetCallback,
    set: SetCallback,
    delete: DeleteCallback,
}

impl CallbackBackend {
    pub(crate) fn new(
        get: impl Fn(String) -> DartFnFuture<anyhow::Result<Option<String>>> + Send + Sync + 'static,
        set: impl Fn(String, String) -> DartFnFuture<anyhow::Result<()>> + Send + Sync + 'static,
        delete: impl Fn(String) -> DartFnFuture<anyhow::Result<()>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            get: Arc::new(get),
            set: Arc::new(set),
            delete: Arc::new(delete),
        }
    }
}

impl TwoEntryBackend for CallbackBackend {
    type Error = StorageError;

    async fn get_secret(&self, key: &str) -> Result<Option<Vec<u8>>, Self::Error> {
        let value = (self.get)(key.to_owned())
            .await
            .map_err(|_| StorageError::Get)?;
        Ok(value.map(String::into_bytes))
    }

    async fn set_secret(&self, key: &str, value: &[u8]) -> Result<(), Self::Error> {
        let text = std::str::from_utf8(value)
            .map_err(|_| StorageError::Encode)?
            .to_owned();
        (self.set)(key.to_owned(), text)
            .await
            .map_err(|_| StorageError::Set)
    }

    async fn delete_secret(&self, key: &str) -> Result<(), Self::Error> {
        (self.delete)(key.to_owned())
            .await
            .map_err(|_| StorageError::Delete)
    }
}

/// A test-only storage backend behind the `testkit` feature.
#[cfg(any(test, feature = "testkit"))]
pub type TestFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, StorageError>> + Send + 'a>>;

/// A test-only storage backend behind the `testkit` feature.
#[cfg(any(test, feature = "testkit"))]
pub trait TestBackend: Send + Sync + 'static {
    /// Reads the secret of `key`.
    fn get_secret<'a>(&'a self, key: &'a str) -> TestFuture<'a, Option<Vec<u8>>>;

    /// Stores `value` under `key`.
    fn set_secret<'a>(&'a self, key: &'a str, value: &'a [u8]) -> TestFuture<'a, ()>;

    /// Deletes the entry of `key`.
    fn delete_secret<'a>(&'a self, key: &'a str) -> TestFuture<'a, ()>;
}

/// The backend the bridge store works over.
pub(crate) enum BridgeBackend {
    Dart(CallbackBackend),
    #[cfg(any(test, feature = "testkit"))]
    Test(Arc<dyn TestBackend>),
}

impl TwoEntryBackend for BridgeBackend {
    type Error = StorageError;

    async fn get_secret(&self, key: &str) -> Result<Option<Vec<u8>>, Self::Error> {
        match self {
            Self::Dart(backend) => backend.get_secret(key).await,
            #[cfg(any(test, feature = "testkit"))]
            Self::Test(backend) => backend.get_secret(key).await,
        }
    }

    async fn set_secret(&self, key: &str, value: &[u8]) -> Result<(), Self::Error> {
        match self {
            Self::Dart(backend) => backend.set_secret(key, value).await,
            #[cfg(any(test, feature = "testkit"))]
            Self::Test(backend) => backend.set_secret(key, value).await,
        }
    }

    async fn delete_secret(&self, key: &str) -> Result<(), Self::Error> {
        match self {
            Self::Dart(backend) => backend.delete_secret(key).await,
            #[cfg(any(test, feature = "testkit"))]
            Self::Test(backend) => backend.delete_secret(key).await,
        }
    }
}

/// Wraps one storage callback with the app-wide desktop storage lock.
pub(crate) struct LockedBackend<B> {
    inner: B,
    storage_lock: Option<FileLock>,
}

impl<B> LockedBackend<B> {
    pub(crate) fn new(inner: B, storage_lock: Option<FileLock>) -> Self {
        Self {
            inner,
            storage_lock,
        }
    }

    async fn take_storage_lock(&self) -> Result<Option<FileLockGuard>, StorageError> {
        match &self.storage_lock {
            Some(lock) => Ok(Some(lock.lock().await.map_err(|_| StorageError::Lock)?)),
            None => Ok(None),
        }
    }
}

impl<B: TwoEntryBackend<Error = StorageError>> TwoEntryBackend for LockedBackend<B> {
    type Error = StorageError;

    async fn get_secret(&self, key: &str) -> Result<Option<Vec<u8>>, Self::Error> {
        let _guard = self.take_storage_lock().await?;
        self.inner.get_secret(key).await
    }

    async fn set_secret(&self, key: &str, value: &[u8]) -> Result<(), Self::Error> {
        let _guard = self.take_storage_lock().await?;
        self.inner.set_secret(key, value).await
    }

    async fn delete_secret(&self, key: &str) -> Result<(), Self::Error> {
        let _guard = self.take_storage_lock().await?;
        self.inner.delete_secret(key).await
    }
}

/// The refresh lock of a bridge session: a file lock on desktop and an in-process lock on mobile.
#[derive(Clone)]
pub(crate) enum BridgeLock {
    File(FileLock),
    InProcess(InProcessLock),
}

/// The guard of a [`BridgeLock`].
#[expect(dead_code, reason = "the guard holds the lock until it drops")]
pub(crate) enum BridgeLockGuard {
    File(FileLockGuard),
    InProcess(OwnedMutexGuard<()>),
}

impl RefreshLock for BridgeLock {
    type Guard = BridgeLockGuard;

    async fn lock(&self) -> Result<Self::Guard, StoreError> {
        match self {
            Self::File(lock) => lock.lock().await.map(BridgeLockGuard::File),
            Self::InProcess(lock) => RefreshLock::lock(lock)
                .await
                .map(BridgeLockGuard::InProcess),
        }
    }
}

/// The token store a bridge session uses.
pub(crate) type AppStore = TwoEntryStore<LockedBackend<BridgeBackend>, BridgeLock>;

/// The storage key prefix of `env` and `url`: `<env>#<canonical_url>`.
pub(crate) fn key_prefix(env: &str, url: &Url) -> String {
    format!("{env}#{}", canonical_url_string(url))
}

/// The refresh lock path of `env` and `url` under `support_dir`.
pub(crate) fn refresh_lock_path(support_dir: &Path, env: &str, url: &Url) -> PathBuf {
    support_dir.join(format!("{env}-{}.lock", server_key(url)))
}

/// The app-wide storage lock path under `support_dir`.
pub(crate) fn storage_lock_path(support_dir: &Path) -> PathBuf {
    support_dir.join("secure-storage.lock")
}

fn process_lock() -> InProcessLock {
    static LOCK: OnceLock<InProcessLock> = OnceLock::new();
    LOCK.get_or_init(InProcessLock::default).clone()
}

/// Whether this platform serializes the refresh lock through a file (desktop) rather than an
/// in-process lock (Android and iOS).
pub(crate) const fn platform_uses_file_lock() -> bool {
    !cfg!(any(target_os = "android", target_os = "ios"))
}

/// Builds the store of one session.
pub(crate) fn build_store(
    env: &str,
    url: &Url,
    support_dir: &Path,
    backend: BridgeBackend,
    use_file_lock: bool,
) -> AppStore {
    let storage_lock = use_file_lock.then(|| FileLock::new(storage_lock_path(support_dir)));
    let backend = LockedBackend::new(backend, storage_lock);
    let lock = if use_file_lock {
        BridgeLock::File(FileLock::new(refresh_lock_path(support_dir, env, url)))
    } else {
        BridgeLock::InProcess(process_lock())
    };
    TwoEntryStore::new(backend, &key_prefix(env, url), lock)
}
