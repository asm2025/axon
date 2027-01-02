//! Per-user limit on open gateway calls.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axon_core::UserId;
use axon_core::wire::ErrorCode;

use crate::error::ApiError;

/// How long a client waits after a call was refused for having too many open calls.
const CONCURRENCY_RETRY: Duration = Duration::from_secs(1);

/// Counts the open gateway calls of each user and refuses one over the limit.
#[derive(Clone, Debug)]
pub struct ConcurrencyTracker {
    open: Arc<Mutex<HashMap<UserId, usize>>>,
    limit: usize,
}

impl ConcurrencyTracker {
    /// A tracker that lets each user hold `limit` calls at once.
    #[must_use]
    pub fn new(limit: usize) -> Self {
        Self {
            open: Arc::new(Mutex::new(HashMap::new())),
            limit,
        }
    }

    /// Takes a place for `user`, or answers 429 `rate_limited` with `Retry-After: 1` when the user
    /// already holds `limit` calls.
    ///
    /// # Errors
    ///
    /// 429 `rate_limited` when the user is at the limit.
    pub fn acquire(&self, user: UserId) -> Result<CallGuard, ApiError> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let count = open.entry(user).or_insert(0);
        if *count >= self.limit {
            return Err(ApiError::new(ErrorCode::RateLimited).with_retry_after(CONCURRENCY_RETRY));
        }
        *count += 1;
        Ok(CallGuard {
            tracker: self.clone(),
            user,
        })
    }
}

/// One open call's place in its user's [`ConcurrencyTracker`]. Dropping it frees the place.
pub struct CallGuard {
    tracker: ConcurrencyTracker,
    user: UserId,
}

impl Drop for CallGuard {
    fn drop(&mut self) {
        let mut open = self
            .tracker
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = open.get_mut(&self.user) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                open.remove(&self.user);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use axon_core::wire::ErrorCode;
    use axon_core::{SystemIdGenerator, UserId};

    use super::*;

    fn user() -> UserId {
        UserId::generate(&SystemIdGenerator)
    }

    #[test]
    fn limit_enforcement_per_user_isolation_and_drop_release() {
        let tracker = ConcurrencyTracker::new(1);
        let bob = user();
        let carol = user();

        let first = tracker.acquire(bob).unwrap();
        let second = tracker.acquire(bob);
        assert!(second.is_err(), "a second call passed the limit");
        if let Err(error) = second {
            assert_eq!(error.status(), 429);
            assert_eq!(error.code(), ErrorCode::RateLimited);
        }

        // Another user is not limited.
        let other = tracker.acquire(carol).unwrap();

        // Dropping a guard frees the place.
        drop(first);
        let again = tracker.acquire(bob).unwrap();
        assert!(tracker.acquire(bob).is_err());

        drop(again);
        drop(other);
        let last = tracker.acquire(bob).unwrap();
        drop(last);
    }
}
