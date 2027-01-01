//! `/api/v1/models`, `/api/v1/keys/{key_id}/models` and the team key models route.

use std::sync::Arc;
use std::time::Duration;

use axon_api::testkit::{TestApp, TestOptions, TestResponse};
use axon_core::gateway::ModelCapabilities;
use axon_core::{TeamId, TeamRole, UserStatus};
use axon_data::{providers, teams, users};
use axon_router::testkit::{FakeProvider, ListModelsBehavior, api_key, keyless};
use axon_router::{ProviderError, ProviderModel, ProviderRegistry};
use axum::http::Method;
use serde_json::json;
use sqlx::PgPool;

use crate::support::{active_user, call_as, gateway_token, sign_in, start};

struct Fakes {
    registry: Arc<ProviderRegistry>,
    groq: Arc<FakeProvider>,
    ollama: Arc<FakeProvider>,
}

fn fakes() -> Fakes {
    let groq = Arc::new(FakeProvider::new(api_key()));
    let ollama = Arc::new(FakeProvider::new(keyless()));
    let mut registry = ProviderRegistry::new();
    registry.register(groq.clone()).unwrap();
    registry.register(ollama.clone()).unwrap();
    Fakes {
        registry: Arc::new(registry),
        groq,
        ollama,
    }
}

async fn set_provider(app: &TestApp, id: &str, enabled: bool) {
    let mut tx = app.pool.begin().await.unwrap();
    providers::set_enabled(&mut tx, id, enabled).await.unwrap();
    tx.commit().await.unwrap();
}

async fn seed_model(pool: &PgPool, provider_id: &str, model_id: &str) {
    sqlx::query(
        "INSERT INTO models (provider_id, model_id, source_date)
         VALUES ($1, $2, '2026-12-31')",
    )
    .bind(provider_id)
    .bind(model_id)
    .execute(pool)
    .await
    .unwrap();
}

async fn create_team(app: &TestApp, jwt: &str) -> TeamId {
    let response = call_as(
        app,
        Method::POST,
        "/api/v1/teams",
        jwt,
        Some(json!({ "name": "Team" })),
    )
    .await;
    assert_eq!(response.status, 201, "{:?}", response.body);
    response.body["id"].as_str().unwrap().parse().unwrap()
}

fn model_ids(response: &TestResponse) -> Vec<String> {
    response
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|model| {
            format!(
                "{}/{}",
                model["provider_id"].as_str().unwrap(),
                model["model_id"].as_str().unwrap()
            )
        })
        .collect()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn catalog_models_endpoint_returns_catalog_and_enabled_ollama(pool: PgPool) {
    let fakes = fakes();
    fakes
        .ollama
        .set_list_models_behavior(ListModelsBehavior::Ok(vec![ProviderModel {
            id: "llama".to_owned(),
            display_name: Some("Llama".to_owned()),
            capabilities: Some(ModelCapabilities::default()),
        }]));
    let app = start(
        pool,
        TestOptions {
            registry: Some(Arc::clone(&fakes.registry)),
            ..TestOptions::default()
        },
    )
    .await;
    seed_model(&app.pool, "mistral", "m1").await;
    seed_model(&app.pool, "groq", "hidden").await;
    set_provider(&app, "groq", false).await;
    let (ada, ada_jwt) = active_user(&app, "ada").await;

    let response = call_as(&app, Method::GET, "/api/v1/models", &ada_jwt, None).await;
    assert_eq!(response.status, 200, "{:?}", response.body);
    let ids = model_ids(&response);
    assert!(ids.contains(&"mistral/m1".to_owned()), "{ids:?}");
    assert!(ids.contains(&"ollama/llama".to_owned()), "{ids:?}");
    assert!(!ids.contains(&"groq/hidden".to_owned()), "{ids:?}");
    let ollama = response
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|model| model["provider_id"] == "ollama")
        .unwrap();
    assert_eq!(ollama["display_name"], "Llama");

    let pending_jwt = sign_in(&app, "pending").await;
    let pending = call_as(&app, Method::GET, "/api/v1/models", &pending_jwt, None).await;
    assert_eq!(pending.status, 403, "{:?}", pending.body);
    assert_eq!(pending.body["code"], "account_pending");

    let (bob, bob_jwt) = active_user(&app, "bob").await;
    let mut tx = app.pool.begin().await.unwrap();
    users::set_status(&mut tx, bob.id, UserStatus::Disabled)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    app.cache.evict(bob.id);
    let disabled = call_as(&app, Method::GET, "/api/v1/models", &bob_jwt, None).await;
    assert_eq!(disabled.status, 403, "{:?}", disabled.body);
    assert_eq!(disabled.body["code"], "account_disabled");
    let token = gateway_token(&app, &ada).await;
    let refused = call_as(&app, Method::GET, "/api/v1/models", &token, None).await;
    assert_eq!(refused.status, 403, "{:?}", refused.body);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn key_models_route_caches_and_maps_provider_errors(pool: PgPool) {
    let fakes = fakes();
    fakes
        .groq
        .set_list_models_behavior(ListModelsBehavior::Ok(vec![ProviderModel {
            id: "m1".to_owned(),
            display_name: Some("M1".to_owned()),
            capabilities: Some(ModelCapabilities {
                tools: Some(true),
                ..ModelCapabilities::default()
            }),
        }]));
    let app = start(
        pool.clone(),
        TestOptions {
            registry: Some(Arc::clone(&fakes.registry)),
            ..TestOptions::default()
        },
    )
    .await;
    let (_ada, ada_jwt) = active_user(&app, "ada").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;
    let (_, carol_jwt) = active_user(&app, "carol").await;
    let team = create_team(&app, &ada_jwt).await;
    {
        let mut conn = app.pool.acquire().await.unwrap();
        assert!(
            teams::add_member(&mut conn, team, bob.id, TeamRole::Member)
                .await
                .unwrap()
        );
    }

    let created = call_as(
        &app,
        Method::POST,
        "/api/v1/keys",
        &ada_jwt,
        Some(json!({"provider_id":"groq","label":"main","secret":"sk-models-1234567890abcdef"})),
    )
    .await;
    assert_eq!(created.status, 201, "{:?}", created.body);
    let key_id = created.body["id"].as_str().unwrap().to_owned();
    let path = format!("/api/v1/keys/{key_id}/models");
    let listed = call_as(&app, Method::GET, &path, &ada_jwt, None).await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    assert_eq!(listed.body[0]["model_id"], "m1");
    assert_eq!(listed.body[0]["capabilities"]["tools"], true);
    assert_eq!(fakes.groq.list_models_calls(), 1);
    call_as(&app, Method::GET, &path, &ada_jwt, None).await;
    assert_eq!(fakes.groq.list_models_calls(), 1, "cached");

    // Rotation invalidates the cache at once.
    let rotated = call_as(
        &app,
        Method::POST,
        &format!("/api/v1/keys/{key_id}/rotate"),
        &ada_jwt,
        Some(json!({"secret":"sk-rotated-1234567890abcdef"})),
    )
    .await;
    assert_eq!(rotated.status, 200, "{:?}", rotated.body);
    call_as(&app, Method::GET, &path, &ada_jwt, None).await;
    assert_eq!(fakes.groq.list_models_calls(), 2);

    // A team member reads the team key's models; a non-member gets 404.
    let team_key = call_as(
        &app,
        Method::POST,
        &format!("/api/v1/teams/{team}/keys"),
        &ada_jwt,
        Some(json!({"provider_id":"groq","label":"t","secret":"sk-team-1234567890abcdef"})),
    )
    .await;
    assert_eq!(team_key.status, 201, "{:?}", team_key.body);
    let team_key_id = team_key.body["id"].as_str().unwrap().to_owned();
    let team_path = format!("/api/v1/teams/{team}/keys/{team_key_id}/models");
    let as_member = call_as(&app, Method::GET, &team_path, &bob_jwt, None).await;
    assert_eq!(as_member.status, 200, "{:?}", as_member.body);
    let as_outsider = call_as(&app, Method::GET, &team_path, &carol_jwt, None).await;
    assert_eq!(as_outsider.status, 404, "{:?}", as_outsider.body);

    // AuthFailed answers 502 provider_auth_failed with x-should-retry: false and marks the key.
    fakes
        .groq
        .set_list_models_behavior(ListModelsBehavior::Err(ProviderError::AuthFailed {
            status: 401,
        }));
    let rotated = call_as(
        &app,
        Method::POST,
        &format!("/api/v1/keys/{key_id}/rotate"),
        &ada_jwt,
        Some(json!({"secret":"sk-rotated2-1234567890abcdef"})),
    )
    .await;
    assert_eq!(rotated.status, 200, "{:?}", rotated.body);
    let auth_failed = call_as(&app, Method::GET, &path, &ada_jwt, None).await;
    assert_eq!(auth_failed.status, 502, "{:?}", auth_failed.body);
    assert_eq!(auth_failed.body["code"], "provider_auth_failed");
    assert_eq!(
        auth_failed
            .headers
            .get("x-should-retry")
            .and_then(|value| value.to_str().ok()),
        Some("false")
    );
    let fetched = call_as(
        &app,
        Method::GET,
        &format!("/api/v1/keys/{key_id}"),
        &ada_jwt,
        None,
    )
    .await;
    assert_eq!(fetched.body["status"], "auth_failed");

    // Other provider errors map to their codes.
    let second = call_as(
        &app,
        Method::POST,
        "/api/v1/keys",
        &ada_jwt,
        Some(json!({"provider_id":"groq","label":"second","secret":"sk-second-1234567890abcdef"})),
    )
    .await;
    assert_eq!(second.status, 201, "{:?}", second.body);
    let second_id = second.body["id"].as_str().unwrap().to_owned();
    let second_path = format!("/api/v1/keys/{second_id}/models");
    fakes
        .groq
        .set_list_models_behavior(ListModelsBehavior::Err(ProviderError::Transient {
            status: Some(503),
            retry_after: None,
        }));
    let failed = call_as(&app, Method::GET, &second_path, &ada_jwt, None).await;
    assert_eq!(failed.status, 502, "{:?}", failed.body);
    assert_eq!(failed.body["code"], "provider_failed");
    fakes
        .groq
        .set_list_models_behavior(ListModelsBehavior::Err(ProviderError::Timeout));
    let timeout = call_as(&app, Method::GET, &second_path, &ada_jwt, None).await;
    assert_eq!(timeout.status, 504, "{:?}", timeout.body);
    assert_eq!(timeout.body["code"], "provider_timeout");
    fakes
        .groq
        .set_list_models_behavior(ListModelsBehavior::Err(ProviderError::RateLimited {
            retry_after: Some(Duration::from_secs(7)),
            rate_limit: None,
        }));
    let limited = call_as(&app, Method::GET, &second_path, &ada_jwt, None).await;
    assert_eq!(limited.status, 429, "{:?}", limited.body);
    assert_eq!(limited.body["code"], "rate_limited");
    assert_eq!(
        limited
            .headers
            .get("retry-after")
            .and_then(|value| value.to_str().ok()),
        Some("7")
    );
}
