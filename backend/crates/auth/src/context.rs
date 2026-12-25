//! What authentication and the services work with.

use std::sync::Arc;

use axon_config::{AuthMode, AuthSettings};
use axon_core::{Clock, IdGenerator};
use axon_data::audit::AuditLog;
use sqlx::PgPool;

/// The database, the time, the ids, the audit log and the settings. Cloning it shares them.
#[derive(Clone)]
pub struct AuthContext {
    pub pool: PgPool,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
    pub audit: Arc<AuditLog>,
    pub settings: Arc<AuthSettings>,
}

impl AuthContext {
    /// Whether the local `api_key` user counts as an active team owner. True in `api_key` mode only.
    pub(crate) fn counts_local_user(&self) -> bool {
        self.settings.mode == AuthMode::ApiKey
    }
}
