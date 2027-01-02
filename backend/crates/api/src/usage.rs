//! Recording of usage events: a bounded queue written by one background task.

use axon_data::usage_events::{self, NewUsageEvent};
use axon_data::{DataError, TOMBSTONE_USER_ID};
use sqlx::PgPool;
use tokio::sync::mpsc::{self, Receiver, Sender, WeakSender};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// How many events may wait for the writer before one is refused.
const QUEUE_CAPACITY: usize = 4096;

/// The SQLSTATE of a foreign key violation.
const FOREIGN_KEY_VIOLATION: &str = "23503";

/// One item of the writer's queue.
enum Message {
    Event(NewUsageEvent),
    Flush(oneshot::Sender<()>),
}

/// The sending end of the usage queue: records events without waiting for the database.
#[derive(Clone)]
pub struct UsageRecorder {
    tx: Sender<Message>,
}

impl UsageRecorder {
    /// A recorder without a writer, which drops every event.
    #[cfg(test)]
    pub(crate) fn discarding() -> Self {
        let (tx, _) = mpsc::channel(1);
        Self { tx }
    }

    /// A recorder whose events the test reads.
    #[cfg(test)]
    pub(crate) fn collecting() -> (Self, CollectedEvents) {
        let (tx, rx) = mpsc::channel(QUEUE_CAPACITY);
        (Self { tx }, CollectedEvents(rx))
    }

    /// Queues `event` for the writer. A full or closed queue drops it with a warning; the call
    /// never waits and never fails on it.
    pub fn record(&self, event: NewUsageEvent) {
        match self.tx.try_send(Message::Event(event)) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                tracing::warn!("the usage queue is full; a usage event was dropped");
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                tracing::warn!("the usage writer has stopped; a usage event was dropped");
            }
        }
    }
}

/// What a [`UsageRecorder::collecting`] recorded.
#[cfg(test)]
pub(crate) struct CollectedEvents(Receiver<Message>);

#[cfg(test)]
impl CollectedEvents {
    /// The next recorded event, or `None` when every recorder is gone.
    pub(crate) async fn next(&mut self) -> Option<NewUsageEvent> {
        loop {
            if let Message::Event(event) = self.0.recv().await? {
                return Some(event);
            }
        }
    }
}

/// The writing end's handle: waits for the queued rows to be written or for every recorder to be
/// gone.
pub struct UsageWriterHandle {
    tx: WeakSender<Message>,
    done: JoinHandle<()>,
}

impl UsageWriterHandle {
    /// Waits until every event queued before this call is written, while recorders still live.
    pub async fn flush(&self) {
        let Some(tx) = self.tx.upgrade() else {
            return;
        };
        let (done, wait) = oneshot::channel();
        if tx.send(Message::Flush(done)).await.is_err() {
            return;
        }
        let _ = wait.await;
    }

    /// Waits until every `UsageRecorder` is gone and every queued event is written.
    pub async fn drain(self) {
        let _ = self.done.await;
    }
}

/// Starts the writer over `pool` and returns the recorder to share and the handle to wait on.
/// Must run inside a Tokio runtime.
pub(crate) fn channel(pool: PgPool) -> (UsageRecorder, UsageWriterHandle) {
    let (tx, rx) = mpsc::channel(QUEUE_CAPACITY);
    let done = tokio::spawn(write_events(pool, rx));
    let recorder = UsageRecorder { tx: tx.clone() };
    let writer = UsageWriterHandle {
        tx: tx.downgrade(),
        done,
    };
    (recorder, writer)
}

async fn write_events(pool: PgPool, mut rx: Receiver<Message>) {
    while let Some(message) = rx.recv().await {
        match message {
            Message::Event(event) => write_event(&pool, event).await,
            Message::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}

async fn write_event(pool: &PgPool, mut event: NewUsageEvent) {
    match insert_event(pool, &event).await {
        Ok(()) => {}
        Err(error) if is_foreign_key_violation(&error) => {
            event.actor_id = TOMBSTONE_USER_ID;
            match insert_event(pool, &event).await {
                Ok(()) => {}
                Err(error) if is_foreign_key_violation(&error) => {
                    tracing::debug!("a usage event was dropped because its owner is gone");
                }
                Err(error) => tracing::warn!(error = %error, "cannot record a usage event"),
            }
        }
        Err(error) => tracing::warn!(error = %error, "cannot record a usage event"),
    }
}

async fn insert_event(pool: &PgPool, event: &NewUsageEvent) -> Result<(), DataError> {
    let mut connection = pool.acquire().await.map_err(DataError::from)?;
    usage_events::insert(&mut connection, event).await?;
    Ok(())
}

fn is_foreign_key_violation(error: &DataError) -> bool {
    matches!(error, DataError::Query(source) if source.code() == Some(FOREIGN_KEY_VIOLATION))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axon_core::gateway::WireFormat;
    use axon_core::{
        OwnerId, SystemIdGenerator, TeamId, UsageEventId, UserId, UserRole, UserStatus,
    };
    use axon_data::usage_events::{self, NewUsageEvent, UsageOutcome};
    use axon_data::users::{self, NewUser, Profile};
    use axon_data::{TOMBSTONE_USER_ID, teams};
    use sqlx::PgPool;
    use time::OffsetDateTime;

    use super::*;

    async fn insert_user(pool: &PgPool, name: &str) -> UserId {
        let id = UserId::generate(&SystemIdGenerator);
        let user = NewUser {
            id,
            issuer: "https://issuer.test".to_owned(),
            subject: name.to_owned(),
            profile: Profile {
                email: Some(format!("{name}@example.test")),
                email_verified: false,
                display_name: name.to_owned(),
            },
            role: UserRole::Member,
            status: UserStatus::Active,
        };
        let mut tx = pool.begin().await.unwrap();
        users::insert(&mut tx, &user).await.unwrap().unwrap();
        tx.commit().await.unwrap();
        id
    }

    async fn insert_team(pool: &PgPool, creator: UserId) -> TeamId {
        let id = TeamId::generate(&SystemIdGenerator);
        let mut tx = pool.begin().await.unwrap();
        teams::create(&mut tx, id, "Team", creator).await.unwrap();
        tx.commit().await.unwrap();
        id
    }

    fn event(actor: UserId, owner: OwnerId, model: &str) -> NewUsageEvent {
        NewUsageEvent {
            id: UsageEventId::generate(&SystemIdGenerator),
            occurred_at: OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap(),
            actor_id: actor,
            owner_id: owner,
            front_door: WireFormat::OpenAiChat,
            requested_model: model.to_owned(),
            provider_id: None,
            model_id: None,
            input_tokens: 0,
            output_tokens: 0,
            cached_input_tokens: 0,
            tokens_estimated: false,
            ttft_ms: None,
            total_ms: 1,
            steps_tried: 0,
            outcome: UsageOutcome::Succeeded,
            error_code: None,
        }
    }

    async fn rows(pool: &PgPool, owner: OwnerId) -> Vec<usage_events::UsageEventRow> {
        let mut conn = pool.acquire().await.unwrap();
        usage_events::list_for_owner(&mut conn, owner, 10)
            .await
            .unwrap()
    }

    #[sqlx::test(migrator = "axon_data::MIGRATOR")]
    async fn flush_writes_queued_rows_while_a_recorder_lives(pool: PgPool) {
        let alice = insert_user(&pool, "alice").await;
        let (recorder, writer) = channel(pool.clone());

        recorder.record(event(alice, OwnerId::from(alice), "model-a"));
        writer.flush().await;
        let listed = rows(&pool, OwnerId::from(alice)).await;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].requested_model, "model-a");

        drop(recorder);
        writer.drain().await;
    }

    #[sqlx::test(migrator = "axon_data::MIGRATOR")]
    async fn drain_waits_for_the_last_recorder(pool: PgPool) {
        let alice = insert_user(&pool, "alice").await;
        let (recorder, writer) = channel(pool.clone());

        let task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            recorder.record(event(alice, OwnerId::from(alice), "late"));
        });
        writer.drain().await;
        task.await.unwrap();

        let listed = rows(&pool, OwnerId::from(alice)).await;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].requested_model, "late");
    }

    #[sqlx::test(migrator = "axon_data::MIGRATOR")]
    async fn rows_of_a_deleted_user_or_team_are_tombstoned_or_dropped(pool: PgPool) {
        let ada = insert_user(&pool, "ada").await;
        let bob = insert_user(&pool, "bob").await;
        let team = insert_team(&pool, bob).await;

        let mut tx = pool.begin().await.unwrap();
        users::delete(&mut tx, ada, OffsetDateTime::now_utc())
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let mut tx = pool.begin().await.unwrap();
        teams::delete(&mut tx, team).await.unwrap();
        tx.commit().await.unwrap();

        let (recorder, writer) = channel(pool.clone());
        recorder.record(event(ada, OwnerId::from(team), "team-call"));
        recorder.record(event(bob, OwnerId::from(team), "team-gone"));
        recorder.record(event(ada, OwnerId::from(bob), "bob-call"));
        recorder.record(event(bob, OwnerId::from(bob), "ok"));
        writer.flush().await;

        let listed = rows(&pool, OwnerId::from(bob)).await;
        let models: Vec<&str> = listed
            .iter()
            .map(|row| row.requested_model.as_str())
            .collect();
        assert!(models.contains(&"ok"), "{models:?}");
        assert!(models.contains(&"bob-call"), "{models:?}");
        let tombstoned = listed
            .iter()
            .find(|row| row.requested_model == "bob-call")
            .unwrap();
        assert_eq!(tombstoned.actor_id, TOMBSTONE_USER_ID);
        let next = listed
            .iter()
            .find(|row| row.requested_model == "ok")
            .unwrap();
        assert_eq!(next.actor_id, bob);
        assert_eq!(models.len(), 2);

        let dropped: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM usage_events WHERE requested_model IN ('team-call', 'team-gone')",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(dropped, 0);

        drop(recorder);
        writer.drain().await;
    }
}
