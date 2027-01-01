//! `/api/v1/keys` and `/api/v1/teams/{id}/keys`: personal and team provider keys.

use std::sync::Arc;

use axon_api::testkit::{TestApp, TestOptions, TestResponse};
use axon_config::AllowedHost;
use axon_core::Clock as _;
use axon_core::{TeamId, TeamRole, UserId, UserRole, UserStatus};
use axon_data::providers;
use axon_data::teams;
use axon_data::users::{self, UserRow};
use axon_router::ProviderRegistry;
use axon_router::testkit::{
    CheckBehavior, FakeProvider, api_key, custom, optional_secret_with_notice, personal_only,
};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::Duration;
use time::format_description::well_known::Rfc3339;

use crate::support::{active_user, call_as, gateway_token, sign_in, start};

const SECRET_A: &str = "sk_first_secret_value_12345";
const SECRET_B: &str = "sk_second_secret_value_6789";
const SECRET_C: &str = "sk_third_secret_value_4321";

fn registry() -> Arc<ProviderRegistry> {
    let mut registry = ProviderRegistry::new();
    for descriptor in [
        api_key(),
        custom(),
        optional_secret_with_notice(),
        personal_only(),
    ] {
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

/// The fake provider of `groq` beside the registry it is registered in.
struct Fakes {
    registry: Arc<ProviderRegistry>,
    groq: Arc<FakeProvider>,
}

fn fakes() -> Fakes {
    let groq = Arc::new(FakeProvider::new(api_key()));
    let custom = Arc::new(FakeProvider::new(custom()));
    let mut registry = ProviderRegistry::new();
    registry.register(groq.clone()).unwrap();
    registry.register(custom).unwrap();
    Fakes {
        registry: Arc::new(registry),
        groq,
    }
}

fn id_of(response: &TestResponse) -> String {
    response.body["id"].as_str().unwrap().to_owned()
}

fn at(time: time::OffsetDateTime) -> String {
    time.format(&Rfc3339).unwrap()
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

async fn admin_user(app: &TestApp, subject: &str) -> (UserRow, String) {
    let (user, jwt) = active_user(app, subject).await;
    make_admin(app, user.id).await;
    (user, jwt)
}

async fn disable(app: &TestApp, id: UserId) {
    let mut tx = app.pool.begin().await.unwrap();
    users::set_status(&mut tx, id, UserStatus::Disabled)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    app.cache.evict(id);
}

async fn enable_provider(app: &TestApp, id: &str) {
    let mut tx = app.pool.begin().await.unwrap();
    providers::set_enabled(&mut tx, id, true)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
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

async fn add_member(app: &TestApp, team: TeamId, user: UserId, role: TeamRole) {
    let mut tx = app.pool.begin().await.unwrap();
    teams::add_member(&mut tx, team, user, role).await.unwrap();
    tx.commit().await.unwrap();
}

async fn create_personal_key(
    app: &TestApp,
    jwt: &str,
    provider_id: &str,
    label: &str,
    secret: &str,
) -> TestResponse {
    call_as(
        app,
        Method::POST,
        "/api/v1/keys",
        jwt,
        Some(json!({
            "provider_id": provider_id,
            "label": label,
            "secret": secret
        })),
    )
    .await
}

async fn create_team_key(
    app: &TestApp,
    jwt: &str,
    team: TeamId,
    provider_id: &str,
    label: &str,
    secret: &str,
) -> TestResponse {
    call_as(
        app,
        Method::POST,
        &format!("/api/v1/teams/{team}/keys"),
        jwt,
        Some(json!({
            "provider_id": provider_id,
            "label": label,
            "secret": secret
        })),
    )
    .await
}

/// All seven personal routes, naming `key_id` in their path.
fn personal_requests(key_id: &str) -> Vec<(Method, String, Option<Value>)> {
    let item = format!("/api/v1/keys/{key_id}");
    vec![
        (Method::GET, "/api/v1/keys".to_owned(), None),
        (
            Method::POST,
            "/api/v1/keys".to_owned(),
            Some(json!({
                "provider_id": "groq",
                "label": "new",
                "secret": SECRET_B
            })),
        ),
        (Method::GET, item.clone(), None),
        (
            Method::PATCH,
            item.clone(),
            Some(json!({ "label": "renamed" })),
        ),
        (Method::DELETE, item.clone(), None),
        (
            Method::POST,
            format!("{item}/rotate"),
            Some(json!({ "secret": SECRET_C })),
        ),
        (Method::POST, format!("{item}/check"), None),
    ]
}

/// All seven team routes, naming `key_id` in their path.
fn team_requests(team: TeamId, key_id: &str) -> Vec<(Method, String, Option<Value>)> {
    let list = format!("/api/v1/teams/{team}/keys");
    let item = format!("{list}/{key_id}");
    vec![
        (Method::GET, list.clone(), None),
        (
            Method::POST,
            list.clone(),
            Some(json!({
                "provider_id": "groq",
                "label": "new team",
                "secret": SECRET_B
            })),
        ),
        (Method::GET, item.clone(), None),
        (
            Method::PATCH,
            item.clone(),
            Some(json!({ "label": "renamed" })),
        ),
        (Method::DELETE, item.clone(), None),
        (
            Method::POST,
            format!("{item}/rotate"),
            Some(json!({ "secret": SECRET_C })),
        ),
        (Method::POST, format!("{item}/check"), None),
    ]
}

/// The five writes of the team routes, which a member may not do.
fn team_write_requests(team: TeamId, key_id: &str) -> Vec<(Method, String, Option<Value>)> {
    let list = format!("/api/v1/teams/{team}/keys");
    let item = format!("{list}/{key_id}");
    vec![
        (
            Method::POST,
            list,
            Some(json!({
                "provider_id": "groq",
                "label": "new team",
                "secret": SECRET_B
            })),
        ),
        (
            Method::PATCH,
            item.clone(),
            Some(json!({ "label": "renamed" })),
        ),
        (Method::DELETE, item.clone(), None),
        (
            Method::POST,
            format!("{item}/rotate"),
            Some(json!({ "secret": SECRET_C })),
        ),
        (Method::POST, format!("{item}/check"), None),
    ]
}

async fn expect_all(
    app: &TestApp,
    bearer: Option<&str>,
    requests: &[(Method, String, Option<Value>)],
    status: StatusCode,
    code: &str,
    who: &str,
) {
    for (method, path, body) in requests {
        let response = app.call(method.clone(), path, bearer, body.clone()).await;
        assert_eq!(
            response.status, status,
            "{who} {method} {path}: {:?}",
            response.body
        );
        assert_eq!(
            response.body["code"], code,
            "{who} {method} {path}: {:?}",
            response.body
        );
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn key_routes_enforce_personal_team_member_owner_admin_and_auth_rules(pool: PgPool) {
    let app = start(pool, options()).await;
    let (alice, alice_jwt) = active_user(&app, "alice").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;
    let (_carol, carol_jwt) = active_user(&app, "carol").await;
    let (_dana, dana_jwt) = admin_user(&app, "dana").await;
    let pat_jwt = sign_in(&app, "pat").await;
    let (eve, eve_jwt) = active_user(&app, "eve").await;

    let team = create_team(&app, &alice_jwt, "Core").await;
    add_member(&app, team, bob.id, TeamRole::Member).await;
    add_member(&app, team, eve.id, TeamRole::Member).await;
    disable(&app, eve.id).await;

    // The personal owner passes all seven personal routes.
    let created = create_personal_key(&app, &alice_jwt, "groq", "personal", SECRET_A).await;
    assert_eq!(created.status, 201, "{:?}", created.body);
    let personal_key = id_of(&created);
    let doomed = create_personal_key(&app, &alice_jwt, "groq", "doomed", SECRET_B).await;
    assert_eq!(doomed.status, 201, "{:?}", doomed.body);
    let doomed_id = id_of(&doomed);
    let item = format!("/api/v1/keys/{personal_key}");
    let listed = call_as(&app, Method::GET, "/api/v1/keys", &alice_jwt, None).await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    assert_eq!(listed.body.as_array().unwrap().len(), 2);
    let got = call_as(&app, Method::GET, &item, &alice_jwt, None).await;
    assert_eq!(got.status, 200, "{:?}", got.body);
    let patched = call_as(
        &app,
        Method::PATCH,
        &item,
        &alice_jwt,
        Some(json!({ "label": "renamed" })),
    )
    .await;
    assert_eq!(patched.status, 200, "{:?}", patched.body);
    assert_eq!(patched.body["label"], "renamed");
    let rotated = call_as(
        &app,
        Method::POST,
        &format!("{item}/rotate"),
        &alice_jwt,
        Some(json!({ "secret": SECRET_C })),
    )
    .await;
    assert_eq!(rotated.status, 200, "{:?}", rotated.body);
    let checked = call_as(
        &app,
        Method::POST,
        &format!("{item}/check"),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(checked.status, 200, "{:?}", checked.body);
    let deleted = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/keys/{doomed_id}"),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(deleted.status, 204, "{:?}", deleted.body);

    // The team owner passes all seven team routes.
    let team_created = create_team_key(&app, &alice_jwt, team, "groq", "team", SECRET_A).await;
    assert_eq!(team_created.status, 201, "{:?}", team_created.body);
    let team_key = id_of(&team_created);
    let team_doomed =
        create_team_key(&app, &alice_jwt, team, "groq", "team doomed", SECRET_B).await;
    assert_eq!(team_doomed.status, 201, "{:?}", team_doomed.body);
    let team_doomed_id = id_of(&team_doomed);
    let team_list = format!("/api/v1/teams/{team}/keys");
    let team_item = format!("{team_list}/{team_key}");
    let listed = call_as(&app, Method::GET, &team_list, &alice_jwt, None).await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    assert_eq!(listed.body.as_array().unwrap().len(), 2);
    let got = call_as(&app, Method::GET, &team_item, &alice_jwt, None).await;
    assert_eq!(got.status, 200, "{:?}", got.body);
    let patched = call_as(
        &app,
        Method::PATCH,
        &team_item,
        &alice_jwt,
        Some(json!({ "label": "team renamed" })),
    )
    .await;
    assert_eq!(patched.status, 200, "{:?}", patched.body);
    assert_eq!(patched.body["label"], "team renamed");
    let rotated = call_as(
        &app,
        Method::POST,
        &format!("{team_item}/rotate"),
        &alice_jwt,
        Some(json!({ "secret": SECRET_C })),
    )
    .await;
    assert_eq!(rotated.status, 200, "{:?}", rotated.body);
    let checked = call_as(
        &app,
        Method::POST,
        &format!("{team_item}/check"),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(checked.status, 200, "{:?}", checked.body);
    let deleted = call_as(
        &app,
        Method::DELETE,
        &format!("{team_list}/{team_doomed_id}"),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(deleted.status, 204, "{:?}", deleted.body);

    // A member reads the team's keys and may not write them.
    let listed = call_as(&app, Method::GET, &team_list, &bob_jwt, None).await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    assert_eq!(listed.body.as_array().unwrap().len(), 1);
    let got = call_as(&app, Method::GET, &team_item, &bob_jwt, None).await;
    assert_eq!(got.status, 200, "{:?}", got.body);
    expect_all(
        &app,
        Some(&bob_jwt),
        &team_write_requests(team, &team_key),
        StatusCode::FORBIDDEN,
        "forbidden",
        "team member",
    )
    .await;

    // A non-member, admin or not, cannot see the team.
    expect_all(
        &app,
        Some(&carol_jwt),
        &team_requests(team, &team_key),
        StatusCode::NOT_FOUND,
        "not_found",
        "non-member",
    )
    .await;
    expect_all(
        &app,
        Some(&dana_jwt),
        &team_requests(team, &team_key),
        StatusCode::NOT_FOUND,
        "not_found",
        "non-member admin",
    )
    .await;

    // A pending or disabled account is refused on both route groups.
    let mut pending_requests = personal_requests(&personal_key);
    pending_requests.extend(team_requests(team, &team_key));
    expect_all(
        &app,
        Some(&pat_jwt),
        &pending_requests,
        StatusCode::FORBIDDEN,
        "account_pending",
        "pending user",
    )
    .await;
    expect_all(
        &app,
        Some(&eve_jwt),
        &pending_requests,
        StatusCode::FORBIDDEN,
        "account_disabled",
        "disabled user",
    )
    .await;

    // A gateway token belongs on the gateway, not here.
    let gateway = gateway_token(&app, &alice).await;
    expect_all(
        &app,
        Some(&gateway),
        &pending_requests,
        StatusCode::FORBIDDEN,
        "gateway_token_not_allowed",
        "gateway token",
    )
    .await;

    // Without a credential every route is 401.
    expect_all(
        &app,
        None,
        &pending_requests,
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
        "unauthenticated",
    )
    .await;

    // A key of another owner is not found, whichever route names its id.
    let mut other_owner_requests = personal_requests(&personal_key);
    other_owner_requests.drain(..2);
    for (method, path, body) in other_owner_requests {
        let response = app.call(method.clone(), &path, Some(&bob_jwt), body).await;
        assert_eq!(
            response.status,
            StatusCode::NOT_FOUND,
            "other owner's personal key {method} {path}: {:?}",
            response.body
        );
        assert_eq!(response.body["code"], "not_found", "{method} {path}");
    }
    // Alice's personal key through the team routes, and the team key through her personal routes.
    for path in [
        format!("/api/v1/teams/{team}/keys/{personal_key}"),
        format!("/api/v1/keys/{team_key}"),
    ] {
        let got = call_as(&app, Method::GET, &path, &alice_jwt, None).await;
        assert_eq!(got.status, 404, "{path}: {:?}", got.body);
        assert_eq!(got.body["code"], "not_found", "{path}");
    }

    // Malformed ids in the path are 400.
    for (method, path, body) in [
        (Method::GET, "/api/v1/keys/not-an-id".to_owned(), None),
        (
            Method::PATCH,
            "/api/v1/keys/not-an-id".to_owned(),
            Some(json!({ "label": "renamed" })),
        ),
        (Method::DELETE, "/api/v1/keys/not-an-id".to_owned(), None),
        (
            Method::POST,
            "/api/v1/keys/not-an-id/check".to_owned(),
            None,
        ),
        (Method::GET, "/api/v1/teams/not-an-id/keys".to_owned(), None),
        (
            Method::GET,
            format!("/api/v1/teams/{team}/keys/not-an-id"),
            None,
        ),
        (
            Method::PATCH,
            format!("/api/v1/teams/{team}/keys/not-an-id"),
            Some(json!({ "label": "renamed" })),
        ),
        (
            Method::POST,
            format!("/api/v1/teams/{team}/keys/not-an-id/check"),
            None,
        ),
        (
            Method::POST,
            format!("/api/v1/teams/{team}/keys/not-an-id/rotate"),
            Some(json!({ "secret": SECRET_C })),
        ),
    ] {
        let response = app
            .call(method.clone(), &path, Some(&alice_jwt), body)
            .await;
        assert_eq!(response.status, 400, "{method} {path}: {:?}", response.body);
        assert_eq!(response.body["code"], "bad_request", "{method} {path}");
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn personal_and_team_key_lifecycle_end_to_end(pool: PgPool) {
    let fakes = fakes();
    let app = start(
        pool,
        TestOptions {
            registry: Some(fakes.registry.clone()),
            ..TestOptions::default()
        },
    )
    .await;
    let (alice, alice_jwt) = active_user(&app, "alice").await;

    let personal = run_lifecycle(&app, &alice_jwt, &fakes.groq, "/api/v1/keys").await;
    let team = create_team(&app, &alice_jwt, "Core").await;
    let team_base = format!("/api/v1/teams/{team}/keys");
    let team_keys = run_lifecycle(&app, &alice_jwt, &fakes.groq, &team_base).await;

    make_admin(&app, alice.id).await;
    let audit = call_as(
        &app,
        Method::GET,
        "/api/v1/admin/audit?page_size=100",
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(audit.status, 200, "{:?}", audit.body);
    let events = audit.body["items"].as_array().unwrap();
    let key_events: Vec<&Value> = events
        .iter()
        .filter(|event| {
            event["kind"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("provider_key_"))
        })
        .collect();
    let count = |kind: &str| {
        key_events
            .iter()
            .filter(|event| event["kind"] == kind)
            .count()
    };
    assert_eq!(count("provider_key_created"), 4, "{key_events:?}");
    assert_eq!(count("provider_key_rotated"), 2, "{key_events:?}");
    assert_eq!(count("provider_key_deleted"), 2, "{key_events:?}");
    for event in &key_events {
        assert_eq!(event["details"]["provider"], "groq", "{event}");
        assert_eq!(event["actor_id"], json!(alice.id), "{event}");
        let subject = event["subject_id"].as_str().unwrap();
        assert!(
            subject == personal.first_id
                || subject == personal.second_id
                || subject == team_keys.first_id
                || subject == team_keys.second_id,
            "{event}"
        );
        let is_personal = subject == personal.first_id || subject == personal.second_id;
        if is_personal {
            assert_eq!(event["subject_user_id"], json!(alice.id), "{event}");
            assert!(event["subject_team_id"].is_null(), "{event}");
        } else {
            assert_eq!(event["subject_team_id"], json!(team.to_string()), "{event}");
            assert!(event["subject_user_id"].is_null(), "{event}");
        }
    }

    let text = audit.body.to_string();
    for (index, forbidden) in [
        "Primary",
        "Secondary",
        "team Primary",
        SECRET_A,
        SECRET_B,
        SECRET_C,
        "sk_f...2345",
        "sk_s...6789",
        "sk_t...4321",
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            !text.contains(forbidden),
            "audit body holds forbidden text at index {index}"
        );
    }
}

struct Lifecycle {
    first_id: String,
    second_id: String,
}

async fn create_and_promote(app: &TestApp, jwt: &str, base: &str) -> Lifecycle {
    // The first key of a provider is its default.
    let first = call_as(
        app,
        Method::POST,
        base,
        jwt,
        Some(json!({
            "provider_id": "groq",
            "label": "Primary",
            "secret": SECRET_A
        })),
    )
    .await;
    assert_eq!(first.status, 201, "{base} create: {:?}", first.body);
    assert_eq!(first.body["provider_id"], "groq");
    assert_eq!(first.body["label"], "Primary");
    assert_eq!(first.body["has_secret"], true);
    assert_eq!(first.body["hint"], "sk_f...2345");
    assert_eq!(first.body["config"], json!({}));
    assert_eq!(first.body["route_names"], json!([]));
    assert_eq!(first.body["status"], "valid");
    assert_eq!(first.body["is_default"], true);
    assert_eq!(first.body["checked_at"], at(app.clock.now()));
    assert!(first.body["rotated_at"].is_null());
    assert!(first.body["notice_accepted_at"].is_null());
    assert!(first.body["created_at"].is_string());
    assert!(first.body["updated_at"].is_string());
    let first_id = id_of(&first);

    let listed = call_as(app, Method::GET, base, jwt, None).await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    let items = listed.body.as_array().unwrap();
    assert_eq!(items.len(), 1, "{:?}", listed.body);
    assert_eq!(items[0]["id"], json!(first_id));

    let item = format!("{base}/{first_id}");
    let got = call_as(app, Method::GET, &item, jwt, None).await;
    assert_eq!(got.status, 200, "{:?}", got.body);
    assert_eq!(got.body["id"], json!(first_id));

    // A second key is not the default until a PATCH promotes it.
    let second = call_as(
        app,
        Method::POST,
        base,
        jwt,
        Some(json!({
            "provider_id": "groq",
            "label": "Secondary",
            "secret": SECRET_B
        })),
    )
    .await;
    assert_eq!(second.status, 201, "{:?}", second.body);
    assert_eq!(second.body["is_default"], false);
    assert_eq!(second.body["hint"], "sk_s...6789");
    let second_id = id_of(&second);
    let second_item = format!("{base}/{second_id}");

    let promoted = call_as(
        app,
        Method::PATCH,
        &second_item,
        jwt,
        Some(json!({ "is_default": true })),
    )
    .await;
    assert_eq!(promoted.status, 200, "{:?}", promoted.body);
    assert_eq!(promoted.body["is_default"], true);
    let demoted = call_as(app, Method::GET, &item, jwt, None).await;
    assert_eq!(demoted.status, 200, "{:?}", demoted.body);
    assert_eq!(demoted.body["is_default"], false);

    Lifecycle {
        first_id,
        second_id,
    }
}

async fn run_lifecycle(app: &TestApp, jwt: &str, groq: &FakeProvider, base: &str) -> Lifecycle {
    let Lifecycle {
        first_id,
        second_id,
    } = create_and_promote(app, jwt, base).await;
    let item = format!("{base}/{first_id}");
    let second_item = format!("{base}/{second_id}");

    // A refused rotation changes nothing.
    app.clock.advance(Duration::seconds(60));
    groq.set_check_behavior(CheckBehavior::AuthFailed);
    let refused = call_as(
        app,
        Method::POST,
        &format!("{second_item}/rotate"),
        jwt,
        Some(json!({ "secret": SECRET_C })),
    )
    .await;
    assert_eq!(refused.status, 422, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "validation_failed");
    groq.set_check_behavior(CheckBehavior::Ok);
    let unchanged = call_as(app, Method::GET, &second_item, jwt, None).await;
    assert_eq!(unchanged.body["hint"], "sk_s...6789");
    assert!(unchanged.body["rotated_at"].is_null());

    // A rotation keeps the id and moves the hint and the rotation time.
    let rotated = call_as(
        app,
        Method::POST,
        &format!("{second_item}/rotate"),
        jwt,
        Some(json!({ "secret": SECRET_C })),
    )
    .await;
    assert_eq!(rotated.status, 200, "{:?}", rotated.body);
    assert_eq!(rotated.body["id"], json!(second_id));
    assert_eq!(rotated.body["hint"], "sk_t...4321");
    assert_eq!(rotated.body["status"], "valid");
    assert_eq!(rotated.body["rotated_at"], at(app.clock.now()));
    assert_eq!(rotated.body["checked_at"], at(app.clock.now()));

    // A check saves the new status and time.
    app.clock.advance(Duration::seconds(60));
    groq.set_check_behavior(CheckBehavior::AuthFailed);
    let failed = call_as(
        app,
        Method::POST,
        &format!("{second_item}/check"),
        jwt,
        None,
    )
    .await;
    assert_eq!(failed.status, 200, "{:?}", failed.body);
    assert_eq!(failed.body["status"], "auth_failed");
    assert_eq!(failed.body["checked_at"], at(app.clock.now()));
    groq.set_check_behavior(CheckBehavior::Ok);
    app.clock.advance(Duration::seconds(60));
    let valid = call_as(
        app,
        Method::POST,
        &format!("{second_item}/check"),
        jwt,
        None,
    )
    .await;
    assert_eq!(valid.status, 200, "{:?}", valid.body);
    assert_eq!(valid.body["status"], "valid");
    assert_eq!(valid.body["checked_at"], at(app.clock.now()));
    assert_ne!(valid.body["checked_at"], failed.body["checked_at"]);

    // Deleting the default key promotes the remaining one.
    let deleted = call_as(app, Method::DELETE, &second_item, jwt, None).await;
    assert_eq!(deleted.status, 204, "{:?}", deleted.body);
    let remaining = call_as(app, Method::GET, &item, jwt, None).await;
    assert_eq!(remaining.status, 200, "{:?}", remaining.body);
    assert_eq!(remaining.body["is_default"], true);
    let gone = call_as(app, Method::GET, &second_item, jwt, None).await;
    assert_eq!(gone.status, 404, "{:?}", gone.body);
    assert_eq!(gone.body["code"], "not_found");

    Lifecycle {
        first_id,
        second_id,
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn custom_key_url_ssrf_and_secret_rules(pool: PgPool) {
    let mut options = options();
    options.allowed_private_hosts = vec!["model.lan:11434".parse::<AllowedHost>().unwrap()];
    let app = start(pool, options).await;
    let (alice, jwt) = active_user(&app, "alice").await;

    // A private address is refused unless the operator allowed it.
    for url in ["https://127.0.0.1/v1", "http://10.0.0.5/v1"] {
        let refused = call_as(
            &app,
            Method::POST,
            "/api/v1/keys",
            &jwt,
            Some(json!({
                "provider_id": "custom",
                "label": "local",
                "config": { "base_url": url }
            })),
        )
        .await;
        assert_eq!(refused.status, 422, "{url}: {:?}", refused.body);
        assert_eq!(refused.body["code"], "validation_failed");
    }

    // A short secret has no hint.
    let with_secret = call_as(
        &app,
        Method::POST,
        "/api/v1/keys",
        &jwt,
        Some(json!({
            "provider_id": "custom",
            "label": "With secret",
            "secret": "sk_short_secret",
            "config": { "base_url": "https://api.example.com/v1" }
        })),
    )
    .await;
    assert_eq!(with_secret.status, 201, "{:?}", with_secret.body);
    assert_eq!(with_secret.body["has_secret"], true);
    assert!(with_secret.body["hint"].is_null());
    assert_eq!(
        with_secret.body["config"]["base_url"],
        "https://api.example.com/v1"
    );
    let with_secret_id = id_of(&with_secret);

    // An allowlisted private host works, without a secret.
    let keyless = call_as(
        &app,
        Method::POST,
        "/api/v1/keys",
        &jwt,
        Some(json!({
            "provider_id": "custom",
            "label": "Local model",
            "config": { "base_url": "http://model.lan:11434/v1" }
        })),
    )
    .await;
    assert_eq!(keyless.status, 201, "{:?}", keyless.body);
    assert_eq!(keyless.body["has_secret"], false);
    assert!(keyless.body["hint"].is_null());
    assert_eq!(
        keyless.body["config"]["base_url"],
        "http://model.lan:11434/v1"
    );
    let keyless_id = id_of(&keyless);

    let item = format!("/api/v1/keys/{with_secret_id}");
    // Changing the URL needs the secret beside it.
    let no_secret = call_as(
        &app,
        Method::PATCH,
        &item,
        &jwt,
        Some(json!({ "config": { "base_url": "https://api2.example.com/v1" } })),
    )
    .await;
    assert_eq!(no_secret.status, 422, "{:?}", no_secret.body);
    assert_eq!(no_secret.body["code"], "validation_failed");

    // A secret without a URL change is refused, even beside the unchanged URL.
    let new_secret = "sk_new_custom_secret_1234567890";
    for body in [
        json!({ "secret": new_secret }),
        json!({
            "config": { "base_url": "https://api.example.com/v1" },
            "secret": new_secret
        }),
    ] {
        let no_change = call_as(&app, Method::PATCH, &item, &jwt, Some(body)).await;
        assert_eq!(no_change.status, 422, "{:?}", no_change.body);
        assert_eq!(no_change.body["code"], "validation_failed");
    }

    // A new URL with a new secret succeeds and records the rotation.
    let changed = call_as(
        &app,
        Method::PATCH,
        &item,
        &jwt,
        Some(json!({
            "config": { "base_url": "https://api2.example.com/v1" },
            "secret": new_secret
        })),
    )
    .await;
    assert_eq!(changed.status, 200, "{:?}", changed.body);
    assert_eq!(
        changed.body["config"]["base_url"],
        "https://api2.example.com/v1"
    );
    assert_eq!(changed.body["hint"], "sk_n...7890");
    assert!(changed.body["rotated_at"].is_string());
    assert_eq!(changed.body["has_secret"], true);

    // A keyless key moves its URL without a secret.
    let keyless_item = format!("/api/v1/keys/{keyless_id}");
    let moved = call_as(
        &app,
        Method::PATCH,
        &keyless_item,
        &jwt,
        Some(json!({ "config": { "base_url": "https://api3.example.com/v1" } })),
    )
    .await;
    assert_eq!(moved.status, 200, "{:?}", moved.body);
    assert_eq!(
        moved.body["config"]["base_url"],
        "https://api3.example.com/v1"
    );
    assert_eq!(moved.body["has_secret"], false);
    assert!(moved.body["hint"].is_null());
    assert!(moved.body["rotated_at"].is_null());

    make_admin(&app, alice.id).await;
    let audit = call_as(
        &app,
        Method::GET,
        "/api/v1/admin/audit?kind=provider_key_rotated&page_size=100",
        &jwt,
        None,
    )
    .await;
    assert_eq!(audit.status, 200, "{:?}", audit.body);
    let events = audit.body["items"].as_array().unwrap();
    assert_eq!(events.len(), 1, "{:?}", audit.body);
    assert_eq!(events[0]["details"]["provider"], "custom");
    assert_eq!(events[0]["subject_id"], json!(with_secret_id));
    let text = audit.body.to_string();
    for (index, forbidden) in [new_secret, "sk_n...7890", "sk_short_secret"]
        .into_iter()
        .enumerate()
    {
        assert!(
            !text.contains(forbidden),
            "audit body holds forbidden text at index {index}"
        );
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn only_team_owners_see_the_config_of_a_team_key(pool: PgPool) {
    let app = start(pool, options()).await;
    let (_, owner_jwt) = active_user(&app, "alice").await;
    let (bob, member_jwt) = active_user(&app, "bob").await;
    let team = create_team(&app, &owner_jwt, "Core").await;
    add_member(&app, team, bob.id, TeamRole::Member).await;
    let base = format!("/api/v1/teams/{team}/keys");
    let url = "https://proxy.example.com/PATH_TOKEN/v1";
    let created = call_as(
        &app,
        Method::POST,
        &base,
        &owner_jwt,
        Some(json!({
            "provider_id": "custom",
            "label": "Proxy",
            "config": { "base_url": url }
        })),
    )
    .await;
    assert_eq!(created.status, 201, "{:?}", created.body);
    assert_eq!(created.body["config"]["base_url"], url);
    let item = format!("{base}/{}", id_of(&created));

    let listed = call_as(&app, Method::GET, &base, &owner_jwt, None).await;
    assert_eq!(listed.body[0]["config"]["base_url"], url);
    let got = call_as(&app, Method::GET, &item, &owner_jwt, None).await;
    assert_eq!(got.body["config"]["base_url"], url);

    for path in [&base, &item] {
        let seen = call_as(&app, Method::GET, path, &member_jwt, None).await;
        assert_eq!(seen.status, 200, "{path}: {:?}", seen.body);
        let key = seen.body.get(0).unwrap_or(&seen.body);
        assert_eq!(key["label"], "Proxy", "{path}");
        assert_eq!(key["provider_id"], "custom", "{path}");
        assert_eq!(key["status"], "valid", "{path}");
        assert_eq!(key.get("config"), Some(&Value::Null), "{path}: {key}");
        assert!(!seen.body.to_string().contains("PATH_TOKEN"), "{path}");
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn notice_and_personal_only_provider_rules(pool: PgPool) {
    let app = start(pool, options()).await;
    let (_, jwt) = active_user(&app, "alice").await;
    enable_provider(&app, "aihorde").await;
    enable_provider(&app, "kaggle").await;

    let refused = create_personal_key(&app, &jwt, "aihorde", "Horde", SECRET_A).await;
    assert_eq!(refused.status, 422, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "validation_failed");

    let accepted = call_as(
        &app,
        Method::POST,
        "/api/v1/keys",
        &jwt,
        Some(json!({
            "provider_id": "aihorde",
            "label": "Horde",
            "secret": SECRET_B,
            "accept_notice": true
        })),
    )
    .await;
    assert_eq!(accepted.status, 201, "{:?}", accepted.body);
    assert_eq!(accepted.body["provider_id"], "aihorde");
    assert!(accepted.body["notice_accepted_at"].is_string());
    assert_eq!(accepted.body["has_secret"], true);

    let team = create_team(&app, &jwt, "Core").await;
    let refused = create_team_key(&app, &jwt, team, "kaggle", "Team T4", SECRET_A).await;
    assert_eq!(refused.status, 403, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "forbidden");

    // The same key is allowed for a personal owner.
    let allowed = create_personal_key(&app, &jwt, "kaggle", "Personal T4", SECRET_A).await;
    assert_eq!(allowed.status, 201, "{:?}", allowed.body);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn personal_and_team_key_settings_round_trip_and_refuse_bad_input(pool: PgPool) {
    let app = start(pool, options()).await;
    let (alice, alice_jwt) = active_user(&app, "alice").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;
    enable_provider(&app, "groq").await;
    let created = call_as(
        &app,
        Method::POST,
        "/api/v1/keys",
        &alice_jwt,
        Some(json!({
            "provider_id": "groq",
            "label": "with settings",
            "secret": SECRET_A,
            "settings": {"reasoning_efforts": {"high": null, "low": 4096}}
        })),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    assert_eq!(
        created.body["settings"]["reasoning_efforts"]["high"],
        Value::Null
    );
    assert_eq!(created.body["settings"]["reasoning_efforts"]["low"], 4096);
    let id = id_of(&created);
    let item = format!("/api/v1/keys/{id}");
    let got = call_as(&app, Method::GET, &item, &alice_jwt, None).await;
    assert_eq!(got.body["settings"], created.body["settings"]);

    // PATCH replaces the whole object, and {} clears it.
    let patched = call_as(
        &app,
        Method::PATCH,
        &item,
        &alice_jwt,
        Some(json!({"settings": {"models": {"m": {"reasoning_efforts": {"ultra": "max-value"}}}}})),
    )
    .await;
    assert_eq!(patched.status, StatusCode::OK, "{:?}", patched.body);
    assert_eq!(
        patched.body["settings"]["models"]["m"]["reasoning_efforts"]["ultra"],
        "max-value"
    );
    assert!(patched.body["settings"].get("reasoning_efforts").is_none());
    let cleared = call_as(
        &app,
        Method::PATCH,
        &item,
        &alice_jwt,
        Some(json!({"settings": {}})),
    )
    .await;
    assert_eq!(cleared.status, StatusCode::OK, "{:?}", cleared.body);
    assert_eq!(cleared.body["settings"], json!({}));

    // A bad setting is 422 validation_failed and never quotes the value.
    let bad = call_as(
        &app,
        Method::PATCH,
        &item,
        &alice_jwt,
        Some(json!({"settings": {"reasoning_efforts": {"high": "SENTINEL_BAD_VALUE_LONG_".to_owned() + &"x".repeat(80)}}})),
    )
    .await;
    assert_eq!(
        bad.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{:?}",
        bad.body
    );
    assert_eq!(bad.body["code"], "validation_failed");
    assert!(!bad.body.to_string().contains("SENTINEL"), "{:?}", bad.body);
    let wrong_type = call_as(
        &app,
        Method::PATCH,
        &item,
        &alice_jwt,
        Some(json!({"settings": {"unknown_field": true}})),
    )
    .await;
    assert_eq!(wrong_type.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(wrong_type.body["code"], "validation_failed");

    // A team member who is not an owner sees null settings.
    let team = create_team(&app, &alice_jwt, "eng").await;
    add_member(&app, team, bob.id, TeamRole::Member).await;
    let team_key = create_team_key(&app, &alice_jwt, team, "groq", "team", SECRET_B).await;
    assert_eq!(team_key.status, StatusCode::CREATED, "{:?}", team_key.body);
    let team_id = id_of(&team_key);
    let owner_seen = call_as(
        &app,
        Method::GET,
        &format!("/api/v1/teams/{team}/keys/{team_id}"),
        &alice_jwt,
        None,
    )
    .await;
    assert!(
        owner_seen.body["settings"].is_object(),
        "{:?}",
        owner_seen.body
    );
    let member_seen = call_as(
        &app,
        Method::GET,
        &format!("/api/v1/teams/{team}/keys/{team_id}"),
        &bob_jwt,
        None,
    )
    .await;
    assert_eq!(member_seen.status, StatusCode::OK);
    assert!(
        member_seen.body["settings"].is_null(),
        "{:?}",
        member_seen.body
    );
    let _ = alice;
}
