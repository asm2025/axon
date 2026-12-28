//! Shared two-entry session storage, server URL helpers and refresh locks.

mod codec;
mod lock;

use std::fmt;
use std::fs;
use std::future::Future;
use std::io;
use std::path::Path;

use crate::Url;
use crate::store::{StoreError, StoredSession, TokenStore};
use crate::url_rule::check_url;
use emixcrypto::{HashAlgorithm as _, Sha256Hash};

pub use lock::{FileLock, FileLockGuard, InProcessLock};

/// Why a server URL was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ServerUrlError {
    /// The text is not a URL.
    #[error("the server URL is not valid")]
    Invalid,
    /// The URL is not https or loopback, or carries credentials, a query or a fragment.
    #[error(
        "the server URL must use https, or http on a loopback host, with no credentials, query or fragment"
    )]
    Insecure,
}

/// Parses and canonicalizes a server URL: https, or http on a loopback host, with no credentials,
/// query or fragment, and without a trailing slash on its path.
///
/// # Errors
///
/// Returns [`ServerUrlError::Invalid`] when `raw` is not a URL, and [`ServerUrlError::Insecure`]
/// when it fails the client's URL rule.
pub fn canonical_server_url(raw: &str) -> Result<Url, ServerUrlError> {
    let mut url = Url::parse(raw).map_err(|_| ServerUrlError::Invalid)?;
    check_url(&url).map_err(|_| ServerUrlError::Insecure)?;
    let trimmed = url.path().trim_end_matches('/').to_owned();
    if !trimmed.is_empty() && trimmed != url.path() {
        url.set_path(&trimmed);
    }
    Ok(url)
}

/// `url` in the canonical text form used for config, keys and account names: the URL without a
/// trailing slash on its path.
#[must_use]
pub fn canonical_url_string(url: &Url) -> String {
    url.as_str().trim_end_matches('/').to_owned()
}

/// The lowercase hex SHA-256 of [`canonical_url_string`] of `url`.
#[must_use]
pub fn server_key(url: &Url) -> String {
    let canonical = canonical_url_string(url);
    // `Sha256Hash` over a string has no failure path; an error would be unreachable.
    Sha256Hash::new()
        .compute_hash_string(&canonical)
        .unwrap_or_default()
}

/// Creates `path` and its parents with owner-only permissions on Unix, and tightens an existing
/// directory to `0700` on Unix.
///
/// # Errors
///
/// Returns an I/O error when the directory cannot be created, is not a directory, or its
/// permissions cannot be set.
pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};

        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
        let metadata = fs::metadata(path)?;
        if !metadata.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the private path is not a directory",
            ));
        }
        if metadata.permissions().mode() & 0o777 != 0o700 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(path)
    }
}

/// Why a stored entry cannot be read or written. It holds no secret.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EntryError {
    /// The entry is not valid JSON.
    #[error("a stored session entry is not valid JSON (line {line}, column {column})")]
    Decode {
        /// The line of the JSON error.
        line: usize,
        /// The column of the JSON error.
        column: usize,
    },
    /// The entry uses a version this client does not know.
    #[error("a stored session entry has unknown version {0}")]
    Version(u64),
    /// The entry's kind is unknown.
    #[error("a stored session entry has an unknown kind")]
    Kind,
    /// The entry lacks a required field.
    #[error("a stored session entry is incomplete")]
    Incomplete,
    /// The entry cannot be encoded.
    #[error("a stored session entry cannot be encoded")]
    Encode,
    /// The token hash cannot be computed.
    #[error("the token hash cannot be computed")]
    Hash,
    /// The entry's expiry is not a valid timestamp.
    #[error("a stored session entry holds an invalid expiry")]
    Expiry,
}

/// The secret operations of a backend that keeps a session's two entries.
pub trait TwoEntryBackend: Send + Sync + 'static {
    /// Becomes the source of the `StoreError`, unchanged.
    type Error: std::error::Error + Send + Sync + 'static;

    /// Reads the secret of `key`, or `None` when there is no entry.
    ///
    /// # Errors
    ///
    /// Returns the backend's error when the secret cannot be read.
    fn get_secret(
        &self,
        key: &str,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, Self::Error>> + Send;

    /// Stores `value` under `key`.
    ///
    /// # Errors
    ///
    /// Returns the backend's error when the secret cannot be written.
    fn set_secret(
        &self,
        key: &str,
        value: &[u8],
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// Deletes the entry of `key`; a missing entry is not an error.
    ///
    /// # Errors
    ///
    /// Returns the backend's error when the entry cannot be deleted.
    fn delete_secret(&self, key: &str) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// An exclusive refresh lock.
pub trait RefreshLock: Send + Sync + 'static {
    /// The guard that holds the lock until it drops.
    type Guard: Send;

    /// Waits for the exclusive lock.
    ///
    /// # Errors
    ///
    /// Returns a [`StoreError`] when the lock cannot be taken.
    fn lock(&self) -> impl Future<Output = Result<Self::Guard, StoreError>> + Send;
}

/// One server's two-entry session in a backend, serialized by a refresh lock.
pub struct TwoEntryStore<B, L> {
    backend: B,
    primary: String,
    access: String,
    lock: L,
}

impl<B: Clone, L: Clone> Clone for TwoEntryStore<B, L> {
    fn clone(&self) -> Self {
        Self {
            backend: self.backend.clone(),
            primary: self.primary.clone(),
            access: self.access.clone(),
            lock: self.lock.clone(),
        }
    }
}

impl<B, L> fmt::Debug for TwoEntryStore<B, L> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TwoEntryStore").finish_non_exhaustive()
    }
}

impl<B: TwoEntryBackend, L: RefreshLock> TwoEntryStore<B, L> {
    /// A store whose keys are `<key_prefix>#primary` and `<key_prefix>#access`.
    #[must_use]
    pub fn new(backend: B, key_prefix: &str, lock: L) -> Self {
        Self {
            backend,
            primary: format!("{key_prefix}#primary"),
            access: format!("{key_prefix}#access"),
            lock,
        }
    }

    /// The primary entry key.
    #[must_use]
    pub fn primary_key(&self) -> &str {
        &self.primary
    }

    /// The access entry key.
    #[must_use]
    pub fn access_key(&self) -> &str {
        &self.access
    }
}

impl<B: TwoEntryBackend, L: RefreshLock> TokenStore for TwoEntryStore<B, L> {
    type Lock = L::Guard;

    async fn load(&self) -> Result<Option<StoredSession>, StoreError> {
        let Some(primary_bytes) = self
            .backend
            .get_secret(&self.primary)
            .await
            .map_err(StoreError::new)?
        else {
            return Ok(None);
        };
        match codec::parse_primary(&primary_bytes)? {
            codec::Primary::ApiKey { key } => Ok(Some(StoredSession::ApiKey { key })),
            codec::Primary::Oidc {
                issuer,
                refresh_token,
                expected_hash,
            } => {
                let access = match self
                    .backend
                    .get_secret(&self.access)
                    .await
                    .map_err(StoreError::new)?
                {
                    Some(bytes) => Some(codec::parse_access(&bytes)?),
                    None => None,
                };
                codec::complete_oidc(issuer, refresh_token, &expected_hash, access)
            }
        }
    }

    async fn save(&self, session: &StoredSession) -> Result<(), StoreError> {
        match session {
            StoredSession::ApiKey { key } => {
                let primary = codec::encode_api_key(key)?;
                self.backend
                    .set_secret(&self.primary, &primary)
                    .await
                    .map_err(StoreError::new)?;
                let deleted = self.backend.delete_secret(&self.access).await;
                if deleted.is_err() {
                    // A failed save must not leave the key behind.
                    let _ = self.backend.delete_secret(&self.primary).await;
                }
                deleted.map_err(StoreError::new)?;
            }
            StoredSession::Oidc {
                issuer,
                access_token,
                expires_at,
                refresh_token,
            } => {
                let (primary, access) =
                    codec::encode_oidc(issuer, access_token, *expires_at, refresh_token.as_ref())?;
                self.backend
                    .set_secret(&self.primary, &primary)
                    .await
                    .map_err(StoreError::new)?;
                let written = self.backend.set_secret(&self.access, &access).await;
                if written.is_err() {
                    // The entry still there belongs to the replaced session. Without it the new
                    // refresh token stays readable, so the caller can revoke it or refresh.
                    let _ = self.backend.delete_secret(&self.access).await;
                }
                written.map_err(StoreError::new)?;
            }
        }
        Ok(())
    }

    async fn clear(&self) -> Result<(), StoreError> {
        // The primary entry goes last: when a delete fails, the refresh token is still there for
        // the next sign-out to revoke.
        self.backend
            .delete_secret(&self.access)
            .await
            .map_err(StoreError::new)?;
        self.backend
            .delete_secret(&self.primary)
            .await
            .map_err(StoreError::new)
    }

    async fn lock(&self) -> Result<Self::Lock, StoreError> {
        self.lock.lock().await
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, VecDeque};
    use std::error::Error as StdError;
    use std::sync::{Arc, Mutex};

    use secrecy::{ExposeSecret, SecretString};
    use time::OffsetDateTime;

    use super::{
        EntryError, ServerUrlError, TwoEntryBackend, TwoEntryStore, canonical_server_url,
        canonical_url_string, server_key,
    };
    use crate::storage::InProcessLock;
    use crate::store::{StoredSession, TokenStore};

    #[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
    #[error("backend failed")]
    struct BackendFailure;

    #[derive(Clone, Default)]
    struct TestBackend {
        entries: Arc<Mutex<HashMap<String, Vec<u8>>>>,
        calls: Arc<Mutex<Vec<String>>>,
        fail_set: Arc<Mutex<VecDeque<String>>>,
        fail_delete: Arc<Mutex<VecDeque<String>>>,
        fail_get: Arc<Mutex<bool>>,
    }

    impl TestBackend {
        fn entry(&self, key: &str) -> Option<Vec<u8>> {
            self.entries.lock().unwrap().get(key).cloned()
        }

        fn set_entry(&self, key: &str, value: &str) {
            self.entries
                .lock()
                .unwrap()
                .insert(key.to_owned(), value.as_bytes().to_vec());
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }

        fn fail_next_set(&self, key: &str) {
            self.fail_set.lock().unwrap().push_back(key.to_owned());
        }

        fn fail_next_delete(&self, key: &str) {
            self.fail_delete.lock().unwrap().push_back(key.to_owned());
        }

        fn fail_gets(&self, fail: bool) {
            *self.fail_get.lock().unwrap() = fail;
        }
    }

    impl TwoEntryBackend for TestBackend {
        type Error = BackendFailure;

        async fn get_secret(&self, key: &str) -> Result<Option<Vec<u8>>, Self::Error> {
            tokio::task::yield_now().await;
            self.calls.lock().unwrap().push(format!("get {key}"));
            if *self.fail_get.lock().unwrap() {
                return Err(BackendFailure);
            }
            Ok(self.entry(key))
        }

        async fn set_secret(&self, key: &str, value: &[u8]) -> Result<(), Self::Error> {
            tokio::task::yield_now().await;
            self.calls.lock().unwrap().push(format!("set {key}"));
            let mut failures = self.fail_set.lock().unwrap();
            if failures.front().is_some_and(|failed| failed == key) {
                failures.pop_front();
                return Err(BackendFailure);
            }
            drop(failures);
            self.entries
                .lock()
                .unwrap()
                .insert(key.to_owned(), value.to_vec());
            Ok(())
        }

        async fn delete_secret(&self, key: &str) -> Result<(), Self::Error> {
            tokio::task::yield_now().await;
            self.calls.lock().unwrap().push(format!("delete {key}"));
            let mut failures = self.fail_delete.lock().unwrap();
            if failures.front().is_some_and(|failed| failed == key) {
                failures.pop_front();
                return Err(BackendFailure);
            }
            drop(failures);
            self.entries.lock().unwrap().remove(key);
            Ok(())
        }
    }

    const PREFIX: &str = "development#https://axongw.local:44410";
    const PRIMARY: &str = "development#https://axongw.local:44410#primary";
    const ACCESS: &str = "development#https://axongw.local:44410#access";
    const HASH: &str = "3f16bed7089f4653e5ef21bfd2824d7f3aaaecc7a598e7e89c580e1606a9cc52";

    fn store(backend: TestBackend) -> TwoEntryStore<TestBackend, InProcessLock> {
        TwoEntryStore::new(backend, PREFIX, InProcessLock::default())
    }

    fn oidc(access: &str, refresh: Option<&str>) -> StoredSession {
        StoredSession::Oidc {
            issuer: "https://idp.example".to_owned(),
            access_token: SecretString::from(access.to_owned()),
            expires_at: Some(OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(1_700_000_000)),
            refresh_token: refresh.map(|token| SecretString::from(token.to_owned())),
        }
    }

    #[test]
    fn canonical_server_url_trims_trailing_slash_and_rejects_insecure() {
        assert_eq!(
            canonical_server_url("not a url").unwrap_err(),
            ServerUrlError::Invalid
        );
        for raw in [
            "http://example.com",
            "https://user:pass@example.com",
            "https://example.com/?a=1",
            "https://example.com/#fragment",
        ] {
            assert_eq!(
                canonical_server_url(raw).unwrap_err(),
                ServerUrlError::Insecure,
                "{raw}"
            );
        }
        let url = canonical_server_url("https://AXONGW.LOCAL:44410/path/").unwrap();
        assert_eq!(
            canonical_url_string(&url),
            "https://axongw.local:44410/path"
        );
        assert_eq!(server_key(&url).len(), 64);
        assert_eq!(
            canonical_url_string(&canonical_server_url("http://127.0.0.1:8443/").unwrap()),
            "http://127.0.0.1:8443"
        );
    }

    #[tokio::test]
    async fn two_entry_store_round_trips_oidc_and_api_key_with_env_prefix() {
        let backend = TestBackend::default();
        let store = store(backend.clone());
        assert_eq!(store.primary_key(), PRIMARY);
        assert_eq!(store.access_key(), ACCESS);
        assert!(store.load().await.unwrap().is_none());

        store
            .save(&oidc("access-token", Some("refresh-token")))
            .await
            .unwrap();
        let Some(StoredSession::Oidc {
            issuer,
            access_token,
            expires_at,
            refresh_token,
        }) = store.load().await.unwrap()
        else {
            panic!("no OIDC session");
        };
        assert_eq!(issuer, "https://idp.example");
        assert_eq!(access_token.expose_secret(), "access-token");
        assert_eq!(
            expires_at,
            Some(OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(1_700_000_000))
        );
        assert_eq!(refresh_token.unwrap().expose_secret(), "refresh-token");

        store
            .save(&StoredSession::ApiKey {
                key: SecretString::from("local-key"),
            })
            .await
            .unwrap();
        let Some(StoredSession::ApiKey { key }) = store.load().await.unwrap() else {
            panic!("no API key session");
        };
        assert_eq!(key.expose_secret(), "local-key");
        assert!(backend.entry(ACCESS).is_none());
        assert!(backend.entry(PRIMARY).is_some());
    }

    #[tokio::test]
    async fn two_entry_store_reads_entries_written_by_the_cli_format() {
        let backend = TestBackend::default();
        backend.set_entry(
            PRIMARY,
            &format!(
                r#"{{"v":1,"k":"oidc","i":"https://idp.example","t":"refresh-token","a":"{HASH}"}}"#
            ),
        );
        backend.set_entry(
            ACCESS,
            r#"{"v":1,"i":"https://idp.example","t":"access-token","e":1700000000}"#,
        );
        let Some(StoredSession::Oidc {
            issuer,
            access_token,
            expires_at,
            refresh_token,
        }) = store(backend).load().await.unwrap()
        else {
            panic!("no OIDC session");
        };
        assert_eq!(issuer, "https://idp.example");
        assert_eq!(access_token.expose_secret(), "access-token");
        assert_eq!(
            expires_at,
            Some(OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(1_700_000_000))
        );
        assert_eq!(refresh_token.unwrap().expose_secret(), "refresh-token");
    }

    #[tokio::test]
    async fn two_entry_store_recovers_when_access_entry_missing_or_hash_mismatched() {
        let backend = TestBackend::default();
        backend.set_entry(
            PRIMARY,
            &format!(
                r#"{{"v":1,"k":"oidc","i":"https://idp.example","t":"refresh-token","a":"{HASH}"}}"#
            ),
        );
        let recovered = store(backend.clone()).load().await.unwrap().unwrap();
        let StoredSession::Oidc {
            access_token,
            expires_at,
            refresh_token,
            ..
        } = recovered
        else {
            panic!("not OIDC");
        };
        assert_eq!(access_token.expose_secret(), "");
        assert_eq!(expires_at, Some(OffsetDateTime::UNIX_EPOCH));
        assert_eq!(refresh_token.unwrap().expose_secret(), "refresh-token");

        backend.set_entry(
            ACCESS,
            r#"{"v":1,"i":"https://idp.example","t":"other-access","e":1700000000}"#,
        );
        let recovered = store(backend).load().await.unwrap().unwrap();
        assert!(matches!(
            recovered,
            StoredSession::Oidc {
                refresh_token: Some(_),
                ..
            }
        ));
    }

    #[tokio::test]
    async fn two_entry_store_reads_signed_out_when_issuers_differ() {
        let backend = TestBackend::default();
        backend.set_entry(
            PRIMARY,
            &format!(
                r#"{{"v":1,"k":"oidc","i":"https://idp.example","t":"refresh-token","a":"{HASH}"}}"#
            ),
        );
        backend.set_entry(
            ACCESS,
            r#"{"v":1,"i":"https://other.example","t":"access-token","e":1700000000}"#,
        );
        assert!(store(backend).load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn two_entry_store_writes_primary_first_and_clears_access_first() {
        let backend = TestBackend::default();
        let store = store(backend.clone());
        store
            .save(&oidc("access-token", Some("refresh-token")))
            .await
            .unwrap();
        assert_eq!(
            backend.calls(),
            vec![format!("set {PRIMARY}"), format!("set {ACCESS}"),]
        );
        backend.calls.lock().unwrap().clear();
        store.clear().await.unwrap();
        assert_eq!(
            backend.calls(),
            vec![format!("delete {ACCESS}"), format!("delete {PRIMARY}"),]
        );
    }

    #[tokio::test]
    async fn failed_access_write_removes_the_old_access_entry() {
        let backend = TestBackend::default();
        backend.set_entry(
            ACCESS,
            r#"{"v":1,"i":"https://old.example","t":"old","e":1}"#,
        );
        let store = store(backend.clone());
        backend.fail_next_set(ACCESS);
        let error = store
            .save(&oidc("access-token", Some("refresh-token")))
            .await
            .unwrap_err();
        assert!(error.source().is_some());
        assert!(backend.entry(ACCESS).is_none());
        assert!(backend.entry(PRIMARY).is_some());
    }

    #[tokio::test]
    async fn failed_access_delete_removes_a_new_api_key() {
        let backend = TestBackend::default();
        backend.set_entry(
            ACCESS,
            r#"{"v":1,"i":"https://old.example","t":"old","e":1}"#,
        );
        let store = store(backend.clone());
        backend.fail_next_delete(ACCESS);
        let error = store
            .save(&StoredSession::ApiKey {
                key: SecretString::from("local-key"),
            })
            .await
            .unwrap_err();
        assert!(error.source().is_some());
        assert!(backend.entry(PRIMARY).is_none());
    }

    #[tokio::test]
    async fn backend_error_is_the_store_error_source() {
        let backend = TestBackend::default();
        backend.fail_gets(true);
        let error = store(backend).load().await.unwrap_err();
        let source = error.source().expect("a source");
        assert!(source.downcast_ref::<BackendFailure>().is_some());
        assert!(
            error
                .source()
                .and_then(|source| source.downcast_ref::<EntryError>())
                .is_none()
        );
    }
}
