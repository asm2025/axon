//! The owner-only file session store used by `axon login --insecure-file-store` and by every
//! later command while that file exists.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use axon_client::{StoreError, StoredSession, TokenStore};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::store::lock::{FileLock, FileLockGuard, ensure_private_dir};

/// One server's session in an owner-only JSON file.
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
enum FileSession {
    ApiKey {
        key: String,
    },
    Oidc {
        issuer: String,
        access_token: String,
        #[serde(default)]
        expires_at: Option<i64>,
        #[serde(default)]
        refresh_token: Option<String>,
    },
}

impl FileSession {
    fn from_stored(session: &StoredSession) -> Self {
        match session {
            StoredSession::ApiKey { key } => Self::ApiKey {
                key: key.expose_secret().to_owned(),
            },
            StoredSession::Oidc {
                issuer,
                access_token,
                expires_at,
                refresh_token,
            } => Self::Oidc {
                issuer: issuer.clone(),
                access_token: access_token.expose_secret().to_owned(),
                expires_at: expires_at.map(OffsetDateTime::unix_timestamp),
                refresh_token: refresh_token
                    .as_ref()
                    .map(|token| token.expose_secret().to_owned()),
            },
        }
    }

    fn into_stored(self) -> Result<StoredSession, StoreError> {
        match self {
            Self::ApiKey { key } => Ok(StoredSession::ApiKey {
                key: SecretString::from(key),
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
                    issuer,
                    access_token: SecretString::from(access_token),
                    expires_at,
                    refresh_token: refresh_token.map(SecretString::from),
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
                format!("the session file is not valid JSON: {error}"),
            ))
        })?;
        session.into_stored().map(Some)
    }

    async fn save(&self, session: &StoredSession) -> Result<(), StoreError> {
        let bytes = serde_json::to_vec(&FileSession::from_stored(session))
            .map_err(|_| StoreError::new(io::Error::other("the session cannot be encoded")))?;
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || write_atomic(&path, &bytes))
            .await
            .map_err(|_| StoreError::new(io::Error::other("the session file task failed")))?
            .map_err(StoreError::new)
    }

    async fn clear(&self) -> Result<(), StoreError> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        })
        .await
        .map_err(|_| StoreError::new(io::Error::other("the session file task failed")))?
        .map_err(StoreError::new)
    }

    async fn lock(&self) -> Result<Self::Lock, StoreError> {
        self.lock.lock().await
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the session file has no parent",
        )
    })?;
    ensure_private_dir(parent)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "the session file has no name")
        })?;
    let temp = parent.join(format!(".{file_name}.{}.tmp", std::process::id()));
    let outcome = write_and_rename(&temp, path, bytes);
    if outcome.is_err() {
        let _ = fs::remove_file(&temp);
    }
    outcome
}

fn write_and_rename(temp: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;

        options.mode(0o600);
    }
    let mut file = options.open(temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, path)?;
    Ok(())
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
}
