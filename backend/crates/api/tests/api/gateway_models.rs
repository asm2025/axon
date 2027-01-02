//! `GET /v1/models`: the owner's aliases and usable provider models, in `OpenAI` or Anthropic form.

use std::sync::Arc;

use axon_api::testkit::{TestApp, TestOptions, TestResponse};
use axon_core::TeamId;
use axon_router::ProviderModel;
use axon_router::ProviderRegistry;
use axon_router::testkit::{FakeProvider, ListModelsBehavior, api_key, custom};
use axum::http::Method;
use serde_json::json;
use sqlx::PgPool;

use crate::support::{
    active_user, call_as, gateway_token, start, team_gateway_token, with_headers,
};

fn registry() -> (Arc<ProviderRegistry>, Arc<FakeProvider>) {
    let groq = Arc::new(FakeProvider::new(api_key()));
    let custom = Arc::new(FakeProvider::new(custom()));
    custom.set_list_models_behavior(ListModelsBehavior::Ok(vec![ProviderModel {
        id: "team-model".to_owned(),
        display_name: Some("Team Model".to_owned()),
        capabilities: None,
    }]));
    let mut registry = ProviderRegistry::new();
    registry.register(groq.clone()).unwrap();
    registry.register(custom).unwrap();
    (Arc::new(registry), groq)
}

fn options(registry: Arc<ProviderRegistry>) -> TestOptions {
    TestOptions {
        registry: Some(registry),
        ..TestOptions::default()
    }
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

async fn get_models(app: &TestApp, headers: &[(&str, &str)]) -> TestResponse {
    app.call_from(
        crate::auth::loopback(),
        with_headers("GET", "/v1/models", headers),
    )
    .await
}

fn ids(response: &TestResponse) -> Vec<String> {
    assert!(
        response.body["data"].is_array(),
        "no data array in {:?}",
        response.body
    );
    response.body["data"].as_array().map_or_default(|entries| {
        entries
            .iter()
            .map(|entry| entry["id"].as_str().unwrap().to_owned())
            .collect()
    })
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn gateway_models_isolates_owners_and_supports_openai_and_anthropic(pool: PgPool) {
    let (registry, _groq) = registry();
    let app = start(pool, options(registry)).await;
    let (alice, jwt) = active_user(&app, "alice").await;
    let team = create_team(&app, &jwt).await;

    // Personal: a groq key and a saved route.
    let key = call_as(
        &app,
        Method::POST,
        "/api/v1/keys",
        &jwt,
        Some(json!({
            "provider_id": "groq",
            "label": "personal",
            "secret": "sk_personal_secret_value"
        })),
    )
    .await;
    assert_eq!(key.status, 201, "{:?}", key.body);
    let route = call_as(
        &app,
        Method::POST,
        "/api/v1/routes",
        &jwt,
        Some(json!({
            "alias": "personal-alias",
            "steps": [{ "provider_id": "groq", "model_id": "m1" }]
        })),
    )
    .await;
    assert_eq!(route.status, 201, "{:?}", route.body);

    // Team: a custom key (whose host lists one model) and a saved route.
    let key = call_as(
        &app,
        Method::POST,
        &format!("/api/v1/teams/{team}/keys"),
        &jwt,
        Some(json!({
            "provider_id": "custom",
            "label": "team",
            "config": { "base_url": "https://custom.example/v1" }
        })),
    )
    .await;
    assert_eq!(key.status, 201, "{:?}", key.body);
    let route = call_as(
        &app,
        Method::POST,
        &format!("/api/v1/teams/{team}/routes"),
        &jwt,
        Some(json!({
            "alias": "team-alias",
            "steps": [{ "provider_id": "custom", "model_id": "team-model" }]
        })),
    )
    .await;
    assert_eq!(route.status, 201, "{:?}", route.body);

    let personal_token = gateway_token(&app, &alice).await;
    let team_token = team_gateway_token(&app, &alice, team).await;
    let bearer = format!("Bearer {jwt}");

    // A personal gateway token sees only the personal scope.
    let personal = get_models(
        &app,
        &[("authorization", &format!("Bearer {personal_token}"))],
    )
    .await;
    assert_eq!(personal.status, 200, "{:?}", personal.body);
    assert_eq!(personal.body["object"], "list");
    let personal_ids = ids(&personal);
    assert!(
        personal_ids.contains(&"personal-alias".to_owned()),
        "{personal_ids:?}"
    );
    assert!(
        personal_ids.contains(&"auto".to_owned()),
        "{personal_ids:?}"
    );
    assert!(
        personal_ids.contains(&"coder".to_owned()),
        "{personal_ids:?}"
    );
    assert!(
        personal_ids.iter().any(|id| id.starts_with("groq/")),
        "{personal_ids:?}"
    );
    assert!(
        !personal_ids.contains(&"team-alias".to_owned()),
        "{personal_ids:?}"
    );
    assert!(
        !personal_ids.iter().any(|id| id.starts_with("custom/")),
        "{personal_ids:?}"
    );
    let entries = personal.body["data"].as_array().unwrap();
    let alias = entries
        .iter()
        .find(|entry| entry["id"] == "personal-alias")
        .unwrap();
    assert_eq!(alias["object"], "model");
    assert_eq!(alias["created"], 0);
    assert_eq!(alias["owned_by"], "axon");
    let model = entries
        .iter()
        .find(|entry| entry["id"].as_str().unwrap().starts_with("groq/"))
        .unwrap();
    assert_eq!(model["owned_by"], "groq");

    // A team gateway token sees only the team scope.
    let team_list = get_models(&app, &[("authorization", &format!("Bearer {team_token}"))]).await;
    assert_eq!(team_list.status, 200, "{:?}", team_list.body);
    let team_ids = ids(&team_list);
    assert!(team_ids.contains(&"team-alias".to_owned()), "{team_ids:?}");
    assert!(
        team_ids.contains(&"custom/team-model".to_owned()),
        "{team_ids:?}"
    );
    assert!(
        !team_ids.contains(&"personal-alias".to_owned()),
        "{team_ids:?}"
    );
    assert!(
        !team_ids.iter().any(|id| id.starts_with("groq/")),
        "{team_ids:?}"
    );

    // OIDC with X-Axon-Owner selects the team scope; without it, the personal one.
    let team_id = team.to_string();
    let selected = get_models(
        &app,
        &[("authorization", &bearer), ("x-axon-owner", &team_id)],
    )
    .await;
    assert_eq!(selected.status, 200, "{:?}", selected.body);
    assert_eq!(ids(&selected), team_ids);
    let mine = get_models(&app, &[("authorization", &bearer)]).await;
    assert_eq!(mine.status, 200, "{:?}", mine.body);
    assert_eq!(ids(&mine), personal_ids);

    // Anthropic format when anthropic-version is present.
    let anthropic = get_models(
        &app,
        &[
            ("authorization", &format!("Bearer {team_token}")),
            ("anthropic-version", "2023-06-01"),
        ],
    )
    .await;
    assert_eq!(anthropic.status, 200, "{:?}", anthropic.body);
    assert!(
        anthropic.body.get("object").is_none(),
        "{:?}",
        anthropic.body
    );
    assert_eq!(anthropic.body["has_more"], false);
    let data = anthropic.body["data"].as_array().unwrap();
    assert_eq!(data.len(), team_ids.len());
    for (entry, id) in data.iter().zip(&team_ids) {
        assert_eq!(entry["type"], "model");
        assert_eq!(entry["id"], id.as_str());
        assert_eq!(entry["created_at"], "1970-01-01T00:00:00Z");
        assert!(entry["display_name"].is_string(), "{entry:?}");
    }
    assert_eq!(anthropic.body["first_id"], team_ids[0].as_str());
    assert_eq!(
        anthropic.body["last_id"],
        team_ids[team_ids.len() - 1].as_str()
    );
    let team_model = data
        .iter()
        .find(|entry| entry["id"] == "custom/team-model")
        .unwrap();
    assert_eq!(team_model["display_name"], "Team Model");
    let alias = data
        .iter()
        .find(|entry| entry["id"] == "team-alias")
        .unwrap();
    assert_eq!(alias["display_name"], "team-alias");
}
