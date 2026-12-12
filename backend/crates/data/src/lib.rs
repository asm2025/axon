//! Data: the PostgreSQL pool, migrations and repositories.

pub mod audit;
mod error;
pub mod invites;
mod page;
mod pool;
pub mod teams;
pub mod tokens;
pub mod user_changes;
pub mod users;
pub mod worker_tasks;

use axon_core::UserId;
pub use emixdb::dto::{Pagination, ResultSet};
use uuid::Uuid;

pub use error::{DataError, SqlError};
pub use pool::{connect, migrate};

/// The migrations, embedded. Tests use it as `#[sqlx::test(migrator = "axon_data::MIGRATOR")]`.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// The user that what a deleted user created for others points at. The first migration creates it.
pub const TOMBSTONE_USER_ID: UserId =
    UserId::from_uuid(Uuid::from_u128(0x0000_0000_0000_7000_8000_0000_0000_0000));
/// The issuer of the tombstone user.
pub const TOMBSTONE_ISSUER: &str = "axon:tombstone";
/// The issuer of the local user of `api_key` mode.
pub const LOCAL_ISSUER: &str = "axon:api_key";
/// The subject of the local user of `api_key` mode.
pub const LOCAL_SUBJECT: &str = "local";
/// The largest page a list returns.
pub const MAX_PAGE_SIZE: u64 = 100;
