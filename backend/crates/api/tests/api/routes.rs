//! `/api/v1/routes` and `/api/v1/teams/{id}/routes`: the saved routes.

use std::sync::Arc;

use axon_api::testkit::{TestApp, TestOptions, TestResponse};
use axon_core::{TeamId, TeamRole, UserRole, UserStatus};
use axon_data::{teams, users};
use axon_router::ProviderRegistry;
use axon_router::testkit::{FakeProvider, api_key, personal_only};
use axum::http::Method;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::support::{active_user, call_as, gateway_token, sign_in, start};

fn registry() -> Arc<ProviderRegistry> {
    let mut registry = ProviderRegistry::new();
    let gemini = {
        let mut descriptor = api_key();
        descriptor.id = "gemini";
        descriptor
    };
    for descriptor in [api_key(), gemini, personal_only()] {
        registry
            .register(Arc::new(FakeProvider::new(descriptor)))
            .unwrap();
    }
    Arc::new(registry)
}

fn options() -> TestOptions {
    TestOptions {
        registry: Some(registry()),
        ..TestOptions::default()
    }
}

async fn create_team(app: &TestApp, jwt: &str, name: &str) -> TeamId {
    let response = call_as(
        app,
        Method::POST,
        "/api/v1/teams",
        jwt,
        Some(json!({ "name": name })),
    )
    .await;
    assert_eq!(response.status, 201, "{:?}", response.body);
    response.body["id"].as_str().unwrap().parse().unwrap()
}

async fn add_member(app: &TestApp, team: TeamId, user: axon_core::UserId, role: TeamRole) {
    let mut conn = app.pool.acquire().await.unwrap();
    assert!(
        teams::add_member(&mut conn, team, user, role)
            .await
            .unwrap()
    );
}

async fn make_admin(app: &TestApp, id: axon_core::UserId) {
    let mut tx = app.pool.begin().await.unwrap();
    users::set_role(&mut tx, id, UserRole::Admin)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    app.cache.evict(id);
}

fn alias_list(response: &TestResponse) -> Vec<String> {
    response
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|route| route["alias"].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn route_endpoints_enforce_role_and_personal_only_rules(pool: PgPool) {
    let app = start(pool.clone(), options()).await;
    let (ada, ada_jwt) = active_user(&app, "ada").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;
    let (carol, carol_jwt) = active_user(&app, "carol").await;
    let (dave, dave_jwt) = active_user(&app, "dave").await;
    make_admin(&app, dave.id).await;
    let team = create_team(&app, &ada_jwt, "Team").await;
    add_member(&app, team, bob.id, TeamRole::Member).await;

    // Built-in aliases are listed without a key, and the personal CRUD works.
    let listed = call_as(&app, Method::GET, "/api/v1/routes", &ada_jwt, None).await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    assert_eq!(alias_list(&listed), ["auto", "coder"]);
    for route in listed.body.as_array().unwrap() {
        assert_eq!(route["built_in"], true);
        assert!(route["id"].is_null());
        assert!(route["created_at"].is_null());
        assert!(route["steps"].is_array());
    }
    let created = call_as(
        &app,
        Method::POST,
        "/api/v1/routes",
        &ada_jwt,
        Some(json!({"alias":"fast","steps":[{"provider_id":"groq","model_id":"m1"}]})),
    )
    .await;
    assert_eq!(created.status, 201, "{:?}", created.body);
    assert_eq!(created.body["built_in"], false);
    let id = created.body["id"].as_str().unwrap().to_owned();
    assert_eq!(created.body["steps"][0]["position"], 0);
    let fetched = call_as(
        &app,
        Method::GET,
        &format!("/api/v1/routes/{id}"),
        &ada_jwt,
        None,
    )
    .await;
    assert_eq!(fetched.status, 200, "{:?}", fetched.body);
    let patched = call_as(
        &app,
        Method::PATCH,
        &format!("/api/v1/routes/{id}"),
        &ada_jwt,
        Some(json!({"alias":"faster"})),
    )
    .await;
    assert_eq!(patched.status, 200, "{:?}", patched.body);
    assert_eq!(patched.body["alias"], "faster");
    let deleted = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/routes/{id}"),
        &ada_jwt,
        None,
    )
    .await;
    assert_eq!(deleted.status, 204);
    let gone = call_as(
        &app,
        Method::GET,
        &format!("/api/v1/routes/{id}"),
        &ada_jwt,
        None,
    )
    .await;
    assert_eq!(gone.status, 404);

    // Overriding and restoring a built-in alias.
    let overridden = call_as(
        &app,
        Method::POST,
        "/api/v1/routes",
        &ada_jwt,
        Some(json!({"alias":"auto","steps":[{"provider_id":"gemini","model_id":"custom"}]})),
    )
    .await;
    assert_eq!(overridden.status, 201, "{:?}", overridden.body);
    let override_id = overridden.body["id"].as_str().unwrap().to_owned();
    let listed = call_as(&app, Method::GET, "/api/v1/routes", &ada_jwt, None).await;
    let auto = listed
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|route| route["alias"] == "auto")
        .unwrap();
    assert_eq!(auto["built_in"], false);
    assert_eq!(auto["id"], override_id.as_str());
    call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/routes/{override_id}"),
        &ada_jwt,
        None,
    )
    .await;
    let listed = call_as(&app, Method::GET, "/api/v1/routes", &ada_jwt, None).await;
    let auto = listed
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|route| route["alias"] == "auto")
        .unwrap();
    assert_eq!(auto["built_in"], true);

    // Team routes: a member reads, only an owner writes; non-members and non-member admins get 404.
    let team_path = format!("/api/v1/teams/{team}/routes");
    let team_route = call_as(
        &app,
        Method::POST,
        &team_path,
        &ada_jwt,
        Some(json!({"alias":"team-route","steps":[{"provider_id":"groq","model_id":"m"}]})),
    )
    .await;
    assert_eq!(team_route.status, 201, "{:?}", team_route.body);
    let team_route_id = team_route.body["id"].as_str().unwrap().to_owned();
    assert_eq!(
        call_as(&app, Method::GET, &team_path, &bob_jwt, None)
            .await
            .status,
        200
    );
    assert_eq!(
        call_as(
            &app,
            Method::GET,
            &format!("{team_path}/{team_route_id}"),
            &bob_jwt,
            None
        )
        .await
        .status,
        200
    );
    assert_eq!(
        call_as(
            &app,
            Method::POST,
            &team_path,
            &bob_jwt,
            Some(json!({"alias":"bob-route","steps":[{"provider_id":"groq","model_id":"m"}]}))
        )
        .await
        .status,
        403
    );
    assert_eq!(
        call_as(
            &app,
            Method::PATCH,
            &format!("{team_path}/{team_route_id}"),
            &bob_jwt,
            Some(json!({"alias":"renamed"}))
        )
        .await
        .status,
        403
    );
    assert_eq!(
        call_as(
            &app,
            Method::DELETE,
            &format!("{team_path}/{team_route_id}"),
            &bob_jwt,
            None
        )
        .await
        .status,
        403
    );
    assert_eq!(
        call_as(&app, Method::GET, &team_path, &carol_jwt, None)
            .await
            .status,
        404
    );
    assert_eq!(
        call_as(&app, Method::GET, &team_path, &dave_jwt, None)
            .await
            .status,
        404
    );

    // A team cannot name a personal-only provider.
    let kaggle = call_as(
        &app,
        Method::POST,
        &team_path,
        &ada_jwt,
        Some(json!({"alias":"kg","steps":[{"provider_id":"kaggle","model_id":"m"}]})),
    )
    .await;
    assert_eq!(kaggle.status, 403, "{:?}", kaggle.body);
    assert_eq!(kaggle.body["code"], "forbidden");

    // A pending user and a disabled user are refused.
    let pending_jwt = sign_in(&app, "pending").await;
    let pending = call_as(&app, Method::GET, "/api/v1/routes", &pending_jwt, None).await;
    assert_eq!(pending.status, 403, "{:?}", pending.body);
    assert_eq!(pending.body["code"], "account_pending");
    let mut tx = app.pool.begin().await.unwrap();
    users::set_status(&mut tx, bob.id, UserStatus::Disabled)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    app.cache.evict(bob.id);
    let disabled = call_as(&app, Method::GET, "/api/v1/routes", &bob_jwt, None).await;
    assert_eq!(disabled.status, 403, "{:?}", disabled.body);
    assert_eq!(disabled.body["code"], "account_disabled");

    // A gateway token cannot call the route endpoints.
    let token = gateway_token(&app, &carol).await;
    let refused = call_as(&app, Method::GET, "/api/v1/routes", &token, None).await;
    assert_eq!(refused.status, 403, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "gateway_token_not_allowed");
    let _ = ada.id;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn route_endpoints_reject_foreign_and_mismatched_credentials(pool: PgPool) {
    let app = start(pool, options()).await;
    let (_, ada_jwt) = active_user(&app, "ada").await;
    let (_, bob_jwt) = active_user(&app, "bob").await;

    let ada_groq = call_as(
        &app,
        Method::POST,
        "/api/v1/keys",
        &ada_jwt,
        Some(json!({"provider_id":"groq","label":"g","secret":"sk-ada-groq-1234567890"})),
    )
    .await;
    assert_eq!(ada_groq.status, 201, "{:?}", ada_groq.body);
    let ada_groq_id = ada_groq.body["id"].as_str().unwrap().to_owned();
    let bob_groq = call_as(
        &app,
        Method::POST,
        "/api/v1/keys",
        &bob_jwt,
        Some(json!({"provider_id":"groq","label":"g","secret":"sk-bob-groq-1234567890"})),
    )
    .await;
    assert_eq!(bob_groq.status, 201, "{:?}", bob_groq.body);
    let bob_groq_id = bob_groq.body["id"].as_str().unwrap().to_owned();
    let ada_gemini = call_as(
        &app,
        Method::POST,
        "/api/v1/keys",
        &ada_jwt,
        Some(json!({"provider_id":"gemini","label":"gm","secret":"sk-ada-gemini-1234567890"})),
    )
    .await;
    assert_eq!(ada_gemini.status, 201, "{:?}", ada_gemini.body);
    let ada_gemini_id = ada_gemini.body["id"].as_str().unwrap().to_owned();

    for steps in [
        json!([{"provider_id":"groq","model_id":"m","credential_id":bob_groq_id}]),
        json!([{"provider_id":"groq","model_id":"m","credential_id":ada_gemini_id}]),
    ] {
        let response = call_as(
            &app,
            Method::POST,
            "/api/v1/routes",
            &ada_jwt,
            Some(json!({"alias":"bad","steps":steps})),
        )
        .await;
        assert_eq!(response.status, 422, "{:?}", response.body);
        assert_eq!(response.body["code"], "validation_failed");
    }

    // Deleting a key updates route_names and removes only the steps naming it.
    let created = call_as(
        &app,
        Method::POST,
        "/api/v1/routes",
        &ada_jwt,
        Some(json!({
            "alias": "chat",
            "steps": [
                {"provider_id":"groq","model_id":"named","credential_id":ada_groq_id},
                {"provider_id":"gemini","model_id":"default"}
            ]
        })),
    )
    .await;
    assert_eq!(created.status, 201, "{:?}", created.body);
    let keys = call_as(&app, Method::GET, "/api/v1/keys", &ada_jwt, None).await;
    let named_key = keys
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|key| key["id"] == ada_groq_id.as_str())
        .unwrap();
    assert_eq!(named_key["route_names"], json!(["chat"]));
    let deleted = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/keys/{ada_groq_id}"),
        &ada_jwt,
        None,
    )
    .await;
    assert_eq!(deleted.status, 204);
    let keys = call_as(&app, Method::GET, "/api/v1/keys", &ada_jwt, None).await;
    for key in keys.body.as_array().unwrap() {
        assert_eq!(key["route_names"], json!([]), "{key}");
    }
    let routes = call_as(&app, Method::GET, "/api/v1/routes", &ada_jwt, None).await;
    let chat = routes
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|route| route["alias"] == "chat")
        .unwrap();
    let steps = chat["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 1, "{:?}", chat["steps"]);
    assert_eq!(steps[0]["model_id"], "default");
    let _ = Value::Null;
}
