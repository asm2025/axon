//! `/api/v1/admin`: user administration and the audit log.

use axon_api::testkit::{TestApp, TestOptions, TestResponse};
use axon_config::AuthMode;
use axon_core::{UserId, UserRole, UserStatus};
use axon_data::TOMBSTONE_USER_ID;
use axon_data::users::{self, UserRow};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

use crate::support::{active_user, gateway_token, row, sign_in, start};

async fn get(app: &TestApp, path: &str, bearer: &str) -> TestResponse {
    app.call(Method::GET, path, Some(bearer), None).await
}

async fn patch(app: &TestApp, id: UserId, bearer: &str, body: Value) -> TestResponse {
    app.call(
        Method::PATCH,
        &format!("/api/v1/admin/users/{id}"),
        Some(bearer),
        Some(body),
    )
    .await
}

/// Gives the stored user `id` the role admin and forgets its cached principal.
async fn make_admin(app: &TestApp, id: UserId) {
    let mut tx = app.pool.begin().await.unwrap();
    users::set_role(&mut tx, id, UserRole::Admin)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    app.cache.evict(id);
}

/// An active admin that signed in, with its access token.
async fn admin_user(app: &TestApp, subject: &str) -> (UserRow, String) {
    let (user, jwt) = active_user(app, subject).await;
    make_admin(app, user.id).await;
    (user, jwt)
}

async fn stored(app: &TestApp, subject: &str) -> UserRow {
    row(app, subject).await.unwrap()
}

fn ids(items: &Value) -> Vec<String> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn pending_users_are_listed_with_a_total(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, jwt) = admin_user(&app, "alice").await;
    for subject in ["p1", "p2", "p3"] {
        sign_in(&app, subject).await;
    }

    let first = get(
        &app,
        "/api/v1/admin/users?status=pending&page=1&page_size=2",
        &jwt,
    )
    .await;
    assert_eq!(first.status, 200, "{:?}", first.body);
    assert_eq!(first.body["items"].as_array().unwrap().len(), 2);
    assert_eq!(first.body["total"], 3);
    assert_eq!(first.body["page"], 1);
    assert_eq!(first.body["page_size"], 2);
    assert!(
        first.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["status"] == "pending")
    );

    let second = get(
        &app,
        "/api/v1/admin/users?status=pending&page=2&page_size=2",
        &jwt,
    )
    .await;
    assert_eq!(second.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(second.body["total"], 3);
    assert_eq!(second.body["page"], 2);
    let mut seen = ids(&first.body["items"]);
    seen.extend(ids(&second.body["items"]));
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 3);

    // Without a page the defaults echo; the admin is the one active user, and nobody is hidden
    // behind the tombstone or the local user.
    let active = get(&app, "/api/v1/admin/users?status=active", &jwt).await;
    assert_eq!(active.body["total"], 1);
    assert_eq!(active.body["page"], 1);
    assert_eq!(active.body["page_size"], 50);
    let all = get(&app, "/api/v1/admin/users", &jwt).await;
    assert_eq!(all.body["total"], 4);
    let found = get(&app, "/api/v1/admin/users?search=P2", &jwt).await;
    assert_eq!(found.body["total"], 1);

    let unknown = get(&app, "/api/v1/admin/users?status=banned", &jwt).await;
    assert_eq!(unknown.status, 422, "{:?}", unknown.body);
    assert_eq!(unknown.body["code"], "validation_failed");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn page_bounds_are_422(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, jwt) = admin_user(&app, "alice").await;

    for route in ["/api/v1/admin/users", "/api/v1/admin/audit"] {
        for query in [
            "page=0",
            "page_size=0",
            "page_size=1000",
            "page=18446744073709551615",
            "page=18446744073709551615&page_size=100",
        ] {
            let refused = get(&app, &format!("{route}?{query}"), &jwt).await;
            assert_eq!(refused.status, 422, "{route}?{query}: {:?}", refused.body);
            assert_eq!(refused.body["code"], "validation_failed", "{route}?{query}");
        }
        // A value that is no number is a malformed query; the limits themselves are allowed.
        for query in ["page=-1", "page=many", "page_size=1.5"] {
            let refused = get(&app, &format!("{route}?{query}"), &jwt).await;
            assert_eq!(refused.status, 400, "{route}?{query}: {:?}", refused.body);
        }
        for query in [
            "page_size=1",
            "page_size=100",
            "page=9223372036854775807&page_size=1",
        ] {
            let allowed = get(&app, &format!("{route}?{query}"), &jwt).await;
            assert_eq!(allowed.status, 200, "{route}?{query}: {:?}", allowed.body);
        }
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn approval_opens_the_api(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, admin) = admin_user(&app, "alice").await;
    let bob_jwt = sign_in(&app, "bob").await;
    let bob = stored(&app, "bob").await;

    let early = get(&app, "/api/v1/tokens", &bob_jwt).await;
    assert_eq!(early.status, 403);
    assert_eq!(early.body["code"], "account_pending");

    let approved = patch(&app, bob.id, &admin, json!({ "status": "active" })).await;
    assert_eq!(approved.status, 200, "{:?}", approved.body);
    assert_eq!(approved.body["status"], "active");
    assert_eq!(approved.body["id"], json!(bob.id));

    // The cached principal leaves through `LISTEN`.
    let opened = app
        .call_until(
            StatusCode::OK,
            Method::GET,
            "/api/v1/tokens",
            Some(&bob_jwt),
            None,
        )
        .await;
    assert_eq!(opened.status, 200, "{:?}", opened.body);

    let audit = get(&app, "/api/v1/admin/audit?kind=user_approved", &admin).await;
    assert_eq!(audit.body["total"], 1);
    assert_eq!(audit.body["items"][0]["subject_user_id"], json!(bob.id));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn refused_transitions_are_422(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, admin) = admin_user(&app, "alice").await;
    let (bob, _) = active_user(&app, "bob").await;
    sign_in(&app, "carol").await;
    let carol = stored(&app, "carol").await;

    let back = patch(&app, bob.id, &admin, json!({ "status": "pending" })).await;
    assert_eq!(back.status, 422, "{:?}", back.body);
    assert_eq!(back.body["code"], "validation_failed");
    let same = patch(&app, carol.id, &admin, json!({ "status": "pending" })).await;
    assert_eq!(same.status, 422, "{:?}", same.body);
    assert_eq!(same.body["code"], "validation_failed");
    // A user who awaits approval has no role to change yet.
    let role = patch(&app, carol.id, &admin, json!({ "role": "admin" })).await;
    assert_eq!(role.status, 422, "{:?}", role.body);

    assert_eq!(stored(&app, "bob").await.status, UserStatus::Active);
    let carol = stored(&app, "carol").await;
    assert_eq!(
        (carol.status, carol.role),
        (UserStatus::Pending, UserRole::Member)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn unknown_request_values_are_422(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, admin) = admin_user(&app, "alice").await;
    let (bob, _) = active_user(&app, "bob").await;

    for (body, echoed) in [
        (json!({ "role": "auditor" }), "auditor"),
        (json!({ "status": "banned" }), "banned"),
        (json!({ "role": "admin", "status": "banned" }), "banned"),
    ] {
        let refused = patch(&app, bob.id, &admin, body).await;
        assert_eq!(refused.status, 422, "{:?}", refused.body);
        assert_eq!(refused.body["code"], "validation_failed");
        assert!(
            !refused.body.to_string().contains(echoed),
            "{:?}",
            refused.body
        );
    }
    let empty = patch(&app, bob.id, &admin, json!({})).await;
    assert_eq!(empty.status, 422, "{:?}", empty.body);
    assert_eq!(empty.body["code"], "validation_failed");

    let bob = stored(&app, "bob").await;
    assert_eq!(
        (bob.role, bob.status),
        (UserRole::Member, UserStatus::Active)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_last_admin_is_guarded(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, alice_jwt) = admin_user(&app, "alice").await;

    for body in [json!({ "role": "member" }), json!({ "status": "disabled" })] {
        let refused = patch(&app, alice.id, &alice_jwt, body).await;
        assert_eq!(refused.status, 409, "{:?}", refused.body);
        assert_eq!(refused.body["code"], "last_admin");
    }
    // An admin deletes their own account through `DELETE /me`, and that one is guarded too; here
    // the route refuses the caller as the target.
    let own = app
        .call(
            Method::DELETE,
            &format!("/api/v1/admin/users/{}", alice.id),
            Some(&alice_jwt),
            None,
        )
        .await;
    assert_eq!(own.status, 422, "{:?}", own.body);
    let me = app
        .call(
            Method::DELETE,
            "/api/v1/me",
            Some(&alice_jwt),
            Some(json!({ "confirm_display_name": alice.display_name })),
        )
        .await;
    assert_eq!(me.status, 409, "{:?}", me.body);
    assert_eq!(me.body["code"], "last_admin");
    let kept = stored(&app, "alice").await;
    assert_eq!(
        (kept.role, kept.status),
        (UserRole::Admin, UserStatus::Active)
    );

    // With a second admin the first may step down, and the second is then the last.
    let (bob, bob_jwt) = admin_user(&app, "bob").await;
    let demoted = patch(&app, alice.id, &alice_jwt, json!({ "role": "member" })).await;
    assert_eq!(demoted.status, 200, "{:?}", demoted.body);
    let refused = patch(&app, bob.id, &bob_jwt, json!({ "status": "disabled" })).await;
    assert_eq!(refused.status, 409, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "last_admin");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn deleting_the_last_admin_through_the_admin_route_is_409(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (alice, alice_jwt) = admin_user(&app, "alice").await;
    let (bob, _) = admin_user(&app, "bob").await;

    // Alice's principal is cached as an admin; she then steps down in the database with a plain
    // statement, which sends no notification (`users::set_role` would, and the eviction would race
    // the request), so the route still lets her in: the guard is the service's, which reads the
    // database.
    // A load that overlaps a notification still on its way is not cached, so ask until it is.
    for _ in 0..100 {
        let me = get(&app, "/api/v1/me", &alice_jwt).await;
        assert_eq!(me.body["user"]["role"], "admin", "{:?}", me.body);
        if app.cache.get(alice.id).is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(app.cache.get(alice.id).is_some(), "alice is not cached");
    sqlx::query("UPDATE users SET role = 'member' WHERE id = $1")
        .bind(alice.id.as_uuid())
        .execute(&app.pool)
        .await
        .unwrap();

    let refused = app
        .call(
            Method::DELETE,
            &format!("/api/v1/admin/users/{}", bob.id),
            Some(&alice_jwt),
            None,
        )
        .await;
    assert_eq!(refused.status, 409, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "last_admin");
    assert_eq!(stored(&app, "bob").await.role, UserRole::Admin);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn tombstone_and_local_user_are_404(pool: PgPool) {
    // An `api_key` start makes the local user in this database; the second app runs in `oidc` mode
    // on the same database, which contains the local user.
    let local = start(
        pool.clone(),
        TestOptions {
            mode: AuthMode::ApiKey,
            ..TestOptions::default()
        },
    )
    .await;
    let key = local.local_key().unwrap().to_owned();
    let local_id = get(&local, "/api/v1/me", &key).await.body["user"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let app = start(pool, TestOptions::default()).await;
    let (_, admin) = admin_user(&app, "alice").await;

    for id in [TOMBSTONE_USER_ID.to_string(), local_id] {
        let path = format!("/api/v1/admin/users/{id}");
        for (method, body) in [
            (Method::GET, None),
            (Method::PATCH, Some(json!({ "status": "active" }))),
            (Method::PATCH, Some(json!({ "role": "member" }))),
            (Method::DELETE, None),
        ] {
            let answer = app.call(method.clone(), &path, Some(&admin), body).await;
            assert_eq!(answer.status, 404, "{method} {path}: {:?}", answer.body);
            assert_eq!(answer.body["code"], "not_found", "{method} {path}");
        }
    }
    let bad = get(&app, "/api/v1/admin/users/not-an-id", &admin).await;
    assert_eq!(bad.status, 400);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_disabled_users_tokens_fail_at_once(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, admin) = admin_user(&app, "alice").await;
    let (bob, _) = active_user(&app, "bob").await;
    let secret = gateway_token(&app, &bob).await;
    let whoami = |status| {
        app.call_until(
            status,
            Method::GET,
            "/v1/testkit/whoami",
            Some(&secret),
            None,
        )
    };
    assert_eq!(whoami(StatusCode::OK).await.status, 200);

    let disabled = patch(&app, bob.id, &admin, json!({ "status": "disabled" })).await;
    assert_eq!(disabled.status, 200, "{:?}", disabled.body);

    // The owner's principal is cached until the `LISTEN` eviction.
    let refused = whoami(StatusCode::FORBIDDEN).await;
    assert_eq!(refused.status, 403, "{:?}", refused.body);
    assert_eq!(refused.body["code"], "account_disabled");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn members_get_403_on_admin_routes(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    admin_user(&app, "alice").await;
    let (bob, jwt) = active_user(&app, "bob").await;
    let user_path = format!("/api/v1/admin/users/{}", bob.id);

    let team_path = "/api/v1/admin/teams/0190e8a0-0000-7000-8000-00000000dead";
    let owners_path = "/api/v1/admin/teams/0190e8a0-0000-7000-8000-00000000dead/owners";
    for (method, path, body) in [
        (Method::GET, "/api/v1/admin/users", None),
        (Method::GET, user_path.as_str(), None),
        (
            Method::PATCH,
            user_path.as_str(),
            Some(json!({ "role": "admin" })),
        ),
        (Method::DELETE, user_path.as_str(), None),
        (Method::GET, "/api/v1/admin/audit", None),
        (Method::GET, "/api/v1/admin/teams/ownerless", None),
        (
            Method::POST,
            owners_path,
            Some(json!({ "user_id": bob.id })),
        ),
        (
            Method::DELETE,
            team_path,
            Some(json!({ "confirm_name": "Team" })),
        ),
    ] {
        let refused = app.call(method.clone(), path, Some(&jwt), body).await;
        assert_eq!(refused.status, 403, "{method} {path}: {:?}", refused.body);
        assert_eq!(refused.body["code"], "forbidden", "{method} {path}");
    }
    assert_eq!(stored(&app, "bob").await.role, UserRole::Member);

    let anonymous = app
        .call(Method::GET, "/api/v1/admin/users", None, None)
        .await;
    assert_eq!(anonymous.status, 401);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn pending_and_disabled_admins_are_refused_on_admin_routes(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, control) = admin_user(&app, "alice").await;
    // The rows are set up with the data layer, then the cached principal is evicted by hand
    // (`TestApp::cache`), rather than waiting for the notification: a pending admin (the role
    // without the approval) and a disabled one.
    let pending_jwt = sign_in(&app, "pending").await;
    let pending = stored(&app, "pending").await;
    make_admin(&app, pending.id).await;
    let (disabled, disabled_jwt) = admin_user(&app, "disabled").await;
    let mut tx = app.pool.begin().await.unwrap();
    users::set_status(&mut tx, disabled.id, UserStatus::Disabled)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();
    app.cache.evict(disabled.id);

    let stored_pending = stored(&app, "pending").await;
    assert_eq!(
        (stored_pending.role, stored_pending.status),
        (UserRole::Admin, UserStatus::Pending)
    );
    assert_eq!(get(&app, "/api/v1/admin/users", &control).await.status, 200);
    for path in [
        "/api/v1/admin/users",
        "/api/v1/admin/audit",
        "/api/v1/admin/teams/ownerless",
    ] {
        let refused = get(&app, path, &pending_jwt).await;
        assert_eq!(refused.status, 403, "{path}: {:?}", refused.body);
        assert_eq!(refused.body["code"], "account_pending", "{path}");
        let refused = get(&app, path, &disabled_jwt).await;
        assert_eq!(refused.status, 403, "{path}: {:?}", refused.body);
        assert_eq!(refused.body["code"], "account_disabled", "{path}");
    }
    let refused = patch(
        &app,
        pending.id,
        &pending_jwt,
        json!({ "status": "active" }),
    )
    .await;
    assert_eq!(refused.status, 403);
    assert_eq!(refused.body["code"], "account_pending");
    assert_eq!(stored(&app, "pending").await.status, UserStatus::Pending);
}

/// `time` as the query value `from` and `to` take: RFC 3339, UTC with `Z` or with an offset
/// whose `+` is percent-encoded (a bare `+` in a query string decodes as a space).
fn query_time(time: OffsetDateTime, offset: Option<UtcOffset>) -> String {
    let time = offset.map_or(time, |offset| time.to_offset(offset));
    time.format(&Rfc3339).unwrap().replace('+', "%2B")
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_audit_log_filters_and_pages(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, admin) = admin_user(&app, "alice").await;
    sign_in(&app, "bob").await;
    sign_in(&app, "carol").await;
    let bob = stored(&app, "bob").await;
    let carol = stored(&app, "carol").await;
    for id in [bob.id, carol.id] {
        let approved = patch(&app, id, &admin, json!({ "status": "active" })).await;
        assert_eq!(approved.status, 200, "{:?}", approved.body);
    }

    // Three sign-ups and two approvals, the newest first.
    let all = get(&app, "/api/v1/admin/audit", &admin).await;
    assert_eq!(all.status, 200, "{:?}", all.body);
    assert_eq!(all.body["total"], 5);
    let items = all.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 5);
    assert_eq!(items[0]["kind"], "user_approved");
    assert_eq!(items[0]["actor_id"], json!(stored(&app, "alice").await.id));

    let approvals = get(&app, "/api/v1/admin/audit?kind=user_approved", &admin).await;
    assert_eq!(approvals.body["total"], 2);
    assert!(
        approvals.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] == "user_approved")
    );

    let of_bob = get(
        &app,
        &format!("/api/v1/admin/audit?user={}", bob.id),
        &admin,
    )
    .await;
    assert_eq!(of_bob.body["total"], 2, "{:?}", of_bob.body);
    let kinds: Vec<_> = of_bob.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["kind"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(kinds, ["user_approved", "user_provisioned"]);
    let both = get(
        &app,
        &format!("/api/v1/admin/audit?user={}&kind=user_approved", bob.id),
        &admin,
    )
    .await;
    assert_eq!(both.body["total"], 1);

    // Paging: one event a page, every page another event.
    let mut seen = Vec::new();
    for page in 1..=5 {
        let one = get(
            &app,
            &format!("/api/v1/admin/audit?page={page}&page_size=1"),
            &admin,
        )
        .await;
        assert_eq!(one.body["total"], 5);
        assert_eq!(one.body["page"], page);
        assert_eq!(one.body["page_size"], 1);
        seen.extend(ids(&one.body["items"]));
    }
    assert_eq!(seen, ids(&all.body["items"]));
    let past = get(&app, "/api/v1/admin/audit?page=6&page_size=1", &admin).await;
    assert_eq!(past.body["items"], json!([]));
    assert_eq!(past.body["total"], 5);

    // Time filters: `from` includes its instant and `to` excludes it, whatever way the instant
    // is written.
    let newest =
        OffsetDateTime::parse(items[0]["occurred_at"].as_str().unwrap(), &Rfc3339).unwrap();
    let times: Vec<_> = items
        .iter()
        .map(|item| OffsetDateTime::parse(item["occurred_at"].as_str().unwrap(), &Rfc3339).unwrap())
        .collect();
    let from_count = times.iter().filter(|time| **time >= newest).count();
    let to_count = times.iter().filter(|time| **time < newest).count();
    assert!(to_count >= 1);
    let plus_two = UtcOffset::from_hms(2, 0, 0).unwrap();
    for offset in [None, Some(plus_two)] {
        let instant = query_time(newest, offset);
        let from = get(&app, &format!("/api/v1/admin/audit?from={instant}"), &admin).await;
        assert_eq!(from.status, 200, "{instant}: {:?}", from.body);
        assert_eq!(from.body["total"], from_count, "from {instant}");
        let to = get(&app, &format!("/api/v1/admin/audit?to={instant}"), &admin).await;
        assert_eq!(to.status, 200, "{instant}: {:?}", to.body);
        assert_eq!(to.body["total"], to_count, "to {instant}");
    }
    let before = query_time(times[times.len() - 1], None);
    let after = query_time(newest + time::Duration::seconds(1), Some(plus_two));
    let window = get(
        &app,
        &format!("/api/v1/admin/audit?from={before}&to={after}"),
        &admin,
    )
    .await;
    assert_eq!(window.body["total"], 5, "{:?}", window.body);
    // A bare `+` decodes as a space, which is no time.
    let bare = get(
        &app,
        "/api/v1/admin/audit?from=2026-01-01T00:00:00+02:00",
        &admin,
    )
    .await;
    assert_eq!(bare.status, 400, "{:?}", bare.body);

    let unknown = get(&app, "/api/v1/admin/audit?kind=teleported", &admin).await;
    assert_eq!(unknown.status, 422, "{:?}", unknown.body);
    assert_eq!(unknown.body["code"], "validation_failed");
    assert!(!unknown.body.to_string().contains("teleported"));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_admin_reads_a_users_detail(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, admin) = admin_user(&app, "alice").await;
    sign_in(&app, "bob").await;
    let bob = stored(&app, "bob").await;

    let detail = get(&app, &format!("/api/v1/admin/users/{}", bob.id), &admin).await;

    assert_eq!(detail.status, 200, "{:?}", detail.body);
    assert_eq!(detail.body["user"]["id"], json!(bob.id));
    assert_eq!(detail.body["user"]["display_name"], "bob");
    assert_eq!(detail.body["user"]["email"], "bob@example.test");
    assert_eq!(detail.body["user"]["status"], "pending");
    assert_eq!(detail.body["user"]["role"], "member");
    assert_eq!(detail.body["teams"], json!([]));
    assert_eq!(
        detail.body.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["teams", "user"]
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn rejecting_a_pending_user_deletes_them(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, admin) = admin_user(&app, "alice").await;
    sign_in(&app, "bob").await;
    let bob = stored(&app, "bob").await;
    let path = format!("/api/v1/admin/users/{}", bob.id);

    let deleted = app.call(Method::DELETE, &path, Some(&admin), None).await;

    assert_eq!(deleted.status, 204, "{:?}", deleted.body);
    let gone = get(&app, &path, &admin).await;
    assert_eq!(gone.status, 404, "{:?}", gone.body);
    assert_eq!(gone.body["code"], "not_found");
    let audit = get(&app, "/api/v1/admin/audit?kind=user_deleted", &admin).await;
    assert_eq!(audit.body["total"], 1, "{:?}", audit.body);
    assert_eq!(
        audit.body["items"][0]["actor_id"],
        json!(stored(&app, "alice").await.id)
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn detail_shows_teams_and_the_inviter(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let (_, admin) = admin_user(&app, "alice").await;
    let (olga, owner_jwt) = active_user(&app, "olga").await;
    let (bob, bob_jwt) = active_user(&app, "bob").await;

    let team = app
        .call(
            Method::POST,
            "/api/v1/teams",
            Some(&owner_jwt),
            Some(json!({ "name": "Core" })),
        )
        .await;
    assert_eq!(team.status, 201, "{:?}", team.body);
    let team_id = team.body["id"].as_str().unwrap().to_owned();
    let invite = app
        .call(
            Method::POST,
            &format!("/api/v1/teams/{team_id}/invites"),
            Some(&owner_jwt),
            Some(json!({})),
        )
        .await;
    assert_eq!(invite.status, 201, "{:?}", invite.body);
    let joined = app
        .call(
            Method::POST,
            "/api/v1/invites/redeem",
            Some(&bob_jwt),
            Some(json!({ "code": invite.body["code"] })),
        )
        .await;
    assert_eq!(joined.status, 200, "{:?}", joined.body);

    let detail = get(&app, &format!("/api/v1/admin/users/{}", bob.id), &admin).await;

    assert_eq!(detail.status, 200, "{:?}", detail.body);
    let teams = detail.body["teams"].as_array().unwrap();
    assert_eq!(teams.len(), 1, "{:?}", detail.body);
    assert_eq!(teams[0]["team"]["id"], json!(team_id));
    assert_eq!(teams[0]["team"]["name"], "Core");
    assert_eq!(teams[0]["role"], "member");
    assert_eq!(teams[0]["invited_by"], json!(olga.id));
    // The creator of the team has no inviter.
    let owner = get(&app, &format!("/api/v1/admin/users/{}", olga.id), &admin).await;
    assert_eq!(owner.body["teams"][0]["role"], "owner");
    assert!(owner.body["teams"][0]["invited_by"].is_null());
}
