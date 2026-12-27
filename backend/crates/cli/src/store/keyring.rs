//! The two-entry keyring session store, the OS keyring backend, and the keyring probe.

use std::fmt;
use std::sync::Arc;

use axon_client::{StoreError, StoredSession, TokenStore, Url};
use emixcrypto::{HashAlgorithm as _, Sha256Hash};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::config::canonical_url_string;
use crate::store::lock::{FileLock, FileLockGuard};

/// The keyring service every axon entry lives under.
const SERVICE: &str = "axon";

/// The fixed text written and deleted to prove the keyring can be written.
const PROBE_TEXT: &[u8] = b"probe";

/// Why a keyring backend operation failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BackendError {
    /// The OS has no keyring service.
    #[error("no keyring storage is available")]
    NoStorage,
    /// The keyring is locked or has no default collection.
    #[error("the keyring is locked")]
    Locked,
    /// The entry is larger than the OS keyring allows.
    #[error(
        "the keyring entry is too long; use `axon login --insecure-file-store` to keep a token that large"
    )]
    TooLong,
    /// Any other backend failure.
    #[error("{0}")]
    Other(String),
}

/// The raw secret operations of a keyring backend.
pub trait SecretBackend: Send + Sync + 'static {
    /// Reads the secret of `account`, or `None` when there is no entry.
    ///
    /// # Errors
    ///
    /// Returns a [`BackendError`] when the backend cannot be read.
    fn get_secret(&self, account: &str) -> Result<Option<Vec<u8>>, BackendError>;
    /// Stores `secret` for `account`.
    ///
    /// # Errors
    ///
    /// Returns a [`BackendError`] when the backend cannot be written.
    fn set_secret(&self, account: &str, secret: &[u8]) -> Result<(), BackendError>;
    /// Deletes the entry of `account`; a missing entry is not an error.
    ///
    /// # Errors
    ///
    /// Returns a [`BackendError`] when the backend cannot be updated.
    fn delete_secret(&self, account: &str) -> Result<(), BackendError>;
}

/// The operating system's keyring through the `keyring` crate.
pub struct OsKeyringBackend;

impl SecretBackend for OsKeyringBackend {
    fn get_secret(&self, account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        let entry = keyring::Entry::new(SERVICE, account).map_err(map_keyring_error)?;
        match entry.get_secret() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(map_keyring_error(error)),
        }
    }

    fn set_secret(&self, account: &str, secret: &[u8]) -> Result<(), BackendError> {
        let entry = keyring::Entry::new(SERVICE, account).map_err(map_keyring_error)?;
        entry.set_secret(secret).map_err(map_keyring_error)
    }

    fn delete_secret(&self, account: &str) -> Result<(), BackendError> {
        let entry = keyring::Entry::new(SERVICE, account).map_err(map_keyring_error)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(map_keyring_error(error)),
        }
    }
}

/// Maps a `keyring` crate error to a [`BackendError`]. Callers turn `NoEntry` into `Ok(None)` or
/// `Ok(())` before they get here.
pub(crate) fn map_keyring_error(error: keyring::Error) -> BackendError {
    match error {
        keyring::Error::NoDefaultStore => BackendError::NoStorage,
        keyring::Error::NoStorageAccess(_) => BackendError::Locked,
        keyring::Error::TooLong(_, _) => BackendError::TooLong,
        other => BackendError::Other(other.to_string()),
    }
}

/// The primary entry account of `server_url`.
#[must_use]
pub fn primary_account(server_url: &Url) -> String {
    format!("{}#primary", canonical_url_string(server_url))
}

/// The access-token entry account of `server_url`.
#[must_use]
pub fn access_account(server_url: &Url) -> String {
    format!("{}#access", canonical_url_string(server_url))
}

/// Writes and deletes a probe entry to show the keyring can be written and is unlocked, and leaves
/// no entry behind.
///
/// # Errors
///
/// Returns the [`BackendError`] of the write or the delete.
pub fn probe(backend: &dyn SecretBackend, server_url: &Url) -> Result<(), BackendError> {
    let account = format!("{}#probe", canonical_url_string(server_url));
    backend.set_secret(&account, PROBE_TEXT)?;
    backend.delete_secret(&account)
}

/// One server's two-entry session in the OS keyring, serialized by a file lock.
#[derive(Clone)]
pub struct KeyringStore {
    backend: Arc<dyn SecretBackend>,
    primary: String,
    access: String,
    lock: FileLock,
}

impl KeyringStore {
    /// A store for `server_url` over `backend`, serialized by `lock`.
    #[must_use]
    pub fn new(backend: Arc<dyn SecretBackend>, server_url: &Url, lock: FileLock) -> Self {
        Self {
            backend,
            primary: primary_account(server_url),
            access: access_account(server_url),
            lock,
        }
    }
}

impl fmt::Debug for KeyringStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyringStore").finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error)]
enum StoreCause {
    #[error(
        "the keyring entry is too long; use `axon login --insecure-file-store` to keep a token that large"
    )]
    TooLong,
    #[error("the keyring is locked")]
    Locked,
    #[error("no keyring storage is available")]
    NoStorage,
    #[error("the keyring backend failed: {0}")]
    Backend(String),
    #[error("a keyring entry is not valid JSON (line {line}, column {column})")]
    Decode { line: usize, column: usize },
    #[error("a keyring entry has unknown version {0}")]
    Version(u64),
    #[error("a keyring entry has an unknown kind")]
    Kind,
    #[error("a keyring entry is incomplete")]
    Incomplete,
    #[error("a keyring entry cannot be encoded")]
    Encode,
    #[error("the token hash cannot be computed")]
    Hash,
    #[error("a keyring entry holds an invalid expiry")]
    Expiry,
    #[error("a keyring operation task failed")]
    Task,
}

impl From<BackendError> for StoreCause {
    fn from(error: BackendError) -> Self {
        match error {
            BackendError::NoStorage => Self::NoStorage,
            BackendError::Locked => Self::Locked,
            BackendError::TooLong => Self::TooLong,
            BackendError::Other(message) => Self::Backend(message),
        }
    }
}

#[derive(Serialize)]
struct ApiKeyPrimary<'a> {
    v: u8,
    k: &'static str,
    t: &'a str,
}

#[derive(Serialize)]
struct OidcPrimary<'a> {
    v: u8,
    k: &'static str,
    i: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    t: Option<&'a str>,
    a: &'a str,
}

#[derive(Serialize)]
struct AccessWrite<'a> {
    v: u8,
    i: &'a str,
    t: &'a str,
    e: Option<i64>,
}

#[derive(Deserialize)]
struct PrimaryRaw {
    v: u64,
    k: String,
    #[serde(default)]
    i: Option<String>,
    #[serde(default)]
    t: Option<String>,
    #[serde(default)]
    a: Option<String>,
}

#[derive(Deserialize)]
struct AccessRaw {
    v: u64,
    i: String,
    t: String,
    #[serde(default)]
    e: Option<i64>,
}

impl TokenStore for KeyringStore {
    type Lock = FileLockGuard;

    async fn load(&self) -> Result<Option<StoredSession>, StoreError> {
        let Some(primary_bytes) = get_secret(self.backend.clone(), self.primary.clone()).await?
        else {
            return Ok(None);
        };
        let primary: PrimaryRaw = serde_json::from_slice(&primary_bytes).map_err(|error| {
            store_error(StoreCause::Decode {
                line: error.line(),
                column: error.column(),
            })
        })?;
        if primary.v != 1 {
            return Err(store_error(StoreCause::Version(primary.v)));
        }
        match primary.k.as_str() {
            "api_key" => {
                let key = primary
                    .t
                    .ok_or_else(|| store_error(StoreCause::Incomplete))?;
                Ok(Some(StoredSession::ApiKey {
                    key: SecretString::from(key),
                }))
            }
            "oidc" => {
                let issuer = primary
                    .i
                    .ok_or_else(|| store_error(StoreCause::Incomplete))?;
                let expected_hash = primary
                    .a
                    .ok_or_else(|| store_error(StoreCause::Incomplete))?;
                let refresh_token = primary.t.map(SecretString::from);
                let Some(access_bytes) =
                    get_secret(self.backend.clone(), self.access.clone()).await?
                else {
                    return Ok(recovered(issuer, refresh_token));
                };
                let access: AccessRaw = serde_json::from_slice(&access_bytes).map_err(|error| {
                    store_error(StoreCause::Decode {
                        line: error.line(),
                        column: error.column(),
                    })
                })?;
                if access.v != 1 {
                    return Err(store_error(StoreCause::Version(access.v)));
                }
                if normalize_issuer(&access.i) != normalize_issuer(&issuer) {
                    return Ok(None);
                }
                let actual_hash = sha256_hex(&access.t)?;
                if actual_hash != expected_hash {
                    return Ok(recovered(issuer, refresh_token));
                }
                let expires_at = access
                    .e
                    .map(OffsetDateTime::from_unix_timestamp)
                    .transpose()
                    .map_err(|_| store_error(StoreCause::Expiry))?;
                Ok(Some(StoredSession::Oidc {
                    issuer,
                    access_token: SecretString::from(access.t),
                    expires_at,
                    refresh_token,
                }))
            }
            _ => Err(store_error(StoreCause::Kind)),
        }
    }

    async fn save(&self, session: &StoredSession) -> Result<(), StoreError> {
        match session {
            StoredSession::ApiKey { key } => {
                let primary = serde_json::to_vec(&ApiKeyPrimary {
                    v: 1,
                    k: "api_key",
                    t: key.expose_secret(),
                })
                .map_err(|_| store_error(StoreCause::Encode))?;
                set_secret(self.backend.clone(), self.primary.clone(), primary).await?;
                let deleted = delete_secret(self.backend.clone(), self.access.clone()).await;
                if deleted.is_err() {
                    // A failed save must not leave the key behind.
                    let _ = delete_secret(self.backend.clone(), self.primary.clone()).await;
                }
                deleted?;
            }
            StoredSession::Oidc {
                issuer,
                access_token,
                expires_at,
                refresh_token,
            } => {
                let hash = sha256_hex(access_token.expose_secret())?;
                let primary = serde_json::to_vec(&OidcPrimary {
                    v: 1,
                    k: "oidc",
                    i: issuer,
                    t: refresh_token.as_ref().map(ExposeSecret::expose_secret),
                    a: &hash,
                })
                .map_err(|_| store_error(StoreCause::Encode))?;
                let access = serde_json::to_vec(&AccessWrite {
                    v: 1,
                    i: issuer,
                    t: access_token.expose_secret(),
                    e: expires_at.map(OffsetDateTime::unix_timestamp),
                })
                .map_err(|_| store_error(StoreCause::Encode))?;
                set_secret(self.backend.clone(), self.primary.clone(), primary).await?;
                let written = set_secret(self.backend.clone(), self.access.clone(), access).await;
                if written.is_err() {
                    // The entry still there belongs to the replaced session. Without it the new
                    // refresh token stays readable, so the caller can revoke it or refresh.
                    let _ = delete_secret(self.backend.clone(), self.access.clone()).await;
                }
                written?;
            }
        }
        Ok(())
    }

    async fn clear(&self) -> Result<(), StoreError> {
        // The primary entry goes last: when a delete fails, the refresh token is still there for
        // the next sign-out to revoke.
        delete_secret(self.backend.clone(), self.access.clone()).await?;
        delete_secret(self.backend.clone(), self.primary.clone()).await
    }

    async fn lock(&self) -> Result<Self::Lock, StoreError> {
        self.lock.lock().await
    }
}

fn store_error(cause: StoreCause) -> StoreError {
    StoreError::new(cause)
}

fn normalize_issuer(issuer: &str) -> &str {
    issuer.strip_suffix('/').unwrap_or(issuer)
}

fn sha256_hex(text: &str) -> Result<String, StoreError> {
    Sha256Hash::new()
        .compute_hash_string(text)
        .map_err(|_| store_error(StoreCause::Hash))
}

fn recovered(issuer: String, refresh_token: Option<SecretString>) -> Option<StoredSession> {
    let refresh_token = refresh_token?;
    Some(StoredSession::Oidc {
        issuer,
        access_token: SecretString::from(""),
        expires_at: Some(OffsetDateTime::UNIX_EPOCH),
        refresh_token: Some(refresh_token),
    })
}

async fn get_secret(
    backend: Arc<dyn SecretBackend>,
    account: String,
) -> Result<Option<Vec<u8>>, StoreError> {
    tokio::task::spawn_blocking(move || backend.get_secret(&account))
        .await
        .map_err(|_| store_error(StoreCause::Task))?
        .map_err(|error| store_error(error.into()))
}

async fn set_secret(
    backend: Arc<dyn SecretBackend>,
    account: String,
    secret: Vec<u8>,
) -> Result<(), StoreError> {
    tokio::task::spawn_blocking(move || backend.set_secret(&account, &secret))
        .await
        .map_err(|_| store_error(StoreCause::Task))?
        .map_err(|error| store_error(error.into()))
}

async fn delete_secret(backend: Arc<dyn SecretBackend>, account: String) -> Result<(), StoreError> {
    tokio::task::spawn_blocking(move || backend.delete_secret(&account))
        .await
        .map_err(|_| store_error(StoreCause::Task))?
        .map_err(|error| store_error(error.into()))
}

#[cfg(test)]
pub(crate) struct FakeKeyring {
    entries: std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>,
    writes: std::sync::Mutex<Vec<String>>,
    deletes: std::sync::Mutex<Vec<String>>,
    write_count: std::sync::atomic::AtomicUsize,
    fail_at: std::sync::Mutex<Option<(usize, BackendError)>>,
    fail_suffix: std::sync::Mutex<Option<(String, BackendError)>>,
    fail_delete_suffix: std::sync::Mutex<Option<(String, BackendError)>>,
    cap: Option<usize>,
}

#[cfg(test)]
impl FakeKeyring {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn with_cap(cap: usize) -> Self {
        Self {
            cap: Some(cap),
            ..Self::default()
        }
    }

    pub(crate) fn fail_write_on(&self, offset: usize, error: BackendError) {
        let current = self.write_count.load(std::sync::atomic::Ordering::SeqCst);
        *self.lock_fail_at() = Some((current + offset, error));
    }

    pub(crate) fn fail_writes_for_suffix(&self, suffix: &str, error: BackendError) {
        *self
            .fail_suffix
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((suffix.to_owned(), error));
    }

    pub(crate) fn fail_deletes_for_suffix(&self, suffix: &str, error: BackendError) {
        *self
            .fail_delete_suffix
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((suffix.to_owned(), error));
    }

    pub(crate) fn allow_deletes(&self) {
        *self
            .fail_delete_suffix
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    pub(crate) fn raw(&self, account: &str) -> Option<Vec<u8>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(account)
            .cloned()
    }

    pub(crate) fn raw_for_suffix(&self, suffix: &str) -> Option<Vec<u8>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .find(|(account, _)| account.ends_with(suffix))
            .map(|(_, secret)| secret.clone())
    }

    pub(crate) fn set_raw(&self, account: &str, secret: &[u8]) {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(account.to_owned(), secret.to_vec());
    }

    pub(crate) fn entries(&self) -> std::collections::HashMap<String, Vec<u8>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn writes(&self) -> Vec<String> {
        self.writes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn deletes(&self) -> Vec<String> {
        self.deletes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn lock_fail_at(&self) -> std::sync::MutexGuard<'_, Option<(usize, BackendError)>> {
        self.fail_at
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
impl Default for FakeKeyring {
    fn default() -> Self {
        Self {
            entries: std::sync::Mutex::new(std::collections::HashMap::new()),
            writes: std::sync::Mutex::new(Vec::new()),
            deletes: std::sync::Mutex::new(Vec::new()),
            write_count: std::sync::atomic::AtomicUsize::new(0),
            fail_at: std::sync::Mutex::new(None),
            fail_suffix: std::sync::Mutex::new(None),
            fail_delete_suffix: std::sync::Mutex::new(None),
            cap: None,
        }
    }
}

#[cfg(test)]
impl SecretBackend for FakeKeyring {
    fn get_secret(&self, account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        Ok(self.raw(account))
    }

    fn set_secret(&self, account: &str, secret: &[u8]) -> Result<(), BackendError> {
        let count = self
            .write_count
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        self.writes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(account_suffix(account));
        if let Some((suffix, error)) = self
            .fail_suffix
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
            && account.ends_with(&suffix)
        {
            return Err(error);
        }
        let failure = self.lock_fail_at().clone();
        if let Some((at, error)) = failure
            && at == count
        {
            *self.lock_fail_at() = None;
            return Err(error);
        }
        if let Some(cap) = self.cap
            && secret.len() > cap
        {
            return Err(BackendError::TooLong);
        }
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(account.to_owned(), secret.to_vec());
        Ok(())
    }

    fn delete_secret(&self, account: &str) -> Result<(), BackendError> {
        self.deletes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(account_suffix(account));
        if let Some((suffix, error)) = self
            .fail_delete_suffix
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
            && account.ends_with(&suffix)
        {
            return Err(error);
        }
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(account);
        Ok(())
    }
}

#[cfg(test)]
fn account_suffix(account: &str) -> String {
    account
        .rsplit_once('#')
        .map_or_else(|| account.to_owned(), |(_, suffix)| format!("#{suffix}"))
}

#[cfg(test)]
pub(crate) struct NoKeyringBackend {
    error: BackendError,
}

#[cfg(test)]
impl NoKeyringBackend {
    pub(crate) fn new(error: BackendError) -> Self {
        Self { error }
    }
}

#[cfg(test)]
impl SecretBackend for NoKeyringBackend {
    fn get_secret(&self, _account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        Err(self.error.clone())
    }

    fn set_secret(&self, _account: &str, _secret: &[u8]) -> Result<(), BackendError> {
        Err(self.error.clone())
    }

    fn delete_secret(&self, _account: &str) -> Result<(), BackendError> {
        Err(self.error.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axon_client::{AxonClient, ClientKind, Session, StoredSession, TokenStore, Url};
    use axon_http::testkit::test_options;
    use secrecy::{ExposeSecret, SecretString};
    use serde_json::{Value, json};
    use tempfile::tempdir;
    use time::OffsetDateTime;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::{
        BackendError, FakeKeyring, KeyringStore, access_account, map_keyring_error, primary_account,
    };
    use crate::store::lock::FileLock;

    fn server_url() -> Url {
        Url::parse("https://axongw.local:44410").unwrap()
    }

    fn fixture() -> (tempfile::TempDir, Arc<FakeKeyring>, KeyringStore, Url) {
        fixture_with(FakeKeyring::new())
    }

    fn fixture_with(fake: FakeKeyring) -> (tempfile::TempDir, Arc<FakeKeyring>, KeyringStore, Url) {
        let dir = tempdir().unwrap();
        let fake = Arc::new(fake);
        let url = server_url();
        let store = KeyringStore::new(
            fake.clone(),
            &url,
            FileLock::new(dir.path().join("locks").join("server.lock")),
        );
        (dir, fake, store, url)
    }

    fn oidc(issuer: &str, access: &str, refresh: Option<&str>) -> StoredSession {
        StoredSession::Oidc {
            issuer: issuer.to_owned(),
            access_token: SecretString::from(access),
            expires_at: Some(OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(1_700_000_000)),
            refresh_token: refresh.map(SecretString::from),
        }
    }

    fn api_key(key: &str) -> StoredSession {
        StoredSession::ApiKey {
            key: SecretString::from(key),
        }
    }

    fn expect_oidc(
        session: StoredSession,
    ) -> (String, String, Option<OffsetDateTime>, Option<String>) {
        let StoredSession::Oidc {
            issuer,
            access_token,
            expires_at,
            refresh_token,
        } = session
        else {
            panic!("expected an OIDC session");
        };
        (
            issuer,
            access_token.expose_secret().to_owned(),
            expires_at,
            refresh_token.map(|token| token.expose_secret().to_owned()),
        )
    }

    #[tokio::test]
    async fn oidc_and_api_key_round_trip_with_issuer() {
        let (_dir, fake, store, url) = fixture();

        store
            .save(&oidc(
                "https://idp.example",
                "access-token",
                Some("refresh-token"),
            ))
            .await
            .unwrap();
        let loaded = store.load().await.unwrap().expect("an OIDC session");
        let (issuer, access, expires_at, refresh) = expect_oidc(loaded);
        assert_eq!(issuer, "https://idp.example");
        assert_eq!(access, "access-token");
        assert_eq!(
            expires_at,
            Some(OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(1_700_000_000))
        );
        assert_eq!(refresh.as_deref(), Some("refresh-token"));

        store.save(&api_key("local-key")).await.unwrap();
        let Some(StoredSession::ApiKey { key }) = store.load().await.unwrap() else {
            panic!("an API key session was not loaded");
        };
        assert_eq!(key.expose_secret(), "local-key");
        assert!(fake.raw(&access_account(&url)).is_none());
    }

    #[tokio::test]
    async fn entries_with_different_issuers_read_as_signed_out() {
        let (_dir, fake, store, url) = fixture();
        store
            .save(&oidc(
                "https://issuer-a.example",
                "access-token",
                Some("refresh-token"),
            ))
            .await
            .unwrap();

        fake.set_raw(
            &access_account(&url),
            br#"{"v":1,"i":"https://issuer-b.example","t":"access-token","e":null}"#,
        );

        assert!(store.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn write_order_puts_primary_first_and_clear_removes_it_last() {
        let (_dir, fake, store, _url) = fixture();

        store
            .save(&oidc(
                "https://idp.example",
                "access-token",
                Some("refresh-token"),
            ))
            .await
            .unwrap();
        assert_eq!(fake.writes(), ["#primary", "#access"]);

        store.clear().await.unwrap();
        assert_eq!(fake.deletes(), ["#access", "#primary"]);
    }

    #[tokio::test]
    async fn failed_clear_keeps_the_refresh_token_for_a_retry() {
        let (_dir, fake, store, _url) = fixture();
        store
            .save(&oidc("https://idp.example", "access", Some("refresh")))
            .await
            .unwrap();
        fake.fail_deletes_for_suffix("#access", BackendError::Locked);

        store.clear().await.unwrap_err();

        let kept = store.load().await.unwrap().expect("the session is kept");
        assert_eq!(expect_oidc(kept).3.as_deref(), Some("refresh"));
    }

    #[tokio::test]
    async fn store_left_between_writes_recovers_via_refresh() {
        let idp = MockServer::start().await;
        let idp_base = idp.uri();
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "issuer": idp_base,
                "token_endpoint": format!("{idp_base}/token"),
                "device_authorization_endpoint": format!("{idp_base}/device_authorization"),
                "authorization_endpoint": format!("{idp_base}/authorize"),
            })))
            .mount(&idp)
            .await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "access-2",
                "token_type": "Bearer",
                "expires_in": 300,
                "refresh_token": "refresh-2",
            })))
            .mount(&idp)
            .await;
        let api = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/auth/config"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "mode": "oidc",
                "web_url": "https://web.example",
                "oidc": {
                    "issuer": idp_base,
                    "audiences": ["axon-test"],
                    "scopes": ["openid", "profile", "email", "offline_access"],
                    "web_client_id": "axon-test-web",
                    "app_client_id": "axon-test-app",
                    "cli_client_id": "axon-test-cli",
                },
            })))
            .mount(&api)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "user": {
                    "id": "0190e8a0-0000-7000-8000-000000000001",
                    "display_name": "alice",
                    "email": null,
                    "email_verified": false,
                    "role": "member",
                    "status": "active",
                    "last_seen_at": null,
                    "created_at": "2026-01-01T00:00:00Z",
                },
                "teams": [],
                "account_url": null,
            })))
            .mount(&api)
            .await;

        let (_dir, fake, store, url) = fixture();
        fake.fail_write_on(2, BackendError::Other("the second write failed".to_owned()));
        store
            .save(&oidc(&idp_base, "access-1", Some("refresh-1")))
            .await
            .unwrap_err();
        assert!(fake.raw(&primary_account(&url)).is_some());
        assert!(fake.raw(&access_account(&url)).is_none());

        let Some(StoredSession::Oidc {
            issuer,
            access_token,
            expires_at,
            refresh_token,
        }) = store.load().await.unwrap()
        else {
            panic!("the partial store did not load as an expired OIDC session");
        };
        assert_eq!(issuer, idp_base);
        assert_eq!(access_token.expose_secret(), "");
        assert_eq!(expires_at, Some(OffsetDateTime::UNIX_EPOCH));
        assert_eq!(refresh_token.unwrap().expose_secret(), "refresh-1");

        let client = AxonClient::new(Url::parse(&api.uri()).unwrap(), &test_options()).unwrap();
        let session = Session::new(client, store, ClientKind::Cli);
        let me = session.me().await.unwrap();
        assert_eq!(me.user.display_name, "alice");
        let saved = session
            .store()
            .load()
            .await
            .unwrap()
            .expect("the refreshed session");
        let (_, access, _, refresh) = expect_oidc(saved);
        assert_eq!(access, "access-2");
        assert_eq!(refresh.as_deref(), Some("refresh-2"));
        assert_eq!(
            fake.writes(),
            ["#primary", "#access", "#primary", "#access"]
        );
    }

    #[tokio::test]
    async fn access_entry_of_another_sign_in_is_never_used() {
        let (_dir, fake, store, url) = fixture();
        store
            .save(&oidc("https://idp.example", "access-a", Some("refresh-a")))
            .await
            .unwrap();

        let stale = fake.raw(&access_account(&url)).unwrap();
        fake.fail_write_on(2, BackendError::Other("the access write failed".to_owned()));
        store
            .save(&oidc("https://idp.example", "access-b", Some("refresh-b")))
            .await
            .unwrap_err();
        // A crash between the writes leaves the earlier access entry in place.
        fake.set_raw(&access_account(&url), &stale);
        let Some(StoredSession::Oidc {
            access_token,
            expires_at,
            refresh_token,
            ..
        }) = store.load().await.unwrap()
        else {
            panic!("a partial sign-in did not load as expired");
        };
        assert_eq!(access_token.expose_secret(), "");
        assert_eq!(expires_at, Some(OffsetDateTime::UNIX_EPOCH));
        assert_eq!(refresh_token.unwrap().expose_secret(), "refresh-b");

        let (_dir, fake, store, url) = fixture();
        store
            .save(&oidc("https://idp.example", "access-a", Some("refresh-a")))
            .await
            .unwrap();
        let stale = fake.raw(&access_account(&url)).unwrap();
        fake.fail_write_on(2, BackendError::Other("the access write failed".to_owned()));
        store
            .save(&oidc("https://idp.example", "access-b", None))
            .await
            .unwrap_err();
        // A crash between the writes leaves the earlier access entry in place.
        fake.set_raw(&access_account(&url), &stale);
        assert!(store.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn corrupt_entry_is_an_error_that_clear_removes() {
        let (_dir, fake, store, url) = fixture();
        let primary = primary_account(&url);

        fake.set_raw(&primary, b"not json");
        assert!(store.load().await.is_err());
        store.clear().await.unwrap();
        assert!(store.load().await.unwrap().is_none());

        fake.set_raw(&primary, br#"{"v":2,"k":"api_key","t":"secret-token"}"#);
        let error = store.load().await.unwrap_err();
        assert!(!format!("{error:?}").contains("secret-token"));
        store.clear().await.unwrap();
        assert!(store.load().await.unwrap().is_none());
    }

    #[test]
    fn keyring_errors_map_to_backend_errors() {
        assert_eq!(
            map_keyring_error(keyring::Error::NoDefaultStore),
            BackendError::NoStorage
        );
        assert_eq!(
            map_keyring_error(keyring::Error::NoStorageAccess(Box::new(
                std::io::Error::other("locked")
            ))),
            BackendError::Locked
        );
        assert!(matches!(
            map_keyring_error(keyring::Error::PlatformFailure(Box::new(
                std::io::Error::other("broken")
            ))),
            BackendError::Other(_)
        ));
        assert_eq!(
            map_keyring_error(keyring::Error::TooLong("secret".to_owned(), 2560)),
            BackendError::TooLong
        );
    }

    #[tokio::test]
    async fn servers_are_isolated_by_url() {
        let dir = tempdir().unwrap();
        let fake = Arc::new(FakeKeyring::new());
        let first_url = Url::parse("https://first.example").unwrap();
        let second_url = Url::parse("https://second.example").unwrap();
        let first = KeyringStore::new(
            fake.clone(),
            &first_url,
            FileLock::new(dir.path().join("first.lock")),
        );
        let second = KeyringStore::new(
            fake.clone(),
            &second_url,
            FileLock::new(dir.path().join("second.lock")),
        );

        first.save(&api_key("first-key")).await.unwrap();
        second.save(&api_key("second-key")).await.unwrap();
        let Some(StoredSession::ApiKey { key }) = first.load().await.unwrap() else {
            panic!("no first session");
        };
        assert_eq!(key.expose_secret(), "first-key");
        let Some(StoredSession::ApiKey { key }) = second.load().await.unwrap() else {
            panic!("no second session");
        };
        assert_eq!(key.expose_secret(), "second-key");
        first.clear().await.unwrap();
        assert!(first.load().await.unwrap().is_none());
        assert!(second.load().await.unwrap().is_some());
    }

    #[tokio::test]
    async fn entries_are_utf8_and_an_oversized_one_is_reported() {
        let (_dir, fake, store, _url) = fixture_with(FakeKeyring::with_cap(2560));
        let big_access = "a".repeat(2000);
        let big_refresh = "r".repeat(2000);
        store
            .save(&StoredSession::Oidc {
                issuer: "https://idp.example".to_owned(),
                access_token: SecretString::from(big_access),
                expires_at: None,
                refresh_token: Some(SecretString::from(big_refresh)),
            })
            .await
            .unwrap();
        for suffix in ["#primary", "#access"] {
            let raw = fake.raw_for_suffix(suffix).expect("an entry");
            assert!(raw.len() < 2560, "{suffix}: {}", raw.len());
            let text = std::str::from_utf8(&raw).unwrap();
            serde_json::from_str::<Value>(text).unwrap();
        }

        let too_big = "secret-token-".repeat(200);
        let error = store
            .save(&StoredSession::Oidc {
                issuer: "https://idp.example".to_owned(),
                access_token: SecretString::from(too_big),
                expires_at: None,
                refresh_token: Some(SecretString::from("refresh")),
            })
            .await
            .unwrap_err();
        let source = std::error::Error::source(&error)
            .expect("a source")
            .to_string();
        assert!(source.contains("too long"), "{source}");
        assert!(
            source.contains("axon login --insecure-file-store"),
            "{source}"
        );
        for text in [error.to_string(), format!("{error:?}"), source] {
            assert!(!text.contains("secret-token-"), "{text}");
        }
    }

    #[tokio::test]
    async fn store_debug_and_errors_hide_secrets() {
        let (_dir, fake, store, url) = fixture();
        store
            .save(&oidc(
                "https://idp.example",
                "secret-access-token",
                Some("secret-refresh-token"),
            ))
            .await
            .unwrap();
        let debug = format!("{store:?}");
        assert!(!debug.contains("secret-access-token"), "{debug}");
        assert!(!debug.contains("secret-refresh-token"), "{debug}");
        assert!(debug.contains("KeyringStore"), "{debug}");

        fake.set_raw(&primary_account(&url), b"secret-refresh-token is not json");
        let error = store.load().await.unwrap_err();
        let source = std::error::Error::source(&error)
            .expect("a source")
            .to_string();
        for text in [error.to_string(), format!("{error:?}"), source] {
            assert!(!text.contains("secret-refresh-token"), "{text}");
            assert!(!text.contains("secret-access-token"), "{text}");
        }

        fake.set_raw(
            &primary_account(&url),
            br#"{"v":"secret-refresh-token","k":"api_key","t":"x"}"#,
        );
        let error = store.load().await.unwrap_err();
        let source = std::error::Error::source(&error)
            .expect("a source")
            .to_string();
        for text in [error.to_string(), format!("{error:?}"), source] {
            assert!(!text.contains("secret-refresh-token"), "{text}");
            assert!(!text.contains("secret-access-token"), "{text}");
        }
        let _ = api_key("secret-api-key");
    }
}
