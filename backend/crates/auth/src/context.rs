//! What authentication and the services work with.

use std::sync::Arc;

use axon_config::AuthSettings;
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
