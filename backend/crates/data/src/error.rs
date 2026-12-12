//! The errors of this crate. No `sqlx` error leaves it except inside [`SqlError`].

use std::fmt;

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
            // Pool, I/O and TLS errors carry no row data.
            return fmt::Display::fmt(&self.0, f);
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
    /// Carries errors of this crate's own migration SQL only.
    #[error("database migration failed")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("database query failed")]
    Query(#[source] SqlError),
    #[error("the database holds a value this build cannot read in {column}")]
    Decode { column: &'static str },
    #[error("page must be at least 1 and page_size from 1 to 100")]
    InvalidPagination,
}

impl DataError {
    /// Whether the database could not be reached, so that trying again later can succeed.
    #[must_use]
    pub fn is_unavailable(&self) -> bool {
        matches!(
            self,
            Self::Connect(_)
                | Self::ConnectTimeout
                | Self::Query(SqlError(
                    sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed | sqlx::Error::Io(_)
                ))
        )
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
}
