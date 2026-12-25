//! `/api/v1/admin/teams`: the teams without an active owner.

use axon_api::testkit::{TestApp, TestOptions};
use axon_core::{SystemIdGenerator, TeamId, TeamRole, UserId, UserRole};
use axon_data::teams;
use axon_data::users::{self, UserRow};
use axum::http::Method;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::support::{active_user, call_as, start};

async fn admin_user(app: &TestApp, subject: &str) -> (UserRow, String) {
    let (user, jwt) = active_user(app, subject).await;
    let mut tx = app.pool.begin().await.unwrap();
    users::set_role(&mut tx, user.id, UserRole::Admin)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    app.cache.evict(user.id);
    (user, jwt)
}

async fn make_team(app: &TestApp, jwt: &str, name: &str) -> (String, Value) {
    let created = call_as(
        app,
        Method::POST,
        "/api/v1/teams",
        jwt,
        Some(json!({ "name": name })),
    )
    .await;
    assert_eq!(created.status, 201, "{:?}", created.body);
    (
        created.body["id"].as_str().unwrap().to_owned(),
        created.body["created_at"].clone(),
    )
}

async fn join(app: &TestApp, owner_jwt: &str, team: &str, jwt: &str) {
    let invite = call_as(
        app,
        Method::POST,
        &format!("/api/v1/teams/{team}/invites"),
        owner_jwt,
        Some(json!({})),
    )
    .await;
    assert_eq!(invite.status, 201, "{:?}", invite.body);
    let code = invite.body["code"].as_str().unwrap();
    let joined = call_as(
        app,
        Method::POST,
        "/api/v1/invites/redeem",
        jwt,
        Some(json!({ "code": code })),
    )
    .await;
    assert_eq!(joined.status, 200, "{:?}", joined.body);
}

async fn get(app: &TestApp, path: &str, jwt: &str) -> axon_api::testkit::TestResponse {
    call_as(app, Method::GET, path, jwt, None).await
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_settles_a_team_and_deletes_its_owner(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, alice_jwt) = admin_user(&app, "alice").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;
    let (carol, carol_jwt) = active_user(&app, "carol").await;
    let (core, created_at) = make_team(&app, &bob_jwt, "Core").await;
    join(&app, &bob_jwt, &core, &carol_jwt).await;

    let refused = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/users/{}", bob.id),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(refused.status, 409, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "sole_team_owner");
    assert_eq!(refused.body["teams"], json!([core]));

    let disabled = call_as(
        &app,
        Method::PATCH,
        &format!("/api/v1/admin/users/{}", bob.id),
        &alice_jwt,
        Some(json!({ "status": "disabled" })),
    )
    .await;
    assert_eq!(disabled.status, 200, "{:?}", disabled.body);

    let listed = get(&app, "/api/v1/admin/teams/ownerless", &alice_jwt).await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    assert_eq!(
        listed.body,
        json!({
            "items": [{
                "team": { "id": core, "name": "Core", "created_at": created_at },
                "members": [
                    { "user_id": bob.id, "display_name": "bob", "email": "bob@example.test", "role": "owner" },
                    { "user_id": carol.id, "display_name": "carol", "email": "carol@example.test", "role": "member" },
                ],
                "can_delete": true,
            }],
            "total": 1, "page": 1, "page_size": 50,
        })
    );

    let promoted = call_as(
        &app,
        Method::POST,
        &format!("/api/v1/admin/teams/{core}/owners"),
        &alice_jwt,
        Some(json!({ "user_id": carol.id })),
    )
    .await;
    assert_eq!(promoted.status, 204, "{:?}", promoted.body);
    let listed = get(&app, "/api/v1/admin/teams/ownerless", &alice_jwt).await;
    assert_eq!(listed.body["total"], 0);
    let deleted = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/users/{}", bob.id),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(deleted.status, 204, "{:?}", deleted.body);

    let audit = get(
        &app,
        "/api/v1/admin/audit?kind=team_role_changed",
        &alice_jwt,
    )
    .await;
    assert_eq!(audit.status, 200, "{:?}", audit.body);
    assert_eq!(audit.body["total"], 1, "{:?}", audit.body);
    let event = &audit.body["items"][0];
    assert_eq!(event["actor_id"], json!(alice.id));
    assert_eq!(event["subject_user_id"], json!(carol.id));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_deletes_an_ownerless_team(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, alice_jwt) = admin_user(&app, "alice").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;
    let (core, _) = make_team(&app, &bob_jwt, "Core").await;
    let disabled = call_as(
        &app,
        Method::PATCH,
        &format!("/api/v1/admin/users/{}", bob.id),
        &alice_jwt,
        Some(json!({ "status": "disabled" })),
    )
    .await;
    assert_eq!(disabled.status, 200, "{:?}", disabled.body);

    let wrong = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/teams/{core}"),
        &alice_jwt,
        Some(json!({ "confirm_name": "core" })),
    )
    .await;
    assert_eq!(wrong.status, 422, "{:?}", wrong.body);
    assert_eq!(wrong.body["code"], "validation_failed");
    let listed = get(&app, "/api/v1/admin/teams/ownerless", &alice_jwt).await;
    assert_eq!(listed.body["total"], 1, "{:?}", listed.body);

    let deleted = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/teams/{core}"),
        &alice_jwt,
        Some(json!({ "confirm_name": "Core" })),
    )
    .await;
    assert_eq!(deleted.status, 204, "{:?}", deleted.body);
    let listed = get(&app, "/api/v1/admin/teams/ownerless", &alice_jwt).await;
    assert_eq!(listed.body["total"], 0);
    assert_eq!(listed.body["items"], json!([]));
    let audit = get(&app, "/api/v1/admin/audit?kind=team_deleted", &alice_jwt).await;
    assert_eq!(audit.status, 200, "{:?}", audit.body);
    assert_eq!(audit.body["total"], 1, "{:?}", audit.body);
    assert_eq!(audit.body["items"][0]["actor_id"], json!(alice.id));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_team_of_the_local_user_is_not_deletable(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, alice_jwt) = admin_user(&app, "alice").await;
    let (carol, carol_jwt) = active_user(&app, "carol").await;
    let mut tx = app.pool.begin().await.unwrap();
    let local = users::ensure_local_admin(&mut tx, UserId::generate(&SystemIdGenerator))
        .await
        .unwrap();
    let crew = teams::create(
        &mut tx,
        TeamId::generate(&SystemIdGenerator),
        "Crew",
        local.id,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let mut conn = app.pool.acquire().await.unwrap();
    assert!(
        teams::add_member(&mut conn, crew.id, carol.id, TeamRole::Member)
            .await
            .unwrap()
    );
    drop(conn);

    let listed = get(&app, "/api/v1/admin/teams/ownerless", &alice_jwt).await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    assert_eq!(listed.body["total"], 1);
    assert_eq!(listed.body["items"][0]["team"]["name"], "Crew");
    assert_eq!(listed.body["items"][0]["can_delete"], false);
    assert_eq!(
        listed.body["items"][0]["members"],
        json!([
            { "user_id": carol.id, "display_name": "carol", "email": "carol@example.test", "role": "member" },
        ])
    );
    let refused = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/teams/{}", crew.id),
        &alice_jwt,
        Some(json!({ "confirm_name": "Crew" })),
    )
    .await;
    assert_eq!(refused.status, 409, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "conflict");
    let promoted = call_as(
        &app,
        Method::POST,
        &format!("/api/v1/admin/teams/{}/owners", crew.id),
        &alice_jwt,
        Some(json!({ "user_id": carol.id })),
    )
    .await;
    assert_eq!(promoted.status, 204, "{:?}", promoted.body);
    let deleted = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/teams/{}", crew.id),
        &carol_jwt,
        Some(json!({ "confirm_name": "Crew" })),
    )
    .await;
    assert_eq!(deleted.status, 204, "{:?}", deleted.body);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_demotes_an_owner(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, alice_jwt) = admin_user(&app, "alice").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;
    let (carol, carol_jwt) = active_user(&app, "carol").await;
    let (core, _) = make_team(&app, &bob_jwt, "Core").await;
    join(&app, &bob_jwt, &core, &carol_jwt).await;
    let disabled = call_as(
        &app,
        Method::PATCH,
        &format!("/api/v1/admin/users/{}", bob.id),
        &alice_jwt,
        Some(json!({ "status": "disabled" })),
    )
    .await;
    assert_eq!(disabled.status, 200, "{:?}", disabled.body);

    let demoted = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/teams/{core}/owners/{}", bob.id),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(demoted.status, 204, "{:?}", demoted.body);
    let listed = get(&app, "/api/v1/admin/teams/ownerless", &alice_jwt).await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    assert_eq!(listed.body["total"], 1);
    assert_eq!(listed.body["items"][0]["team"]["name"], "Core");
    assert_eq!(
        listed.body["items"][0]["members"],
        json!([
            { "user_id": carol.id, "display_name": "carol", "email": "carol@example.test", "role": "member" },
        ])
    );
    let deleted = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/users/{}", bob.id),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(deleted.status, 204, "{:?}", deleted.body);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn refusals(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, alice_jwt) = admin_user(&app, "alice").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;
    let (carol, carol_jwt) = active_user(&app, "carol").await;
    let (owned, _) = make_team(&app, &bob_jwt, "Owned").await;
    join(&app, &bob_jwt, &owned, &carol_jwt).await;

    for (method, path, body) in [
        (
            Method::POST,
            format!("/api/v1/admin/teams/{owned}/owners"),
            Some(json!({ "user_id": carol.id })),
        ),
        (
            Method::DELETE,
            format!("/api/v1/admin/teams/{owned}/owners/{}", bob.id),
            None,
        ),
        (
            Method::DELETE,
            format!("/api/v1/admin/teams/{owned}"),
            Some(json!({ "confirm_name": "Owned" })),
        ),
    ] {
        let refused = call_as(&app, method, &path, &alice_jwt, body).await;
        assert_eq!(refused.status, 409, "{path}: {:?}", refused.body);
        assert_eq!(refused.body["code"], "conflict", "{path}");
    }

    let (crew, _) = make_team(&app, &bob_jwt, "Crew").await;
    let disabled = call_as(
        &app,
        Method::PATCH,
        &format!("/api/v1/admin/users/{}", bob.id),
        &alice_jwt,
        Some(json!({ "status": "disabled" })),
    )
    .await;
    assert_eq!(disabled.status, 200, "{:?}", disabled.body);

    let outsider = call_as(
        &app,
        Method::POST,
        &format!("/api/v1/admin/teams/{crew}/owners"),
        &alice_jwt,
        Some(json!({ "user_id": alice.id })),
    )
    .await;
    assert_eq!(outsider.status, 404, "{:?}", outsider.body);
    assert_eq!(outsider.body["code"], "not_found");
    let no_member = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/teams/{crew}/owners/{}", alice.id),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(no_member.status, 404, "{:?}", no_member.body);
    assert_eq!(no_member.body["code"], "not_found");
    let target = call_as(
        &app,
        Method::POST,
        &format!("/api/v1/admin/teams/{crew}/owners"),
        &alice_jwt,
        Some(json!({ "user_id": bob.id })),
    )
    .await;
    assert_eq!(target.status, 422, "{:?}", target.body);
    assert_eq!(target.body["code"], "validation_failed");

    let unknown = "0190e8a0-0000-7000-8000-00000000dead";
    let missing = call_as(
        &app,
        Method::POST,
        &format!("/api/v1/admin/teams/{unknown}/owners"),
        &alice_jwt,
        Some(json!({ "user_id": carol.id })),
    )
    .await;
    assert_eq!(missing.status, 404, "{:?}", missing.body);
    let missing = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/teams/{unknown}"),
        &alice_jwt,
        Some(json!({ "confirm_name": "None" })),
    )
    .await;
    assert_eq!(missing.status, 404, "{:?}", missing.body);

    let bad_id = call_as(
        &app,
        Method::POST,
        "/api/v1/admin/teams/not-an-id/owners",
        &alice_jwt,
        Some(json!({ "user_id": carol.id })),
    )
    .await;
    assert_eq!(bad_id.status, 400, "{:?}", bad_id.body);
    let no_user = call_as(
        &app,
        Method::POST,
        &format!("/api/v1/admin/teams/{crew}/owners"),
        &alice_jwt,
        Some(json!({})),
    )
    .await;
    assert_eq!(no_user.status, 422, "{:?}", no_user.body);
    assert_eq!(no_user.body["code"], "validation_failed");
    let bad_page = get(
        &app,
        "/api/v1/admin/teams/ownerless?page_size=0",
        &alice_jwt,
    )
    .await;
    assert_eq!(bad_page.status, 422, "{:?}", bad_page.body);
    assert_eq!(bad_page.body["code"], "validation_failed");
}
