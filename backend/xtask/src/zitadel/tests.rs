use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
use aws_lc_rs::rsa::{KeyPair, KeySize};
use axon_http::{HttpClient, HttpOptions, RootSource};
use jsonwebtoken::jwk::Jwk;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde_json::{Value, json};
use time::Duration;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::*;
use crate::local_toml::render_local_toml;
use crate::tokens::schema::{load, resolve_color};
use crate::tokens::test_support::repo_root;

const ACCESS_TOKEN: &str = "test-access-token-7c3e91";

fn wrap_pem(label: &str, der: &[u8]) -> String {
    let encoded = STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for chunk in encoded.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).unwrap());
        out.push('\n');
    }
    out.push_str("-----END ");
    out.push_str(label);
    out.push_str("-----\n");
    out
}

struct TestKey {
    machine: MachineKey,
    pkcs1_der: Vec<u8>,
    pkcs1_pem: String,
    pkcs8_pem: String,
}

fn test_key() -> TestKey {
    let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
    let pkcs8 = AsDer::<Pkcs8V1Der>::as_der(&pair).unwrap();
    let pkcs1 = pkcs1_from_pkcs8(pkcs8.as_ref()).unwrap();
    let pkcs1_der = pkcs1.to_vec();
    let pkcs1_pem = wrap_pem("RSA PRIVATE KEY", pkcs1);
    let pkcs8_pem = wrap_pem("PRIVATE KEY", pkcs8.as_ref());
    let machine = MachineKey {
        user_id: "user-1".to_owned(),
        key_id: "key-1".to_owned(),
        key: SecretString::from(pkcs1_pem.clone()),
    };
    TestKey {
        machine,
        pkcs1_der,
        pkcs1_pem,
        pkcs8_pem,
    }
}

fn test_client() -> HttpClient {
    HttpClient::new(&HttpOptions::new(RootSource::Empty, "axon-xtask-test")).unwrap()
}

fn test_branding() -> Branding {
    Branding::load(&repo_root()).unwrap()
}

fn verify_token(token: &SecretString, pkcs1_der: &[u8], now: OffsetDateTime, audience: &str) {
    let header = decode_header(token.expose_secret()).unwrap();
    assert_eq!(header.alg, Algorithm::RS256);
    assert_eq!(header.kid.as_deref(), Some("key-1"));
    let encoding = EncodingKey::from_rsa_der(pkcs1_der);
    let jwk = Jwk::from_encoding_key(&encoding, Algorithm::RS256).unwrap();
    let decoding = DecodingKey::from_jwk(&jwk).unwrap();
    let mut validation = Validation::new(Algorithm::RS256);
    validation.validate_exp = false;
    validation.set_audience(&[audience]);
    validation.set_issuer(&["user-1"]);
    let claims: Value = decode::<Value>(token.expose_secret(), &decoding, &validation)
        .unwrap()
        .claims;
    assert_eq!(claims["iss"], "user-1");
    assert_eq!(claims["sub"], "user-1");
    assert_eq!(claims["aud"], audience);
    assert_eq!(claims["iat"], now.unix_timestamp());
    assert_eq!(claims["exp"], now.unix_timestamp() + 300);
}

#[test]
fn pem_decoder_accepts_pkcs1_and_pkcs8() {
    let key = test_key();
    let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);
    let issuer = Url::parse("https://axongw.local:44400").unwrap();
    let audience = "https://axongw.local:44400";

    for pem in [key.pkcs1_pem.clone(), key.pkcs8_pem.clone()] {
        let machine = MachineKey {
            user_id: "user-1".to_owned(),
            key_id: "key-1".to_owned(),
            key: SecretString::from(pem.clone()),
        };
        let token = sign_jwt_assertion(&machine, &issuer, now).unwrap();
        verify_token(&token, &key.pkcs1_der, now, audience);
    }

    let secret_body = STANDARD.encode(b"secret-body-bytes");
    let machine = MachineKey {
        user_id: "user-1".to_owned(),
        key_id: "key-1".to_owned(),
        key: SecretString::from(format!(
            "-----BEGIN EC PRIVATE KEY-----\n{secret_body}\n-----END EC PRIVATE KEY-----\n"
        )),
    };
    let error = sign_jwt_assertion(&machine, &issuer, now).unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("EC PRIVATE KEY"), "{text}");
    assert!(!text.contains(&secret_body), "{text}");

    let mismatched = MachineKey {
        user_id: "user-1".to_owned(),
        key_id: "key-1".to_owned(),
        key: SecretString::from(format!(
            "-----BEGIN RSA PRIVATE KEY-----\n{secret_body}\n-----END PRIVATE KEY-----\n"
        )),
    };
    let error = sign_jwt_assertion(&mismatched, &issuer, now).unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("does not match"), "{text}");
    assert!(!text.contains(&secret_body), "{text}");
}

#[derive(Clone)]
struct FakeZitadel {
    state: Arc<Mutex<FakeState>>,
}

struct FakeApp {
    id: String,
    project_id: String,
    name: String,
    client_id: String,
}

#[derive(Default)]
struct FakeState {
    projects: Vec<(String, String)>,
    apps: Vec<FakeApp>,
    users: Vec<(String, String)>,
    next_id: u32,
    created: Vec<String>,
    updated: Vec<String>,
    token_content_type: Option<String>,
    token_form: Vec<(String, String)>,
    fail_after_token: Option<u16>,
    import_conflict: bool,
    update_response: Option<(u16, Value)>,
    requests: Vec<(String, Value)>,
    label_policy: Option<Value>,
    label_policy_status: Option<u16>,
    domain_policy: Option<Value>,
    domain_policy_status: Option<u16>,
    refused_call: Option<&'static str>,
    uploads: Vec<(String, String, Vec<u8>)>,
    calls: Vec<String>,
}

impl FakeState {
    fn next_id(&mut self) -> String {
        self.next_id += 1;
        format!("{}", 400_000 + self.next_id)
    }
}

async fn fake_server() -> (Arc<Mutex<FakeState>>, MockServer) {
    let state = Arc::new(Mutex::new(FakeState::default()));
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(FakeZitadel {
            state: Arc::clone(&state),
        })
        .mount(&server)
        .await;
    (state, server)
}

fn is_authorized(request: &Request) -> bool {
    let expected = format!("Bearer {ACCESS_TOKEN}");
    request
        .headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value == expected)
}

fn body_of(request: &Request) -> Value {
    request.body_json::<Value>().unwrap_or(Value::Null)
}

impl Respond for FakeZitadel {
    #[expect(
        clippy::too_many_lines,
        reason = "one in-memory stand-in covers every route the bootstrap calls"
    )]
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut state = self.state.lock().unwrap();
        let method = request.method.as_str();
        let path = request.url.path();
        if method == "POST" && path == "/oauth/v2/token" {
            state.token_content_type = request
                .headers
                .get("content-type")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            state.token_form = url::form_urlencoded::parse(&request.body)
                .into_owned()
                .collect();
            return ResponseTemplate::new(200).set_body_json(json!({
                "access_token": ACCESS_TOKEN,
                "token_type": "Bearer",
                "expires_in": 3600,
            }));
        }
        if !is_authorized(request) {
            return ResponseTemplate::new(401).set_body_json(json!({"code": 16}));
        }
        if let Some(status) = state.fail_after_token {
            return ResponseTemplate::new(status);
        }
        if let Some(call) = state.refused_call
            && method != "GET"
            && path.ends_with(call)
            && !(method == "PUT" && call == "policies/label")
        {
            return ResponseTemplate::new(403);
        }
        let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
        match (method, segments.as_slice()) {
            ("POST", ["management", "v1", "projects", "_search"]) => {
                let body = body_of(request);
                state
                    .requests
                    .push(("project_search".to_owned(), body.clone()));
                let name = body["queries"][0]["nameQuery"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let result: Vec<Value> = state
                    .projects
                    .iter()
                    .filter(|(_, project)| *project == name)
                    .map(|(id, project)| json!({"id": id, "name": project}))
                    .collect();
                ResponseTemplate::new(200).set_body_json(json!({"details": {}, "result": result}))
            }
            ("POST", ["management", "v1", "projects"]) => {
                let body = body_of(request);
                state
                    .requests
                    .push(("project_create".to_owned(), body.clone()));
                let name = body["name"].as_str().unwrap_or_default().to_owned();
                if state.projects.iter().any(|(_, project)| *project == name) {
                    return ResponseTemplate::new(409)
                        .set_body_json(json!({"code": 6, "message": "Project already exists"}));
                }
                let id = state.next_id();
                state.projects.push((id.clone(), name.clone()));
                state.created.push(format!("project:{name}"));
                ResponseTemplate::new(200).set_body_json(json!({"id": id}))
            }
            (
                "POST",
                [
                    "management",
                    "v1",
                    "projects",
                    project_id,
                    "apps",
                    "_search",
                ],
            ) => {
                state
                    .requests
                    .push(("app_search".to_owned(), body_of(request)));
                let result: Vec<Value> = state
                    .apps
                    .iter()
                    .filter(|app| app.project_id == *project_id)
                    .map(|app| {
                        json!({
                            "id": app.id,
                            "name": app.name,
                            "oidcConfig": {"clientId": app.client_id},
                        })
                    })
                    .collect();
                ResponseTemplate::new(200).set_body_json(json!({"details": {}, "result": result}))
            }
            ("POST", ["management", "v1", "projects", project_id, "apps", "oidc"]) => {
                let body = body_of(request);
                state.requests.push(("app_create".to_owned(), body.clone()));
                let name = body["name"].as_str().unwrap_or_default().to_owned();
                let id = state.next_id();
                let client_id = format!("client-{id}");
                state.apps.push(FakeApp {
                    id: id.clone(),
                    project_id: (*project_id).to_owned(),
                    name: name.clone(),
                    client_id: client_id.clone(),
                });
                state.created.push(format!("app:{name}"));
                ResponseTemplate::new(200)
                    .set_body_json(json!({"appId": id, "clientId": client_id}))
            }
            (
                "PUT",
                [
                    "management",
                    "v1",
                    "projects",
                    project_id,
                    "apps",
                    app_id,
                    "oidc_config",
                ],
            ) => {
                state
                    .requests
                    .push(("app_update".to_owned(), body_of(request)));
                let found = state
                    .apps
                    .iter()
                    .find(|app| app.project_id == *project_id && app.id == *app_id)
                    .map(|app| app.name.clone());
                if let Some(name) = found {
                    state.updated.push(format!("app:{name}"));
                    if let Some((status, body)) = &state.update_response {
                        ResponseTemplate::new(*status).set_body_json(body.clone())
                    } else {
                        ResponseTemplate::new(200).set_body_json(json!({"details": {}}))
                    }
                } else {
                    ResponseTemplate::new(404).set_body_json(json!({"code": 5}))
                }
            }
            ("POST", ["management", "v1", "users", "_search"]) => {
                let body = body_of(request);
                state
                    .requests
                    .push(("user_search".to_owned(), body.clone()));
                let email = body["queries"][0]["emailQuery"]["emailAddress"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let result: Vec<Value> = state
                    .users
                    .iter()
                    .filter(|(_, user)| *user == email)
                    .map(|(id, _)| json!({"id": id}))
                    .collect();
                ResponseTemplate::new(200).set_body_json(json!({"details": {}, "result": result}))
            }
            ("POST", ["management", "v1", "users", "human", "_import"]) => {
                let body = body_of(request);
                state
                    .requests
                    .push(("user_import".to_owned(), body.clone()));
                let email = body["email"]["email"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                if state.import_conflict || state.users.iter().any(|(_, user)| *user == email) {
                    return ResponseTemplate::new(409)
                        .set_body_json(json!({"code": 6, "message": "User already exists"}));
                }
                let id = state.next_id();
                state.users.push((id.clone(), email.clone()));
                state.created.push(format!("user:{email}"));
                ResponseTemplate::new(200).set_body_json(json!({"userId": id}))
            }
            ("PUT", ["management", "v1", "policies", "label"]) => {
                state.calls.push("PUT policy".to_owned());
                if let Some(status) = state.label_policy_status {
                    return ResponseTemplate::new(status);
                }
                let body = body_of(request);
                match &state.label_policy {
                    None => ResponseTemplate::new(404).set_body_json(json!({"code": 5})),
                    Some(policy) if *policy == body => {
                        ResponseTemplate::new(400).set_body_json(json!({
                            "code": 9,
                            "message": "Private Label Policy has not been changed",
                        }))
                    }
                    Some(_) => {
                        state.label_policy = Some(body);
                        ResponseTemplate::new(200).set_body_json(json!({"details": {}}))
                    }
                }
            }
            ("POST", ["management", "v1", "policies", "label"]) => {
                state.calls.push("POST policy".to_owned());
                state.label_policy = Some(body_of(request));
                state.created.push("label_policy".to_owned());
                ResponseTemplate::new(200).set_body_json(json!({"details": {}}))
            }
            ("POST", ["management", "v1", "policies", "label", "_activate"]) => {
                state.calls.push("activate".to_owned());
                ResponseTemplate::new(200).set_body_json(json!({"details": {}}))
            }
            ("POST", ["assets", "v1", "org", "policy", "label", asset @ ..]) => {
                let asset = asset.join("/");
                let content_type = request
                    .headers
                    .get("content-type")
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or_default()
                    .to_owned();
                state.calls.push(format!("upload {asset}"));
                state
                    .uploads
                    .push((asset, content_type, request.body.clone()));
                ResponseTemplate::new(200)
            }
            ("PUT", ["admin", "v1", "restrictions"]) => {
                state.calls.push("PUT restrictions".to_owned());
                state
                    .requests
                    .push(("restrictions".to_owned(), body_of(request)));
                ResponseTemplate::new(200).set_body_json(json!({"details": {}}))
            }
            ("PUT", ["admin", "v1", "policies", "domain"]) => {
                state.calls.push("PUT domain policy".to_owned());
                let body = body_of(request);
                state
                    .requests
                    .push(("domain_policy".to_owned(), body.clone()));
                if let Some(status) = state.domain_policy_status {
                    return ResponseTemplate::new(status)
                        .set_body_json(json!({"code": 3, "message": "Invalid domain policy"}));
                }
                if state.domain_policy.as_ref() == Some(&body) {
                    return ResponseTemplate::new(400).set_body_json(json!({
                        "code": 9,
                        "message": "Organization Domain Policy has not been changed",
                    }));
                }
                state.domain_policy = Some(body);
                ResponseTemplate::new(200).set_body_json(json!({"details": {}}))
            }
            ("PUT", ["v2", "settings", "hosted_login_translation"]) => {
                state.calls.push("PUT translation".to_owned());
                state
                    .requests
                    .push(("translation".to_owned(), body_of(request)));
                ResponseTemplate::new(200).set_body_json(json!({"etag": "e"}))
            }
            _ => ResponseTemplate::new(404).set_body_json(json!({"code": 5})),
        }
    }
}

fn recorded(state: &FakeState, label: &str) -> Vec<Value> {
    state
        .requests
        .iter()
        .filter(|(name, _)| name == label)
        .map(|(_, body)| body.clone())
        .collect()
}

#[tokio::test]
async fn token_request_is_form_encoded() {
    let key = test_key();
    let (state, server) = fake_server().await;
    let issuer = Url::parse(&server.uri()).unwrap();
    let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);
    let _client = ZitadelClient::authenticate(test_client(), &issuer, &key.machine, now)
        .await
        .unwrap();
    let state = state.lock().unwrap();
    assert_eq!(
        state.token_content_type.as_deref(),
        Some("application/x-www-form-urlencoded")
    );
    assert_eq!(state.token_form.len(), 3);
    let pairs: HashMap<&str, &str> = state
        .token_form
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    assert_eq!(
        pairs.get("grant_type").copied(),
        Some("urn:ietf:params:oauth:grant-type:jwt-bearer")
    );
    assert_eq!(
        pairs.get("scope").copied(),
        Some("openid urn:zitadel:iam:org:project:id:zitadel:aud")
    );
    let assertion = pairs.get("assertion").unwrap();
    assert_eq!(assertion.split('.').count(), 3);
    let claims: Value = jsonwebtoken::dangerous::insecure_decode_claims(assertion).unwrap();
    assert_eq!(claims["iss"], "user-1");
    assert_eq!(claims["aud"], server.uri());
}

#[tokio::test]
async fn secrets_are_redacted_in_debug_and_errors() {
    let key = test_key();
    let secret_body = key
        .machine
        .key
        .expose_secret()
        .lines()
        .nth(1)
        .unwrap()
        .to_owned();
    let issuer = Url::parse("https://axongw.local:44400").unwrap();
    let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);
    let assertion = sign_jwt_assertion(&key.machine, &issuer, now).unwrap();
    let assertion_secret = assertion.expose_secret().to_owned();

    let key_debug = format!("{:?}", key.machine);
    assert!(!key_debug.contains(&secret_body), "{key_debug}");
    assert!(!key_debug.contains("BEGIN RSA PRIVATE KEY"), "{key_debug}");
    assert!(!key_debug.contains(&assertion_secret), "{key_debug}");

    let client = ZitadelClient {
        http: test_client(),
        base_url: issuer.clone(),
        token: SecretString::from(ACCESS_TOKEN),
    };
    let client_debug = format!("{client:?}");
    assert!(!client_debug.contains(ACCESS_TOKEN), "{client_debug}");
    assert!(client_debug.contains("[REDACTED]"), "{client_debug}");

    let unauthorized = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(401))
        .mount(&unauthorized)
        .await;
    let unauthorized_issuer = Url::parse(&unauthorized.uri()).unwrap();
    let error = ZitadelClient::authenticate(test_client(), &unauthorized_issuer, &key.machine, now)
        .await
        .unwrap_err();
    let text = format!("{error:#}");
    assert!(!text.contains(&secret_body), "{text}");
    assert!(!text.contains(&assertion_secret), "{text}");
    assert!(!text.contains(ACCESS_TOKEN), "{text}");

    let (state, server) = fake_server().await;
    state.lock().unwrap().fail_after_token = Some(500);
    let server_issuer = Url::parse(&server.uri()).unwrap();
    let client = ZitadelClient::authenticate(test_client(), &server_issuer, &key.machine, now)
        .await
        .unwrap();
    let error = client.find_or_create_project("axon").await.unwrap_err();
    let text = format!("{error:#}");
    assert!(!text.contains(&secret_body), "{text}");
    assert!(!text.contains(&assertion_secret), "{text}");
    assert!(!text.contains(ACCESS_TOKEN), "{text}");
}

#[expect(
    clippy::too_many_lines,
    reason = "the end-to-end bootstrap assertions read best in one place"
)]
#[tokio::test]
async fn bootstrap_creates_resources_and_is_idempotent_against_wiremock() {
    let key = test_key();
    let (state, server) = fake_server().await;
    let http = test_client();
    let issuer = Url::parse(&server.uri()).unwrap();
    let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);

    let first = run_bootstrap(&http, &issuer, &key.machine, now, &test_branding())
        .await
        .unwrap();
    assert_eq!(first.issuer, server.uri());
    assert_eq!(
        first.created_flags,
        CreatedFlags {
            project: true,
            web: true,
            app: true,
            cli: true,
            member: true,
            branding: true,
        }
    );
    assert_ne!(first.project_id, "");
    assert_ne!(first.web_client_id, "");
    assert_ne!(first.app_client_id, "");
    assert_ne!(first.cli_client_id, "");
    {
        let state = state.lock().unwrap();
        assert_eq!(state.created.len(), 6);
    }

    let first_toml = render_local_toml(None, &first).unwrap();
    let edited = first_toml.replacen(
        "admin_email = \"admin@axongw.dev\"",
        "admin_subject = \"sub-123\"",
        1,
    );
    assert!(edited.contains("admin_subject"));

    let second = run_bootstrap(&http, &issuer, &key.machine, now, &test_branding())
        .await
        .unwrap();
    assert_eq!(second.issuer, first.issuer);
    assert_eq!(second.project_id, first.project_id);
    assert_eq!(second.web_client_id, first.web_client_id);
    assert_eq!(second.app_client_id, first.app_client_id);
    assert_eq!(second.cli_client_id, first.cli_client_id);
    assert_eq!(second.created_flags, CreatedFlags::default());
    {
        let state = state.lock().unwrap();
        assert_eq!(
            state.created.len(),
            6,
            "the second run must not create duplicates"
        );
        assert_eq!(state.updated.len(), 3);
        assert_eq!(state.projects.len(), 1);
        assert_eq!(state.apps.len(), 3);
        assert_eq!(state.users.len(), 1);

        let project_query = json!({
            "queries": [{
                "nameQuery": {"name": "axon", "method": "TEXT_QUERY_METHOD_EQUALS"}
            }]
        });
        let searches = recorded(&state, "project_search");
        assert_eq!(searches.len(), 2);
        assert!(searches.iter().all(|body| body == &project_query));
        assert_eq!(
            recorded(&state, "project_create"),
            [json!({"name": "axon"})]
        );
        let app_searches = recorded(&state, "app_search");
        assert_eq!(app_searches.len(), 6);
        assert!(app_searches.iter().all(|body| body == &json!({})));
        let user_query = json!({
            "queries": [{
                "emailQuery": {
                    "emailAddress": "member@axongw.dev",
                    "method": "TEXT_QUERY_METHOD_EQUALS"
                }
            }]
        });
        let user_searches = recorded(&state, "user_search");
        assert_eq!(user_searches.len(), 2);
        assert!(user_searches.iter().all(|body| body == &user_query));

        let web_create = json!({
            "name": "axon-web",
            "redirectUris": [
                "https://axongw.local:44415/auth/callback",
                "https://axongw.local:44410/docs/oauth2-redirect.html"
            ],
            "postLogoutRedirectUris": ["https://axongw.local:44415"],
            "responseTypes": ["OIDC_RESPONSE_TYPE_CODE"],
            "grantTypes": [
                "OIDC_GRANT_TYPE_AUTHORIZATION_CODE",
                "OIDC_GRANT_TYPE_REFRESH_TOKEN"
            ],
            "appType": "OIDC_APP_TYPE_USER_AGENT",
            "authMethodType": "OIDC_AUTH_METHOD_TYPE_NONE",
            "version": "OIDC_VERSION_1_0",
            "devMode": false,
            "accessTokenType": "OIDC_TOKEN_TYPE_JWT"
        });
        let app_create = json!({
            "name": "axon-app",
            "redirectUris": [
                "io.github.asm2025.axon.dev:/auth/callback",
                "http://127.0.0.1/auth/callback"
            ],
            "postLogoutRedirectUris": [
                "io.github.asm2025.axon.dev:/auth/logout",
                "http://127.0.0.1/auth/logout"
            ],
            "responseTypes": ["OIDC_RESPONSE_TYPE_CODE"],
            "grantTypes": [
                "OIDC_GRANT_TYPE_AUTHORIZATION_CODE",
                "OIDC_GRANT_TYPE_REFRESH_TOKEN"
            ],
            "appType": "OIDC_APP_TYPE_NATIVE",
            "authMethodType": "OIDC_AUTH_METHOD_TYPE_NONE",
            "version": "OIDC_VERSION_1_0",
            "devMode": true,
            "accessTokenType": "OIDC_TOKEN_TYPE_JWT"
        });
        let cli_create = json!({
            "name": "axon-cli",
            "redirectUris": [],
            "postLogoutRedirectUris": [],
            "responseTypes": ["OIDC_RESPONSE_TYPE_CODE"],
            "grantTypes": [
                "OIDC_GRANT_TYPE_DEVICE_CODE",
                "OIDC_GRANT_TYPE_REFRESH_TOKEN"
            ],
            "appType": "OIDC_APP_TYPE_NATIVE",
            "authMethodType": "OIDC_AUTH_METHOD_TYPE_NONE",
            "version": "OIDC_VERSION_1_0",
            "devMode": false,
            "accessTokenType": "OIDC_TOKEN_TYPE_JWT"
        });
        let creates = recorded(&state, "app_create");
        assert_eq!(creates.len(), 3);
        let by_name: HashMap<&str, &Value> = creates
            .iter()
            .filter_map(|body| {
                body.get("name")
                    .and_then(Value::as_str)
                    .map(|name| (name, body))
            })
            .collect();
        assert_eq!(by_name.get("axon-web"), Some(&&web_create));
        assert_eq!(by_name.get("axon-app"), Some(&&app_create));
        assert_eq!(by_name.get("axon-cli"), Some(&&cli_create));

        let update_of = |create: &Value| {
            let mut update = create.clone();
            let object = update.as_object_mut().unwrap();
            object.remove("name");
            object.remove("version");
            update
        };
        let updates = recorded(&state, "app_update");
        assert_eq!(updates.len(), 3);
        for expected in [
            update_of(&web_create),
            update_of(&app_create),
            update_of(&cli_create),
        ] {
            assert!(updates.contains(&expected), "missing update {expected}");
        }
        assert_eq!(
            recorded(&state, "user_import"),
            [json!({
                "userName": "member@axongw.dev",
                "profile": {
                    "firstName": "Axon",
                    "lastName": "Member",
                    "displayName": "Axon Member",
                    "preferredLanguage": "en"
                },
                "email": {
                    "email": "member@axongw.dev",
                    "isEmailVerified": true
                },
                "password": "AxonDevMember1!",
                "passwordChangeRequired": false
            })]
        );
    }

    let second_toml = render_local_toml(Some(&edited), &second).unwrap();
    assert!(
        second_toml.contains("admin_subject = \"sub-123\""),
        "{second_toml}"
    );
    assert!(!second_toml.contains("admin_email"), "{second_toml}");
    let doc: toml_edit::DocumentMut = second_toml.parse().unwrap();
    assert_eq!(
        doc["auth"]["oidc"]["issuer"].as_str(),
        Some(first.issuer.as_str())
    );
    assert_eq!(
        doc["auth"]["oidc"]["cli_client_id"].as_str(),
        Some(first.cli_client_id.as_str())
    );
}

#[tokio::test]
async fn update_no_changes_is_idempotent() {
    let key = test_key();
    let (state, server) = fake_server().await;
    let http = test_client();
    let issuer = Url::parse(&server.uri()).unwrap();
    let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);
    let first = run_bootstrap(&http, &issuer, &key.machine, now, &test_branding())
        .await
        .unwrap();
    assert!(first.created_flags.web && first.created_flags.app && first.created_flags.cli);
    state.lock().unwrap().update_response = Some((
        400,
        json!({"code": 9, "message": "No changes (COMMAND-1m88i)"}),
    ));
    let second = run_bootstrap(&http, &issuer, &key.machine, now, &test_branding())
        .await
        .unwrap();
    assert_eq!(second.created_flags, CreatedFlags::default());
    assert_eq!(second.web_client_id, first.web_client_id);
    assert_eq!(second.app_client_id, first.app_client_id);
    assert_eq!(second.cli_client_id, first.cli_client_id);
}

#[tokio::test]
async fn update_bad_request_without_no_changes_fails() {
    let key = test_key();
    let (state, server) = fake_server().await;
    let http = test_client();
    let issuer = Url::parse(&server.uri()).unwrap();
    let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);
    run_bootstrap(&http, &issuer, &key.machine, now, &test_branding())
        .await
        .unwrap();
    state.lock().unwrap().update_response =
        Some((400, json!({"code": 3, "message": "Invalid redirect URI"})));
    let error = run_bootstrap(&http, &issuer, &key.machine, now, &test_branding())
        .await
        .unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("400"), "{text}");
    assert!(text.contains("axon-web"), "{text}");
}

#[tokio::test]
async fn member_create_conflict_is_idempotent() {
    let key = test_key();
    let (state, server) = fake_server().await;
    let http = test_client();
    let issuer = Url::parse(&server.uri()).unwrap();
    let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);
    let run = run_bootstrap(&http, &issuer, &key.machine, now, &test_branding())
        .await
        .unwrap();
    assert!(run.created_flags.member);
    {
        let mut state = state.lock().unwrap();
        state.users.clear();
        state.import_conflict = true;
    }
    let second = run_bootstrap(&http, &issuer, &key.machine, now, &test_branding())
        .await
        .unwrap();
    assert!(!second.created_flags.member);
}

#[test]
fn branding_reads_colors_and_files_from_the_design_system() {
    let root = repo_root();
    let branding = Branding::load(&root).unwrap();
    let tokens = load(&root).unwrap();
    let color = |name: &str| resolve_color(&tokens, name).unwrap();
    let (accent, ground, ink, danger) = (
        color("accent"),
        color("ground"),
        color("ink"),
        color("danger"),
    );
    assert_eq!(
        serde_json::to_value(&branding.policy).unwrap(),
        json!({
            "primaryColor": accent.light,
            "primaryColorDark": accent.dark,
            "backgroundColor": ground.light,
            "backgroundColorDark": ground.dark,
            "fontColor": ink.light,
            "fontColorDark": ink.dark,
            "warnColor": danger.light,
            "warnColorDark": danger.dark,
            "themeMode": "THEME_MODE_AUTO",
            "hideLoginNameSuffix": false,
            "disableWatermark": false,
        })
    );
}

#[tokio::test]
async fn bootstrap_brands_the_default_organization() {
    let key = test_key();
    let (state, server) = fake_server().await;
    let issuer = Url::parse(&server.uri()).unwrap();
    let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);

    let result = run_bootstrap(&test_client(), &issuer, &key.machine, now, &test_branding())
        .await
        .unwrap();

    assert!(result.created_flags.branding);
    let state = state.lock().unwrap();
    assert_eq!(
        state.calls,
        [
            "PUT policy",
            "POST policy",
            "upload logo",
            "upload logo/dark",
            "upload font",
            "activate",
            "PUT restrictions",
            "PUT domain policy",
            "PUT translation",
        ]
    );
    let design_system = repo_root().join("docs/design/system");
    let expected = [
        ("logo", "assets/Logos/axon-lockup-on-light.svg"),
        ("logo/dark", "assets/Logos/axon-lockup-on-dark.svg"),
        ("font", "fonts/Onest-Variable.woff2"),
    ];
    assert_eq!(state.uploads.len(), expected.len());
    for ((asset, content_type, body), (expected_asset, file)) in state.uploads.iter().zip(expected)
    {
        assert_eq!(asset, expected_asset);
        assert!(
            content_type.starts_with("multipart/form-data; boundary="),
            "{content_type}"
        );
        let contains = |needle: &[u8]| body.windows(needle.len()).any(|window| window == needle);
        assert!(contains(b"name=\"file\""), "{asset} has no file field");
        let bytes = fs::read(design_system.join(file)).unwrap();
        assert!(contains(&bytes), "{asset} does not carry {file}");
    }
}

#[tokio::test]
async fn bootstrap_restricts_the_instance_and_renames_the_login_field() {
    let key = test_key();
    let (state, server) = fake_server().await;
    let issuer = Url::parse(&server.uri()).unwrap();
    let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);

    run_bootstrap(&test_client(), &issuer, &key.machine, now, &test_branding())
        .await
        .unwrap();

    let state = state.lock().unwrap();
    // `en-US.json` is the only file in `web/src/i18n/locales`.
    assert_eq!(
        recorded(&state, "restrictions"),
        [json!({
            "disallowPublicOrgRegistration": true,
            "allowedLanguages": {"list": ["en"]},
        })]
    );
    assert_eq!(
        recorded(&state, "domain_policy"),
        [json!({
            "userLoginMustBeDomain": false,
            "validateOrgDomains": true,
            "smtpSenderAddressMatchesInstanceDomain": false,
        })]
    );
    assert_eq!(
        recorded(&state, "translation"),
        [json!({
            "instance": true,
            "locale": "en",
            "translations": {"loginname": {"labels": {"loginname": "Email"}}},
        })]
    );
}

#[tokio::test]
async fn rerun_accepts_unchanged_policies() {
    let key = test_key();
    let (state, server) = fake_server().await;
    let http = test_client();
    let issuer = Url::parse(&server.uri()).unwrap();
    let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);
    let branding = test_branding();
    run_bootstrap(&http, &issuer, &key.machine, now, &branding)
        .await
        .unwrap();
    state.lock().unwrap().calls.clear();

    let second = run_bootstrap(&http, &issuer, &key.machine, now, &branding)
        .await
        .unwrap();

    assert!(!second.created_flags.branding);
    assert_eq!(
        state.lock().unwrap().calls,
        [
            "PUT policy",
            "upload logo",
            "upload logo/dark",
            "upload font",
            "activate",
            "PUT restrictions",
            "PUT domain policy",
            "PUT translation",
        ]
    );
}

async fn branding_error(refuse: impl FnOnce(&mut FakeState)) -> String {
    let key = test_key();
    let (state, server) = fake_server().await;
    refuse(&mut state.lock().unwrap());
    let issuer = Url::parse(&server.uri()).unwrap();
    let now = OffsetDateTime::UNIX_EPOCH + Duration::seconds(1_765_000_000);
    let error = run_bootstrap(&test_client(), &issuer, &key.machine, now, &test_branding())
        .await
        .unwrap_err();
    format!("{error:#}")
}

#[tokio::test]
async fn refused_branding_fails_the_bootstrap() {
    let mut errors = Vec::new();
    // A 400 without the "has not been changed" message is a refusal like any other.
    for status in [400, 403] {
        errors.push(branding_error(|state| state.label_policy_status = Some(status)).await);
    }
    errors.push(branding_error(|state| state.domain_policy_status = Some(400)).await);
    for call in [
        "policies/label",
        "label/logo/dark",
        "label/_activate",
        "v1/restrictions",
        "policies/domain",
        "hosted_login_translation",
    ] {
        errors.push(branding_error(|state| state.refused_call = Some(call)).await);
    }
    for text in errors {
        assert!(
            text.contains("Zitadel refused the login branding"),
            "{text}"
        );
        assert!(!text.contains(ACCESS_TOKEN), "{text}");
    }
}
