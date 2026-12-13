//! A key source that answers from memory.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use jsonwebtoken::jwk::JwkSet;

use crate::oidc::{BoxFuture, JwksSource, OidcError};

/// A [`JwksSource`] that serves the set it was given, and can be told to fail or to hang.
pub struct StaticJwks {
    keys: Mutex<JwkSet>,
    fetches: AtomicUsize,
    failing: AtomicBool,
    hanging: AtomicBool,
}

impl StaticJwks {
    #[must_use]
    pub fn new(keys: JwkSet) -> Self {
        Self {
            keys: Mutex::new(keys),
            fetches: AtomicUsize::new(0),
            failing: AtomicBool::new(false),
            hanging: AtomicBool::new(false),
        }
    }

    /// Serves `keys` from now on.
    pub fn set(&self, keys: JwkSet) {
        *self.keys.lock().unwrap_or_else(PoisonError::into_inner) = keys;
    }

    /// How many fetches have been started, failed and unfinished ones included.
    #[must_use]
    pub fn fetches(&self) -> usize {
        self.fetches.load(Ordering::SeqCst)
    }

    /// Every later fetch is [`OidcError::Document`].
    pub fn fail_from_now(&self) {
        self.failing.store(true, Ordering::SeqCst);
    }

    /// Every later fetch never completes.
    pub fn hang_from_now(&self) {
        self.hanging.store(true, Ordering::SeqCst);
    }
}

impl JwksSource for StaticJwks {
    fn fetch(&self) -> BoxFuture<'_, Result<JwkSet, OidcError>> {
        Box::pin(async move {
            self.fetches.fetch_add(1, Ordering::SeqCst);
            if self.hanging.load(Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
            if self.failing.load(Ordering::SeqCst) {
                return Err(OidcError::Document);
            }
            Ok(self
                .keys
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone())
        })
    }
}
