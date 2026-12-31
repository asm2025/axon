//! `/api/v1/admin/providers`: listing the registered providers and toggling them.

use std::sync::Arc;

use axon_api::testkit::{TestApp, TestOptions};
use axon_core::{UserId, UserRole};
use axon_data::users::{self, UserRow};
use axon_router::ProviderRegistry;
use axon_router::testkit::{FakeProvider, api_key, optional_secret_with_notice};
use axum::http::Method;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::support::{active_user, call_as, start};

const SECRET: &str = "sk_admin_provider_secret_1234";

fn registry() -> Arc<ProviderRegistry> {
    let mut registry = ProviderRegistry::new();
    for descriptor in [api_key(), optional_secret_with_notice()] {
        registry
            .register(Arc::new(FakeProvider::new(descriptor)))
            .unwrap();
    }
    Arc::new(registry)
}

async fn admin_user(app: &TestApp, subject: &str) -> (UserRow, String) {
    let (user, jwt) = active_user(app, subject).await;
    make_admin(app, user.id).await;
    (user, jwt)
}

async fn make_admin(app: &TestApp, id: UserId) {
    let mut tx = app.pool.begin().await.unwrap();
    users::set_role(&mut tx, id, UserRole::Admin)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    app.cache.evict(id);
}

fn events<'a>(body: &'a Value, kind: &str) -> Vec<&'a Value> {
    body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == kind)
        .collect()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn admin_provider_routes_enforce_admin_role_and_audit(pool: PgPool) {
    let app = start(
        pool,
        TestOptions {
            registry: Some(registry()),
            ..TestOptions::default()
        },
    )
    .await;
    let (admin, admin_jwt) = admin_user(&app, "root").await;
    let (_, alice_jwt) = active_user(&app, "alice").await;

    // Startup sync lists the registered providers: experimental ones start off.
    let listed = call_as(
        &app,
        Method::GET,
        "/api/v1/admin/providers",
        &admin_jwt,
        None,
    )
    .await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    let items = listed.body.as_array().unwrap();
    assert_eq!(items.len(), 2, "{:?}", listed.body);
    assert_eq!(items[0]["id"], "aihorde");
    assert_eq!(items[0]["display_name"], "AI Horde");
    assert_eq!(items[0]["enabled"], false);
    assert_eq!(items[0]["experimental"], true);
    assert_eq!(items[1]["id"], "groq");
    assert_eq!(items[1]["display_name"], "Groq");
    assert_eq!(items[1]["enabled"], true);
    assert_eq!(items[1]["experimental"], false);

    // A non-admin may neither list nor toggle.
    let refused = call_as(
        &app,
        Method::GET,
        "/api/v1/admin/providers",
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(refused.status, 403, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "forbidden");
    let refused = call_as(
        &app,
        Method::PATCH,
        "/api/v1/admin/providers/groq",
        &alice_jwt,
        Some(json!({ "enabled": false })),
    )
    .await;
    assert_eq!(refused.status, 403, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "forbidden");

    // A provider this build does not register is not found.
    let unknown = call_as(
        &app,
        Method::PATCH,
        "/api/v1/admin/providers/nope",
        &admin_jwt,
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(unknown.status, 404, "{:?}", unknown.body);
    assert_eq!(unknown.body["code"], "not_found");

    // A key made while the provider is on.
    let created = call_as(
        &app,
        Method::POST,
        "/api/v1/keys",
        &alice_jwt,
        Some(json!({
            "provider_id": "groq",
            "label": "Primary",
            "secret": SECRET
        })),
    )
    .await;
    assert_eq!(created.status, 201, "{:?}", created.body);
    let key_id = created.body["id"].as_str().unwrap().to_owned();

    // An admin turns groq off.
    let disabled = call_as(
        &app,
        Method::PATCH,
        "/api/v1/admin/providers/groq",
        &admin_jwt,
        Some(json!({ "enabled": false })),
    )
    .await;
    assert_eq!(disabled.status, 200, "{:?}", disabled.body);
    assert_eq!(disabled.body["id"], "groq");
    assert_eq!(disabled.body["display_name"], "Groq");
    assert_eq!(disabled.body["enabled"], false);
    assert_eq!(disabled.body["experimental"], false);

    // Turning it off stops new keys, but deleting an existing one still works.
    let refused = call_as(
        &app,
        Method::POST,
        "/api/v1/keys",
        &alice_jwt,
        Some(json!({
            "provider_id": "groq",
            "label": "Second",
            "secret": SECRET
        })),
    )
    .await;
    assert_eq!(refused.status, 422, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "validation_failed");
    let deleted = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/keys/{key_id}"),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(deleted.status, 204, "{:?}", deleted.body);

    // Turning it off again is idempotent and records nothing new.
    let again = call_as(
        &app,
        Method::PATCH,
        "/api/v1/admin/providers/groq",
        &admin_jwt,
        Some(json!({ "enabled": false })),
    )
    .await;
    assert_eq!(again.status, 200, "{:?}", again.body);
    assert_eq!(again.body["enabled"], false);

    let audit = call_as(
        &app,
        Method::GET,
        "/api/v1/admin/audit?kind=provider_disabled&page_size=100",
        &admin_jwt,
        None,
    )
    .await;
    assert_eq!(audit.status, 200, "{:?}", audit.body);
    let disabled_events = events(&audit.body, "provider_disabled");
    assert_eq!(disabled_events.len(), 1, "{:?}", audit.body);
    assert_eq!(disabled_events[0]["details"]["provider"], "groq");
    assert_eq!(disabled_events[0]["actor_id"], json!(admin.id));
    assert!(disabled_events[0]["subject_id"].is_null());
    assert!(disabled_events[0]["subject_user_id"].is_null());
    assert!(disabled_events[0]["subject_team_id"].is_null());

    // An admin turns groq back on.
    let enabled = call_as(
        &app,
        Method::PATCH,
        "/api/v1/admin/providers/groq",
        &admin_jwt,
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(enabled.status, 200, "{:?}", enabled.body);
    assert_eq!(enabled.body["enabled"], true);
    let again = call_as(
        &app,
        Method::PATCH,
        "/api/v1/admin/providers/groq",
        &admin_jwt,
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(again.status, 200, "{:?}", again.body);

    let audit = call_as(
        &app,
        Method::GET,
        "/api/v1/admin/audit?kind=provider_enabled&page_size=100",
        &admin_jwt,
        None,
    )
    .await;
    assert_eq!(audit.status, 200, "{:?}", audit.body);
    let enabled_events = events(&audit.body, "provider_enabled");
    assert_eq!(enabled_events.len(), 1, "{:?}", audit.body);
    assert_eq!(enabled_events[0]["details"]["provider"], "groq");
    assert_eq!(enabled_events[0]["actor_id"], json!(admin.id));

    let listed = call_as(
        &app,
        Method::GET,
        "/api/v1/admin/providers",
        &admin_jwt,
        None,
    )
    .await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    assert_eq!(listed.body[1]["id"], "groq");
    assert_eq!(listed.body[1]["enabled"], true);
}
