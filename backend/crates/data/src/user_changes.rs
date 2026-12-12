//! Telling every process that a user's access changed: a notification sent with the change, and the
//! listener that receives it.

use std::mem;
use std::time::Duration;

use axon_core::UserId;
use sqlx::postgres::PgListener;
use sqlx::{Acquire, Connection, PgConnection, PgPool, PgTransaction};
use tokio::time::{Instant, sleep_until, timeout};
use tracing::warn;

use crate::DataError;

/// The channel of the notifications. Each names one user, by its id.
pub const CHANNEL: &str = "axon_user_changed";
/// How long the listener hears nothing before [`UserChanges::next`] asks its connection for an
/// answer.
const PROBE_AFTER: Duration = Duration::from_secs(60);
/// How long that answer may take.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// The pause after the first failed reconnection. Each further failure doubles it.
const FIRST_PAUSE: Duration = Duration::from_millis(100);
const LONGEST_PAUSE: Duration = Duration::from_secs(5);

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

/// What [`UserChanges`] holds of its connection.
enum State {
    Listening(PgListener),
    /// It left a probe unanswered, so it may be half open: [`discard`] takes it.
    Unanswered(PgListener),
    /// Gone, until a fresh listener is open.
    Lost,
}

/// The listener of [`CHANNEL`].
pub struct UserChanges {
    pool: PgPool,
    state: State,
    /// When the connection last delivered a notification or answered a probe.
    heard: Instant,
    probe_after: Duration,
    probe_timeout: Duration,
    /// How many reconnections in a row have failed.
    failures: u32,
    /// The next reconnection waits until then.
    retry_at: Instant,
}

impl UserChanges {
    /// Starts listening. What commits after this returns is received.
    ///
    /// The listener holds one connection of `pool` for its whole life, so `database.max_connections`
    /// must count it, and it must be dropped before [`PgPool::close`], which waits for every
    /// connection. Replacing a connection that stopped answering opens one more for a moment.
    ///
    /// # Errors
    ///
    /// [`DataError::Query`] when no connection can listen.
    pub async fn listen(pool: &PgPool) -> Result<Self, DataError> {
        Ok(Self {
            state: State::Listening(open(pool).await?),
            pool: pool.clone(),
            heard: Instant::now(),
            probe_after: PROBE_AFTER,
            probe_timeout: PROBE_TIMEOUT,
            failures: 0,
            retry_at: Instant::now(),
        })
    }

    /// Changes when [`next`](Self::next) asks the connection for an answer: after `silence` without
    /// hearing anything, 60 s unless set, giving it `answer_within`, 10 s unless set.
    #[must_use]
    pub fn with_probe(mut self, silence: Duration, answer_within: Duration) -> Self {
        self.probe_after = silence;
        self.probe_timeout = answer_within;
        self
    }

    /// Waits for the next change. Each lost connection yields one [`UserChange::Reconnected`], sent
    /// only once the listener hears the changes again. A connection can be lost without a sign, so
    /// after a silence it is asked for an answer, and replaced when none comes.
    ///
    /// Run it in its own task, or in a `select!` whose other branches rarely fire. The future can be
    /// dropped at any point without losing a change or a report, but dropping it abandons the probe
    /// or the reconnection under way, which the next call starts over.
    ///
    /// # Errors
    ///
    /// [`DataError::Query`] and [`DataError::ConnectTimeout`] when the database cannot be listened
    /// to, such as once the pool is closed. The next call tries again with a fresh connection,
    /// after a pause that doubles with each failure, up to 5 s.
    pub async fn next(&mut self) -> Result<UserChange, DataError> {
        loop {
            match &mut self.state {
                State::Listening(listener) => {
                    let silence_left = self.probe_after.saturating_sub(self.heard.elapsed());
                    match timeout(silence_left, listener.try_recv()).await {
                        Ok(Ok(Some(notification))) => {
                            self.heard = Instant::now();
                            if let Ok(id) = notification.payload().parse() {
                                return Ok(UserChange::Changed(id));
                            }
                            warn!(
                                channel = CHANNEL,
                                "skipped a notification that names no user"
                            );
                        }
                        // The connection is lost, a terminated backend's too: `sqlx` skips the
                        // server's error and then reads the end of the stream.
                        Ok(Ok(None)) => self.state = State::Lost,
                        Ok(Err(error)) => {
                            self.state = State::Lost;
                            return Err(error.into());
                        }
                        // What arrives during the probe is kept for `try_recv`.
                        Err(_) => {
                            if answers(listener, self.probe_timeout).await {
                                self.heard = Instant::now();
                            } else {
                                warn!(channel = CHANNEL, "the listener stopped answering");
                                self.state = match mem::replace(&mut self.state, State::Lost) {
                                    State::Listening(listener) => State::Unanswered(listener),
                                    other => other,
                                };
                            }
                        }
                    }
                }
                State::Unanswered(listener) => {
                    sleep_until(self.retry_at).await;
                    let discarded = discard(listener, &self.pool, self.probe_timeout).await;
                    self.paced(discarded)?;
                    self.state = State::Lost;
                }
                State::Lost => {
                    sleep_until(self.retry_at).await;
                    let opened = open(&self.pool).await;
                    self.state = State::Listening(self.paced(opened)?);
                    self.heard = Instant::now();
                    return Ok(UserChange::Reconnected);
                }
            }
        }
    }

    /// Counts a failed reconnection and puts off the next one, or forgets the failures.
    fn paced<T>(&mut self, outcome: Result<T, DataError>) -> Result<T, DataError> {
        if outcome.is_ok() {
            self.failures = 0;
        } else {
            self.failures = self.failures.saturating_add(1);
            self.retry_at = Instant::now() + pause(self.failures);
        }
        outcome
    }
}

/// The pause before the try that follows `failures` failed ones in a row.
fn pause(failures: u32) -> Duration {
    let doublings = failures.saturating_sub(1).min(16);
    FIRST_PAUSE
        .saturating_mul(1 << doublings)
        .min(LONGEST_PAUSE)
}

/// Whether the connection of `listener` answers a query within `limit`.
async fn answers(listener: &mut PgListener, limit: Duration) -> bool {
    let probe = sqlx::query!("SELECT 1 AS probe").fetch_one(listener);
    matches!(timeout(limit, probe).await, Ok(Ok(_)))
}

/// Makes `listener` safe to drop. Dropping a `PgListener` sends `UNLISTEN` and waits for the answer
/// before its connection goes back to the pool: on a half-open connection that wait, and the slot
/// of the pool with it, can last as long as the process. So a fresh connection, opened within
/// `limit`, takes its place, and the old one is only closed.
async fn discard(
    listener: &mut PgListener,
    pool: &PgPool,
    limit: Duration,
) -> Result<(), DataError> {
    let options = pool.connect_options();
    let mut spare = timeout(limit, PgConnection::connect_with(&options))
        .await
        .map_err(|_| DataError::ConnectTimeout)??;
    // The listener still has a connection, so this opens none.
    mem::swap(listener.acquire().await?, &mut spare);
    drop(spare);
    Ok(())
}

async fn open(pool: &PgPool) -> Result<PgListener, DataError> {
    let mut listener = PgListener::connect_with(pool).await?;
    // `sqlx` would reconnect inside `try_recv`: a future dropped there would leave it to the next
    // call, which would not report the loss.
    listener.eager_reconnect(false);
    listener.listen(CHANNEL).await?;
    Ok(listener)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pause_doubles_up_to_its_cap() {
        for (failures, millis) in [
            (1, 100),
            (2, 200),
            (3, 400),
            (6, 3_200),
            (7, 5_000),
            (u32::MAX, 5_000),
        ] {
            assert_eq!(pause(failures), Duration::from_millis(millis), "{failures}");
        }
    }
}
