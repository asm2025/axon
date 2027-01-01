//! The routes repository: steps, aliases, credential isolation, and locking.

use std::time::Duration;

use axon_core::{
    OwnerId, ProviderCredentialId, RouteId, RouteStepId, SystemIdGenerator, UserId, UserRole,
    UserStatus,
};
use axon_data::credentials;
use axon_data::routes::{self, NewRouteStep, RouteWriteOutcome};
use sqlx::PgPool;
use tokio::time::{Instant, sleep};

use crate::support;

async fn provider(pool: &PgPool, id: &str) {
    sqlx::query("INSERT INTO providers (id, enabled, experimental) VALUES ($1, true, false)")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
}

async fn credential(
    pool: &PgPool,
    id: ProviderCredentialId,
    owner: OwnerId,
    provider_id: &str,
    actor: UserId,
) {
    sqlx::query(
        "INSERT INTO provider_credentials
             (id, owner_id, provider_id, label, status, created_by, updated_by)
         VALUES ($1, $2, $3, 'Key', 'valid', $4, $4)",
    )
    .bind(id.as_uuid())
    .bind(owner.as_uuid())
    .bind(provider_id)
    .bind(actor.as_uuid())
    .execute(pool)
    .await
    .unwrap();
}

fn assert_foreign_key(error: &sqlx::Error, case: &str) {
    let error = error.as_database_error().unwrap();
    assert_eq!(error.code().as_deref(), Some("23503"), "{case}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn route_steps_composite_fk_enforces_owner_and_provider_isolation(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    provider(&pool, "groq").await;
    provider(&pool, "gemini").await;
    let ids = SystemIdGenerator;
    let ada_groq = ProviderCredentialId::generate(&ids);
    let ada_gemini = ProviderCredentialId::generate(&ids);
    let bob_groq = ProviderCredentialId::generate(&ids);
    credential(&pool, ada_groq, OwnerId::from(ada.id), "groq", ada.id).await;
    credential(&pool, ada_gemini, OwnerId::from(ada.id), "gemini", ada.id).await;
    credential(&pool, bob_groq, OwnerId::from(bob.id), "groq", bob.id).await;

    let route_id = RouteId::generate(&ids);
    sqlx::query(
        "INSERT INTO routes (id, owner_id, alias, created_by, updated_by)
         VALUES ($1, $2, 'chat', $3, $3)",
    )
    .bind(route_id.as_uuid())
    .bind(ada.id.as_uuid())
    .bind(ada.id.as_uuid())
    .execute(&pool)
    .await
    .unwrap();

    // Another owner's credential.
    let refused = sqlx::query(
        "INSERT INTO route_steps
             (id, route_id, owner_id, position, provider_id, model_id, credential_id)
         VALUES ($1, $2, $3, 0, 'groq', 'm', $4)",
    )
    .bind(RouteStepId::generate(&ids).as_uuid())
    .bind(route_id.as_uuid())
    .bind(ada.id.as_uuid())
    .bind(bob_groq.as_uuid())
    .execute(&pool)
    .await
    .unwrap_err();
    assert_foreign_key(&refused, "another owner's credential");

    // The owner's credential, but for another provider.
    let refused = sqlx::query(
        "INSERT INTO route_steps
             (id, route_id, owner_id, position, provider_id, model_id, credential_id)
         VALUES ($1, $2, $3, 0, 'groq', 'm', $4)",
    )
    .bind(RouteStepId::generate(&ids).as_uuid())
    .bind(route_id.as_uuid())
    .bind(ada.id.as_uuid())
    .bind(ada_gemini.as_uuid())
    .execute(&pool)
    .await
    .unwrap_err();
    assert_foreign_key(&refused, "a credential of another provider");

    // A step without a credential needs no key.
    sqlx::query(
        "INSERT INTO route_steps
             (id, route_id, owner_id, position, provider_id, model_id)
         VALUES ($1, $2, $3, 0, 'groq', 'm')",
    )
    .bind(RouteStepId::generate(&ids).as_uuid())
    .bind(route_id.as_uuid())
    .bind(ada.id.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn routes_crud_duplicate_alias_and_step_replacement(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    provider(&pool, "groq").await;
    provider(&pool, "gemini").await;
    let ids = SystemIdGenerator;
    let cred = ProviderCredentialId::generate(&ids);
    credential(&pool, cred, OwnerId::from(ada.id), "groq", ada.id).await;
    let foreign = ProviderCredentialId::generate(&ids);
    credential(&pool, foreign, OwnerId::from(bob.id), "groq", bob.id).await;
    let owner = OwnerId::from(ada.id);

    let mut tx = pool.begin().await.unwrap();
    let beta = RouteId::generate(&ids);
    let steps = [
        NewRouteStep {
            id: RouteStepId::generate(&ids),
            provider_id: "groq",
            model_id: "m1",
            credential_id: Some(cred),
        },
        NewRouteStep {
            id: RouteStepId::generate(&ids),
            provider_id: "groq",
            model_id: "m2",
            credential_id: Some(cred),
        },
    ];
    let outcome = routes::create(&mut tx, beta, owner, "beta", &steps, ada.id)
        .await
        .unwrap();
    let RouteWriteOutcome::Saved(saved) = outcome else {
        panic!("expected Saved, got {outcome:?}");
    };
    assert_eq!(saved.route.id, beta);
    assert_eq!(saved.route.alias, "beta");
    assert_eq!(saved.route.created_by, ada.id);
    assert_eq!(saved.route.updated_by, ada.id);
    assert_eq!(saved.steps.len(), 2);
    assert_eq!(
        saved
            .steps
            .iter()
            .map(|step| (step.position, step.model_id.as_str()))
            .collect::<Vec<_>>(),
        [(0, "m1"), (1, "m2")]
    );

    let duplicate = RouteId::generate(&ids);
    let outcome = routes::create(&mut tx, duplicate, owner, "beta", &steps, ada.id)
        .await
        .unwrap();
    assert!(
        matches!(outcome, RouteWriteOutcome::DuplicateAlias),
        "{outcome:?}"
    );

    // A step naming another provider's credential for its provider id is refused.
    let mismatched = [NewRouteStep {
        id: RouteStepId::generate(&ids),
        provider_id: "gemini",
        model_id: "m",
        credential_id: Some(cred),
    }];
    let outcome = routes::create(
        &mut tx,
        RouteId::generate(&ids),
        owner,
        "mismatch",
        &mismatched,
        ada.id,
    )
    .await
    .unwrap();
    assert!(
        matches!(outcome, RouteWriteOutcome::InvalidCredential),
        "{outcome:?}"
    );

    // Stored later, so that listing proves the sort by alias.
    let alpha = RouteId::generate(&ids);
    let alpha_steps = [NewRouteStep {
        id: RouteStepId::generate(&ids),
        provider_id: "gemini",
        model_id: "g1",
        credential_id: None,
    }];
    let outcome = routes::create(&mut tx, alpha, owner, "alpha", &alpha_steps, ada.id)
        .await
        .unwrap();
    assert!(
        matches!(outcome, RouteWriteOutcome::Saved(_)),
        "{outcome:?}"
    );

    // Updating replaces the whole step list.
    let replaced = [NewRouteStep {
        id: RouteStepId::generate(&ids),
        provider_id: "gemini",
        model_id: "m3",
        credential_id: None,
    }];
    let outcome = routes::update(&mut tx, owner, beta, Some("gamma"), Some(&replaced), ada.id)
        .await
        .unwrap();
    let RouteWriteOutcome::Saved(updated) = outcome else {
        panic!("expected Saved, got {outcome:?}");
    };
    assert_eq!(updated.route.alias, "gamma");
    assert_eq!(updated.route.created_by, ada.id);
    assert_eq!(updated.route.updated_by, ada.id);
    assert_eq!(updated.steps.len(), 1);
    assert_eq!(updated.steps[0].provider_id, "gemini");
    assert_eq!(updated.steps[0].model_id, "m3");
    assert_eq!(updated.steps[0].position, 0);

    // A foreign credential on update is refused and leaves the route as it was.
    let foreign_step = [NewRouteStep {
        id: RouteStepId::generate(&ids),
        provider_id: "groq",
        model_id: "m4",
        credential_id: Some(foreign),
    }];
    let outcome = routes::update(
        &mut tx,
        owner,
        beta,
        Some("delta"),
        Some(&foreign_step),
        ada.id,
    )
    .await
    .unwrap();
    assert!(
        matches!(outcome, RouteWriteOutcome::InvalidCredential),
        "{outcome:?}"
    );

    // The same alias as another route is refused.
    let outcome = routes::update(&mut tx, owner, beta, Some("alpha"), None, ada.id)
        .await
        .unwrap();
    assert!(
        matches!(outcome, RouteWriteOutcome::DuplicateAlias),
        "{outcome:?}"
    );

    let outcome = routes::update(&mut tx, owner, RouteId::generate(&ids), None, None, ada.id)
        .await
        .unwrap();
    assert!(
        matches!(outcome, RouteWriteOutcome::NotFound),
        "{outcome:?}"
    );

    // An empty patch keeps everything as it is.
    let outcome = routes::update(&mut tx, owner, beta, None, None, ada.id)
        .await
        .unwrap();
    let RouteWriteOutcome::Saved(same) = outcome else {
        panic!("expected Saved, got {outcome:?}");
    };
    assert_eq!(same.route.alias, "gamma");
    assert_eq!(same.steps.len(), 1);
    tx.commit().await.unwrap();

    let mut conn = pool.acquire().await.unwrap();
    let listed = routes::list_for_owner(&mut conn, owner).await.unwrap();
    let aliases: Vec<&str> = listed.iter().map(|r| r.route.alias.as_str()).collect();
    assert_eq!(aliases, ["alpha", "gamma"]);

    let found = routes::find_by_alias(&mut conn, owner, "gamma")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.route.id, beta);
    assert_eq!(found.steps.len(), 1);
    assert!(
        routes::get_for_owner(&mut conn, owner, alpha)
            .await
            .unwrap()
            .is_some()
    );

    let mut tx = pool.begin().await.unwrap();
    assert!(routes::delete(&mut tx, owner, beta).await.unwrap());
    assert!(!routes::delete(&mut tx, owner, beta).await.unwrap());
    tx.commit().await.unwrap();
    assert!(
        routes::get_for_owner(&mut conn, owner, beta)
            .await
            .unwrap()
            .is_none()
    );
    let steps_left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM route_steps WHERE route_id = $1")
            .bind(beta.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(steps_left, 0);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn deleting_credential_cascades_steps_and_updates_route_names(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    provider(&pool, "groq").await;
    let ids = SystemIdGenerator;
    let owner = OwnerId::from(ada.id);
    let key_a = ProviderCredentialId::generate(&ids);
    let key_b = ProviderCredentialId::generate(&ids);
    credential(&pool, key_a, owner, "groq", ada.id).await;
    credential(&pool, key_b, owner, "groq", ada.id).await;

    let mut tx = pool.begin().await.unwrap();
    let alpha = RouteId::generate(&ids);
    let alpha_steps = [
        NewRouteStep {
            id: RouteStepId::generate(&ids),
            provider_id: "groq",
            model_id: "m1",
            credential_id: Some(key_a),
        },
        NewRouteStep {
            id: RouteStepId::generate(&ids),
            provider_id: "groq",
            model_id: "m2",
            credential_id: Some(key_b),
        },
    ];
    assert!(matches!(
        routes::create(&mut tx, alpha, owner, "alpha", &alpha_steps, ada.id)
            .await
            .unwrap(),
        RouteWriteOutcome::Saved(_)
    ));
    let beta = RouteId::generate(&ids);
    let beta_steps = [
        NewRouteStep {
            id: RouteStepId::generate(&ids),
            provider_id: "groq",
            model_id: "m3",
            credential_id: Some(key_a),
        },
        NewRouteStep {
            id: RouteStepId::generate(&ids),
            provider_id: "groq",
            model_id: "m4",
            credential_id: Some(key_a),
        },
        NewRouteStep {
            id: RouteStepId::generate(&ids),
            provider_id: "groq",
            model_id: "m5",
            credential_id: None,
        },
    ];
    assert!(matches!(
        routes::create(&mut tx, beta, owner, "beta", &beta_steps, ada.id)
            .await
            .unwrap(),
        RouteWriteOutcome::Saved(_)
    ));
    tx.commit().await.unwrap();

    let mut conn = pool.acquire().await.unwrap();
    let rows = credentials::list_for_owner(&mut conn, owner).await.unwrap();
    let key_a_names = rows
        .iter()
        .find(|row| row.id == key_a)
        .unwrap()
        .route_names
        .clone();
    assert_eq!(key_a_names, ["alpha", "beta"]);
    let key_b_names = rows
        .iter()
        .find(|row| row.id == key_b)
        .unwrap()
        .route_names
        .clone();
    assert_eq!(key_b_names, ["alpha"]);
    assert_eq!(
        credentials::get_for_owner(&mut conn, owner, key_a)
            .await
            .unwrap()
            .unwrap()
            .route_names,
        ["alpha", "beta"]
    );
    assert_eq!(
        credentials::get_sealed_for_owner(&mut conn, owner, key_a)
            .await
            .unwrap()
            .unwrap()
            .row
            .route_names,
        ["alpha", "beta"]
    );

    let mut tx = pool.begin().await.unwrap();
    let deleted = credentials::delete_and_promote_default(&mut tx, owner, key_a)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(deleted.route_names, ["alpha", "beta"]);

    let remaining: Vec<(uuid::Uuid, String)> =
        sqlx::query_as("SELECT route_id, model_id FROM route_steps ORDER BY model_id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        remaining,
        [
            (alpha.as_uuid(), "m2".to_owned()),
            (beta.as_uuid(), "m5".to_owned()),
        ]
    );
    let rows = credentials::list_for_owner(&mut conn, owner).await.unwrap();
    let key_b_row = rows.iter().find(|row| row.id == key_b).unwrap();
    assert_eq!(key_b_row.route_names, ["alpha"]);
}

async fn wait_for_lock_wait(pool: &PgPool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity
             WHERE datname = current_database()
                 AND pid <> pg_backend_pid()
                 AND wait_event_type = 'Lock'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        if waiting > 0 {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the update never waited for the credential lock"
        );
        sleep(Duration::from_millis(10)).await;
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn route_update_locks_credentials_before_the_route(pool: PgPool) {
    let ada = support::user(&pool, "ada", UserRole::Member, UserStatus::Active).await;
    let bob = support::user(&pool, "bob", UserRole::Member, UserStatus::Active).await;
    let team = support::team(&pool, "Team", ada.id).await;
    provider(&pool, "groq").await;
    let ids = SystemIdGenerator;
    let owner = OwnerId::from(team.id);
    let cred = ProviderCredentialId::generate(&ids);
    // Bob created the key and the route, and is no longer a member of the team.
    credential(&pool, cred, owner, "groq", bob.id).await;
    let route_id = RouteId::generate(&ids);
    sqlx::query(
        "INSERT INTO routes (id, owner_id, alias, created_by, updated_by)
         VALUES ($1, $2, 'chat', $3, $3)",
    )
    .bind(route_id.as_uuid())
    .bind(team.id.as_uuid())
    .bind(bob.id.as_uuid())
    .execute(&pool)
    .await
    .unwrap();

    let mut holder = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM provider_credentials WHERE id = $1 FOR UPDATE")
        .bind(cred.as_uuid())
        .execute(&mut *holder)
        .await
        .unwrap();

    let step = NewRouteStep {
        id: RouteStepId::generate(&ids),
        provider_id: "groq",
        model_id: "m1",
        credential_id: Some(cred),
    };
    let pool_for_task = pool.clone();
    let task = tokio::spawn(async move {
        let mut tx = pool_for_task.begin().await.unwrap();
        let outcome = routes::update(&mut tx, owner, route_id, None, Some(&[step]), ada.id)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        outcome
    });

    wait_for_lock_wait(&pool).await;
    // The update must not hold the route while it waits for the credential.
    let locked = sqlx::query("SELECT id FROM routes WHERE id = $1 FOR UPDATE NOWAIT")
        .bind(route_id.as_uuid())
        .execute(&mut *holder)
        .await;
    assert!(
        locked.is_ok(),
        "the update touched the route before it locked the credential"
    );
    holder.commit().await.unwrap();

    let outcome = task.await.unwrap();
    assert!(
        matches!(outcome, RouteWriteOutcome::Saved(_)),
        "{outcome:?}"
    );
}
