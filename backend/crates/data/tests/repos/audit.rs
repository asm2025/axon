//! The audit log.

use std::sync::Arc;

use axon_core::{
    AuditEventId, AuditKind, GatewayTokenId, ProviderCredentialId, SequentialIdGenerator,
    SystemIdGenerator, TeamId, TeamInviteId, TeamRole, UserId, UserRole, UserStatus,
};
use axon_data::audit::{AuditEvent, AuditFilter, AuditLog, AuditRecord};
use axon_data::{DataError, Pagination, ResultSet, users};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::support;

/// What the columns of a recorded event hold.
struct Columns {
    event: AuditEvent,
    kind: AuditKind,
    actor: UserId,
    user: Option<UserId>,
    team: Option<TeamId>,
    subject: Option<Uuid>,
    details: Value,
}

fn log() -> AuditLog {
    AuditLog::new(Arc::new(SequentialIdGenerator::new()))
}

fn user_id() -> UserId {
    UserId::generate(&SystemIdGenerator)
}

fn team_id() -> TeamId {
    TeamId::generate(&SystemIdGenerator)
}

fn at(second: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_800_000_000 + second).unwrap()
}

async fn record(pool: &PgPool, log: &AuditLog, event: &AuditEvent) -> AuditEventId {
    let mut connection = pool.acquire().await.unwrap();
    log.record(&mut connection, event).await.unwrap()
}

/// Records `event` as if it had happened at `occurred_at`.
async fn record_at(
    pool: &PgPool,
    log: &AuditLog,
    event: &AuditEvent,
    occurred_at: OffsetDateTime,
) -> AuditEventId {
    let id = record(pool, log, event).await;
    happened_at(pool, id, occurred_at).await;
    id
}

/// Makes the event `id` one that happened at `occurred_at`.
async fn happened_at(pool: &PgPool, id: AuditEventId, occurred_at: OffsetDateTime) {
    sqlx::query("UPDATE audit_log SET occurred_at = $2 WHERE id = $1")
        .bind(id.as_uuid())
        .bind(occurred_at)
        .execute(pool)
        .await
        .unwrap();
}

async fn list(
    pool: &PgPool,
    filter: &AuditFilter,
    page: u64,
    page_size: u64,
) -> Result<ResultSet<AuditRecord>, DataError> {
    let mut connection = pool.acquire().await.unwrap();
    let pagination = Pagination { page, page_size };
    log().list(&mut connection, filter, pagination).await
}

/// The ids of the first page of `filter`, and its total.
async fn found(pool: &PgPool, filter: AuditFilter) -> (Vec<AuditEventId>, u64) {
    let page = list(pool, &filter, 1, 100).await.unwrap();
    (
        page.data.iter().map(|record| record.id).collect(),
        page.total,
    )
}

/// One event of each kind, with the columns it is to fill.
#[expect(
    clippy::too_many_lines,
    reason = "a flat table with an entry for each of the 23 events"
)]
fn every_event() -> Vec<Columns> {
    let actor = user_id();
    let user = user_id();
    let team = team_id();
    let invite = TeamInviteId::generate(&SystemIdGenerator);
    let token = GatewayTokenId::generate(&SystemIdGenerator);
    let key = ProviderCredentialId::generate(&SystemIdGenerator);
    let columns = |event, kind, actor, user, team, subject, details| Columns {
        event,
        kind,
        actor,
        user,
        team,
        subject,
        details,
    };
    let by_admin = |event, kind| columns(event, kind, actor, Some(user), None, None, json!({}));
    let on_team_token = |event, kind, actor| {
        let subject = Some(token.as_uuid());
        columns(
            event,
            kind,
            actor,
            Some(user),
            Some(team),
            subject,
            json!({}),
        )
    };
    let on_team = |event, kind| columns(event, kind, actor, None, Some(team), None, json!({}));
    let on_invite = |event, kind| {
        let subject = Some(invite.as_uuid());
        columns(event, kind, actor, None, Some(team), subject, json!({}))
    };

    vec![
        columns(
            AuditEvent::UserProvisioned {
                user,
                status: UserStatus::Pending,
            },
            AuditKind::UserProvisioned,
            user,
            Some(user),
            None,
            None,
            json!({"status": "pending"}),
        ),
        columns(
            AuditEvent::BootstrapAdminGranted { user },
            AuditKind::BootstrapAdminGranted,
            user,
            Some(user),
            None,
            None,
            json!({}),
        ),
        by_admin(
            AuditEvent::UserApproved { actor, user },
            AuditKind::UserApproved,
        ),
        by_admin(
            AuditEvent::UserDisabled { actor, user },
            AuditKind::UserDisabled,
        ),
        by_admin(
            AuditEvent::UserEnabled { actor, user },
            AuditKind::UserEnabled,
        ),
        columns(
            AuditEvent::RoleChanged {
                actor,
                user,
                from: UserRole::Member,
                to: UserRole::Admin,
            },
            AuditKind::RoleChanged,
            actor,
            Some(user),
            None,
            None,
            json!({"from": "member", "to": "admin"}),
        ),
        by_admin(
            AuditEvent::UserDeleted { actor, user },
            AuditKind::UserDeleted,
        ),
        on_team_token(
            AuditEvent::GatewayTokenCreated {
                user,
                team: Some(team),
                token,
            },
            AuditKind::GatewayTokenCreated,
            user,
        ),
        on_team_token(
            AuditEvent::GatewayTokenRevoked {
                actor,
                user,
                team: Some(team),
                token,
            },
            AuditKind::GatewayTokenRevoked,
            actor,
        ),
        on_team(
            AuditEvent::TeamCreated { actor, team },
            AuditKind::TeamCreated,
        ),
        on_team(
            AuditEvent::TeamRenamed { actor, team },
            AuditKind::TeamRenamed,
        ),
        on_team(
            AuditEvent::TeamDeleted { actor, team },
            AuditKind::TeamDeleted,
        ),
        on_invite(
            AuditEvent::TeamInviteCreated {
                actor,
                team,
                invite,
            },
            AuditKind::TeamInviteCreated,
        ),
        on_invite(
            AuditEvent::TeamInviteRevoked {
                actor,
                team,
                invite,
            },
            AuditKind::TeamInviteRevoked,
        ),
        columns(
            AuditEvent::TeamMemberJoined { user, team, invite },
            AuditKind::TeamMemberJoined,
            user,
            Some(user),
            Some(team),
            Some(invite.as_uuid()),
            json!({}),
        ),
        columns(
            AuditEvent::TeamMemberRemoved { actor, team, user },
            AuditKind::TeamMemberRemoved,
            actor,
            Some(user),
            Some(team),
            None,
            json!({}),
        ),
        columns(
            AuditEvent::TeamMemberLeft { user, team },
            AuditKind::TeamMemberLeft,
            user,
            Some(user),
            Some(team),
            None,
            json!({}),
        ),
        columns(
            AuditEvent::TeamRoleChanged {
                actor,
                team,
                user,
                from: TeamRole::Owner,
                to: TeamRole::Member,
            },
            AuditKind::TeamRoleChanged,
            actor,
            Some(user),
            Some(team),
            None,
            json!({"from": "owner", "to": "member"}),
        ),
        columns(
            AuditEvent::ProviderKeyCreated {
                actor,
                team: Some(team),
                key,
                provider_id: "groq".to_owned(),
            },
            AuditKind::ProviderKeyCreated,
            actor,
            None,
            Some(team),
            Some(key.as_uuid()),
            json!({"provider": "groq"}),
        ),
        columns(
            AuditEvent::ProviderKeyRotated {
                actor: user,
                team: None,
                key,
                provider_id: "groq".to_owned(),
            },
            AuditKind::ProviderKeyRotated,
            user,
            Some(user),
            None,
            Some(key.as_uuid()),
            json!({"provider": "groq"}),
        ),
        columns(
            AuditEvent::ProviderKeyDeleted {
                actor,
                team: Some(team),
                key,
                provider_id: "gemini".to_owned(),
            },
            AuditKind::ProviderKeyDeleted,
            actor,
            None,
            Some(team),
            Some(key.as_uuid()),
            json!({"provider": "gemini"}),
        ),
        columns(
            AuditEvent::ProviderEnabled {
                actor,
                provider_id: "groq".to_owned(),
            },
            AuditKind::ProviderEnabled,
            actor,
            None,
            None,
            None,
            json!({"provider": "groq"}),
        ),
        columns(
            AuditEvent::ProviderDisabled {
                actor,
                provider_id: "gemini".to_owned(),
            },
            AuditKind::ProviderDisabled,
            actor,
            None,
            None,
            None,
            json!({"provider": "gemini"}),
        ),
    ]
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn every_event_maps_to_its_columns(pool: PgPool) {
    let events = every_event();
    assert_eq!(events.len(), 23);
    let log = log();
    let ids = SequentialIdGenerator::new();

    let mut recorded = Vec::new();
    for columns in &events {
        assert_eq!(columns.event.kind(), columns.kind);
        let id = record(&pool, &log, &columns.event).await;
        assert_eq!(id, AuditEventId::generate(&ids));
        recorded.push(id);
    }

    let page = list(&pool, &AuditFilter::default(), 1, 100).await.unwrap();

    assert_eq!(page.total, 23);
    // `zip` below would hide a short page.
    assert_eq!(page.data.len(), 23);
    // The newest comes first.
    let expected: Vec<_> = events
        .into_iter()
        .zip(recorded)
        .rev()
        .zip(&page.data)
        .map(|((columns, id), listed)| AuditRecord {
            id,
            occurred_at: listed.occurred_at,
            kind: columns.kind,
            actor_id: columns.actor,
            subject_user_id: columns.user,
            subject_team_id: columns.team,
            subject_id: columns.subject,
            details: columns.details,
        })
        .collect();
    assert_eq!(page.data, expected);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn key_and_provider_events_carry_only_ids_and_the_provider(pool: PgPool) {
    let log = log();
    let actor = user_id();
    let team = team_id();
    let key = ProviderCredentialId::generate(&SystemIdGenerator);
    let events = [
        AuditEvent::ProviderKeyCreated {
            actor,
            team: None,
            key,
            provider_id: "groq".to_owned(),
        },
        AuditEvent::ProviderKeyRotated {
            actor,
            team: Some(team),
            key,
            provider_id: "groq".to_owned(),
        },
        AuditEvent::ProviderKeyDeleted {
            actor,
            team: None,
            key,
            provider_id: "gemini".to_owned(),
        },
        AuditEvent::ProviderEnabled {
            actor,
            provider_id: "groq".to_owned(),
        },
        AuditEvent::ProviderDisabled {
            actor,
            provider_id: "gemini".to_owned(),
        },
    ];
    for event in &events {
        record(&pool, &log, event).await;
    }

    let page = list(&pool, &AuditFilter::default(), 1, 100).await.unwrap();
    assert_eq!(page.total, 5);
    for record in &page.data {
        let details = record.details.as_object().unwrap();
        assert_eq!(
            details.keys().map(String::as_str).collect::<Vec<_>>(),
            ["provider"],
            "only the provider id is recorded"
        );
        for forbidden in ["label", "hint", "secret"] {
            assert!(!details.contains_key(forbidden), "{forbidden}");
        }
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn recording_in_a_rolled_back_transaction_leaves_nothing(pool: PgPool) {
    let log = log();
    let event = AuditEvent::BootstrapAdminGranted { user: user_id() };
    let mut tx = pool.begin().await.unwrap();

    let id = log.record(&mut tx, &event).await.unwrap();

    let everything = Pagination {
        page: 1,
        page_size: 100,
    };
    let inside = log
        .list(&mut tx, &AuditFilter::default(), everything)
        .await
        .unwrap();
    assert_eq!(inside.data[0].id, id);
    tx.rollback().await.unwrap();
    assert_eq!(found(&pool, AuditFilter::default()).await, (vec![], 0));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn events_of_one_instant_are_listed_by_id_the_later_first(pool: PgPool) {
    let log = log();
    let event = AuditEvent::BootstrapAdminGranted { user: user_id() };

    let mut ids = Vec::new();
    for _ in 0..5 {
        ids.push(record(&pool, &log, &event).await);
    }
    // Rewritten out of order, so that the table holds them in neither order of their ids.
    for index in [2, 0, 4, 1, 3] {
        happened_at(&pool, ids[index], at(0)).await;
    }

    assert!(ids.is_sorted_by_key(|id| id.as_uuid()));
    ids.reverse();
    assert_eq!(found(&pool, AuditFilter::default()).await, (ids, 5));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn list_filters_by_kind_time_and_user_and_pages(pool: PgPool) {
    let log = log();
    let (admin, ada, bob, team) = (user_id(), user_id(), user_id(), team_id());
    let approved_ada = AuditEvent::UserApproved {
        actor: admin,
        user: ada,
    };
    let by_ada = AuditEvent::TeamCreated { actor: ada, team };
    let approved_bob = AuditEvent::UserApproved {
        actor: admin,
        user: bob,
    };
    let renamed = AuditEvent::TeamRenamed { actor: admin, team };
    let first = record_at(&pool, &log, &approved_ada, at(0)).await;
    let second = record_at(&pool, &log, &by_ada, at(1)).await;
    let third = record_at(&pool, &log, &approved_bob, at(2)).await;
    let fourth = record_at(&pool, &log, &renamed, at(3)).await;

    let any = AuditFilter::default;
    for (filter, expected) in [
        (any(), vec![fourth, third, second, first]),
        (
            AuditFilter {
                kind: Some(AuditKind::UserApproved),
                ..any()
            },
            vec![third, first],
        ),
        (
            AuditFilter {
                from: Some(at(1)),
                ..any()
            },
            vec![fourth, third, second],
        ),
        (
            AuditFilter {
                to: Some(at(2)),
                ..any()
            },
            vec![second, first],
        ),
        (
            AuditFilter {
                user: Some(ada),
                ..any()
            },
            vec![second, first],
        ),
        (
            AuditFilter {
                user: Some(bob),
                ..any()
            },
            vec![third],
        ),
        (
            AuditFilter {
                kind: Some(AuditKind::UserApproved),
                from: Some(at(0)),
                to: Some(at(2)),
                user: Some(admin),
            },
            vec![first],
        ),
    ] {
        let total = expected.len() as u64;
        assert_eq!(found(&pool, filter).await, (expected, total));
    }

    let of_admin = AuditFilter {
        user: Some(admin),
        ..any()
    };
    for (page, expected) in [(1, vec![fourth, third]), (2, vec![first]), (3, vec![])] {
        let listed = list(&pool, &of_admin, page, 2).await.unwrap();
        let ids: Vec<_> = listed.data.iter().map(|record| record.id).collect();
        assert_eq!((ids, listed.total), (expected, 3), "page {page}");
        assert_eq!(
            listed.pagination.map(|p| (p.page, p.page_size)),
            Some((page, 2))
        );
    }

    for (page, page_size) in [(0, 10), (1, 0), (1, 101), (u64::MAX, 10)] {
        assert!(
            matches!(
                list(&pool, &any(), page, page_size).await,
                Err(DataError::InvalidPagination)
            ),
            "page {page}, page_size {page_size}"
        );
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn delete_before_removes_only_older_rows(pool: PgPool) {
    let log = log();
    let cutoff = at(0);
    let event = AuditEvent::BootstrapAdminGranted { user: user_id() };
    record_at(&pool, &log, &event, cutoff - Duration::SECOND).await;
    let on_the_cutoff = record_at(&pool, &log, &event, cutoff).await;
    let after = record_at(&pool, &log, &event, cutoff + Duration::SECOND).await;
    let mut connection = pool.acquire().await.unwrap();

    let deleted = log.delete_before(&mut connection, cutoff).await.unwrap();

    assert_eq!(deleted, 1);
    assert_eq!(
        found(&pool, AuditFilter::default()).await,
        (vec![after, on_the_cutoff], 2)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn rows_survive_the_users_they_name(pool: PgPool) {
    let admin = support::user(&pool, "admin", UserRole::Admin, UserStatus::Active).await;
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let log = log();
    let approved = AuditEvent::UserApproved {
        actor: admin.id,
        user: ada.id,
    };
    let created = AuditEvent::GatewayTokenCreated {
        user: ada.id,
        team: None,
        token: GatewayTokenId::generate(&SystemIdGenerator),
    };
    record(&pool, &log, &approved).await;
    record(&pool, &log, &created).await;
    let of_ada = AuditFilter {
        user: Some(ada.id),
        ..AuditFilter::default()
    };
    let before = list(&pool, &of_ada, 1, 100).await.unwrap().data;
    assert_eq!(before.len(), 2);
    let mut tx = pool.begin().await.unwrap();

    let deleted = users::delete(&mut tx, ada.id, at(0)).await;
    assert!(deleted.unwrap().is_some());
    tx.commit().await.unwrap();

    assert_eq!(list(&pool, &of_ada, 1, 100).await.unwrap().data, before);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn gateway_token_events_record_team_and_distinct_actor(pool: PgPool) {
    let log = log();
    let owner = support::user(&pool, "owner", UserRole::Member, UserStatus::Active).await;
    let member = support::user(&pool, "member", UserRole::Member, UserStatus::Active).await;
    let team = support::team(&pool, "Team", owner.id).await;
    let token = GatewayTokenId::generate(&SystemIdGenerator);
    let created = AuditEvent::GatewayTokenCreated {
        user: member.id,
        team: Some(team.id),
        token,
    };
    let revoked = AuditEvent::GatewayTokenRevoked {
        actor: owner.id,
        user: member.id,
        team: Some(team.id),
        token,
    };
    record(&pool, &log, &created).await;
    record(&pool, &log, &revoked).await;

    let page = list(&pool, &AuditFilter::default(), 1, 100).await.unwrap();
    assert_eq!(page.data.len(), 2);
    let expected = |kind, actor, user| AuditRecord {
        id: page
            .data
            .iter()
            .find(|record| record.kind == kind)
            .unwrap()
            .id,
        occurred_at: page
            .data
            .iter()
            .find(|record| record.kind == kind)
            .unwrap()
            .occurred_at,
        kind,
        actor_id: actor,
        subject_user_id: Some(user),
        subject_team_id: Some(team.id),
        subject_id: Some(token.as_uuid()),
        details: json!({}),
    };
    assert_eq!(
        page.data,
        vec![
            expected(AuditKind::GatewayTokenRevoked, owner.id, member.id),
            expected(AuditKind::GatewayTokenCreated, member.id, member.id),
        ]
    );
}
