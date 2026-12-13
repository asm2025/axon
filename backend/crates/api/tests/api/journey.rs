//! The foundation journey: the F6 exit scenario, walked through the router from the first sign-in to
//! the audit trail it leaves.

use std::collections::BTreeMap;

use axon_api::testkit::{TestApp, TestOptions, TestResponse};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::support::start;

/// The email of the admin, who becomes one at the first sign-in.
const ADMIN_EMAIL: &str = "admin@example.test";

/// A well-formed invite code that no invite holds.
const UNKNOWN_CODE: &str = "axi_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

/// A JWT for `subject` with its email, which the identity provider verified.
fn jwt(app: &TestApp, subject: &str, email: &str) -> String {
    app.token(subject, Some(email), true).unwrap()
}

/// `method path` as `bearer`, with `body`.
async fn call(
    app: &TestApp,
    method: Method,
    path: &str,
    bearer: &str,
    body: Option<Value>,
) -> TestResponse {
    app.call(method, path, Some(bearer), body).await
}

/// Like [`call`], for a route that answers `expected` only once the principal cache has caught up.
async fn call_until(
    app: &TestApp,
    expected: StatusCode,
    method: Method,
    path: &str,
    bearer: &str,
    body: Option<Value>,
) -> TestResponse {
    app.call_until(expected, method, path, Some(bearer), body)
        .await
}

fn assert_status(answer: &TestResponse, status: u16) {
    assert_eq!(answer.status, status, "{:?}", answer.body);
}

fn assert_problem(answer: &TestResponse, status: u16, code: &str) {
    assert_status(answer, status);
    assert_eq!(answer.body["code"], code, "{:?}", answer.body);
}

/// `GET /api/v1/me` as `bearer`: `status` and the answer.
async fn me(app: &TestApp, bearer: &str) -> TestResponse {
    call(app, Method::GET, "/api/v1/me", bearer, None).await
}

/// Makes a team as `bearer`'s user and returns its id.
async fn create_team(app: &TestApp, bearer: &str, name: &str) -> String {
    let created = call(
        app,
        Method::POST,
        "/api/v1/teams",
        bearer,
        Some(json!({ "name": name })),
    )
    .await;
    assert_status(&created, 201);
    created.body["id"].as_str().unwrap().to_owned()
}

/// Makes an invite into `team` as `bearer`'s user and returns its code.
async fn create_invite(app: &TestApp, bearer: &str, team: &str, email: Option<&str>) -> String {
    let body = email.map_or_else(|| json!({}), |email| json!({ "email": email }));
    let created = call(
        app,
        Method::POST,
        &format!("/api/v1/teams/{team}/invites"),
        bearer,
        Some(body),
    )
    .await;
    assert_status(&created, 201);
    created.body["code"].as_str().unwrap().to_owned()
}

/// Redeems `code` as `bearer`'s user.
async fn redeem(app: &TestApp, bearer: &str, code: &str) -> TestResponse {
    call(
        app,
        Method::POST,
        "/api/v1/invites/redeem",
        bearer,
        Some(json!({ "code": code })),
    )
    .await
}

/// Sets the role of `user` in the team at `team_path` as `bearer`'s user.
async fn set_team_role(app: &TestApp, bearer: &str, team_path: &str, user: &str, role: &str) {
    let changed = call(
        app,
        Method::PATCH,
        &format!("{team_path}/members/{user}"),
        bearer,
        Some(json!({ "role": role })),
    )
    .await;
    assert_status(&changed, 204);
}

/// Approves `user` as `admin`.
async fn approve(app: &TestApp, admin: &str, user: &str) {
    let approved = call(
        app,
        Method::PATCH,
        &format!("/api/v1/admin/users/{user}"),
        admin,
        Some(json!({ "status": "active" })),
    )
    .await;
    assert_status(&approved, 200);
    assert_eq!(approved.body["status"], "active", "{:?}", approved.body);
}

/// Every audit event as `admin` sees it, newest first, across the pages.
async fn audit_kinds(app: &TestApp, admin: &str) -> Vec<String> {
    let mut kinds = Vec::new();
    let mut page = 1_u64;
    loop {
        let answer = call(
            app,
            Method::GET,
            &format!("/api/v1/admin/audit?page={page}&page_size=100"),
            admin,
            None,
        )
        .await;
        assert_status(&answer, 200);
        let items = answer.body["items"].as_array().unwrap();
        kinds.extend(
            items
                .iter()
                .map(|event| event["kind"].as_str().unwrap().to_owned()),
        );
        let total = answer.body["total"].as_u64().unwrap();
        if items.is_empty() || u64::try_from(kinds.len()).unwrap() >= total {
            assert_eq!(u64::try_from(kinds.len()).unwrap(), total);
            return kinds;
        }
        page += 1;
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_foundation_journey(pool: PgPool) {
    let app = start(
        pool,
        TestOptions {
            bootstrap_email: Some(ADMIN_EMAIL.to_owned()),
            ..TestOptions::default()
        },
    )
    .await;
    let admin_jwt = jwt(&app, "admin", ADMIN_EMAIL);
    let bob_jwt = jwt(&app, "bob", "bob@example.test");
    let carol_jwt = jwt(&app, "carol", "carol@example.test");

    // 1. The admin signs in with a verified email: active, and an admin.
    let signed_in = me(&app, &admin_jwt).await;
    assert_status(&signed_in, 200);
    assert_eq!(signed_in.body["user"]["status"], "active");
    assert_eq!(signed_in.body["user"]["role"], "admin");
    let admin_id = signed_in.body["user"]["id"].as_str().unwrap().to_owned();

    // 2. Bob signs in: pending. He reaches `/me` and the invite routes, and nothing else.
    let signed_in = me(&app, &bob_jwt).await;
    assert_status(&signed_in, 200);
    assert_eq!(signed_in.body["user"]["status"], "pending");
    assert_eq!(signed_in.body["user"]["role"], "member");
    let bob_id = signed_in.body["user"]["id"].as_str().unwrap().to_owned();
    for path in ["/api/v1/tokens", "/api/v1/teams", "/api/v1/admin/users"] {
        let refused = call(&app, Method::GET, path, &bob_jwt, None).await;
        assert_problem(&refused, 403, "account_pending");
    }
    let unknown = call(
        &app,
        Method::POST,
        "/api/v1/invites/inspect",
        &bob_jwt,
        Some(json!({ "code": UNKNOWN_CODE })),
    )
    .await;
    assert_problem(&unknown, 422, "invite_invalid");

    // 3. The admin lists the pending users, which are Bob, and approves him.
    let pending = call(
        &app,
        Method::GET,
        "/api/v1/admin/users?status=pending",
        &admin_jwt,
        None,
    )
    .await;
    assert_status(&pending, 200);
    assert_eq!(pending.body["total"], 1, "{:?}", pending.body);
    let items = pending.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], json!(bob_id));
    approve(&app, &admin_jwt, &bob_id).await;

    // 4. Bob's pending principal leaves the cache through `LISTEN`: he reaches `/tokens`. He makes
    // a gateway token and uses it on the gateway, creates "Core" and invites the admin, who
    // inspects the invite and redeems it.
    let tokens = call_until(
        &app,
        StatusCode::OK,
        Method::GET,
        "/api/v1/tokens",
        &bob_jwt,
        None,
    )
    .await;
    assert_status(&tokens, 200);
    assert_eq!(tokens.body, json!([]));
    let created = call(
        &app,
        Method::POST,
        "/api/v1/tokens",
        &bob_jwt,
        Some(json!({ "name": "laptop" })),
    )
    .await;
    assert_status(&created, 201);
    let gateway = created.body["secret"].as_str().unwrap().to_owned();
    let whoami = call(&app, Method::GET, "/v1/testkit/whoami", &gateway, None).await;
    assert_status(&whoami, 200);
    assert_eq!(whoami.body["id"], json!(bob_id));
    assert_eq!(whoami.body["status"], "active");

    let core = create_team(&app, &bob_jwt, "Core").await;
    let core_path = format!("/api/v1/teams/{core}");
    let admin_code = create_invite(&app, &bob_jwt, &core, Some(ADMIN_EMAIL)).await;
    let preview = call(
        &app,
        Method::POST,
        "/api/v1/invites/inspect",
        &admin_jwt,
        Some(json!({ "code": admin_code })),
    )
    .await;
    assert_status(&preview, 200);
    assert_eq!(preview.body["team_id"], json!(core));
    assert_eq!(preview.body["team_name"], "Core");
    let joined = redeem(&app, &admin_jwt, &admin_code).await;
    assert_status(&joined, 200);
    assert_eq!(joined.body["role"], "member");
    assert_eq!(joined.body["team"]["id"], json!(core));
    assert_eq!(joined.body["invited_by"], json!(bob_id));

    // 5. Carol signs in, pending, and redeems a second invite: she joins, and `/me` lists "Core".
    // Until the admin approves her, the team is closed to her, and then it is open, as she is a
    // member already.
    let signed_in = me(&app, &carol_jwt).await;
    assert_status(&signed_in, 200);
    assert_eq!(signed_in.body["user"]["status"], "pending");
    let carol_id = signed_in.body["user"]["id"].as_str().unwrap().to_owned();
    let carol_code = create_invite(&app, &bob_jwt, &core, None).await;
    let joined = redeem(&app, &carol_jwt, &carol_code).await;
    assert_status(&joined, 200);
    assert_eq!(joined.body["role"], "member");
    let signed_in = me(&app, &carol_jwt).await;
    assert_status(&signed_in, 200);
    let teams = signed_in.body["teams"].as_array().unwrap();
    assert_eq!(teams.len(), 1, "{:?}", signed_in.body);
    assert_eq!(teams[0]["team"]["id"], json!(core));
    assert_eq!(teams[0]["team"]["name"], "Core");
    assert_eq!(teams[0]["role"], "member");
    let closed = call(&app, Method::GET, &core_path, &carol_jwt, None).await;
    assert_problem(&closed, 403, "account_pending");
    approve(&app, &admin_jwt, &carol_id).await;
    let open = call_until(
        &app,
        StatusCode::OK,
        Method::GET,
        &core_path,
        &carol_jwt,
        None,
    )
    .await;
    assert_status(&open, 200);
    assert_eq!(open.body["role"], "member");
    assert_eq!(open.body["members"].as_array().unwrap().len(), 3);

    // 6. Bob makes the admin an owner and a member again, Carol leaves, and Bob deletes "Core",
    // confirming its name.
    set_team_role(&app, &bob_jwt, &core_path, &admin_id, "owner").await;
    set_team_role(&app, &bob_jwt, &core_path, &admin_id, "member").await;
    let left = call(
        &app,
        Method::DELETE,
        &format!("{core_path}/members/{carol_id}"),
        &carol_jwt,
        None,
    )
    .await;
    assert_status(&left, 204);
    let detail = call(&app, Method::GET, &core_path, &bob_jwt, None).await;
    assert_status(&detail, 200);
    assert_eq!(detail.body["members"].as_array().unwrap().len(), 2);
    let deleted = call(
        &app,
        Method::DELETE,
        &core_path,
        &bob_jwt,
        Some(json!({ "confirm_name": "Core" })),
    )
    .await;
    assert_status(&deleted, 204);
    let gone = call(&app, Method::GET, &core_path, &bob_jwt, None).await;
    assert_problem(&gone, 404, "not_found");

    // 7. The admin deletes Bob. His gateway token goes with him and fails on the next request, and
    // his JWT signs him in again as a new, pending user.
    let removed = call(
        &app,
        Method::DELETE,
        &format!("/api/v1/admin/users/{bob_id}"),
        &admin_jwt,
        None,
    )
    .await;
    assert_status(&removed, 204);
    let refused = call(&app, Method::GET, "/v1/testkit/whoami", &gateway, None).await;
    assert_problem(&refused, 401, "unauthenticated");
    let again = call_until(
        &app,
        StatusCode::OK,
        Method::GET,
        "/api/v1/me",
        &bob_jwt,
        None,
    )
    .await;
    assert_status(&again, 200);
    assert_eq!(again.body["user"]["status"], "pending");
    assert_ne!(again.body["user"]["id"], json!(bob_id));
    assert_eq!(again.body["teams"], json!([]));

    // 8. The audit log holds what the journey did, newest first, and nothing else.
    let kinds = audit_kinds(&app, &admin_jwt).await;
    assert_eq!(
        kinds,
        [
            "user_provisioned",        // Bob, again
            "user_deleted",            // Bob
            "team_deleted",            // Core
            "team_member_left",        // Carol
            "team_role_changed",       // the admin, a member again
            "team_role_changed",       // the admin, an owner
            "user_approved",           // Carol
            "team_member_joined",      // Carol
            "team_invite_created",     // for Carol
            "user_provisioned",        // Carol
            "team_member_joined",      // the admin
            "team_invite_created",     // for the admin
            "team_created",            // Core
            "gateway_token_created",   // Bob's
            "user_approved",           // Bob
            "user_provisioned",        // Bob
            "bootstrap_admin_granted", // the admin
            "user_provisioned",        // the admin
        ]
    );
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for kind in &kinds {
        *counts.entry(kind.as_str()).or_default() += 1;
    }
    assert_eq!(counts["user_provisioned"], 4);
    assert_eq!(counts["user_approved"], 2);
    assert_eq!(counts["team_invite_created"], 2);
    assert_eq!(counts["team_member_joined"], 2);
    assert_eq!(counts["team_role_changed"], 2);
}
