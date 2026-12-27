//! The owner-only file session store used by `axon login --insecure-file-store` and by every
//! later command while that file exists.

use std::borrow::Cow;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use axon_client::{StoreError, StoredSession, TokenStore};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::config::{private_temps, write_private_atomic};
use crate::store::lock::{FileLock, FileLockGuard};

/// One server's session in an owner-only JSON file.
#[derive(Clone)]
pub struct InsecureFileStore {
    path: PathBuf,
    lock: FileLock,
}

impl InsecureFileStore {
    /// A store at `path`, serialized by `lock`.
    #[must_use]
    pub fn new(path: PathBuf, lock: FileLock) -> Self {
        Self { path, lock }
    }

    /// The session file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether the session file exists.
    #[must_use]
    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    /// Whether [`TokenStore::clear`] has anything to remove: the session file, or a temporary file
    /// that an interrupted save left behind with a session in it.
    #[must_use]
    pub fn has_files(&self) -> bool {
        self.exists() || private_temps(&self.path).is_ok_and(|temps| !temps.is_empty())
    }
}

/// Removes the temporary files that interrupted saves of `path` left behind. The caller holds the
/// store lock, so none of them belongs to a save in progress.
fn remove_leftovers(path: &Path) -> io::Result<()> {
    private_temps(path)?
        .iter()
        .try_for_each(|temp| remove_if_present(temp))
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

impl fmt::Debug for InsecureFileStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InsecureFileStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum FileSession<'a> {
    ApiKey {
        key: Cow<'a, str>,
    },
    Oidc {
        issuer: Cow<'a, str>,
        access_token: Cow<'a, str>,
        #[serde(default)]
        expires_at: Option<i64>,
        #[serde(default)]
        refresh_token: Option<Cow<'a, str>>,
    },
}

impl<'a> FileSession<'a> {
    /// Borrows the secrets of `session`, so encoding makes no other copy of them.
    fn from_stored(session: &'a StoredSession) -> Self {
        match session {
            StoredSession::ApiKey { key } => Self::ApiKey {
                key: Cow::Borrowed(key.expose_secret()),
            },
            StoredSession::Oidc {
                issuer,
                access_token,
                expires_at,
                refresh_token,
            } => Self::Oidc {
                issuer: Cow::Borrowed(issuer),
                access_token: Cow::Borrowed(access_token.expose_secret()),
                expires_at: expires_at.map(OffsetDateTime::unix_timestamp),
                refresh_token: refresh_token
                    .as_ref()
                    .map(|token| Cow::Borrowed(token.expose_secret())),
            },
        }
    }

    fn into_stored(self) -> Result<StoredSession, StoreError> {
        match self {
            Self::ApiKey { key } => Ok(StoredSession::ApiKey {
                key: SecretString::from(key.into_owned()),
            }),
            Self::Oidc {
                issuer,
                access_token,
                expires_at,
                refresh_token,
            } => {
                let expires_at = expires_at
                    .map(OffsetDateTime::from_unix_timestamp)
                    .transpose()
                    .map_err(|_| {
                        StoreError::new(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "the session file has an invalid expiry",
                        ))
                    })?;
                Ok(StoredSession::Oidc {
                    issuer: issuer.into_owned(),
                    access_token: SecretString::from(access_token.into_owned()),
                    expires_at,
                    refresh_token: refresh_token
                        .map(|token| SecretString::from(token.into_owned())),
                })
            }
        }
    }
}

impl TokenStore for InsecureFileStore {
    type Lock = FileLockGuard;

    async fn load(&self) -> Result<Option<StoredSession>, StoreError> {
        let path = self.path.clone();
        let bytes = tokio::task::spawn_blocking(move || match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        })
        .await
        .map_err(|_| StoreError::new(io::Error::other("the session file task failed")))?
        .map_err(StoreError::new)?;
        let Some(bytes) = bytes else {
            return Ok(None);
        };
        let session: FileSession = serde_json::from_slice(&bytes).map_err(|error| {
            StoreError::new(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "the session file is not valid JSON (line {}, column {})",
                    error.line(),
                    error.column()
                ),
            ))
        })?;
        session.into_stored().map(Some)
    }

    async fn save(&self, session: &StoredSession) -> Result<(), StoreError> {
        let bytes = serde_json::to_vec(&FileSession::from_stored(session))
            .map_err(|_| StoreError::new(io::Error::other("the session cannot be encoded")))?;
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            // Best effort: losing a rotated token would be worse than keeping an old file.
            let _ = remove_leftovers(&path);
            write_private_atomic(&path, &bytes)
        })
        .await
        .map_err(|_| StoreError::new(io::Error::other("the session file task failed")))?
        .map_err(StoreError::new)
    }

    async fn clear(&self) -> Result<(), StoreError> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            // Neither removal keeps the other from being tried.
            let leftovers = remove_leftovers(&path);
            remove_if_present(&path).and(leftovers)
        })
        .await
        .map_err(|_| StoreError::new(io::Error::other("the session file task failed")))?
        .map_err(StoreError::new)
    }

    async fn lock(&self) -> Result<Self::Lock, StoreError> {
        self.lock.lock().await
    }
}

#[cfg(test)]
mod tests {
    use axon_client::{StoredSession, TokenStore};
    use secrecy::{ExposeSecret, SecretString};
    use tempfile::tempdir;
    use time::OffsetDateTime;

    use super::InsecureFileStore;
    use crate::store::lock::FileLock;

    fn oidc(access: &str, refresh: &str) -> StoredSession {
        StoredSession::Oidc {
            issuer: "https://idp.example".to_owned(),
            access_token: SecretString::from(access),
            expires_at: Some(OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(1_700_000_000)),
            refresh_token: Some(SecretString::from(refresh)),
        }
    }

    #[tokio::test]
    async fn corrupt_session_file_error_hides_the_secret_value() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions").join("server.json");
        let lock = FileLock::new(dir.path().join("locks").join("server.lock"));
        let store = InsecureFileStore::new(path.clone(), lock);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            br#"{"kind":"oidc","issuer":"https://idp.example","access_token":"access","expires_at":"secret-file-token"}"#,
        )
        .unwrap();

        let error = store.load().await.unwrap_err();
        let source = std::error::Error::source(&error)
            .expect("a source")
            .to_string();
        for text in [error.to_string(), format!("{error:?}"), source] {
            assert!(!text.contains("secret-file-token"), "{text}");
        }
    }

    #[tokio::test]
    async fn insecure_file_store_round_trips_and_clears_file() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions").join("server.json");
        let lock = FileLock::new(dir.path().join("locks").join("server.lock"));
        let store = InsecureFileStore::new(path.clone(), lock);

        assert!(!store.exists());
        assert_eq!(store.path(), path.as_path());
        assert!(store.load().await.unwrap().is_none());

        store
            .save(&oidc("access-token", "refresh-token"))
            .await
            .unwrap();
        assert!(store.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;

            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let Some(StoredSession::Oidc {
            issuer,
            access_token,
            expires_at,
            refresh_token,
        }) = store.load().await.unwrap()
        else {
            panic!("an OIDC session was not stored");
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
            panic!("an API key session was not stored");
        };
        assert_eq!(key.expose_secret(), "local-key");

        store.clear().await.unwrap();
        assert!(!store.exists());
        assert!(store.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn save_and_clear_remove_the_leftovers_of_an_interrupted_save() {
        let dir = tempdir().unwrap();
        let sessions = dir.path().join("sessions");
        let path = sessions.join("server.json");
        let lock = FileLock::new(dir.path().join("locks").join("server.lock"));
        let store = InsecureFileStore::new(path.clone(), lock);
        std::fs::create_dir_all(&sessions).unwrap();
        let leftover = sessions.join(".server.json.4242.0.17.tmp");
        let other = sessions.join(".other.json.4242.0.17.tmp");
        std::fs::write(&other, b"another server").unwrap();

        std::fs::write(&leftover, b"secret").unwrap();
        store.save(&oidc("access", "refresh")).await.unwrap();
        assert!(!leftover.exists(), "save kept the leftover");

        std::fs::write(&leftover, b"secret").unwrap();
        store.clear().await.unwrap();
        assert!(!leftover.exists(), "clear kept the leftover");
        assert!(!path.exists());
        assert!(other.exists(), "another server's file was removed");
    }
}
