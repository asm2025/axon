//! The task that keeps the principal cache in step with what any process changes.

use std::error::Error;
use std::sync::Arc;

use axon_data::user_changes::{UserChange, UserChanges};
use tokio::task::JoinHandle;
use tracing::{info, warn};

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
    /// Ends the task and waits for it, so that its [`UserChanges`] is dropped when this returns. Do
    /// so before [`PgPool::close`](sqlx::PgPool::close), which waits for the connection it holds.
    pub async fn stop(mut self) {
        self.task.abort();
        // It never returns, so this is the report of the abort.
        drop((&mut self.task).await);
    }
}

impl Drop for ListenerHandle {
    /// A task left behind would hold its connection of the pool for the life of the process.
    fn drop(&mut self) {
        self.task.abort();
    }
}
