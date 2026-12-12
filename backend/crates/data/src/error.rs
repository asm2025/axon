//! The errors of this crate. No `sqlx` error leaves it except inside [`SqlError`].

use std::fmt;

use sqlx::migrate::MigrateError;

/// The SQLSTATE class `invalid_authorization_specification`, such as a wrong password.
const INVALID_AUTHORIZATION: &str = "28";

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
                // Pool, I/O and TLS errors carry no row data.
                other => fmt::Display::fmt(other, f),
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
    #[error("page must be at least 1 and page_size from 1 to 100")]
    InvalidPagination,
    #[error("a task interval must be whole microseconds and fit a Postgres interval")]
    InvalidInterval,
}

impl DataError {
    /// Whether the database could not be reached, so that trying again later can succeed. Refused
    /// credentials and settings that no connection can be made from stay wrong until changed.
    #[must_use]
    pub fn is_unavailable(&self) -> bool {
        match self {
            Self::Connect(error) => {
                !matches!(error.0, sqlx::Error::Configuration(_))
                    && !error
                        .code()
                        .is_some_and(|code| code.starts_with(INVALID_AUTHORIZATION))
            }
            Self::ConnectTimeout
            | Self::Query(SqlError(
                sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed | sqlx::Error::Io(_),
            )) => true,
            _ => false,
        }
    }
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
