//! The `OpenAPI` document, the spec endpoint and Swagger UI.

use std::collections::BTreeSet;

use axon_api::document;
use axon_api::testkit::{TestOptions, TestResponse};
use axon_config::{AuthMode, Environment};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt as _;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt as _;
use url::Url;

use crate::support::{limit, start};

/// The document as `cargo xtask openapi` writes it.
fn rendered() -> String {
    let mut text = serde_json::to_string_pretty(&document()).unwrap();
    text.push('\n');
    text
}

#[test]
fn committed_openapi_is_current() {
    // This test binary has `testkit`, which mounts two test routes: the document does not list
    // them, so the committed file (written without the feature) still matches.
    assert_eq!(
        include_str!("../../../../openapi.json"),
        rendered(),
        "backend/openapi.json is stale; run cargo xtask openapi"
    );
}

#[test]
fn the_committed_spec_names_placeholder_endpoints() {
    let spec: Value = serde_json::from_str(include_str!("../../../../openapi.json")).unwrap();
    let flow = &spec["components"]["securitySchemes"]["oidc"]["flows"]["authorizationCode"];
    assert_eq!(flow["authorizationUrl"], "https://idp.invalid/authorize");
    assert_eq!(flow["tokenUrl"], "https://idp.invalid/token");
    let scopes: BTreeSet<&str> = flow["scopes"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        scopes,
        BTreeSet::from(["email", "offline_access", "openid", "profile"])
    );
    assert_eq!(
        spec["components"]["securitySchemes"]["bearer"]["type"],
        "http"
    );
    assert_eq!(
        spec["components"]["securitySchemes"]["bearer"]["scheme"],
        "bearer"
    );
    assert_eq!(spec["info"]["title"], "axon");
    assert_eq!(spec["info"]["version"], env!("CARGO_PKG_VERSION"));
}

/// Every `enum` array in `value`.
fn enums<'a>(value: &'a Value, found: &mut Vec<&'a Value>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                if key == "enum" {
                    found.push(inner);
                }
                enums(inner, found);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| enums(item, found)),
        _ => {}
    }
}

#[test]
fn openapi_has_no_unknown_values() {
    let spec = serde_json::to_value(document()).unwrap();
    let mut found = Vec::new();
    enums(&spec, &mut found);
    assert!(!found.is_empty(), "the document lists no enum at all");
    for values in found {
        assert!(
            !values
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value == "unknown"),
            "an enum lists `unknown`: {values}"
        );
    }
}

/// The operations of contract 02's endpoint table.
const OPERATIONS: [(&str, &str); 60] = [
    ("get", "/api/v1/auth/config"),
    ("get", "/api/v1/me"),
    ("delete", "/api/v1/me"),
    ("get", "/api/v1/admin/users"),
    ("get", "/api/v1/admin/users/{id}"),
    ("patch", "/api/v1/admin/users/{id}"),
    ("delete", "/api/v1/admin/users/{id}"),
    ("get", "/api/v1/admin/audit"),
    ("get", "/api/v1/admin/teams/ownerless"),
    ("post", "/api/v1/admin/teams/{id}/owners"),
    ("delete", "/api/v1/admin/teams/{id}/owners/{user_id}"),
    ("delete", "/api/v1/admin/teams/{id}"),
    ("get", "/api/v1/admin/providers"),
    ("patch", "/api/v1/admin/providers/{provider_id}"),
    ("get", "/api/v1/keys"),
    ("post", "/api/v1/keys"),
    ("get", "/api/v1/keys/{key_id}"),
    ("patch", "/api/v1/keys/{key_id}"),
    ("delete", "/api/v1/keys/{key_id}"),
    ("post", "/api/v1/keys/{key_id}/rotate"),
    ("post", "/api/v1/keys/{key_id}/check"),
    ("get", "/api/v1/routes"),
    ("post", "/api/v1/routes"),
    ("get", "/api/v1/routes/{route_id}"),
    ("patch", "/api/v1/routes/{route_id}"),
    ("delete", "/api/v1/routes/{route_id}"),
    ("get", "/api/v1/teams/{id}/routes"),
    ("post", "/api/v1/teams/{id}/routes"),
    ("get", "/api/v1/teams/{id}/routes/{route_id}"),
    ("patch", "/api/v1/teams/{id}/routes/{route_id}"),
    ("delete", "/api/v1/teams/{id}/routes/{route_id}"),
    ("get", "/api/v1/models"),
    ("get", "/api/v1/keys/{key_id}/models"),
    ("get", "/api/v1/teams/{id}/keys/{key_id}/models"),
    ("get", "/api/v1/tokens"),
    ("post", "/api/v1/tokens"),
    ("delete", "/api/v1/tokens/{id}"),
    ("get", "/api/v1/teams"),
    ("post", "/api/v1/teams"),
    ("get", "/api/v1/teams/{id}"),
    ("patch", "/api/v1/teams/{id}"),
    ("delete", "/api/v1/teams/{id}"),
    ("get", "/api/v1/teams/{id}/keys"),
    ("post", "/api/v1/teams/{id}/keys"),
    ("get", "/api/v1/teams/{id}/keys/{key_id}"),
    ("patch", "/api/v1/teams/{id}/keys/{key_id}"),
    ("delete", "/api/v1/teams/{id}/keys/{key_id}"),
    ("post", "/api/v1/teams/{id}/keys/{key_id}/rotate"),
    ("post", "/api/v1/teams/{id}/keys/{key_id}/check"),
    ("get", "/api/v1/teams/{id}/invites"),
    ("post", "/api/v1/teams/{id}/invites"),
    ("delete", "/api/v1/teams/{id}/invites/{invite_id}"),
    ("post", "/api/v1/invites/inspect"),
    ("post", "/api/v1/invites/redeem"),
    ("patch", "/api/v1/teams/{id}/members/{user_id}"),
    ("delete", "/api/v1/teams/{id}/members/{user_id}"),
    ("get", "/health"),
    ("get", "/ready"),
    ("get", "/v1/models"),
    ("post", "/v1/chat/completions"),
];

#[test]
fn the_spec_lists_every_operation() {
    let spec = serde_json::to_value(document()).unwrap();
    let mut listed = BTreeSet::new();
    for (path, item) in spec["paths"].as_object().unwrap() {
        for (method, operation) in item.as_object().unwrap() {
            assert!(operation.is_object(), "{path} {method}");
            listed.insert((method.clone(), path.clone()));
        }
    }
    let expected: BTreeSet<(String, String)> = OPERATIONS
        .iter()
        .map(|(method, path)| ((*method).to_owned(), (*path).to_owned()))
        .collect();
    assert_eq!(
        expected.len(),
        60,
        "56 under /api/v1, the two probes and the two gateway routes: a duplicate in the list above"
    );
    assert_eq!(listed, expected);
}

#[test]
fn operation_ids_are_unique() {
    let spec = serde_json::to_value(document()).unwrap();
    let mut seen = BTreeSet::new();
    for item in spec["paths"].as_object().unwrap().values() {
        for operation in item.as_object().unwrap().values() {
            let id = operation["operationId"].as_str().unwrap().to_owned();
            assert!(seen.insert(id.clone()), "two operations are named {id}");
        }
    }
    assert_eq!(seen.len(), OPERATIONS.len());
}

#[test]
fn creating_an_invite_requires_a_body() {
    let spec = serde_json::to_value(document()).unwrap();
    let operation = &spec["paths"]["/api/v1/teams/{id}/invites"]["post"];
    assert_eq!(operation["requestBody"]["required"], true, "{operation}");
}

#[test]
fn every_secured_operation_names_a_declared_scheme() {
    let spec = serde_json::to_value(document()).unwrap();
    let declared: BTreeSet<&str> = spec["components"]["securitySchemes"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut secured = 0;
    for item in spec["paths"].as_object().unwrap().values() {
        for operation in item.as_object().unwrap().values() {
            for requirement in operation["security"].as_array().into_iter().flatten() {
                secured += 1;
                for scheme in requirement.as_object().unwrap().keys() {
                    assert!(declared.contains(scheme.as_str()), "{scheme}");
                }
            }
        }
    }
    assert!(secured > 0);
}

async fn get(app: &axon_api::testkit::TestApp, path: &str) -> TestResponse {
    app.call(Method::GET, path, None, None).await
}

fn flow(spec: &Value) -> &Value {
    &spec["components"]["securitySchemes"]["oidc"]["flows"]["authorizationCode"]
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn served_spec_uses_the_issuer_endpoints(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let issuer = app.issuer.issuer();

    let answer = get(&app, "/api/openapi.json").await;
    assert_eq!(answer.status, StatusCode::OK, "{:?}", answer.body);
    let flow = flow(&answer.body);
    assert_eq!(flow["authorizationUrl"], format!("{issuer}/authorize"));
    assert_eq!(flow["tokenUrl"], format!("{issuer}/token"));
    // The scopes are those of `auth.oidc.scopes`.
    let scopes: BTreeSet<&str> = flow["scopes"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        scopes,
        BTreeSet::from(["email", "offline_access", "openid", "profile"])
    );
    // The rest is the committed document.
    let mut patched = answer.body.clone();
    patched["components"]["securitySchemes"]["oidc"] =
        serde_json::to_value(document()).unwrap()["components"]["securitySchemes"]["oidc"].clone();
    assert_eq!(patched, serde_json::to_value(document()).unwrap());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn served_spec_names_the_configured_scopes(pool: PgPool) {
    let options = TestOptions {
        oidc_scopes: Some(vec!["openid".to_owned(), "axon:custom".to_owned()]),
        ..TestOptions::default()
    };
    let app = start(pool, options).await;
    let answer = get(&app, "/api/openapi.json").await;
    let served: BTreeSet<&str> = flow(&answer.body)["scopes"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(served, BTreeSet::from(["axon:custom", "openid"]));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn api_key_mode_serves_the_placeholders(pool: PgPool) {
    let options = TestOptions {
        mode: AuthMode::ApiKey,
        ..TestOptions::default()
    };
    let app = start(pool, options).await;

    let answer = get(&app, "/api/openapi.json").await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.body, serde_json::to_value(document()).unwrap());
    assert_eq!(
        flow(&answer.body)["authorizationUrl"],
        "https://idp.invalid/authorize"
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn docs_are_off_in_production(pool: PgPool) {
    let production = TestOptions {
        environment: Environment::Production,
        ..TestOptions::default()
    };
    let app = start(pool.clone(), production).await;
    assert_eq!(get(&app, "/docs").await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&app, "/docs/").await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        get(&app, "/docs/swagger-initializer.js").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(get(&app, "/api/openapi.json").await.status, StatusCode::OK);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn docs_are_on_in_development_and_qa(pool: PgPool) {
    for environment in [Environment::Development, Environment::Qa] {
        let options = TestOptions {
            environment,
            ..TestOptions::default()
        };
        let app = start(pool.clone(), options).await;

        let bare = get(&app, "/docs").await;
        assert!(
            bare.status == StatusCode::OK || bare.status.is_redirection(),
            "{environment:?}: {}",
            bare.status
        );
        if bare.status.is_redirection() {
            assert_eq!(bare.headers["location"], "/docs/");
        }
        let page = app
            .router
            .clone()
            .oneshot(Request::get("/docs/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(page.status(), StatusCode::OK, "{environment:?}");
        let html = String::from_utf8(
            page.into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(html.contains("swagger"), "{environment:?}");
        assert_eq!(get(&app, "/api/openapi.json").await.status, StatusCode::OK);
    }
}

/// The text of `path`, which Swagger UI serves.
async fn text(app: &axon_api::testkit::TestApp, path: &str) -> String {
    let response = app
        .router
        .clone()
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    String::from_utf8(
        response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn swagger_ui_signs_in_with_the_web_client_and_pkce(pool: PgPool) {
    let options = TestOptions {
        public_url: Url::parse("https://api.test").ok(),
        ..TestOptions::default()
    };
    let app = start(pool, options).await;

    let initializer = text(&app, "/docs/swagger-initializer.js").await;
    assert!(initializer.contains("/api/openapi.json"), "{initializer}");
    assert!(initializer.contains("axon-test-web"), "{initializer}");
    assert!(
        initializer.contains("usePkceWithAuthorizationCodeGrant"),
        "{initializer}"
    );
    assert!(
        initializer.contains("https://api.test/docs/oauth2-redirect.html"),
        "{initializer}"
    );
    // The page the identity provider sends the browser back to is served too.
    assert!(
        text(&app, "/docs/oauth2-redirect.html")
            .await
            .contains("oauth2")
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn swagger_ui_has_no_redirect_url_without_a_public_url(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let initializer = text(&app, "/docs/swagger-initializer.js").await;
    assert!(!initializer.contains("oauth2RedirectUrl"), "{initializer}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_spec_and_docs_are_limited_by_ip_but_the_probes_are_not(pool: PgPool) {
    let mut options = TestOptions::default();
    options.rate_limit.ip = limit(1, 1);
    let app = start(pool.clone(), options).await;

    assert_eq!(get(&app, "/api/openapi.json").await.status, StatusCode::OK);
    let refused = get(&app, "/api/openapi.json").await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(refused.body["code"], "rate_limited");
    assert!(refused.headers.contains_key("retry-after"));
    for _ in 0..3 {
        assert_eq!(get(&app, "/health").await.status, StatusCode::OK);
    }

    // `/docs` has its own bucket here only because it is a new app (the limiter is per app).
    let mut options = TestOptions::default();
    options.rate_limit.ip = limit(1, 1);
    let app = start(pool, options).await;
    assert!(get(&app, "/docs/").await.status.is_success());
    assert_eq!(
        get(&app, "/docs/").await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
}
