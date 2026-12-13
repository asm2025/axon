//! The errors of this crate. No `sqlx` error leaves it except inside [`SqlError`].

use std::fmt;

use std::str::FromStr;

use sqlx::migrate::MigrateError;

use crate::MAX_PAGE_SIZE;

/// The SQLSTATE class `connection_exception`: the connection broke or could not be made.
const CONNECTION_EXCEPTION: &str = "08";
/// SQLSTATEs that end once the server has room or is back: `too_many_connections`,
/// `admin_shutdown`, `crash_shutdown` and `cannot_connect_now`.
const SERVER_BUSY_OR_RESTARTING: [&str; 4] = ["53300", "57P01", "57P02", "57P03"];

/// A `sqlx` error that says nothing about row values. Postgres quotes them in the message and the
/// detail of a database error (`Failing row contains (…)`, `Key (hash)=(…)`), so neither is ever
/// shown, and the error has no `source` through which to reach them.
pub struct SqlError(pub(crate) sqlx::Error);

impl SqlError {
    /// The SQLSTATE, when the database refused something.
    #[must_use]
    pub fn code(&self) -> Option<&str> {
        self.0
            .as_database_error()?
            .try_downcast_ref::<sqlx::postgres::PgDatabaseError>()
            .map(sqlx::postgres::PgDatabaseError::code)
    }

    /// The name of the constraint that refused a row.
    #[must_use]
    pub fn constraint(&self) -> Option<&str> {
        self.0.as_database_error()?.constraint()
    }
}

impl fmt::Display for SqlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(database) = self.0.as_database_error() else {
            return match &self.0 {
                // The source of a decode error can quote the stored value.
                sqlx::Error::ColumnDecode { index, .. } => {
                    write!(f, "cannot decode column {index}")
                }
                sqlx::Error::Decode(_) => f.write_str("cannot decode a value"),
                // `saslprep` quotes a character of the password it refuses.
                sqlx::Error::Configuration(_) => f.write_str("invalid database configuration"),
                // What the pool, the socket and TLS say, and names of columns and types: no row
                // data.
                sqlx::Error::Io(_)
                | sqlx::Error::Tls(_)
                | sqlx::Error::RowNotFound
                | sqlx::Error::TypeNotFound { .. }
                | sqlx::Error::ColumnIndexOutOfBounds { .. }
                | sqlx::Error::ColumnNotFound(_)
                | sqlx::Error::PoolTimedOut
                | sqlx::Error::PoolClosed
                | sqlx::Error::WorkerCrashed
                | sqlx::Error::InvalidSavePointStatement
                | sqlx::Error::BeginFailed => fmt::Display::fmt(&self.0, f),
                // These carry text that may hold a value: what the server sent, what failed to
                // encode, or a database error inside a migration error.
                sqlx::Error::Protocol(_) => f.write_str("unexpected data from the database"),
                sqlx::Error::Encode(_) => f.write_str("cannot encode a value"),
                _ => f.write_str("database driver error"),
            };
        };
        f.write_str("database error")?;
        if let Some(code) = self.code() {
            write!(f, " {code}")?;
        }
        if let Some(table) = database.table() {
            write!(f, " on table {table}")?;
        }
        if let Some(constraint) = database.constraint() {
            write!(f, " (constraint {constraint})")?;
        }
        Ok(())
    }
}

impl fmt::Debug for SqlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SqlError({self})")
    }
}

impl std::error::Error for SqlError {}

/// What can go wrong between this crate and the database.
#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("database.url names no database")]
    NoDatabaseName,
    #[error("cannot connect to the database")]
    Connect(#[source] SqlError),
    #[error("timed out connecting to the database")]
    ConnectTimeout,
    /// The connection did not answer `LISTEN` in time, so it may be half open.
    #[error("timed out waiting for the database to answer LISTEN")]
    ListenTimeout,
    #[error("cannot create database {name:?}; the role needs CREATEDB, or create it by hand")]
    CreateDatabase {
        name: String,
        #[source]
        source: SqlError,
    },
    /// The database refused a migration's SQL, or the bookkeeping around it.
    #[error("database migration failed")]
    MigrationQuery {
        /// The migration that was running, when one was.
        version: Option<i64>,
        #[source]
        source: SqlError,
    },
    /// Any other migration error. None made from a [`MigrateError`] holds a `sqlx` error.
    #[error("database migration failed")]
    Migrate(#[source] MigrateError),
    #[error("database query failed")]
    Query(#[source] SqlError),
    #[error("the database holds a value this build cannot read in {column}")]
    Decode { column: &'static str },
    #[error("page must be at least 1 and page_size from 1 to {MAX_PAGE_SIZE}")]
    InvalidPagination,
    #[error("a task interval must be whole microseconds and fit a Postgres interval")]
    InvalidInterval,
    /// The rows to lock kept changing while they were being locked, attempt after attempt.
    #[error("the rows to lock kept changing; try again")]
    LockContended,
}

impl DataError {
    /// Whether the database could not be reached, or was too busy or restarting, so that trying
    /// again later can succeed (F6 answers 503). Refused credentials or privileges, and settings no
    /// connection can be made from, stay wrong until changed.
    #[must_use]
    pub fn is_unavailable(&self) -> bool {
        match self {
            Self::Connect(error) | Self::Query(error) => error.is_transient(),
            Self::ConnectTimeout | Self::ListenTimeout => true,
            _ => false,
        }
    }
}

impl SqlError {
    /// Whether the database was out of reach, busy or restarting, rather than refusing.
    fn is_transient(&self) -> bool {
        match &self.0 {
            sqlx::Error::Io(_) | sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed => true,
            sqlx::Error::Database(_) => self.code().is_some_and(transient_code),
            _ => false,
        }
    }
}

/// Whether the SQLSTATE `code` says the connection broke, or the server was busy or restarting.
fn transient_code(code: &str) -> bool {
    code.starts_with(CONNECTION_EXCEPTION) || SERVER_BUSY_OR_RESTARTING.contains(&code)
}

/// Reads an enum stored as text in `column`. The parse error quotes the stored value, so it is
/// dropped.
pub(crate) fn stored<T: FromStr>(text: &str, column: &'static str) -> Result<T, DataError> {
    text.parse().map_err(|_| DataError::Decode { column })
}

impl From<MigrateError> for DataError {
    fn from(error: MigrateError) -> Self {
        let (version, error) = match error {
            MigrateError::Execute(error) => (None, error),
            MigrateError::ExecuteMigration(error, version) => (Some(version), error),
            other => return Self::Migrate(other),
        };
        Self::MigrationQuery {
            version,
            source: SqlError(error),
        }
    }
}

impl From<sqlx::Error> for DataError {
    fn from(error: sqlx::Error) -> Self {
        Self::Query(SqlError(error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_is_unavailable_only_when_the_database_cannot_be_reached() {
        for error in [
            sqlx::Error::PoolTimedOut,
            sqlx::Error::PoolClosed,
            sqlx::Error::Io(std::io::Error::other("reset")),
        ] {
            assert!(DataError::from(error).is_unavailable());
        }
        assert!(!DataError::from(sqlx::Error::RowNotFound).is_unavailable());
        assert!(!DataError::NoDatabaseName.is_unavailable());
    }

    #[test]
    fn only_a_broken_connection_or_a_busy_or_restarting_server_is_transient() {
        for code in ["08000", "08006", "53300", "57P01", "57P02", "57P03"] {
            assert!(transient_code(code), "{code}");
        }
        // A wrong password, a missing privilege, a missing database, a constraint.
        for code in ["28P01", "42501", "3D000", "23505", "53100"] {
            assert!(!transient_code(code), "{code}");
        }
    }

    #[test]
    fn a_refused_connection_is_unavailable_only_when_it_may_work_later() {
        let tls = || sqlx::Error::Tls(Box::from("certificate expired"));
        assert!(!DataError::Connect(SqlError(tls())).is_unavailable());
        assert!(
            DataError::Connect(SqlError(sqlx::Error::Io(std::io::Error::other("reset"))))
                .is_unavailable()
        );
        assert!(DataError::ListenTimeout.is_unavailable());
        assert!(!DataError::LockContended.is_unavailable());
    }

    #[test]
    fn text_that_may_hold_a_value_is_never_quoted() {
        for (error, text) in [
            (
                sqlx::Error::Protocol("leak@example.com".to_owned()),
                "unexpected data from the database",
            ),
            (
                sqlx::Error::Encode(Box::from("leak@example.com")),
                "cannot encode a value",
            ),
            (
                sqlx::Error::InvalidArgument("leak@example.com".to_owned()),
                "database driver error",
            ),
        ] {
            let error = SqlError(error);

            assert_eq!(error.to_string(), text);
            assert_eq!(format!("{error:?}"), format!("SqlError({text})"));
        }
    }

    #[test]
    fn the_pagination_error_names_the_largest_page() {
        assert_eq!(
            DataError::InvalidPagination.to_string(),
            "page must be at least 1 and page_size from 1 to 100"
        );
    }

    #[test]
    fn a_configuration_error_is_never_quoted_and_trying_again_cannot_help() {
        // What `sqlx` says when `saslprep` refuses a password: it quotes a character of it.
        let quoting =
            || sqlx::Error::config(std::io::Error::other("Prohibited character `\\u{7}`"));
        let error = SqlError(quoting());

        assert_eq!(error.to_string(), "invalid database configuration");
        assert_eq!(
            format!("{error:?}"),
            "SqlError(invalid database configuration)"
        );
        assert!(!DataError::Connect(error).is_unavailable());
        assert!(!DataError::from(quoting()).is_unavailable());
        assert!(DataError::Connect(SqlError(sqlx::Error::PoolTimedOut)).is_unavailable());
    }

    #[test]
    fn only_a_migration_error_that_holds_a_sqlx_error_is_wrapped() {
        assert!(matches!(
            DataError::from(MigrateError::Execute(sqlx::Error::PoolClosed)),
            DataError::MigrationQuery { version: None, .. }
        ));
        assert!(matches!(
            DataError::from(MigrateError::VersionMismatch(1)),
            DataError::Migrate(MigrateError::VersionMismatch(1))
        ));
    }

    #[test]
    fn a_decode_error_shows_no_stored_value() {
        let quoting = || Box::from("invalid value: leak@example.com");
        for (error, text) in [
            (
                sqlx::Error::ColumnDecode {
                    index: "\"email\"".to_owned(),
                    source: quoting(),
                },
                "cannot decode column \"email\"",
            ),
            (sqlx::Error::Decode(quoting()), "cannot decode a value"),
        ] {
            let error = SqlError(error);

            assert_eq!(error.to_string(), text);
            assert_eq!(format!("{error:?}"), format!("SqlError({text})"));
            assert!(std::error::Error::source(&error).is_none());
        }
    }
}
