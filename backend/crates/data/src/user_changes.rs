//! Telling every process that a user's access changed: a notification sent with the change, and the
//! listener that receives it.

use std::mem;
use std::time::Duration;

use axon_core::UserId;
use sqlx::postgres::PgListener;
use sqlx::{Acquire, PgPool, PgTransaction};
use tokio::time::{Instant, sleep_until, timeout};
use tracing::warn;

use crate::DataError;
use crate::pool::open;

/// The channel of the notifications. Each names one user, by its id.
pub const CHANNEL: &str = "axon_user_changed";
/// How long the listener hears nothing before [`UserChanges::next`] asks its connection for an
/// answer.
const PROBE_AFTER: Duration = Duration::from_secs(60);
/// How long that answer, or the one to `LISTEN`, may take.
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
    /// A replacement that has yet to hear the channel.
    Subscribing(PgListener),
    /// It left a probe or `LISTEN` unanswered, so it may be half open: [`discard`] takes it.
    Unanswered(PgListener),
    /// Gone, until a fresh listener is open.
    Lost,
}

/// When the listener asks its connection for an answer, and how long it waits for one.
#[derive(Clone, Copy)]
struct Probe {
    /// The silence after which it asks.
    after: Duration,
    /// How long the answer, or the one to `LISTEN`, may take.
    timeout: Duration,
}

/// The pause before the next reconnection, which grows with each one that fails in a row.
struct Backoff {
    /// How many reconnections in a row have failed.
    failures: u32,
    /// The next reconnection waits until then.
    retry_at: Instant,
}

impl Backoff {
    fn new() -> Self {
        Self {
            failures: 0,
            retry_at: Instant::now(),
        }
    }

    /// Waits until the next reconnection may start.
    async fn wait(&self) {
        sleep_until(self.retry_at).await;
    }

    /// Counts a failed reconnection and puts off the next one.
    fn failed(&mut self) {
        self.failures = self.failures.saturating_add(1);
        self.retry_at = Instant::now() + pause(self.failures);
    }

    fn succeeded(&mut self) {
        self.failures = 0;
    }
}

/// The listener of [`CHANNEL`].
pub struct UserChanges {
    pool: PgPool,
    state: State,
    /// When the connection last delivered a notification or answered a probe.
    heard: Instant,
    probe: Probe,
    backoff: Backoff,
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
    /// [`DataError::Query`] when no connection can listen, and [`DataError::ListenTimeout`] when
    /// `LISTEN` gets no answer within 10 s.
    pub async fn listen(pool: &PgPool) -> Result<Self, DataError> {
        let mut listener = new_listener(pool).await?;
        if let Err(error) = subscribe(&mut listener, PROBE_TIMEOUT).await {
            if matches!(error, DataError::ListenTimeout) {
                // Dropped as it is, it could keep its slot of the pool for as long as the process,
                // which it still does should no spare open. The error to report is the first one.
                drop(discard(&mut listener, pool, PROBE_TIMEOUT).await);
            }
            return Err(error);
        }
        Ok(Self {
            state: State::Listening(listener),
            pool: pool.clone(),
            heard: Instant::now(),
            probe: Probe {
                after: PROBE_AFTER,
                timeout: PROBE_TIMEOUT,
            },
            backoff: Backoff::new(),
        })
    }

    /// Changes when [`next`](Self::next) asks the connection for an answer: after `silence` without
    /// hearing anything, 60 s unless set, giving it `answer_within`, 10 s unless set. A
    /// reconnection gives `LISTEN` the same `answer_within`.
    #[must_use]
    pub fn with_probe(mut self, silence: Duration, answer_within: Duration) -> Self {
        self.probe = Probe {
            after: silence,
            timeout: answer_within,
        };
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
    /// [`DataError::Query`], [`DataError::Connect`], [`DataError::ConnectTimeout`] and
    /// [`DataError::ListenTimeout`] when the database cannot be listened to, such as once the pool
    /// is closed, when no spare connection opens, or when `LISTEN` gets no answer. The next call tries
    /// again with a fresh connection, after a pause that doubles with each failure, up to 5 s.
    pub async fn next(&mut self) -> Result<UserChange, DataError> {
        loop {
            match &mut self.state {
                State::Listening(listener) => {
                    let silence_left = self.probe.after.saturating_sub(self.heard.elapsed());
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
                            if answers(listener, self.probe.timeout).await {
                                self.heard = Instant::now();
                            } else {
                                warn!(channel = CHANNEL, "the listener stopped answering");
                                self.move_listener(State::Unanswered);
                            }
                        }
                    }
                }
                State::Unanswered(listener) => {
                    self.backoff.wait().await;
                    if let Err(error) = discard(listener, &self.pool, self.probe.timeout).await {
                        return Err(self.failed(error));
                    }
                    self.state = State::Lost;
                }
                State::Lost => {
                    self.backoff.wait().await;
                    match new_listener(&self.pool).await {
                        Ok(listener) => self.state = State::Subscribing(listener),
                        Err(error) => return Err(self.failed(error)),
                    }
                }
                // The state holds the listener while `LISTEN` is under way: dropping this future
                // must not drop a connection that may be half open.
                State::Subscribing(listener) => {
                    match subscribe(listener, self.probe.timeout).await {
                        Ok(()) => {
                            self.move_listener(State::Listening);
                            self.backoff.succeeded();
                            self.heard = Instant::now();
                            return Ok(UserChange::Reconnected);
                        }
                        Err(error @ DataError::ListenTimeout) => {
                            // Counted and marked first: should this future be dropped while the
                            // spare opens, the next call pauses and does not ask this one again.
                            let error = self.failed(error);
                            self.move_listener(State::Unanswered);
                            // The spare at once, as after a probe, so that dropping `self` after
                            // this holds no slot. Should none open, a later call sees to it.
                            if let State::Unanswered(listener) = &mut self.state
                                && discard(listener, &self.pool, self.probe.timeout)
                                    .await
                                    .is_ok()
                            {
                                self.state = State::Lost;
                            }
                            return Err(error);
                        }
                        Err(error) => {
                            self.state = State::Lost;
                            return Err(self.failed(error));
                        }
                    }
                }
            }
        }
    }

    /// Puts the listener the state holds into the state `to` makes of it.
    fn move_listener(&mut self, to: fn(PgListener) -> State) {
        self.state = match mem::replace(&mut self.state, State::Lost) {
            State::Listening(listener)
            | State::Subscribing(listener)
            | State::Unanswered(listener) => to(listener),
            State::Lost => State::Lost,
        };
    }

    /// Counts a failed reconnection, puts off the next one, and gives back its error.
    fn failed(&mut self, error: DataError) -> DataError {
        self.backoff.failed();
        error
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
    let mut spare = open(&pool.connect_options(), limit).await?;
    // The listener still has a connection, so this opens none.
    mem::swap(listener.acquire().await?, &mut spare);
    drop(spare);
    Ok(())
}

/// A listener with a connection of `pool`, which hears nothing until it [`subscribe`]s.
async fn new_listener(pool: &PgPool) -> Result<PgListener, DataError> {
    let mut listener = PgListener::connect_with(pool).await?;
    // `sqlx` would reconnect inside `try_recv`: a future dropped there would leave it to the next
    // call, which would not report the loss.
    listener.eager_reconnect(false);
    Ok(listener)
}

/// Sends `LISTEN`, given up after `limit`: a connection that went half open never answers it.
async fn subscribe(listener: &mut PgListener, limit: Duration) -> Result<(), DataError> {
    timeout(limit, listener.listen(CHANNEL))
        .await
        .map_err(|_| DataError::ListenTimeout)??;
    Ok(())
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
