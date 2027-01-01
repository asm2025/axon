//! What the schema itself guarantees, and how a refused statement reads.

use std::error::Error;

use axon_core::{GatewayTokenId, SystemIdGenerator, UserRole, UserStatus};
use axon_data::{DataError, TOMBSTONE_ISSUER, TOMBSTONE_USER_ID};
use sqlx::migrate::{Migration, MigrationType, Migrator};
use sqlx::{PgPool, SqlSafeStr};
use uuid::Uuid;

use crate::support::{self, everything_said};

/// A user with a membership and a token (`...01`), a team (`...02`), and an owner of each kind that
/// has no row yet (`...03` and `...04`).
const FIXTURE: &str = "
    INSERT INTO owners (id, kind) VALUES
        ('00000000-0000-7000-8000-000000000001', 'user'),
        ('00000000-0000-7000-8000-000000000002', 'team'),
        ('00000000-0000-7000-8000-000000000003', 'user'),
        ('00000000-0000-7000-8000-000000000004', 'team');
    INSERT INTO users (id, issuer, subject, display_name, role, status)
        VALUES ('00000000-0000-7000-8000-000000000001', 'issuer', 'one', 'One', 'member', 'active');
    INSERT INTO teams (id, name) VALUES ('00000000-0000-7000-8000-000000000002', 'Team');
    INSERT INTO team_members (team_id, user_id, role)
        VALUES ('00000000-0000-7000-8000-000000000002', '00000000-0000-7000-8000-000000000001', 'owner');
    INSERT INTO gateway_tokens (id, user_id, name, prefix, hash)
        VALUES ('00000000-0000-7000-8000-000000000005', '00000000-0000-7000-8000-000000000001',
                'token', repeat('a', 12), decode(repeat('00', 32), 'hex'));
    INSERT INTO providers (id, enabled, experimental) VALUES ('groq', true, false);
    INSERT INTO routes (id, owner_id, alias, created_by, updated_by)
        VALUES ('00000000-0000-7000-8000-000000000020', '00000000-0000-7000-8000-000000000001',
                'chat', '00000000-0000-7000-8000-000000000001',
                '00000000-0000-7000-8000-000000000001');
    INSERT INTO usage_events
        (id, actor_id, owner_id, front_door, requested_model, total_ms, outcome)
        VALUES ('00000000-0000-7000-8000-000000000050', '00000000-0000-7000-8000-000000000001',
                '00000000-0000-7000-8000-000000000001', 'openai_chat', 'groq/m', 10, 'succeeded');
";

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn tombstone_exists_and_is_disabled(pool: PgPool) {
    let row: (String, String, String, String, String, String) = sqlx::query_as(
        "SELECT u.issuer, u.subject, u.display_name, u.role, u.status, o.kind
         FROM users u JOIN owners o ON o.id = u.id
         WHERE u.id = $1",
    )
    .bind(TOMBSTONE_USER_ID.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();

    assert_eq!(
        TOMBSTONE_USER_ID.to_string(),
        "00000000-0000-7000-8000-000000000000"
    );
    assert_eq!(row.0, TOMBSTONE_ISSUER);
    assert_eq!(row.1, "tombstone");
    assert_eq!(row.2, "Deleted user");
    assert_eq!(row.3, "member");
    assert_eq!(row.4, "disabled");
    assert_eq!(row.5, "user");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn checks_refuse_bad_values(pool: PgPool) {
    sqlx::raw_sql(FIXTURE).execute(&pool).await.unwrap();
    let cases = [
        (
            "INSERT INTO users (id, issuer, subject, display_name, role, status)
             VALUES ('00000000-0000-7000-8000-000000000003', 'issuer', 'x', 'X', 'root', 'active')",
            "users_role_check",
        ),
        (
            "INSERT INTO users (id, issuer, subject, display_name, role, status)
             VALUES ('00000000-0000-7000-8000-000000000003', 'issuer', 'x', 'X', 'member', 'banned')",
            "users_status_check",
        ),
        (
            "INSERT INTO users (id, issuer, subject, display_name, role, status)
             VALUES ('00000000-0000-7000-8000-000000000003', 'issuer', 'x', '', 'member', 'active')",
            "users_display_name_check",
        ),
        (
            "INSERT INTO teams (id, name)
             VALUES ('00000000-0000-7000-8000-000000000004', repeat('a', 101))",
            "teams_name_check",
        ),
        (
            "INSERT INTO gateway_tokens (id, user_id, name, prefix, hash)
             VALUES ('00000000-0000-7000-8000-000000000006', '00000000-0000-7000-8000-000000000001',
                     'short hash', repeat('a', 12), decode(repeat('01', 31), 'hex'))",
            "gateway_tokens_hash_check",
        ),
        (
            "INSERT INTO gateway_tokens (id, user_id, name, prefix, hash)
             VALUES ('00000000-0000-7000-8000-000000000006', '00000000-0000-7000-8000-000000000001',
                     'long prefix', repeat('a', 13), decode(repeat('02', 32), 'hex'))",
            "gateway_tokens_prefix_check",
        ),
        (
            "INSERT INTO team_invites (id, team_id, code_hash, created_by, expires_at, redeemed_by)
             VALUES ('00000000-0000-7000-8000-000000000007', '00000000-0000-7000-8000-000000000002',
                     decode(repeat('03', 32), 'hex'), '00000000-0000-7000-8000-000000000001',
                     now(), '00000000-0000-7000-8000-000000000001')",
            "team_invites_check",
        ),
        (
            "INSERT INTO audit_log (id, kind, actor_id)
             VALUES ('00000000-0000-7000-8000-000000000008', 'user_promoted',
                     '00000000-0000-7000-8000-000000000001')",
            "audit_log_kind_check",
        ),
        (
            "INSERT INTO providers (id, enabled, experimental) VALUES ('', true, false)",
            "providers_id_check",
        ),
        (
            "INSERT INTO provider_credentials
                 (id, owner_id, provider_id, label, status, created_by, updated_by)
             VALUES ('00000000-0000-7000-8000-000000000010',
                     '00000000-0000-7000-8000-000000000001', 'groq', '', 'unchecked',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001')",
            "provider_credentials_label_check",
        ),
        (
            "INSERT INTO provider_credentials
                 (id, owner_id, provider_id, label, status, created_by, updated_by)
             VALUES ('00000000-0000-7000-8000-000000000011',
                     '00000000-0000-7000-8000-000000000001', 'groq', 'Key', 'expired',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001')",
            "provider_credentials_status_check",
        ),
        (
            "INSERT INTO provider_credentials
                 (id, owner_id, provider_id, label, secret, status, created_by, updated_by)
             VALUES ('00000000-0000-7000-8000-000000000012',
                     '00000000-0000-7000-8000-000000000001', 'groq', 'Key',
                     decode('', 'hex'), 'unchecked',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001')",
            "provider_credentials_secret_check",
        ),
        (
            "INSERT INTO models (provider_id, model_id, source_date)
             VALUES ('', 'm', '2026-12-31')",
            "models_provider_id_check",
        ),
        (
            "INSERT INTO models (provider_id, model_id, source_date)
             VALUES ('groq', '', '2026-12-31')",
            "models_model_id_check",
        ),
        (
            "INSERT INTO models (provider_id, model_id, source_date)
             VALUES ('groq', repeat('m', 201), '2026-12-31')",
            "models_model_id_check",
        ),
        (
            "INSERT INTO models (provider_id, model_id, display_name, source_date)
             VALUES ('groq', 'm', '', '2026-12-31')",
            "models_display_name_check",
        ),
        (
            "INSERT INTO models (provider_id, model_id, context_window, source_date)
             VALUES ('groq', 'm', 0, '2026-12-31')",
            "models_context_window_check",
        ),
        (
            "INSERT INTO models (provider_id, model_id, max_output_tokens, source_date)
             VALUES ('groq', 'm', 0, '2026-12-31')",
            "models_max_output_tokens_check",
        ),
        (
            "INSERT INTO routes (id, owner_id, alias, created_by, updated_by)
             VALUES ('00000000-0000-7000-8000-000000000030',
                     '00000000-0000-7000-8000-000000000001', 'Bad',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001')",
            "routes_alias_check",
        ),
        (
            "INSERT INTO route_steps
                 (id, route_id, owner_id, position, provider_id, model_id)
             VALUES ('00000000-0000-7000-8000-000000000031',
                     '00000000-0000-7000-8000-000000000020',
                     '00000000-0000-7000-8000-000000000001', -1, 'groq', 'm')",
            "route_steps_position_check",
        ),
        (
            "INSERT INTO route_steps
                 (id, route_id, owner_id, position, provider_id, model_id)
             VALUES ('00000000-0000-7000-8000-000000000032',
                     '00000000-0000-7000-8000-000000000020',
                     '00000000-0000-7000-8000-000000000001', 0, '', 'm')",
            "route_steps_provider_id_check",
        ),
        (
            "INSERT INTO route_steps
                 (id, route_id, owner_id, position, provider_id, model_id)
             VALUES ('00000000-0000-7000-8000-000000000033',
                     '00000000-0000-7000-8000-000000000020',
                     '00000000-0000-7000-8000-000000000001', 0, 'groq', '')",
            "route_steps_model_id_check",
        ),
        (
            "INSERT INTO route_steps
                 (id, route_id, owner_id, position, provider_id, model_id)
             VALUES ('00000000-0000-7000-8000-000000000034',
                     '00000000-0000-7000-8000-000000000020',
                     '00000000-0000-7000-8000-000000000001', 0, 'groq', repeat('m', 201))",
            "route_steps_model_id_check",
        ),
        (
            "INSERT INTO usage_events
                 (id, actor_id, owner_id, front_door, requested_model, total_ms, outcome)
             VALUES ('00000000-0000-7000-8000-000000000051',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001', 'other', 'm', 1, 'succeeded')",
            "usage_events_front_door_check",
        ),
        (
            "INSERT INTO usage_events
                 (id, actor_id, owner_id, front_door, requested_model, total_ms, outcome)
             VALUES ('00000000-0000-7000-8000-000000000052',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001', 'openai_chat', '', 1, 'succeeded')",
            "usage_events_requested_model_check",
        ),
        (
            "INSERT INTO usage_events
                 (id, actor_id, owner_id, front_door, requested_model, total_ms, outcome)
             VALUES ('00000000-0000-7000-8000-000000000053',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001', 'openai_chat', repeat('m', 301), 1,
                     'succeeded')",
            "usage_events_requested_model_check",
        ),
        (
            "INSERT INTO usage_events
                 (id, actor_id, owner_id, front_door, requested_model, provider_id, model_id,
                  total_ms, outcome)
             VALUES ('00000000-0000-7000-8000-000000000054',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001', 'openai_chat', 'm', '', 'x', 1,
                     'succeeded')",
            "usage_events_provider_id_check",
        ),
        (
            "INSERT INTO usage_events
                 (id, actor_id, owner_id, front_door, requested_model, provider_id, model_id,
                  total_ms, outcome)
             VALUES ('00000000-0000-7000-8000-000000000055',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001', 'openai_chat', 'm', 'groq', '', 1,
                     'succeeded')",
            "usage_events_model_id_check",
        ),
        (
            "INSERT INTO usage_events
                 (id, actor_id, owner_id, front_door, requested_model, provider_id,
                  total_ms, outcome)
             VALUES ('00000000-0000-7000-8000-000000000056',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001', 'openai_chat', 'm', 'groq', 1,
                     'succeeded')",
            "usage_events_check",
        ),
        (
            "INSERT INTO usage_events
                 (id, actor_id, owner_id, front_door, requested_model, input_tokens, total_ms,
                  outcome)
             VALUES ('00000000-0000-7000-8000-000000000057',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001', 'openai_chat', 'm', -1, 1,
                     'succeeded')",
            "usage_events_input_tokens_check",
        ),
        (
            "INSERT INTO usage_events
                 (id, actor_id, owner_id, front_door, requested_model, output_tokens, total_ms,
                  outcome)
             VALUES ('00000000-0000-7000-8000-000000000058',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001', 'openai_chat', 'm', -1, 1,
                     'succeeded')",
            "usage_events_output_tokens_check",
        ),
        (
            "INSERT INTO usage_events
                 (id, actor_id, owner_id, front_door, requested_model, cached_input_tokens,
                  total_ms, outcome)
             VALUES ('00000000-0000-7000-8000-000000000059',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001', 'openai_chat', 'm', -1, 1,
                     'succeeded')",
            "usage_events_cached_input_tokens_check",
        ),
        (
            "INSERT INTO usage_events
                 (id, actor_id, owner_id, front_door, requested_model, ttft_ms, total_ms, outcome)
             VALUES ('00000000-0000-7000-8000-00000000005a',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001', 'openai_chat', 'm', -1, 1,
                     'succeeded')",
            "usage_events_ttft_ms_check",
        ),
        (
            "INSERT INTO usage_events
                 (id, actor_id, owner_id, front_door, requested_model, total_ms, outcome)
             VALUES ('00000000-0000-7000-8000-00000000005b',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001', 'openai_chat', 'm', -1, 'succeeded')",
            "usage_events_total_ms_check",
        ),
        (
            "INSERT INTO usage_events
                 (id, actor_id, owner_id, front_door, requested_model, total_ms, steps_tried,
                  outcome)
             VALUES ('00000000-0000-7000-8000-00000000005c',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001', 'openai_chat', 'm', 1, -1,
                     'succeeded')",
            "usage_events_steps_tried_check",
        ),
        (
            "INSERT INTO usage_events
                 (id, actor_id, owner_id, front_door, requested_model, total_ms, outcome)
             VALUES ('00000000-0000-7000-8000-00000000005d',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001', 'openai_chat', 'm', 1, 'pending')",
            "usage_events_outcome_check",
        ),
        (
            "INSERT INTO usage_events
                 (id, actor_id, owner_id, front_door, requested_model, total_ms, outcome,
                  error_code)
             VALUES ('00000000-0000-7000-8000-00000000005e',
                     '00000000-0000-7000-8000-000000000001',
                     '00000000-0000-7000-8000-000000000001', 'openai_chat', 'm', 1, 'failed',
                     '')",
            "usage_events_error_code_check",
        ),
    ];

    for (statement, constraint) in cases {
        let error = sqlx::query(statement).execute(&pool).await.unwrap_err();

        let error = error.as_database_error().unwrap();
        assert_eq!(error.code().as_deref(), Some("23514"), "{constraint}");
        assert_eq!(error.constraint(), Some(constraint));
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn route_uniqueness_is_per_owner(pool: PgPool) {
    sqlx::raw_sql(FIXTURE).execute(&pool).await.unwrap();
    let refused = sqlx::query(
        "INSERT INTO routes (id, owner_id, alias, created_by, updated_by)
         VALUES ('00000000-0000-7000-8000-000000000021', '00000000-0000-7000-8000-000000000001',
                 'chat', '00000000-0000-7000-8000-000000000001',
                 '00000000-0000-7000-8000-000000000001')",
    )
    .execute(&pool)
    .await
    .unwrap_err();
    let error = refused.as_database_error().unwrap();
    assert_eq!(error.code().as_deref(), Some("23505"));
    assert_eq!(error.constraint(), Some("routes_owner_id_alias_key"));

    sqlx::query(
        "INSERT INTO routes (id, owner_id, alias, created_by, updated_by)
         VALUES ('00000000-0000-7000-8000-000000000022', '00000000-0000-7000-8000-000000000002',
                 'chat', '00000000-0000-7000-8000-000000000001',
                 '00000000-0000-7000-8000-000000000001')",
    )
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO route_steps (id, route_id, owner_id, position, provider_id, model_id)
         VALUES ('00000000-0000-7000-8000-000000000040', '00000000-0000-7000-8000-000000000020',
                 '00000000-0000-7000-8000-000000000001', 0, 'groq', 'm')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let refused = sqlx::query(
        "INSERT INTO route_steps (id, route_id, owner_id, position, provider_id, model_id)
         VALUES ('00000000-0000-7000-8000-000000000041', '00000000-0000-7000-8000-000000000020',
                 '00000000-0000-7000-8000-000000000001', 0, 'groq', 'm2')",
    )
    .execute(&pool)
    .await
    .unwrap_err();
    let error = refused.as_database_error().unwrap();
    assert_eq!(error.code().as_deref(), Some("23505"));
    assert_eq!(
        error.constraint(),
        Some("route_steps_route_id_position_key")
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn deleting_an_owner_cascades(pool: PgPool) {
    sqlx::raw_sql(FIXTURE).execute(&pool).await.unwrap();

    sqlx::query("DELETE FROM owners WHERE id = '00000000-0000-7000-8000-000000000001'")
        .execute(&pool)
        .await
        .unwrap();

    let left: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT
             (SELECT count(*) FROM users WHERE id <> $1),
             (SELECT count(*) FROM team_members),
             (SELECT count(*) FROM gateway_tokens),
             (SELECT count(*) FROM teams),
             (SELECT count(*) FROM usage_events)",
    )
    .bind(TOMBSTONE_USER_ID.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        left,
        (0, 0, 0, 1, 0),
        "users, members, tokens, teams, usage"
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_refused_statement_shows_no_row_value(pool: PgPool) {
    sqlx::raw_sql(FIXTURE).execute(&pool).await.unwrap();
    let refused = sqlx::query(
        "INSERT INTO users (id, issuer, subject, email, display_name, role, status)
         VALUES ('00000000-0000-7000-8000-000000000003', 'issuer', 'x', 'leak@example.com',
                 'X', 'root', 'active')",
    )
    .execute(&pool)
    .await
    .unwrap_err();

    let DataError::Query(error) = DataError::from(refused) else {
        panic!("a `sqlx` error becomes `Query`");
    };

    assert_eq!(error.code(), Some("23514"));
    assert_eq!(error.constraint(), Some("users_role_check"));
    assert_eq!(
        error.to_string(),
        "database error 23514 on table users (constraint users_role_check)"
    );
    assert!(!format!("{error:?}").contains("leak@example.com"));
    assert!(error.source().is_none());
}

#[sqlx::test(migrations = false)]
async fn a_failed_migration_shows_no_row_value(pool: PgPool) {
    // Postgres quotes the stored value in the message of this failure.
    let migration = Migration::new(
        1,
        "quotes a row".into(),
        MigrationType::Simple,
        "CREATE TABLE t (v text);
         INSERT INTO t VALUES ('leak@example.com');
         SELECT v::uuid FROM t;"
            .into_sql_str(),
        false,
    );
    let failed = Migrator::with_migrations(vec![migration])
        .run(&pool)
        .await
        .unwrap_err();
    assert!(failed.to_string().contains("leak@example.com"));

    let error = DataError::from(failed);

    assert!(
        matches!(
            error,
            DataError::MigrationQuery {
                version: Some(1),
                ..
            }
        ),
        "not the variant of a failed migration"
    );
    assert_eq!(error.to_string(), "database migration failed");
    let said = everything_said(&error);
    assert!(
        said.iter().all(|text| !text.contains("leak@example.com")),
        "{said:?}"
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn team_token_fk_enforces_membership_and_cascades_on_member_and_team_delete(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let team = support::team(&pool, "Team", ada.id).await;
    let token_id = GatewayTokenId::generate(&SystemIdGenerator);
    let hash: Vec<u8> = vec![0x11; 32];

    let refused = sqlx::query(
        "INSERT INTO gateway_tokens (id, user_id, team_id, name, prefix, hash)
         VALUES ($1, $2, $3, 'token', repeat('a', 12), $4)",
    )
    .bind(token_id.as_uuid())
    .bind(bob.id.as_uuid())
    .bind(team.id.as_uuid())
    .bind(&hash)
    .execute(&pool)
    .await
    .unwrap_err();
    let error = refused.as_database_error().unwrap();
    assert_eq!(error.code().as_deref(), Some("23503"));

    // A personal token needs no membership.
    let personal_id = GatewayTokenId::generate(&SystemIdGenerator);
    let personal_hash: Vec<u8> = vec![0x22; 32];
    sqlx::query(
        "INSERT INTO gateway_tokens (id, user_id, name, prefix, hash)
         VALUES ($1, $2, 'personal', repeat('a', 12), $3)",
    )
    .bind(personal_id.as_uuid())
    .bind(bob.id.as_uuid())
    .bind(&personal_hash)
    .execute(&pool)
    .await
    .unwrap();

    let team_token_id = GatewayTokenId::generate(&SystemIdGenerator);
    let team_hash: Vec<u8> = vec![0x33; 32];
    sqlx::query(
        "INSERT INTO gateway_tokens (id, user_id, team_id, name, prefix, hash)
         VALUES ($1, $2, $3, 'team', repeat('a', 12), $4)",
    )
    .bind(team_token_id.as_uuid())
    .bind(ada.id.as_uuid())
    .bind(team.id.as_uuid())
    .bind(&team_hash)
    .execute(&pool)
    .await
    .unwrap();

    // Deleting the membership deletes only its team tokens.
    sqlx::query("DELETE FROM team_members WHERE team_id = $1 AND user_id = $2")
        .bind(team.id.as_uuid())
        .bind(ada.id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let left: (i64, i64) = sqlx::query_as(
        "SELECT
             (SELECT count(*) FROM gateway_tokens WHERE id = $1),
             (SELECT count(*) FROM gateway_tokens WHERE id = $2)",
    )
    .bind(team_token_id.as_uuid())
    .bind(personal_id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, (0, 1));

    // Re-adding the member and deleting the team removes its team tokens.
    sqlx::query("INSERT INTO team_members (team_id, user_id, role) VALUES ($1, $2, 'owner')")
        .bind(team.id.as_uuid())
        .bind(ada.id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let team_token_id = GatewayTokenId::generate(&SystemIdGenerator);
    let team_hash: Vec<u8> = vec![0x44; 32];
    sqlx::query(
        "INSERT INTO gateway_tokens (id, user_id, team_id, name, prefix, hash)
         VALUES ($1, $2, $3, 'team', repeat('a', 12), $4)",
    )
    .bind(team_token_id.as_uuid())
    .bind(ada.id.as_uuid())
    .bind(team.id.as_uuid())
    .bind(&team_hash)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("DELETE FROM owners WHERE id = $1")
        .bind(team.id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let left: (i64, i64) = sqlx::query_as(
        "SELECT
             (SELECT count(*) FROM gateway_tokens WHERE id = $1),
             (SELECT count(*) FROM gateway_tokens WHERE id = $2)",
    )
    .bind(team_token_id.as_uuid())
    .bind(personal_id.as_uuid())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, (0, 1));
}

async fn insert_provider_credential(
    pool: &PgPool,
    id: Uuid,
    owner: Uuid,
    created_by: Uuid,
    provider: &str,
    is_default: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO provider_credentials
             (id, owner_id, provider_id, label, status, is_default, created_by, updated_by)
         VALUES ($1, $2, $3, 'Key', 'unchecked', $4, $5, $5)",
    )
    .bind(id)
    .bind(owner)
    .bind(provider)
    .bind(is_default)
    .bind(created_by)
    .execute(pool)
    .await
    .map(|_| ())
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn provider_credentials_enforces_one_default_and_composite_unique(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let team = support::team(&pool, "Team", ada.id).await;
    sqlx::raw_sql(
        "INSERT INTO providers (id, enabled, experimental)
         VALUES ('groq', true, false), ('gemini', true, false);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let ada_owner = ada.id.as_uuid();
    let bob_owner = bob.id.as_uuid();
    let team_owner = team.id.as_uuid();
    let actor = ada.id.as_uuid();

    // The first default per owner and provider is allowed.
    insert_provider_credential(&pool, Uuid::from_u128(10), ada_owner, actor, "groq", true)
        .await
        .unwrap();
    // A second default for the same owner and provider is refused.
    let refused =
        insert_provider_credential(&pool, Uuid::from_u128(11), ada_owner, actor, "groq", true)
            .await
            .unwrap_err();
    let error = refused.as_database_error().unwrap();
    assert_eq!(error.code().as_deref(), Some("23505"));
    assert_eq!(error.constraint(), Some("provider_credentials_one_default"));

    // Any number of non-default keys fit.
    for id in [12, 13, 14] {
        insert_provider_credential(&pool, Uuid::from_u128(id), ada_owner, actor, "groq", false)
            .await
            .unwrap();
    }
    // Another owner and another provider each have their own default.
    insert_provider_credential(&pool, Uuid::from_u128(15), bob_owner, actor, "groq", true)
        .await
        .unwrap();
    insert_provider_credential(&pool, Uuid::from_u128(16), team_owner, actor, "groq", true)
        .await
        .unwrap();
    insert_provider_credential(&pool, Uuid::from_u128(17), ada_owner, actor, "gemini", true)
        .await
        .unwrap();

    let definition: String = sqlx::query_scalar(
        "SELECT pg_get_constraintdef(oid) FROM pg_constraint
         WHERE conrelid = 'provider_credentials'::regclass
             AND contype = 'u'
             AND conname = 'provider_credentials_id_owner_id_provider_id_key'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(definition, "UNIQUE (id, owner_id, provider_id)");
}
