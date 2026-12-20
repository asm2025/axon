//! `/api/v1/teams`, the members of a team and the invite routes.

use axon_api::testkit::{TestApp, TestOptions, TestResponse};
use axon_core::{UserRole, UserStatus};
use axon_data::users::{self, UserRow};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::Duration;

use axon_auth::testkit::capture_logs;

use crate::support::{active_user, call_as, limit, row, sign_in, start};

/// Makes a team as `jwt`'s user and returns its id.
async fn make_team(app: &TestApp, jwt: &str, name: &str) -> String {
    let created = call_as(
        app,
        Method::POST,
        "/api/v1/teams",
        jwt,
        Some(json!({ "name": name })),
    )
    .await;
    assert_eq!(created.status, 201, "{:?}", created.body);
    created.body["id"].as_str().unwrap().to_owned()
}

/// Makes an invite into `team` as `jwt`'s user: its id and its code.
async fn make_invite(
    app: &TestApp,
    jwt: &str,
    team: &str,
    email: Option<&str>,
) -> (String, String) {
    let body = email.map_or_else(|| json!({}), |email| json!({ "email": email }));
    let created = call_as(
        app,
        Method::POST,
        &format!("/api/v1/teams/{team}/invites"),
        jwt,
        Some(body),
    )
    .await;
    assert_eq!(created.status, 201, "{:?}", created.body);
    (
        created.body["invite"]["id"].as_str().unwrap().to_owned(),
        created.body["code"].as_str().unwrap().to_owned(),
    )
}

async fn redeem(app: &TestApp, jwt: &str, code: &str) -> TestResponse {
    call_as(
        app,
        Method::POST,
        "/api/v1/invites/redeem",
        jwt,
        Some(json!({ "code": code })),
    )
    .await
}

async fn inspect(app: &TestApp, jwt: &str, code: &str) -> TestResponse {
    call_as(
        app,
        Method::POST,
        "/api/v1/invites/inspect",
        jwt,
        Some(json!({ "code": code })),
    )
    .await
}

/// `jwt`'s user joins `team` through a new invite of `owner_jwt`'s user.
async fn join(app: &TestApp, owner_jwt: &str, team: &str, jwt: &str) {
    let (_, code) = make_invite(app, owner_jwt, team, None).await;
    let joined = redeem(app, jwt, &code).await;
    assert_eq!(joined.status, 200, "{:?}", joined.body);
}

/// Makes the stored user `user` an admin and forgets its cached principal.
async fn make_admin(app: &TestApp, user: &UserRow) {
    let mut tx = app.pool.begin().await.unwrap();
    users::set_role(&mut tx, user.id, UserRole::Admin)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    app.cache.evict(user.id);
}

fn team_path(team: &str) -> String {
    format!("/api/v1/teams/{team}")
}

fn assert_problem(answer: &TestResponse, status: u16, code: &str) {
    assert_eq!(answer.status, status, "{:?}", answer.body);
    assert_eq!(answer.body["code"], code, "{:?}", answer.body);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn team_lifecycle(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, alice_jwt) = active_user(&app, "alice").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;

    let created = call_as(
        &app,
        Method::POST,
        "/api/v1/teams",
        &alice_jwt,
        Some(json!({ "name": "  Core  " })),
    )
    .await;
    assert_eq!(created.status, 201, "{:?}", created.body);
    assert_eq!(created.body["name"], "Core");
    let team = created.body["id"].as_str().unwrap().to_owned();
    let path = team_path(&team);

    let listed = call_as(&app, Method::GET, "/api/v1/teams", &alice_jwt, None).await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    let teams = listed.body.as_array().unwrap();
    assert_eq!(teams.len(), 1);
    assert_eq!(teams[0]["team"]["id"], json!(team));
    assert_eq!(teams[0]["role"], "owner");
    assert!(teams[0]["invited_by"].is_null());

    let detail = call_as(&app, Method::GET, &path, &alice_jwt, None).await;
    assert_eq!(detail.status, 200, "{:?}", detail.body);
    assert_eq!(detail.body["role"], "owner");
    let members = detail.body["members"].as_array().unwrap();
    assert_eq!(members.len(), 1);
    assert_eq!(members[0]["user_id"], json!(alice.id));
    assert_eq!(members[0]["status"], "active");

    let renamed = call_as(
        &app,
        Method::PATCH,
        &path,
        &alice_jwt,
        Some(json!({ "name": "Platform" })),
    )
    .await;
    assert_eq!(renamed.status, 200, "{:?}", renamed.body);
    assert_eq!(renamed.body["name"], "Platform");
    assert_eq!(renamed.body["id"], json!(team));
    let blank = call_as(
        &app,
        Method::PATCH,
        &path,
        &alice_jwt,
        Some(json!({ "name": "   " })),
    )
    .await;
    assert_problem(&blank, 422, "validation_failed");

    // Bob joins through an invite and is a member.
    let (_, code) = make_invite(&app, &alice_jwt, &team, None).await;
    let preview = inspect(&app, &bob_jwt, &code).await;
    assert_eq!(preview.status, 200, "{:?}", preview.body);
    assert_eq!(preview.body["team_id"], json!(team));
    assert_eq!(preview.body["team_name"], "Platform");
    let joined = redeem(&app, &bob_jwt, &code).await;
    assert_eq!(joined.status, 200, "{:?}", joined.body);
    assert_eq!(joined.body["role"], "member");
    assert_eq!(joined.body["team"]["id"], json!(team));
    assert_eq!(joined.body["invited_by"], json!(alice.id));
    let as_member = call_as(&app, Method::GET, &path, &bob_jwt, None).await;
    assert_eq!(as_member.body["role"], "member");
    assert_eq!(as_member.body["members"].as_array().unwrap().len(), 2);

    // Owner, then member again, then out.
    let member_path = format!("{path}/members/{}", bob.id);
    let promoted = call_as(
        &app,
        Method::PATCH,
        &member_path,
        &alice_jwt,
        Some(json!({ "role": "owner" })),
    )
    .await;
    assert_eq!(promoted.status, 204, "{:?}", promoted.body);
    let detail = call_as(&app, Method::GET, &path, &alice_jwt, None).await;
    let bob_entry = detail.body["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["user_id"] == json!(bob.id))
        .unwrap();
    assert_eq!(bob_entry["role"], "owner");
    let demoted = call_as(
        &app,
        Method::PATCH,
        &member_path,
        &alice_jwt,
        Some(json!({ "role": "member" })),
    )
    .await;
    assert_eq!(demoted.status, 204, "{:?}", demoted.body);
    let unknown = call_as(
        &app,
        Method::PATCH,
        &member_path,
        &alice_jwt,
        Some(json!({ "role": "emperor" })),
    )
    .await;
    assert_problem(&unknown, 422, "validation_failed");
    let removed = call_as(&app, Method::DELETE, &member_path, &alice_jwt, None).await;
    assert_eq!(removed.status, 204, "{:?}", removed.body);
    let gone = call_as(&app, Method::GET, &path, &bob_jwt, None).await;
    assert_problem(&gone, 404, "not_found");

    // The team is deleted only under its current name.
    let mismatch = call_as(
        &app,
        Method::DELETE,
        &path,
        &alice_jwt,
        Some(json!({ "confirm_name": "Core" })),
    )
    .await;
    assert_problem(&mismatch, 422, "validation_failed");
    assert!(!mismatch.body.to_string().contains("Core"));
    let deleted = call_as(
        &app,
        Method::DELETE,
        &path,
        &alice_jwt,
        Some(json!({ "confirm_name": "Platform" })),
    )
    .await;
    assert_eq!(deleted.status, 204, "{:?}", deleted.body);
    let after = call_as(&app, Method::GET, &path, &alice_jwt, None).await;
    assert_problem(&after, 404, "not_found");
    let listed = call_as(&app, Method::GET, "/api/v1/teams", &alice_jwt, None).await;
    assert_eq!(listed.body, json!([]));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn outsiders_get_404_and_members_403(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, alice_jwt) = active_user(&app, "alice").await;
    let (_, bob_jwt) = active_user(&app, "bob").await;
    let (_, carol_jwt) = active_user(&app, "carol").await;
    let team = make_team(&app, &alice_jwt, "Core").await;
    join(&app, &alice_jwt, &team, &carol_jwt).await;
    let (invite, _) = make_invite(&app, &alice_jwt, &team, None).await;

    let path = team_path(&team);
    let routes: Vec<(Method, String, Option<Value>)> = vec![
        (Method::GET, path.clone(), None),
        (Method::PATCH, path.clone(), Some(json!({ "name": "New" }))),
        (
            Method::DELETE,
            path.clone(),
            Some(json!({ "confirm_name": "Core" })),
        ),
        (Method::GET, format!("{path}/invites"), None),
        (Method::POST, format!("{path}/invites"), Some(json!({}))),
        (Method::DELETE, format!("{path}/invites/{invite}"), None),
        (
            Method::PATCH,
            format!("{path}/members/{}", alice.id),
            Some(json!({ "role": "member" })),
        ),
        (Method::DELETE, format!("{path}/members/{}", alice.id), None),
    ];

    // Someone who is no member learns nothing about the team.
    for (method, uri, body) in &routes {
        let answer = call_as(&app, method.clone(), uri, &bob_jwt, body.clone()).await;
        assert_eq!(answer.status, 404, "{method} {uri}: {:?}", answer.body);
        assert_eq!(answer.body["code"], "not_found", "{method} {uri}");
    }
    // A member may read the team, and the rest is for owners.
    for (method, uri, body) in &routes {
        let answer = call_as(&app, method.clone(), uri, &carol_jwt, body.clone()).await;
        if *method == Method::GET && *uri == path {
            assert_eq!(answer.status, 200, "{:?}", answer.body);
        } else {
            assert_eq!(answer.status, 403, "{method} {uri}: {:?}", answer.body);
            assert_eq!(answer.body["code"], "forbidden", "{method} {uri}");
        }
    }
    // Nothing changed.
    let detail = call_as(&app, Method::GET, &path, &alice_jwt, None).await;
    assert_eq!(detail.body["team"]["name"], "Core");
    assert_eq!(detail.body["members"].as_array().unwrap().len(), 2);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn ids_from_another_team_reach_nothing(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, alice_jwt) = active_user(&app, "alice").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;
    let first = make_team(&app, &alice_jwt, "First").await;
    let second = make_team(&app, &alice_jwt, "Second").await;
    join(&app, &alice_jwt, &second, &bob_jwt).await;
    let (second_invite, _) = make_invite(&app, &alice_jwt, &second, None).await;

    // Alice owns both teams, but a member of `second` is not a member of `first`, and an invite of
    // `second` is not an invite of `first`.
    let member_path = format!("/api/v1/teams/{first}/members/{}", bob.id);
    for (method, uri, body) in [
        (
            Method::PATCH,
            member_path.clone(),
            Some(json!({ "role": "owner" })),
        ),
        (Method::DELETE, member_path.clone(), None),
        (
            Method::DELETE,
            format!("/api/v1/teams/{first}/invites/{second_invite}"),
            None,
        ),
    ] {
        let answer = call_as(&app, method.clone(), &uri, &alice_jwt, body).await;
        assert_problem(&answer, 404, "not_found");
    }
    // Neither the member nor the invite of `second` changed.
    let detail = call_as(
        &app,
        Method::GET,
        &format!("/api/v1/teams/{second}"),
        &alice_jwt,
        None,
    )
    .await;
    let bob_entry = detail.body["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["user_id"] == json!(bob.id))
        .unwrap();
    assert_eq!(bob_entry["role"], "member");
    let listed = call_as(
        &app,
        Method::GET,
        &format!("/api/v1/teams/{second}/invites"),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(listed.body.as_array().unwrap().len(), 1);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn invite_codes_are_shown_once(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, jwt) = active_user(&app, "alice").await;
    let team = make_team(&app, &jwt, "Core").await;

    let created = call_as(
        &app,
        Method::POST,
        &format!("/api/v1/teams/{team}/invites"),
        &jwt,
        Some(json!({ "email": "  bob@example.test " })),
    )
    .await;

    assert_eq!(created.status, 201, "{:?}", created.body);
    let code = created.body["code"].as_str().unwrap().to_owned();
    assert_eq!(code.len(), 37);
    assert!(code.starts_with("axi_"), "{}", &code[..4]);
    assert_eq!(created.body["invite"]["email"], "bob@example.test");
    assert_eq!(created.body["invite"]["team_id"], json!(team));
    assert_eq!(created.body["invite"]["created_by"], json!(alice.id));

    let listed = call_as(
        &app,
        Method::GET,
        &format!("/api/v1/teams/{team}/invites"),
        &jwt,
        None,
    )
    .await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    let invites = listed.body.as_array().unwrap();
    assert_eq!(invites.len(), 1);
    assert_eq!(invites[0]["id"], created.body["invite"]["id"]);
    assert!(invites[0].get("code").is_none() && invites[0].get("code_hash").is_none());
    assert!(!listed.body.to_string().contains(&code));
    let bad = call_as(
        &app,
        Method::POST,
        &format!("/api/v1/teams/{team}/invites"),
        &jwt,
        Some(json!({ "email": "no-at-sign" })),
    )
    .await;
    assert_problem(&bad, 422, "validation_failed");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn invalid_invites_have_one_code(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, alice_jwt) = active_user(&app, "alice").await;
    let (_, bob_jwt) = active_user(&app, "bob").await;
    let dave_jwt = sign_in(&app, "dave").await;
    let team = make_team(&app, &alice_jwt, "Core").await;

    let unknown = format!("axi_{}", "A".repeat(33));
    let malformed = "not-a-code".to_owned();
    let (_, used) = make_invite(&app, &alice_jwt, &team, None).await;
    assert_eq!(redeem(&app, &bob_jwt, &used).await.status, 200);
    let (revoked_id, revoked) = make_invite(&app, &alice_jwt, &team, None).await;
    let revoke = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/teams/{team}/invites/{revoked_id}"),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(revoke.status, 204, "{:?}", revoke.body);
    let (_, elsewhere) = make_invite(&app, &alice_jwt, &team, Some("someone@example.test")).await;
    let (_, unverified) = make_invite(&app, &alice_jwt, &team, Some("erin@example.test")).await;
    let (_, expiring) = make_invite(&app, &alice_jwt, &team, None).await;
    let erin_jwt = app
        .token("erin", Some("erin@example.test"), false)
        .unwrap();
    let me = call_as(&app, Method::GET, "/api/v1/me", &erin_jwt, None).await;
    assert_eq!(me.status, 200, "{:?}", me.body);

    // Everything is within its week here, so each of these is refused for its own reason only. The
    // caller (pending, like any new user) could use an open invite: the last one is open now.
    for (what, code) in [
        ("unknown", &unknown),
        ("malformed", &malformed),
        ("used", &used),
        ("revoked", &revoked),
        ("another email", &elsewhere),
    ] {
        assert_invalid(&app, what, code, &dave_jwt).await;
    }
    assert_invalid(&app, "unverified email", &unverified, &erin_jwt).await;
    let open = inspect(&app, &dave_jwt, &expiring).await;
    assert_eq!(open.status, 200, "{:?}", open.body);

    // A week and a day later every token of the test is stale: dave signs in with a fresh one, and
    // the open invite has expired.
    app.clock.advance(Duration::days(8));
    let dave_jwt = app.token("dave", Some("dave@example.test"), true).unwrap();
    assert_invalid(&app, "expired", &expiring, &dave_jwt).await;

    let me = call_as(&app, Method::GET, "/api/v1/me", &dave_jwt, None).await;
    assert_eq!(me.body["teams"], json!([]));
}

/// `code` is refused by `inspect` and by `redeem` alike, as `invite_invalid` and nothing more.
async fn assert_invalid(app: &TestApp, what: &str, code: &str, jwt: &str) {
    for route in ["inspect", "redeem"] {
        let answer = call_as(
            app,
            Method::POST,
            &format!("/api/v1/invites/{route}"),
            jwt,
            Some(json!({ "code": code })),
        )
        .await;
        assert_eq!(answer.status, 422, "{what} {route}: {:?}", answer.body);
        assert_eq!(answer.body["code"], "invite_invalid", "{what} {route}");
        assert!(answer.body.get("detail").is_none(), "{what} {route}");
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_invite_for_an_email_admits_that_email(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, alice_jwt) = active_user(&app, "alice").await;
    let (_, bob_jwt) = active_user(&app, "bob").await;
    let team = make_team(&app, &alice_jwt, "Core").await;
    let (_, code) = make_invite(&app, &alice_jwt, &team, Some("BOB@example.test")).await;

    let preview = inspect(&app, &bob_jwt, &code).await;
    assert_eq!(preview.status, 200, "{:?}", preview.body);
    let joined = redeem(&app, &bob_jwt, &code).await;
    assert_eq!(joined.status, 200, "{:?}", joined.body);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn redeeming_as_a_member_is_409_and_keeps_the_code(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, alice_jwt) = active_user(&app, "alice").await;
    let (_, bob_jwt) = active_user(&app, "bob").await;
    let team = make_team(&app, &alice_jwt, "Core").await;
    let (_, code) = make_invite(&app, &alice_jwt, &team, None).await;

    let own = redeem(&app, &alice_jwt, &code).await;
    assert_problem(&own, 409, "conflict");

    // The code is still good for someone else, and listed.
    let listed = call_as(
        &app,
        Method::GET,
        &format!("/api/v1/teams/{team}/invites"),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(listed.body.as_array().unwrap().len(), 1);
    let third = redeem(&app, &bob_jwt, &code).await;
    assert_eq!(third.status, 200, "{:?}", third.body);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_pending_redeemer_joins_but_stays_pending(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, alice_jwt) = active_user(&app, "alice").await;
    let (admin, admin_jwt) = active_user(&app, "root").await;
    make_admin(&app, &admin).await;
    let carol_jwt = sign_in(&app, "carol").await;
    let carol = row(&app, "carol").await.unwrap();
    let team = make_team(&app, &alice_jwt, "Core").await;
    let (_, code) = make_invite(&app, &alice_jwt, &team, None).await;

    let preview = inspect(&app, &carol_jwt, &code).await;
    assert_eq!(preview.status, 200, "{:?}", preview.body);
    let joined = redeem(&app, &carol_jwt, &code).await;
    assert_eq!(joined.status, 200, "{:?}", joined.body);
    assert_eq!(joined.body["role"], "member");

    let me = call_as(&app, Method::GET, "/api/v1/me", &carol_jwt, None).await;
    assert_eq!(me.body["user"]["status"], "pending");
    assert_eq!(me.body["teams"][0]["team"]["id"], json!(team));
    let refused = call_as(&app, Method::GET, &team_path(&team), &carol_jwt, None).await;
    assert_problem(&refused, 403, "account_pending");

    let approved = call_as(
        &app,
        Method::PATCH,
        &format!("/api/v1/admin/users/{}", carol.id),
        &admin_jwt,
        Some(json!({ "status": "active" })),
    )
    .await;
    assert_eq!(approved.status, 200, "{:?}", approved.body);
    let opened = app
        .call_until(
            StatusCode::OK,
            Method::GET,
            &team_path(&team),
            Some(&carol_jwt),
            None,
        )
        .await;
    assert_eq!(opened.status, 200, "{:?}", opened.body);
    assert_eq!(opened.body["role"], "member");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_pending_member_cannot_be_made_owner(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, alice_jwt) = active_user(&app, "alice").await;
    let carol_jwt = sign_in(&app, "carol").await;
    let carol = row(&app, "carol").await.unwrap();
    let team = make_team(&app, &alice_jwt, "Core").await;
    join(&app, &alice_jwt, &team, &carol_jwt).await;

    let refused = call_as(
        &app,
        Method::PATCH,
        &format!("/api/v1/teams/{team}/members/{}", carol.id),
        &alice_jwt,
        Some(json!({ "role": "owner" })),
    )
    .await;

    assert_problem(&refused, 422, "validation_failed");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_disabled_user_cannot_redeem(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, alice_jwt) = active_user(&app, "alice").await;
    let (dave, dave_jwt) = active_user(&app, "dave").await;
    let team = make_team(&app, &alice_jwt, "Core").await;
    let (_, code) = make_invite(&app, &alice_jwt, &team, None).await;
    let mut tx = app.pool.begin().await.unwrap();
    users::set_status(&mut tx, dave.id, UserStatus::Disabled)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    app.cache.evict(dave.id);

    let refused = redeem(&app, &dave_jwt, &code).await;

    assert_problem(&refused, 403, "account_disabled");
    let inspected = inspect(&app, &dave_jwt, &code).await;
    assert_problem(&inspected, 403, "account_disabled");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn leaving_revokes_the_leavers_invites(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, alice_jwt) = active_user(&app, "alice").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;
    let (_, dave_jwt) = active_user(&app, "dave").await;
    let team = make_team(&app, &alice_jwt, "Core").await;
    join(&app, &alice_jwt, &team, &bob_jwt).await;
    let promoted = call_as(
        &app,
        Method::PATCH,
        &format!("/api/v1/teams/{team}/members/{}", bob.id),
        &alice_jwt,
        Some(json!({ "role": "owner" })),
    )
    .await;
    assert_eq!(promoted.status, 204, "{:?}", promoted.body);
    let (_, bobs_code) = make_invite(&app, &bob_jwt, &team, None).await;
    let (alices_id, _) = make_invite(&app, &alice_jwt, &team, None).await;
    let listed = call_as(
        &app,
        Method::GET,
        &format!("/api/v1/teams/{team}/invites"),
        &alice_jwt,
        None,
    )
    .await;
    assert_eq!(listed.body.as_array().unwrap().len(), 2);

    let left = call_as(
        &app,
        Method::DELETE,
        &format!("/api/v1/teams/{team}/members/{}", bob.id),
        &bob_jwt,
        None,
    )
    .await;
    assert_eq!(left.status, 204, "{:?}", left.body);

    let listed = call_as(
        &app,
        Method::GET,
        &format!("/api/v1/teams/{team}/invites"),
        &alice_jwt,
        None,
    )
    .await;
    let remaining = listed.body.as_array().unwrap();
    assert_eq!(remaining.len(), 1, "{:?}", listed.body);
    assert_eq!(remaining[0]["id"], json!(alices_id));
    let refused = redeem(&app, &dave_jwt, &bobs_code).await;
    assert_problem(&refused, 422, "invite_invalid");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_last_owner_cannot_leave(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, jwt) = active_user(&app, "alice").await;
    let team = make_team(&app, &jwt, "Core").await;
    let member_path = format!("/api/v1/teams/{team}/members/{}", alice.id);

    let leave = call_as(&app, Method::DELETE, &member_path, &jwt, None).await;
    assert_problem(&leave, 409, "last_team_owner");
    let demote = call_as(
        &app,
        Method::PATCH,
        &member_path,
        &jwt,
        Some(json!({ "role": "member" })),
    )
    .await;
    assert_problem(&demote, 409, "last_team_owner");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn invite_routes_are_limited_like_provisioning(pool: PgPool) {
    let mut options = TestOptions::default();
    options.rate_limit.provisioning = limit(1, 1);
    let app = start(pool, options).await;
    let token = app
        .token("alice", Some("alice@example.test"), true)
        .unwrap();

    let first = inspect(&app, &token, "axi_nope").await;
    assert_problem(&first, 422, "invite_invalid");
    // `redeem` shares the same per-client provisioning quota as `inspect`.
    let second = redeem(&app, &token, "axi_nope").await;

    assert_problem(&second, 429, "rate_limited");
    let wait: u64 = second.headers["retry-after"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&wait), "{wait}");
    // The route after it is not the invite routes' business.
    let me = call_as(&app, Method::GET, "/api/v1/me", &token, None).await;
    assert_eq!(me.status, 200, "{:?}", me.body);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn refused_bodies_are_not_echoed(pool: PgPool) {
    let (buffer, _guard) = capture_logs();
    let app = start(pool, TestOptions::default()).await;
    let (_, jwt) = active_user(&app, "alice").await;
    let s4 = "s4-body-secret";

    let cases = [
        (
            "/api/v1/invites/inspect",
            json!({ "code": [format!("axi_{s4}")] }),
        ),
        (
            "/api/v1/tokens",
            json!({ "name": "t", "expires_at": format!("axk_{s4}") }),
        ),
        (
            "/api/v1/invites/redeem",
            json!({ "code": 1, "note": format!("axi_{s4}") }),
        ),
    ];
    for (uri, body) in cases {
        let refused = call_as(&app, Method::POST, uri, &jwt, Some(body)).await;
        assert_problem(&refused, 422, "validation_failed");
        assert!(
            refused.body.get("detail").is_none(),
            "{uri}: {:?}",
            refused.body
        );
        assert!(!refused.body.to_string().contains(s4), "{uri}");
    }

    let log = buffer.text();
    // The capture sees the requests: it holds the lines that name the kind of each rejection.
    assert!(log.contains("refused a request body"), "{log}");
    assert!(!log.contains(s4), "the log holds the secret:\n{log}");
    assert!(
        !log.contains(&jwt),
        "the log holds the bearer token:\n{log}"
    );
}
