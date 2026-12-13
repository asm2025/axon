//! The connection pool, and the database it creates when the server does not have it.

use std::str::FromStr;
use std::time::Duration;

use axon_config::DatabaseSettings;
use percent_encoding::percent_decode_str;
use secrecy::ExposeSecret;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};
use tracing::{Span, debug, info, instrument};

use crate::{DataError, SqlError};

/// The database every server has, to connect to while creating another one.
const MAINTENANCE_DATABASE: &str = "postgres";
/// SQLSTATE `invalid_catalog_name`: the database does not exist.
const INVALID_CATALOG_NAME: &str = "3D000";
/// SQLSTATE `duplicate_database`, and `unique_violation` on the catalog's index of names: another
/// process created the database first.
const CREATED_BY_ANOTHER: [&str; 2] = ["42P04", "23505"];

/// Opens the pool of the database `settings.url` names, creating that database first when the
/// server does not have it.
///
/// Every connection asks for READ COMMITTED with the startup parameter `options`, so a connection
/// pooler in front of Postgres must pass that parameter on. One that refuses it, as `PgBouncer` does
/// unless configured otherwise, makes this fail. One set to ignore it silently leaves the default of
/// the server, the database or the role in force, which must then be `read committed`.
///
/// # Errors
///
/// [`DataError::NoDatabaseName`] when the URL has no database, [`DataError::Connect`] or
/// [`DataError::ConnectTimeout`] when the server cannot be reached or refuses the credentials, and
/// [`DataError::CreateDatabase`] when the database is missing and cannot be created.
#[instrument(skip_all, fields(database = tracing::field::Empty))]
pub async fn connect(settings: &DatabaseSettings) -> Result<PgPool, DataError> {
    // Read from the URL itself: `PgConnectOptions` falls back to `PGDATABASE`.
    let name = percent_decode_str(settings.url.path().trim_start_matches('/'))
        .decode_utf8()
        .map_err(|error| DataError::Connect(SqlError(sqlx::Error::config(error))))?;
    if name.is_empty() {
        return Err(DataError::NoDatabaseName);
    }
    Span::current().record("database", &*name);

    // Never format these with `Debug`, which prints the password.
    let options = PgConnectOptions::from_str(settings.url.as_str())
        .map_err(|error| DataError::Connect(SqlError(error)))?
        .database(&name)
        .username(settings.username.expose_secret())
        .password(settings.password.expose_secret())
        .application_name("axon")
        // Over the default of the server, the database or the role: the guards that lock and then
        // count need it.
        .options([("default_transaction_isolation", "read committed")]);

    // One connection outside the pool: the pool would hide why it cannot open one.
    match open(&options, settings.acquire_timeout).await {
        // A failure to say goodbye changes nothing: the connection has served its purpose.
        Ok(connection) => drop(connection.close().await),
        Err(DataError::Connect(error)) if error.code() == Some(INVALID_CATALOG_NAME) => {
            create_database(&options, &name, settings.acquire_timeout).await?;
        }
        Err(error) => return Err(error),
    }

    PgPoolOptions::new()
        .max_connections(settings.max_connections.get())
        .acquire_timeout(settings.acquire_timeout)
        .connect_with(options)
        .await
        .map_err(|error| DataError::Connect(SqlError(error)))
}

/// Applies the migrations the database does not have yet.
///
/// # Errors
///
/// [`DataError::MigrationQuery`] when the database refuses one, and [`DataError::Migrate`] for the
/// rest, such as a recorded migration that differs from this build's.
pub async fn migrate(pool: &PgPool) -> Result<(), DataError> {
    crate::MIGRATOR.run(pool).await?;
    Ok(())
}

/// One connection, given up after `timeout`: the operating system's TCP timeout is far longer.
pub(crate) async fn open(
    options: &PgConnectOptions,
    timeout: Duration,
) -> Result<PgConnection, DataError> {
    tokio::time::timeout(timeout, PgConnection::connect_with(options))
        .await
        .map_err(|_| DataError::ConnectTimeout)?
        .map_err(|error| DataError::Connect(SqlError(error)))
}

async fn create_database(
    options: &PgConnectOptions,
    name: &str,
    timeout: Duration,
) -> Result<(), DataError> {
    let mut connection = open(&options.clone().database(MAINTENANCE_DATABASE), timeout).await?;
    // An identifier cannot be bound, so it is quoted: inside quotes, only `"` is special.
    let statement = format!("CREATE DATABASE \"{}\"", name.replace('"', "\"\""));
    match sqlx::raw_sql(AssertSqlSafe(statement))
        .execute(&mut connection)
        .await
    {
        Ok(_) => info!(database = name, "created database"),
        Err(error) => {
            let error = SqlError(error);
            if !error
                .code()
                .is_some_and(|code| CREATED_BY_ANOTHER.contains(&code))
            {
                return Err(DataError::CreateDatabase {
                    name: name.to_owned(),
                    source: error,
                });
            }
            debug!(database = name, "database created by another process");
        }
    }
    drop(connection.close().await);
    Ok(())
}
