//! What the service tests share.

use std::sync::Arc;

use axon_auth::AuthContext;
use axon_auth::testkit::t0;
use axon_config::AuthSettings;
use axon_core::{
    ManualClock, SequentialIdGenerator, SystemIdGenerator, UserId, UserRole, UserStatus,
};
use axon_data::audit::AuditLog;
use axon_data::users::{self, NewUser, Profile, UserRow};
use sqlx::PgPool;

/// What the services work with: `pool`, a clock that stands at [`t0`], ids in order and `settings`.
pub fn context(pool: &PgPool, settings: AuthSettings) -> AuthContext {
    let ids = Arc::new(SequentialIdGenerator::new());
    AuthContext {
        pool: pool.clone(),
        clock: Arc::new(ManualClock::new(t0())),
        ids: ids.clone(),
        audit: Arc::new(AuditLog::new(ids)),
        settings: Arc::new(settings),
    }
}

/// Inserts a user and commits: issuer `https://issuer.test`, subject and display name `name`, email
/// `<name>@example.test`.
pub async fn user(pool: &PgPool, name: &str, role: UserRole, status: UserStatus) -> UserRow {
    let user = NewUser {
        id: UserId::generate(&SystemIdGenerator),
        issuer: "https://issuer.test".to_owned(),
        subject: name.to_owned(),
        profile: Profile {
            email: Some(format!("{name}@example.test")),
            email_verified: false,
            display_name: name.to_owned(),
        },
        role,
        status,
    };
    let mut tx = pool.begin().await.unwrap();
    let row = users::insert(&mut tx, &user).await.unwrap().unwrap();
    tx.commit().await.unwrap();
    row
}
