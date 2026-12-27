//! Opening the session store for a command: the owner-only file, the OS keyring, or an in-memory
//! store for tests.

pub mod file;
pub mod keyring;
pub mod lock;

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use axon_client::{MemoryStore, StoreError, StoredSession, TokenStore, Url};

use self::file::InsecureFileStore;
use self::keyring::{BackendError, KeyringStore, SecretBackend, primary_account};
use self::lock::{FileLock, FileLockGuard};
use crate::config::{CliPaths, server_key};
use crate::error::CliError;

/// The concrete store a CLI command works over.
#[derive(Clone)]
pub enum CliStore {
    /// The two-entry OS keyring store.
    Keyring(KeyringStore),
    /// The owner-only file store.
    InsecureFile(InsecureFileStore),
    /// An in-memory store for tests.
    Memory(MemoryStore),
}

impl fmt::Debug for CliStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Keyring(_) => "Keyring(..)",
            Self::InsecureFile(_) => "InsecureFile(..)",
            Self::Memory(_) => "Memory(..)",
        })
    }
}

/// The lock guard of a [`CliStore`].
pub enum CliStoreLock {
    /// The file lock of a keyring or file store.
    File(FileLockGuard),
    /// The in-process lock of the memory store.
    Memory(<MemoryStore as TokenStore>::Lock),
}

impl TokenStore for CliStore {
    type Lock = CliStoreLock;

    async fn load(&self) -> Result<Option<StoredSession>, StoreError> {
        match self {
            Self::Keyring(store) => store.load().await,
            Self::InsecureFile(store) => store.load().await,
            Self::Memory(store) => store.load().await,
        }
    }

    async fn save(&self, session: &StoredSession) -> Result<(), StoreError> {
        match self {
            Self::Keyring(store) => store.save(session).await,
            Self::InsecureFile(store) => store.save(session).await,
            Self::Memory(store) => store.save(session).await,
        }
    }

    async fn clear(&self) -> Result<(), StoreError> {
        match self {
            Self::Keyring(store) => store.clear().await,
            Self::InsecureFile(store) => store.clear().await,
            Self::Memory(store) => store.clear().await,
        }
    }

    async fn lock(&self) -> Result<Self::Lock, StoreError> {
        match self {
            Self::Keyring(store) => store.lock().await.map(CliStoreLock::File),
            Self::InsecureFile(store) => store.lock().await.map(CliStoreLock::File),
            Self::Memory(store) => store.lock().await.map(CliStoreLock::Memory),
        }
    }
}

/// A store opened for a command, with the insecure file path to warn about when one was used.
#[derive(Debug)]
pub struct OpenedStore {
    /// The store to run the command over.
    pub store: CliStore,
    /// The insecure session file path, when the owner-only file store is in use.
    pub insecure_warning_path: Option<PathBuf>,
}

/// What a command needs the store for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorePurpose {
    /// Signing in: probes the keyring, or opens the insecure file when asked.
    Login {
        /// Whether `login --insecure-file-store` was given.
        insecure_file_store: bool,
    },
    /// Any command after login: uses an existing file, otherwise the keyring.
    Use,
}

/// The stores a logout starts with, kept separate so a keyring error never hides the file.
#[derive(Debug)]
pub struct LogoutStores {
    /// The file store, when its session file or a leftover of an interrupted save exists.
    pub file: Option<OpenedStore>,
    /// The keyring store, `None` when the OS has no keyring, or the error opening it.
    pub keyring: Result<Option<CliStore>, CliError>,
}

/// Opens the session store for `purpose`.
///
/// # Errors
///
/// Returns [`CliError::NoKeyring`] when `login` finds no keyring, [`CliError::KeyringLocked`]
/// when the keyring is locked, and other keyring errors as they happen.
pub async fn open_store(
    paths: &CliPaths,
    server_url: &Url,
    purpose: StorePurpose,
    backend: Arc<dyn SecretBackend>,
) -> Result<Option<OpenedStore>, CliError> {
    let hash = server_key(server_url);
    let file_path = paths.insecure_session_file(&hash);
    let lock_path = paths.lock_file(&hash);
    match purpose {
        StorePurpose::Login {
            insecure_file_store: true,
        } => {
            let store = InsecureFileStore::new(file_path.clone(), FileLock::new(lock_path));
            Ok(Some(OpenedStore {
                store: CliStore::InsecureFile(store),
                insecure_warning_path: Some(file_path),
            }))
        }
        StorePurpose::Login {
            insecure_file_store: false,
        } => {
            let probe_backend = Arc::clone(&backend);
            let probe_url = server_url.clone();
            let result = tokio::task::spawn_blocking(move || {
                keyring::probe(probe_backend.as_ref(), &probe_url)
            })
            .await
            .map_err(|_| CliError::Other(anyhow::anyhow!("the keyring probe task failed")))?;
            match result {
                Ok(()) => Ok(Some(keyring_opened(backend, server_url, lock_path))),
                Err(error) => Err(keyring_error_to_cli(error)),
            }
        }
        StorePurpose::Use => {
            if file_exists(file_path.clone()).await {
                let store = InsecureFileStore::new(file_path.clone(), FileLock::new(lock_path));
                return Ok(Some(OpenedStore {
                    store: CliStore::InsecureFile(store),
                    insecure_warning_path: Some(file_path),
                }));
            }
            let read_backend = Arc::clone(&backend);
            let account = primary_account(server_url);
            let read = tokio::task::spawn_blocking(move || read_backend.get_secret(&account))
                .await
                .map_err(|_| CliError::Other(anyhow::anyhow!("the keyring read task failed")))?;
            match read {
                Ok(Some(_)) => Ok(Some(keyring_opened(backend, server_url, lock_path))),
                Ok(None) | Err(BackendError::NoStorage) => Ok(None),
                Err(error) => Err(keyring_error_to_cli(error)),
            }
        }
    }
}

/// Opens both stores a logout needs, keeping a keyring error separate from the file store.
pub async fn open_all_for_logout(
    paths: &CliPaths,
    server_url: &Url,
    backend: Arc<dyn SecretBackend>,
) -> LogoutStores {
    let hash = server_key(server_url);
    let file_path = paths.insecure_session_file(&hash);
    let lock_path = paths.lock_file(&hash);
    let store = InsecureFileStore::new(file_path.clone(), FileLock::new(lock_path.clone()));
    let probe = store.clone();
    let has_files = tokio::task::spawn_blocking(move || probe.has_files())
        .await
        .unwrap_or(false);
    let file = has_files.then_some(OpenedStore {
        store: CliStore::InsecureFile(store),
        insecure_warning_path: Some(file_path),
    });
    let keyring = match open_keyring_for_logout(backend, server_url, &lock_path).await {
        Ok(store) => Ok(store.map(CliStore::Keyring)),
        Err(error) => Err(error),
    };
    LogoutStores { file, keyring }
}

async fn open_keyring_for_logout(
    backend: Arc<dyn SecretBackend>,
    server_url: &Url,
    lock_path: &std::path::Path,
) -> Result<Option<KeyringStore>, CliError> {
    let read_backend = Arc::clone(&backend);
    let account = primary_account(server_url);
    let read = tokio::task::spawn_blocking(move || read_backend.get_secret(&account))
        .await
        .map_err(|_| CliError::Other(anyhow::anyhow!("the keyring read task failed")))?;
    match read {
        Ok(_) => Ok(Some(KeyringStore::new(
            backend,
            server_url,
            FileLock::new(lock_path.to_path_buf()),
        ))),
        Err(BackendError::NoStorage) => Ok(None),
        Err(error) => Err(keyring_error_to_cli(error)),
    }
}

fn keyring_opened(
    backend: Arc<dyn SecretBackend>,
    server_url: &Url,
    lock_path: PathBuf,
) -> OpenedStore {
    OpenedStore {
        store: CliStore::Keyring(KeyringStore::new(
            backend,
            server_url,
            FileLock::new(lock_path),
        )),
        insecure_warning_path: None,
    }
}

fn keyring_error_to_cli(error: BackendError) -> CliError {
    match error {
        BackendError::NoStorage => CliError::NoKeyring,
        BackendError::Locked => CliError::KeyringLocked,
        BackendError::TooLong => CliError::Other(anyhow::anyhow!(
            "the keyring entry is too long; use `axon login --insecure-file-store` to keep a token that large"
        )),
        BackendError::Other(message) => {
            CliError::Other(anyhow::anyhow!("the keyring failed: {message}"))
        }
    }
}

async fn file_exists(path: PathBuf) -> bool {
    tokio::task::spawn_blocking(move || path.exists())
        .await
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axon_client::{StoredSession, TokenStore, Url};
    use secrecy::{ExposeSecret, SecretString};
    use tempfile::tempdir;

    use super::{CliStore, OpenedStore, StorePurpose, open_all_for_logout, open_store};
    use crate::config::{CliPaths, server_key};
    use crate::error::CliError;
    use crate::store::file::InsecureFileStore;
    use crate::store::keyring::{
        BackendError, FakeKeyring, KeyringStore, NoKeyringBackend, SecretBackend,
    };
    use crate::store::lock::FileLock;

    fn server_url() -> Url {
        Url::parse("https://axongw.local:44410").unwrap()
    }

    async fn seed_file(paths: &CliPaths, server: &Url, session: StoredSession) {
        let hash = server_key(server);
        let store = InsecureFileStore::new(
            paths.insecure_session_file(&hash),
            FileLock::new(paths.lock_file(&hash)),
        );
        store.save(&session).await.unwrap();
    }

    #[tokio::test]
    async fn open_store_refuses_login_without_insecure_flag_when_no_keyring() {
        let dir = tempdir().unwrap();
        let paths = CliPaths::with_root(dir.path().to_path_buf());
        let server = server_url();
        let backend: Arc<dyn SecretBackend> =
            Arc::new(NoKeyringBackend::new(BackendError::NoStorage));

        let error = open_store(
            &paths,
            &server,
            StorePurpose::Login {
                insecure_file_store: false,
            },
            backend,
        )
        .await
        .unwrap_err();

        assert!(matches!(error, CliError::NoKeyring), "{error:?}");
    }

    #[tokio::test]
    async fn probe_finds_a_locked_keyring_without_an_entry() {
        let dir = tempdir().unwrap();
        let paths = CliPaths::with_root(dir.path().to_path_buf());
        let server = server_url();
        let locked = Arc::new(FakeKeyring::new());
        locked.fail_writes_for_suffix("", BackendError::Locked);
        let backend: Arc<dyn SecretBackend> = locked.clone();

        let error = open_store(
            &paths,
            &server,
            StorePurpose::Login {
                insecure_file_store: false,
            },
            backend,
        )
        .await
        .unwrap_err();
        assert!(matches!(error, CliError::KeyringLocked), "{error:?}");

        let working = Arc::new(FakeKeyring::new());
        let backend: Arc<dyn SecretBackend> = working.clone();
        let opened = open_store(
            &paths,
            &server,
            StorePurpose::Login {
                insecure_file_store: false,
            },
            backend,
        )
        .await
        .unwrap()
        .expect("a keyring store");
        assert!(opened.insecure_warning_path.is_none());
        assert!(matches!(opened.store, CliStore::Keyring(_)));
        assert!(working.entries().is_empty());
    }

    #[tokio::test]
    async fn too_long_keyring_error_names_the_insecure_file_store() {
        let dir = tempdir().unwrap();
        let paths = CliPaths::with_root(dir.path().to_path_buf());
        let server = server_url();
        let backend: Arc<dyn SecretBackend> =
            Arc::new(NoKeyringBackend::new(BackendError::TooLong));

        let error = open_store(
            &paths,
            &server,
            StorePurpose::Login {
                insecure_file_store: false,
            },
            backend,
        )
        .await
        .unwrap_err();

        assert!(
            error
                .to_string()
                .contains("axon login --insecure-file-store"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn use_without_file_or_keyring_opens_nothing() {
        let dir = tempdir().unwrap();
        let paths = CliPaths::with_root(dir.path().to_path_buf());
        let server = server_url();
        let backend: Arc<dyn SecretBackend> =
            Arc::new(NoKeyringBackend::new(BackendError::NoStorage));

        let opened = open_store(&paths, &server, StorePurpose::Use, backend)
            .await
            .unwrap();
        assert!(opened.is_none());

        let empty = Arc::new(FakeKeyring::new());
        let backend: Arc<dyn SecretBackend> = empty;
        let opened = open_store(&paths, &server, StorePurpose::Use, backend)
            .await
            .unwrap();
        assert!(opened.is_none());
    }

    #[tokio::test]
    async fn logout_stores_keep_the_file_when_the_keyring_is_locked() {
        let dir = tempdir().unwrap();
        let paths = CliPaths::with_root(dir.path().to_path_buf());
        let server = server_url();
        seed_file(
            &paths,
            &server,
            StoredSession::ApiKey {
                key: SecretString::from("file-key"),
            },
        )
        .await;
        let backend: Arc<dyn SecretBackend> = Arc::new(NoKeyringBackend::new(BackendError::Locked));

        let stores = open_all_for_logout(&paths, &server, backend).await;

        assert!(matches!(
            stores.file,
            Some(OpenedStore {
                insecure_warning_path: Some(_),
                ..
            })
        ));
        assert!(
            matches!(stores.keyring, Err(CliError::KeyringLocked)),
            "{:?}",
            stores.keyring
        );
    }

    #[tokio::test]
    async fn locked_keyring_is_not_a_missing_keyring() {
        let dir = tempdir().unwrap();
        let paths = CliPaths::with_root(dir.path().to_path_buf());
        let server = server_url();
        let backend: Arc<dyn SecretBackend> = Arc::new(NoKeyringBackend::new(BackendError::Locked));

        let error = open_store(
            &paths,
            &server,
            StorePurpose::Login {
                insecure_file_store: false,
            },
            backend.clone(),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, CliError::KeyringLocked), "{error:?}");

        let error = open_store(&paths, &server, StorePurpose::Use, backend)
            .await
            .unwrap_err();
        assert!(matches!(error, CliError::KeyringLocked), "{error:?}");
        assert!(!paths.insecure_session_file(&server_key(&server)).exists());
    }

    #[tokio::test]
    async fn open_store_prefers_an_existing_file_and_warns_every_time() {
        let dir = tempdir().unwrap();
        let paths = CliPaths::with_root(dir.path().to_path_buf());
        let server = server_url();
        let hash = server_key(&server);
        let file_path = paths.insecure_session_file(&hash);
        seed_file(
            &paths,
            &server,
            StoredSession::ApiKey {
                key: SecretString::from("file-key"),
            },
        )
        .await;
        let fake = Arc::new(FakeKeyring::new());
        let keyring_store =
            KeyringStore::new(fake.clone(), &server, FileLock::new(paths.lock_file(&hash)));
        keyring_store
            .save(&StoredSession::ApiKey {
                key: SecretString::from("keyring-key"),
            })
            .await
            .unwrap();
        let backend: Arc<dyn SecretBackend> = fake;

        let opened = open_store(&paths, &server, StorePurpose::Use, backend.clone())
            .await
            .unwrap()
            .expect("the file store");
        assert_eq!(opened.insecure_warning_path, Some(file_path.clone()));
        assert!(matches!(&opened.store, CliStore::InsecureFile(_)));
        let Some(StoredSession::ApiKey { key }) = opened.store.load().await.unwrap() else {
            panic!("no file session");
        };
        assert_eq!(key.expose_secret(), "file-key");

        std::fs::remove_file(&file_path).unwrap();
        let opened = open_store(&paths, &server, StorePurpose::Use, backend)
            .await
            .unwrap()
            .expect("the keyring store");
        assert!(opened.insecure_warning_path.is_none());
        assert!(matches!(&opened.store, CliStore::Keyring(_)));
        let Some(StoredSession::ApiKey { key }) = opened.store.load().await.unwrap() else {
            panic!("no keyring session");
        };
        assert_eq!(key.expose_secret(), "keyring-key");
    }
}
