//! The usage events repository and how deletions treat the rows.

use std::pin::pin;
use std::time::Duration;

use axon_core::gateway::WireFormat;
use axon_core::{OwnerId, SystemIdGenerator, TeamRole, UsageEventId, UserRole, UserStatus};
use axon_data::usage_events::{self, NewUsageEvent, UsageOutcome};
use axon_data::{TOMBSTONE_USER_ID, teams, users};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::time::timeout;
use uuid::Uuid;

use crate::support;

fn now() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap()
}

fn event(
    actor: axon_core::UserId,
    owner: OwnerId,
    model: String,
    outcome: UsageOutcome,
) -> NewUsageEvent {
    NewUsageEvent {
        id: UsageEventId::generate(&SystemIdGenerator),
        occurred_at: now(),
        actor_id: actor,
        owner_id: owner,
        front_door: WireFormat::OpenAiChat,
        requested_model: model,
        provider_id: None,
        model_id: None,
        input_tokens: 0,
        output_tokens: 0,
        cached_input_tokens: 0,
        tokens_estimated: false,
        ttft_ms: None,
        total_ms: 5,
        steps_tried: 0,
        outcome,
        error_code: None,
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn insert_and_list_usage_events_for_owner(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let team = support::team(&pool, "Team", bob.id).await;
    let mut conn = pool.acquire().await.unwrap();

    let mut succeeded = event(
        ada.id,
        OwnerId::from(ada.id),
        "m".repeat(300),
        UsageOutcome::Succeeded,
    );
    succeeded.occurred_at = now() - time::Duration::minutes(3);
    succeeded.provider_id = Some("groq".into());
    succeeded.model_id = Some("m".into());
    succeeded.input_tokens = 12;
    succeeded.output_tokens = 7;
    succeeded.cached_input_tokens = 3;
    succeeded.ttft_ms = Some(42);
    succeeded.total_ms = 90;
    succeeded.steps_tried = 2;
    let first = usage_events::insert(&mut conn, &succeeded).await.unwrap();
    assert_eq!(first.outcome, UsageOutcome::Succeeded);
    assert_eq!(first.input_tokens, 12);
    assert_eq!(first.ttft_ms, Some(42));
    assert_eq!(first.front_door, "openai_chat");
    assert_eq!(first.requested_model.len(), 300);

    let mut failed = event(
        ada.id,
        OwnerId::from(ada.id),
        "alias".into(),
        UsageOutcome::Failed,
    );
    failed.occurred_at = now() - time::Duration::minutes(2);
    failed.error_code = Some("provider_failed".into());
    usage_events::insert(&mut conn, &failed).await.unwrap();

    let mut canceled = event(
        ada.id,
        OwnerId::from(ada.id),
        "alias".into(),
        UsageOutcome::Canceled,
    );
    canceled.occurred_at = now() - time::Duration::minutes(1);
    canceled.tokens_estimated = true;
    usage_events::insert(&mut conn, &canceled).await.unwrap();

    let team_event = event(
        ada.id,
        OwnerId::from(team.id),
        "team-alias".into(),
        UsageOutcome::Succeeded,
    );
    usage_events::insert(&mut conn, &team_event).await.unwrap();

    let personal = usage_events::list_for_owner(&mut conn, OwnerId::from(ada.id), 10)
        .await
        .unwrap();
    assert_eq!(personal.len(), 3);
    assert_eq!(personal[0].outcome, UsageOutcome::Canceled);
    assert!(personal[0].tokens_estimated);
    assert_eq!(personal[1].outcome, UsageOutcome::Failed);
    assert_eq!(personal[1].provider_id, None);
    assert_eq!(personal[1].model_id, None);
    assert_eq!(personal[1].ttft_ms, None);
    assert_eq!(personal[1].error_code.as_deref(), Some("provider_failed"));
    assert_eq!(personal[2], first);
    let limited = usage_events::list_for_owner(&mut conn, OwnerId::from(ada.id), 1)
        .await
        .unwrap();
    assert_eq!(limited.len(), 1);

    let team_rows = usage_events::list_for_owner(&mut conn, OwnerId::from(team.id), 10)
        .await
        .unwrap();
    assert_eq!(team_rows.len(), 1);
    assert_eq!(team_rows[0].requested_model, "team-alias");
    let bob_rows = usage_events::list_for_owner(&mut conn, OwnerId::from(bob.id), 10)
        .await
        .unwrap();
    assert_eq!(bob_rows.len(), 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn deleting_user_cascades_personal_usage_and_tombstones_team_usage(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let team = support::team(&pool, "Team", bob.id).await;
    let mut conn = pool.acquire().await.unwrap();
    let personal = usage_events::insert(
        &mut conn,
        &event(
            ada.id,
            OwnerId::from(ada.id),
            "mine".into(),
            UsageOutcome::Succeeded,
        ),
    )
    .await
    .unwrap();
    let team_row = usage_events::insert(
        &mut conn,
        &event(
            ada.id,
            OwnerId::from(team.id),
            "team".into(),
            UsageOutcome::Succeeded,
        ),
    )
    .await
    .unwrap();

    let mut tx = pool.begin().await.unwrap();
    assert_eq!(
        users::delete(&mut tx, ada.id, now()).await.unwrap(),
        Some(vec![])
    );
    tx.commit().await.unwrap();

    let gone: i64 = sqlx::query_scalar("SELECT count(*) FROM usage_events WHERE id = $1")
        .bind(personal.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(gone, 0, "personal usage cascaded with its owner");
    let actor: Uuid = sqlx::query_scalar("SELECT actor_id FROM usage_events WHERE id = $1")
        .bind(team_row.id.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(actor, TOMBSTONE_USER_ID.as_uuid());
}

/// A deletion of a team and one of a former member share no team or user lock, so both lock the
/// team's usage events in id order after every earlier row.
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn team_and_user_deletions_lock_usage_events_in_order(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let team = support::team(&pool, "Team", ada.id).await;
    let mut tx = pool.begin().await.unwrap();
    assert!(
        teams::add_member(&mut tx, team.id, bob.id, TeamRole::Owner)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let (low, high) = (Uuid::from_u128(1), Uuid::from_u128(2));
    for id in [high, low] {
        sqlx::query(
            "INSERT INTO usage_events (id, actor_id, owner_id, front_door, requested_model, total_ms, outcome)
             VALUES ($1, $2, $3, 'openai_chat', 'm', 1, 'succeeded')",
        )
        .bind(id)
        .bind(ada.id.as_uuid())
        .bind(team.id.as_uuid())
        .execute(&mut *conn)
        .await
        .unwrap();
    }
    let mut tx = pool.begin().await.unwrap();
    assert!(
        teams::remove_member(&mut tx, team.id, ada.id)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();

    for held in [low, high] {
        for deletes_team in [true, false] {
            let mut holder = pool.begin().await.unwrap();
            sqlx::query("SELECT id FROM usage_events WHERE id = $1 FOR UPDATE")
                .bind(held)
                .execute(&mut *holder)
                .await
                .unwrap();
            let mut deleting = pool.begin().await.unwrap();
            {
                let mut waiting = pin!(async {
                    if deletes_team {
                        teams::delete(&mut deleting, team.id).await.map(|_| ())
                    } else {
                        users::delete(&mut deleting, ada.id, now())
                            .await
                            .map(|_| ())
                    }
                });
                assert!(
                    timeout(Duration::from_millis(200), &mut waiting)
                        .await
                        .is_err(),
                    "team {deletes_team}: no wait at usage event {held}"
                );
                holder.rollback().await.unwrap();
                timeout(Duration::from_secs(5), waiting)
                    .await
                    .unwrap()
                    .unwrap();
            }
            deleting.rollback().await.unwrap();
        }
    }
}
