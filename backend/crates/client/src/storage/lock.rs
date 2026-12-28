//! Refresh locks: an exclusive file lock and an in-process mutex.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::sync::{Mutex, OwnedMutexGuard};

use super::{RefreshLock, ensure_private_dir};
use crate::store::StoreError;

/// The path of one server's refresh lock file.
#[derive(Clone, Debug)]
pub struct FileLock {
    path: PathBuf,
}

impl FileLock {
    /// A lock on the file at `path`.
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Takes the exclusive lock, blocking a blocking thread until it is free. The lock is
    /// released when the returned guard drops.
    ///
    /// # Errors
    ///
    /// Returns a [`StoreError`] when the lock directory or file cannot be created or the lock
    /// cannot be taken.
    pub async fn lock(&self) -> Result<FileLockGuard, StoreError> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || lock_blocking(&path))
            .await
            .map_err(|_| StoreError::new(io::Error::other("the lock task failed")))?
            .map_err(StoreError::new)
    }
}

impl RefreshLock for FileLock {
    type Guard = FileLockGuard;

    async fn lock(&self) -> Result<Self::Guard, StoreError> {
        Self::lock(self).await
    }
}

/// Holds one exclusive file lock until it drops.
pub struct FileLockGuard(Option<File>);

impl Drop for FileLockGuard {
    fn drop(&mut self) {
        if let Some(file) = self.0.take() {
            let _ = file.unlock();
        }
    }
}

fn lock_blocking(path: &Path) -> io::Result<FileLockGuard> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "the lock file has no parent")
    })?;
    ensure_private_dir(parent)?;
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;

        options.mode(0o600);
    }
    let file = options.open(path)?;
    file.lock()?;
    Ok(FileLockGuard(Some(file)))
}

/// An in-process exclusive refresh lock.
#[derive(Clone, Debug, Default)]
pub struct InProcessLock {
    mutex: Arc<Mutex<()>>,
}

impl RefreshLock for InProcessLock {
    type Guard = OwnedMutexGuard<()>;

    async fn lock(&self) -> Result<Self::Guard, StoreError> {
        Ok(Arc::clone(&self.mutex).lock_owned().await)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tempfile::tempdir;

    use super::{FileLock, InProcessLock, RefreshLock};

    #[tokio::test]
    async fn file_lock_is_exclusive_across_handles() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("locks").join("server.lock");
        let first = FileLock::new(path.clone());
        let second = FileLock::new(path);

        let guard = first.lock().await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(50), second.lock())
                .await
                .is_err()
        );
        drop(guard);
        let guard = tokio::time::timeout(Duration::from_secs(1), second.lock())
            .await
            .unwrap()
            .unwrap();
        drop(guard);
    }

    #[tokio::test]
    async fn in_process_lock_is_exclusive() {
        let lock = InProcessLock::default();
        let guard = lock.lock().await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(50), lock.lock())
                .await
                .is_err()
        );
        drop(guard);
        assert!(
            tokio::time::timeout(Duration::from_secs(1), lock.lock())
                .await
                .is_ok()
        );
    }
}
