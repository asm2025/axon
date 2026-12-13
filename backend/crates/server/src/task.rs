//! A spawned task that cannot outlive its owner.

use tokio::task::JoinHandle;

/// A spawned task that is aborted when this is dropped, so that a boot that fails halfway, or a
/// shutdown that gives up, leaves nothing running.
pub(crate) struct Task<T>(pub(crate) JoinHandle<T>);

impl<T> Task<T> {
    pub(crate) fn spawn<F>(future: F) -> Self
    where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        Self(tokio::spawn(future))
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}
