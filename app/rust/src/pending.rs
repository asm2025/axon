//! Pending desktop waits and mobile sign-in/sign-out state, keyed by a `UUIDv7` pending id.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axon_client::{EndSession, LoopbackReceiver, OidcClient, PkcePending};
use tokio::sync::oneshot;
use uuid::Uuid;

/// How long a desktop sign-in waits for the browser callback.
pub(crate) const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(600);
/// How long a desktop sign-out waits for the browser callback.
pub(crate) const LOGOUT_TIMEOUT: Duration = Duration::from_secs(120);

pub(crate) struct DesktopAuth {
    pub(crate) receiver: LoopbackReceiver,
    pub(crate) pending: PkcePending,
    pub(crate) oidc: OidcClient,
}

pub(crate) struct DesktopLogout {
    pub(crate) receiver: LoopbackReceiver,
    pub(crate) end_session: EndSession,
}

pub(crate) struct MobileAuth {
    pub(crate) pending: PkcePending,
    pub(crate) oidc: OidcClient,
}

struct AuthEntry {
    _cancel: oneshot::Sender<()>,
    parts: Option<(oneshot::Receiver<()>, DesktopAuth)>,
}

struct LogoutEntry {
    _cancel: oneshot::Sender<()>,
    parts: Option<(oneshot::Receiver<()>, DesktopLogout)>,
}

/// The pending operations of one bridge session.
#[derive(Default)]
pub(crate) struct Pending {
    auth: Mutex<HashMap<Uuid, AuthEntry>>,
    logout: Mutex<HashMap<Uuid, LogoutEntry>>,
    mobile_auth: Mutex<HashMap<Uuid, MobileAuth>>,
    mobile_logout: Mutex<HashMap<Uuid, EndSession>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Pending {
    pub(crate) fn insert_desktop_auth(&self, parts: DesktopAuth) -> Uuid {
        let id = Uuid::now_v7();
        let (cancel, receiver) = oneshot::channel();
        lock(&self.auth).insert(
            id,
            AuthEntry {
                _cancel: cancel,
                parts: Some((receiver, parts)),
            },
        );
        id
    }

    pub(crate) fn insert_desktop_logout(&self, parts: DesktopLogout) -> Uuid {
        let id = Uuid::now_v7();
        let (cancel, receiver) = oneshot::channel();
        lock(&self.logout).insert(
            id,
            LogoutEntry {
                _cancel: cancel,
                parts: Some((receiver, parts)),
            },
        );
        id
    }

    pub(crate) fn insert_mobile_auth(&self, parts: MobileAuth) -> Uuid {
        let id = Uuid::now_v7();
        lock(&self.mobile_auth).insert(id, parts);
        id
    }

    pub(crate) fn insert_mobile_logout(&self, end_session: EndSession) -> Uuid {
        let id = Uuid::now_v7();
        lock(&self.mobile_logout).insert(id, end_session);
        id
    }

    pub(crate) fn take_desktop_auth(
        &self,
        id: Uuid,
    ) -> Option<(oneshot::Receiver<()>, DesktopAuth)> {
        lock(&self.auth).get_mut(&id)?.parts.take()
    }

    pub(crate) fn finish_desktop_auth(&self, id: Uuid) {
        lock(&self.auth).remove(&id);
    }

    pub(crate) fn cancel_desktop_auth(&self, id: Uuid) -> bool {
        lock(&self.auth).remove(&id).is_some()
    }

    pub(crate) fn take_desktop_logout(
        &self,
        id: Uuid,
    ) -> Option<(oneshot::Receiver<()>, DesktopLogout)> {
        lock(&self.logout).get_mut(&id)?.parts.take()
    }

    pub(crate) fn finish_desktop_logout(&self, id: Uuid) {
        lock(&self.logout).remove(&id);
    }

    pub(crate) fn cancel_desktop_logout(&self, id: Uuid) -> bool {
        lock(&self.logout).remove(&id).is_some()
    }

    pub(crate) fn take_mobile_auth(&self, id: Uuid) -> Option<MobileAuth> {
        lock(&self.mobile_auth).remove(&id)
    }

    pub(crate) fn cancel_mobile_auth(&self, id: Uuid) -> bool {
        lock(&self.mobile_auth).remove(&id).is_some()
    }

    pub(crate) fn take_mobile_logout(&self, id: Uuid) -> Option<EndSession> {
        lock(&self.mobile_logout).remove(&id)
    }

    pub(crate) fn cancel_mobile_logout(&self, id: Uuid) -> bool {
        lock(&self.mobile_logout).remove(&id).is_some()
    }

    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        lock(&self.auth).len()
            + lock(&self.logout).len()
            + lock(&self.mobile_auth).len()
            + lock(&self.mobile_logout).len()
    }
}
