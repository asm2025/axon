//! The task that keeps the principal cache in step with what any process changes.

use std::error::Error;
use std::sync::Arc;

use axon_data::user_changes::{UserChange, UserChanges};
use tokio::task::{AbortHandle, JoinError, JoinHandle};
use tracing::{error, info, warn};

use crate::PrincipalCache;

/// Starts the task that hears `changes` and evicts each changed user from `cache`. A lost connection
/// clears the whole cache, as does an error, after which the task goes on and `changes` reconnects.
///
/// The task calls [`UserChanges::next`] alone, so that no other work abandons its probe or its
/// reconnection. It runs until the handle is stopped or dropped.
#[must_use]
pub fn spawn_listener(mut changes: UserChanges, cache: Arc<PrincipalCache>) -> ListenerHandle {
    let task = tokio::spawn(async move {
        loop {
            match changes.next().await {
                Ok(UserChange::Changed(id)) => cache.evict(id),
                Ok(UserChange::Reconnected) => {
                    cache.clear();
                    info!("user-change listener reconnected; principal cache cleared");
                }
                Err(error) => {
                    cache.clear();
                    warn!(
                        error = &error as &dyn Error,
                        "cannot hear user changes; principal cache cleared"
                    );
                }
            }
        }
    });
    ListenerHandle { task }
}

/// The running task of [`spawn_listener`]. Dropping it ends the task without waiting for it.
pub struct ListenerHandle {
    task: JoinHandle<()>,
}

impl ListenerHandle {
    /// Whether the task still runs. It never ends by itself, so `false` means it panicked: the
    /// cache then hears no change and keeps each principal up to `auth.principal_cache_ttl`.
    /// Readiness reports it.
    #[must_use]
    pub fn is_running(&self) -> bool {
        !self.task.is_finished()
    }

    /// A copy of the task's state that stays valid when the handle is stopped or dropped, for
    /// readiness to report [`ListenerWatch::is_running`] without owning the handle.
    #[must_use]
    pub fn watch(&self) -> ListenerWatch {
        ListenerWatch {
            task: self.task.abort_handle(),
        }
    }

    /// Ends the task and waits for it, so that its [`UserChanges`] is dropped when this returns. Do
    /// so before [`PgPool::close`](sqlx::PgPool::close), which waits for the connection it holds.
    pub async fn stop(mut self) {
        self.task.abort();
        // The task never returns by itself, so the result is the abort, unless it had panicked.
        report_end((&mut self.task).await);
    }
}

/// A view of the task of a [`ListenerHandle`]. It cannot stop the task, and it does not keep it
/// alive.
#[derive(Clone, Debug)]
pub struct ListenerWatch {
    task: AbortHandle,
}

impl ListenerWatch {
    /// Whether the task still runs: see [`ListenerHandle::is_running`].
    #[must_use]
    pub fn is_running(&self) -> bool {
        !self.task.is_finished()
    }
}

/// Logs how the task ended, unless it was cancelled, which is what `stop` asks for. A panic would
/// otherwise go unseen, and the cache would be left without anyone to evict from it.
fn report_end(result: Result<(), JoinError>) {
    if let Err(end) = result
        && !end.is_cancelled()
    {
        error!(
            error = &end as &dyn Error,
            "the user-change listener ended without being stopped; the principal cache is no longer \
             evicted by changes"
        );
    }
}

impl Drop for ListenerHandle {
    /// A task left behind would hold its connection of the pool for the life of the process.
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// What `report_end` logs for the end of `task`.
    async fn logged(task: JoinHandle<()>, abort: bool) -> String {
        let buffer = Buffer::default();
        let writer = buffer.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        if abort {
            task.abort();
        }
        let result = task.await;
        tracing::subscriber::with_default(subscriber, || report_end(result));
        let bytes = buffer.0.lock().unwrap().clone();
        String::from_utf8(bytes).unwrap()
    }

    #[tokio::test]
    async fn a_panicked_task_is_logged() {
        let task = tokio::spawn(async { panic!("listener test panic") });

        let log = logged(task, false).await;

        assert!(log.contains("ERROR"), "{log}");
        assert!(log.contains("ended without being stopped"), "{log}");
    }

    #[tokio::test]
    async fn a_panicked_task_is_not_running() {
        let handle = ListenerHandle {
            task: tokio::spawn(async { panic!("listener test panic") }),
        };
        let running = ListenerHandle {
            task: tokio::spawn(std::future::pending()),
        };

        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while handle.is_running() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();

        assert!(running.is_running());
        running.stop().await;
    }

    #[tokio::test]
    async fn a_stopped_task_is_not() {
        let task = tokio::spawn(std::future::pending());

        let log = logged(task, true).await;

        assert_eq!(log, "");
    }
}
