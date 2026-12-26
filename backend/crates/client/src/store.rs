//! The token store contract and the in-memory store.

use std::error::Error as StdError;
use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use secrecy::SecretString;
use time::OffsetDateTime;
use tokio::sync::{Mutex, OwnedMutexGuard};

/// The signed-in session kept in a [`TokenStore`].
///
/// `issuer` is the issuer that minted the OIDC tokens, without a trailing `/`; it binds the refresh
/// token to the identity provider that issued it. A stored session holds no ID token and no client
/// id. The secrets are [`SecretString`]s, and [`Debug`] prints only the variant, the issuer and the
/// expiry.
#[derive(Clone)]
pub enum StoredSession {
    /// A local API key, for a server in `api_key` mode.
    ApiKey {
        /// The local key.
        key: SecretString,
    },
    /// OIDC tokens from a sign-in against `issuer`.
    Oidc {
        /// The issuer that minted the tokens, without a trailing `/`.
        issuer: String,
        /// The access token sent as the bearer credential.
        access_token: SecretString,
        /// When the access token expires, when the identity provider said so.
        expires_at: Option<OffsetDateTime>,
        /// The refresh token, when the identity provider issued one.
        refresh_token: Option<SecretString>,
    },
}

impl fmt::Debug for StoredSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ApiKey { .. } => f.debug_struct("ApiKey").finish_non_exhaustive(),
            Self::Oidc {
                issuer, expires_at, ..
            } => f
                .debug_struct("Oidc")
                .field("issuer", issuer)
                .field("expires_at", expires_at)
                .finish_non_exhaustive(),
        }
    }
}

/// The failure of a token store operation. Its message is fixed text; the cause is a source.
#[derive(Clone, Debug)]
pub struct StoreError(Arc<dyn StdError + Send + Sync>);

impl StoreError {
    /// Wraps `error` as the cause.
    #[must_use]
    pub fn new(error: impl Into<Box<dyn StdError + Send + Sync>>) -> Self {
        Self(Arc::from(error.into()))
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the token store failed")
    }
}

impl StdError for StoreError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(self.0.as_ref())
    }
}

/// A store of the signed-in session, so it outlives one run and can be shared by processes.
///
/// Each store holds one [`StoredSession`], or none. The callers bring their own implementations:
/// the CLI keeps a keyring, and the app keeps its platform's secure storage. An implementation
/// keeps the stored session, and so the refresh token, in the operating system's secret store, and
/// keeps the refresh lock outside it (a file lock for the CLI and desktop, an in-process lock on
/// mobile), so the lock never hides or replaces the secrets. The CLI's owner-only file, which the
/// user has to ask for with `login --insecure-file-store`, is the one exception to the secret
/// store rule.
///
/// # Refreshing across processes
///
/// After the session takes [`lock`](TokenStore::lock), it calls [`load`](TokenStore::load) again
/// and holds the lock through the refresh grant and the save. An implementation backed by shared
/// storage must therefore make `load` see what another process saved while it held the lock: a
/// write must be visible to other processes before the lock is released (flushed and synced to a
/// file, for example), and a `load` must not serve a stale copy cached from before the lock was
/// taken.
pub trait TokenStore: Send + Sync + 'static {
    /// The guard that holds the exclusive refresh lock until it drops.
    type Lock: Send;

    /// Reads the stored session, or `None` when none is stored.
    ///
    /// # Errors
    ///
    /// Returns a [`StoreError`] when the storage cannot be read or decoded.
    fn load(&self) -> impl Future<Output = Result<Option<StoredSession>, StoreError>> + Send;

    /// Stores `session`, replacing any session already stored.
    ///
    /// # Errors
    ///
    /// Returns a [`StoreError`] when the session cannot be encoded or written.
    fn save(&self, session: &StoredSession) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Removes the stored session, if there is one.
    ///
    /// # Errors
    ///
    /// Returns a [`StoreError`] when the storage cannot be updated.
    fn clear(&self) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Waits for the exclusive refresh lock; it is released when the guard drops. The session
    /// holds it from the reload through the refresh grant to the save, so no other process
    /// refreshes at the same time, and drops it before it sends or retries the API request. A
    /// sign-in and a sign-out hold it too, so a refresh in flight cannot save its tokens over them.
    /// `load`, `save` and `clear` are called while the caller holds the lock and must not acquire
    /// it again (would self-deadlock).
    ///
    /// # Errors
    ///
    /// Returns a [`StoreError`] when the lock cannot be taken.
    fn lock(&self) -> impl Future<Output = Result<Self::Lock, StoreError>> + Send;
}

/// An in-memory token store. Its clones share one state, so two sessions over clones of one store
/// stand in for two processes sharing a store.
#[derive(Clone)]
pub struct MemoryStore {
    shared: Arc<Shared>,
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self {
            shared: Arc::new(Shared {
                session: Mutex::new(None),
                lock: Arc::new(Mutex::new(())),
                saves: AtomicUsize::new(0),
            }),
        }
    }
}

struct Shared {
    session: Mutex<Option<StoredSession>>,
    lock: Arc<Mutex<()>>,
    saves: AtomicUsize,
}

impl MemoryStore {
    /// The number of saves made through this store and its clones.
    #[must_use]
    pub fn saves(&self) -> usize {
        self.shared.saves.load(Ordering::Relaxed)
    }
}

impl TokenStore for MemoryStore {
    type Lock = OwnedMutexGuard<()>;

    async fn load(&self) -> Result<Option<StoredSession>, StoreError> {
        Ok(self.shared.session.lock().await.clone())
    }

    async fn save(&self, session: &StoredSession) -> Result<(), StoreError> {
        *self.shared.session.lock().await = Some(session.clone());
        self.shared.saves.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    async fn clear(&self) -> Result<(), StoreError> {
        *self.shared.session.lock().await = None;
        Ok(())
    }

    async fn lock(&self) -> Result<Self::Lock, StoreError> {
        Ok(Arc::clone(&self.shared.lock).lock_owned().await)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use secrecy::{ExposeSecret, SecretString};
    use time::OffsetDateTime;

    use super::{MemoryStore, StoredSession, TokenStore};

    fn api_key() -> StoredSession {
        StoredSession::ApiKey {
            key: SecretString::from("super-secret-key"),
        }
    }

    fn oidc() -> StoredSession {
        StoredSession::Oidc {
            issuer: "https://idp.example".to_owned(),
            access_token: SecretString::from("super-secret-access-token"),
            expires_at: Some(OffsetDateTime::UNIX_EPOCH),
            refresh_token: Some(SecretString::from("super-secret-refresh-token")),
        }
    }

    #[tokio::test]
    async fn memory_store_round_trips() {
        let store = MemoryStore::default();
        assert!(store.load().await.unwrap().is_none());

        store.save(&api_key()).await.unwrap();
        let Some(StoredSession::ApiKey { key }) = store.load().await.unwrap() else {
            panic!("an api key session was not stored");
        };
        assert_eq!(key.expose_secret(), "super-secret-key");

        store.save(&oidc()).await.unwrap();
        let Some(StoredSession::Oidc {
            issuer,
            access_token,
            expires_at,
            refresh_token,
        }) = store.load().await.unwrap()
        else {
            panic!("an oidc session was not stored");
        };
        assert_eq!(issuer, "https://idp.example");
        assert_eq!(access_token.expose_secret(), "super-secret-access-token");
        assert_eq!(expires_at, Some(OffsetDateTime::UNIX_EPOCH));
        assert_eq!(
            refresh_token.unwrap().expose_secret(),
            "super-secret-refresh-token"
        );
        assert_eq!(store.saves(), 2);

        store.clear().await.unwrap();
        assert!(store.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn clones_share_one_store() {
        let first = MemoryStore::default();
        let second = first.clone();

        first.save(&oidc()).await.unwrap();
        let loaded = second.load().await.unwrap();
        assert!(matches!(loaded, Some(StoredSession::Oidc { .. })));
        assert_eq!(second.saves(), 1);
    }

    #[tokio::test]
    async fn the_lock_is_exclusive() {
        let store = MemoryStore::default();
        let guard = store.lock().await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(50), store.lock())
                .await
                .is_err()
        );
        drop(guard);
        assert!(
            tokio::time::timeout(Duration::from_secs(1), store.lock())
                .await
                .is_ok()
        );
    }

    #[test]
    fn stored_session_debug_hides_secrets() {
        let oidc_debug = format!("{:?}", oidc());
        for secret in ["super-secret-access-token", "super-secret-refresh-token"] {
            assert!(!oidc_debug.contains(secret), "{oidc_debug}");
        }
        assert!(oidc_debug.contains("Oidc"), "{oidc_debug}");
        assert!(oidc_debug.contains("https://idp.example"), "{oidc_debug}");
        assert!(oidc_debug.contains("expires_at"), "{oidc_debug}");

        let api_key_debug = format!("{:?}", api_key());
        assert!(
            !api_key_debug.contains("super-secret-key"),
            "{api_key_debug}"
        );
        assert!(api_key_debug.contains("ApiKey"), "{api_key_debug}");
    }
}
