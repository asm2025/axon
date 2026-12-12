//! Telling every process that a user's access changed: a notification sent with the change, and the
//! listener that receives it.

use axon_core::UserId;
use sqlx::postgres::PgListener;
use sqlx::{PgPool, PgTransaction};
use tracing::warn;

use crate::DataError;

/// The channel of the notifications. Each names one user, by its id.
pub const CHANNEL: &str = "axon_user_changed";
/// The SQLSTATE class `operator_intervention`, such as `admin_shutdown`: the server ended the
/// backend.
const OPERATOR_INTERVENTION: &str = "57";

/// Announces that the user `id` changed. Postgres delivers it when `tx` commits, and never when it
/// rolls back.
///
/// # Errors
///
/// [`DataError::Query`] when the database cannot be asked.
pub async fn notify_user_changed(tx: &mut PgTransaction<'_>, id: UserId) -> Result<(), DataError> {
    sqlx::query!("SELECT pg_notify($1, $2)", CHANNEL, id.to_string())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// What the listener heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserChange {
    /// This user changed.
    Changed(UserId),
    /// The connection was lost and replaced. Notifications may have been lost with it, so whatever
    /// is cached about any user must be cleared.
    Reconnected,
}

/// The listener of [`CHANNEL`].
pub struct UserChanges {
    pool: PgPool,
    /// `None` once its connection is lost, until a fresh one is open.
    listener: Option<PgListener>,
}

impl UserChanges {
    /// Starts listening. What commits after this returns is received.
    ///
    /// The listener holds one connection of `pool` for its whole life, so `database.max_connections`
    /// must count it, and it must be dropped before [`PgPool::close`], which waits for every
    /// connection.
    ///
    /// # Errors
    ///
    /// [`DataError::Query`] when no connection can listen.
    pub async fn listen(pool: &PgPool) -> Result<Self, DataError> {
        Ok(Self {
            listener: Some(open(pool).await?),
            pool: pool.clone(),
        })
    }

    /// Waits for the next change. Each lost connection yields one [`UserChange::Reconnected`], sent
    /// only once the listener hears the changes again. The future can be dropped at any point, as
    /// in a `select!`, without losing that report.
    ///
    /// # Errors
    ///
    /// [`DataError::Query`] when the database cannot be listened to, such as once the pool is
    /// closed. The next call tries again with a fresh connection.
    pub async fn next(&mut self) -> Result<UserChange, DataError> {
        loop {
            let Some(listener) = self.listener.as_mut() else {
                self.listener = Some(open(&self.pool).await?);
                return Ok(UserChange::Reconnected);
            };
            match listener.try_recv().await {
                Ok(Some(notification)) => {
                    if let Ok(id) = notification.payload().parse() {
                        return Ok(UserChange::Changed(id));
                    }
                    warn!(
                        channel = CHANNEL,
                        "skipped a notification that names no user"
                    );
                }
                // The connection is lost, a terminated backend's too: `sqlx` skips the server's
                // error and then reads the end of the stream. The next turn replaces it.
                Ok(None) => self.listener = None,
                // `sqlx` 0.9.1 does not pass the server's error on. A version that does gets the same
                // treatment as the end of the stream.
                Err(error) => {
                    self.listener = None;
                    if !ended_by_the_server(&error) {
                        return Err(error.into());
                    }
                }
            }
        }
    }
}

async fn open(pool: &PgPool) -> Result<PgListener, DataError> {
    let mut listener = PgListener::connect_with(pool).await?;
    // `sqlx` would reconnect inside `try_recv`: a future dropped there would leave it to the next
    // call, which would not report the loss.
    listener.eager_reconnect(false);
    listener.listen(CHANNEL).await?;
    Ok(listener)
}

fn ended_by_the_server(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .is_some_and(|code| code.starts_with(OPERATOR_INTERVENTION))
}
