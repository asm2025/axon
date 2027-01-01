//! Data: the PostgreSQL pool, migrations and repositories.
//!
//! # Transactions and locks
//!
//! Every transaction is READ COMMITTED: the guards that lock and then count depend on a statement
//! after the lock seeing what the previous holder committed. [`connect`] sets it on each connection,
//! over whatever default the server, the database or the role has. A transaction that takes several
//! of these locks takes them in this order, so that no two deadlock:
//!
//! 1. the admin advisory lock ([`users::lock_admins`]);
//! 2. team rows, in id order ([`teams::lock_for_member`], [`teams::lock`]);
//! 3. the user row;
//! 4. other rows. A transaction that takes several takes `team_invites` rows before
//!    `provider_credentials` rows before `routes` rows before `usage_events` rows, each in id
//!    order.
//!
//! The catalog's advisory lock ([`models::lock_catalog`]) is taken on its own: its holder takes
//! none of the locks above.
//!
//! # Rules for later contracts
//!
//! A later contract keeps these rules (contracts 01, 02 and 03 in `docs/contracts/`):
//!
//! - **One migration until the first release.** Until the first `v*` tag there is one migration,
//!   `migrations/0001_InitialSchema.sql`, and each contract edits it in place to add its tables and
//!   columns. A database that applied the earlier text fails the checksum check, so it is emptied
//!   (contract 03's `db drop <env>`) after such a change, in every environment.
//! - **After the first release, migrations are only added,** and each release stays compatible with
//!   the previous one, because during an upgrade the new `api` may migrate while an old `worker`
//!   still runs. A release only adds tables and nullable or defaulted columns; dropping or renaming
//!   waits for a later release (expand, then contract).
//! - **Privileges.** axon connects as the owner of its database and migrates with that role, so a
//!   migration needs no superuser right beyond the owner's. Creating a missing database also needs
//!   `CREATEDB`.
//! - **Query cache.** Builds read the committed `backend/.sqlx/` (`SQLX_OFFLINE=true`) and need no
//!   database. `cargo sqlx prepare --workspace` writes it, with `DATABASE_URL` naming a scratch
//!   database `axon_prepare` that `sqlx migrate run` has just built from the migrations, so a
//!   development database that lags them cannot leak into the cache. The scratch database is
//!   dropped afterwards. Contract 03's `db prepare` does all of this.

pub mod audit;
pub mod credentials;
mod error;
pub mod invites;
pub mod models;
mod page;
mod pool;
pub mod providers;
pub mod routes;
pub mod teams;
pub mod tokens;
pub mod usage_events;
pub mod user_changes;
pub mod users;
pub mod worker_tasks;

use axon_core::UserId;
pub use emixdb::dto::{Pagination, ResultSet};
use uuid::Uuid;

pub use error::{DataError, SqlError};
pub use page::page_bounds;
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
