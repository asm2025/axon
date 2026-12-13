//! The OAuth endpoints of the test issuer, asked with raw requests.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::sync::Arc;

use axon_auth::codes::hash_secret;
use axon_auth::oidc::{JwksSource, OidcDiscovery, OidcVerifier, VerifierConfig};
use axon_auth::testkit::{StaticJwks, TestIssuer, auth_settings};
use axon_config::AuthMode;
use axon_core::SystemClock;
use axon_http::header::HeaderMap;
use axon_http::testkit::test_client;
use axon_http::{Method, StatusCode, Url, header, read_json};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;
use url::form_urlencoded;

const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const REDIRECT: &str = "http://127.0.0.1:8123/callback";

/// A form POST to `path` of the issuer: the status and the JSON answer.
async fn post(issuer: &TestIssuer, path: &str, form: &[(&str, &str)]) -> (StatusCode, Value) {
    let (status, _, body) = post_with_headers(issuer, path, form).await;
    (status, body)
}

/// [`post`], and the headers of the answer too.
async fn post_with_headers(
    issuer: &TestIssuer,
    path: &str,
    form: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Value) {
    let body = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish();
    let client = test_client().unwrap();
    let url = Url::parse(&format!("{}{path}", issuer.issuer())).unwrap();
    let request = client
        .request(Method::POST, url)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(body);
    let response = client.send(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    (status, headers, read_json(response).await.unwrap())
}

/// Fails unless the answer forbids caching, as RFC 6749 section 5.1 asks of every token response.
fn assert_not_cacheable(headers: &HeaderMap) {
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(headers[header::PRAGMA], "no-cache");
}

/// The error code of a refused request, after checking that it is a 400.
fn refused((status, body): &(StatusCode, Value)) -> &str {
    assert_eq!(*status, StatusCode::BAD_REQUEST, "{body}");
    body["error"].as_str().unwrap()
}

/// The body of a successful token request.
fn granted((status, body): (StatusCode, Value)) -> Value {
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

/// A verifier of the issuer's tokens on the real clock, which is the clock they are stamped with.
async fn verifier(issuer: &TestIssuer) -> OidcVerifier {
    let discovery = OidcDiscovery::new(test_client().unwrap(), &issuer.issuer());
    let source = Arc::new(StaticJwks::new(discovery.fetch().await.unwrap()));
    let settings = auth_settings(&issuer.issuer(), AuthMode::Oidc).unwrap();
    let config = VerifierConfig::from_settings(&settings.oidc).unwrap();
    let verifier = OidcVerifier::new(config, source, Arc::new(SystemClock));
    verifier.refresh().await.unwrap();
    verifier
}

/// Checks that the token response's access token is one of `subject` for the verifier.
async fn assert_access_token(verifier: &OidcVerifier, tokens: &Value, subject: &str) {
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["expires_in"], 300);
    let token = verifier
        .verify(tokens["access_token"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(token.subject, subject);
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(hash_secret(verifier).unwrap())
}

#[tokio::test]
async fn device_flow_goes_pending_slow_down_then_tokens() {
    let issuer = TestIssuer::start().await.unwrap();
    let verifier = verifier(&issuer).await;

    let (status, started) = post(
        &issuer,
        "/device_authorization",
        &[("client_id", "axon-test-cli"), ("scope", "openid")],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{started}");
    let device_code = started["device_code"].as_str().unwrap();
    let user_code = started["user_code"].as_str().unwrap();
    assert_eq!(user_code.len(), 8);
    assert!(user_code.bytes().all(|byte| byte.is_ascii_uppercase()));
    assert_eq!(started["expires_in"], 600);
    assert_eq!(started["interval"], 1);
    let uri = started["verification_uri"].as_str().unwrap();
    assert!(uri.starts_with(&issuer.issuer()), "{uri}");
    let complete = started["verification_uri_complete"].as_str().unwrap();
    assert!(complete.starts_with(uri) && complete.contains(user_code));

    let form = [
        ("grant_type", DEVICE_GRANT),
        ("device_code", device_code),
        ("client_id", "axon-test-cli"),
    ];
    assert_eq!(
        refused(&post(&issuer, "/token", &form).await),
        "authorization_pending"
    );

    issuer.slow_down_next(1);
    assert_eq!(refused(&post(&issuer, "/token", &form).await), "slow_down");
    assert_eq!(
        refused(&post(&issuer, "/token", &form).await),
        "authorization_pending"
    );

    // An unknown user code approves nothing.
    assert!(!issuer.approve_device("NOSUCHCD", "alice"));
    assert_eq!(
        refused(&post(&issuer, "/token", &form).await),
        "authorization_pending"
    );
    assert!(issuer.approve_device(user_code, "alice"));
    let tokens = granted(post(&issuer, "/token", &form).await);
    assert_access_token(&verifier, &tokens, "alice").await;
    assert_ne!(tokens["refresh_token"].as_str().unwrap(), "");

    assert_eq!(
        refused(&post(&issuer, "/token", &form).await),
        "invalid_grant"
    );
    // The flow is over: its user code approves nothing any more.
    assert!(!issuer.approve_device(user_code, "alice"));
}

#[tokio::test]
async fn token_answers_are_not_cacheable() {
    let issuer = TestIssuer::start().await.unwrap();
    let secret = "a-code-verifier-of-sufficient-length-0123456789";
    let code = issuer.authorization_code("alice", "axon-test-app", REDIRECT, &challenge(secret));
    let exchange = |code: &str| {
        vec![
            ("grant_type".to_owned(), "authorization_code".to_owned()),
            ("code".to_owned(), code.to_owned()),
            ("redirect_uri".to_owned(), REDIRECT.to_owned()),
            ("client_id".to_owned(), "axon-test-app".to_owned()),
            ("code_verifier".to_owned(), secret.to_owned()),
        ]
    };
    let call = |form: Vec<(String, String)>| {
        let issuer = &issuer;
        async move {
            let form: Vec<(&str, &str)> = form
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect();
            post_with_headers(issuer, "/token", &form).await
        }
    };

    // A success, then the refusal of the same code, and one of a request that names no grant.
    let (status, headers, body) = call(exchange(&code)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_not_cacheable(&headers);
    let (status, headers, body) = call(exchange(&code)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_not_cacheable(&headers);
    let (status, headers, body) = call(Vec::new()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_not_cacheable(&headers);
}

#[tokio::test]
async fn malformed_and_unknown_requests_are_refused() {
    let issuer = TestIssuer::start().await.unwrap();
    let unknown = [
        ("grant_type", DEVICE_GRANT),
        ("device_code", "nope"),
        ("client_id", "axon-test-cli"),
    ];
    assert_eq!(
        refused(&post(&issuer, "/token", &unknown).await),
        "invalid_grant"
    );
    assert_eq!(
        refused(&post(&issuer, "/token", &[("client_id", "x")]).await),
        "invalid_request"
    );
    assert_eq!(
        refused(&post(&issuer, "/token", &[("grant_type", "password")]).await),
        "unsupported_grant_type"
    );
    assert_eq!(
        refused(&post(&issuer, "/device_authorization", &[]).await),
        "invalid_request"
    );
}

#[tokio::test]
async fn authorization_code_checks_pkce() {
    let issuer = TestIssuer::start().await.unwrap();
    let verifier = verifier(&issuer).await;
    let secret = "a-code-verifier-of-sufficient-length-0123456789";
    let exchange = |code: &str, redirect: &str, code_verifier: &str| {
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect),
            ("client_id", "axon-test-app"),
            ("code_verifier", code_verifier),
        ]
        .map(|(name, value)| (name.to_owned(), value.to_owned()));
        let issuer = &issuer;
        async move {
            let form: Vec<(&str, &str)> = form
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect();
            post(issuer, "/token", &form).await
        }
    };
    let mint = || issuer.authorization_code("alice", "axon-test-app", REDIRECT, &challenge(secret));

    let code = mint();
    let tokens = granted(exchange(&code, REDIRECT, secret).await);
    assert_access_token(&verifier, &tokens, "alice").await;
    assert_ne!(tokens["refresh_token"].as_str().unwrap(), "");
    // A code is good once.
    assert_eq!(
        refused(&exchange(&code, REDIRECT, secret).await),
        "invalid_grant"
    );

    let code = mint();
    assert_eq!(
        refused(&exchange(&code, REDIRECT, "another-verifier").await),
        "invalid_grant"
    );
    assert_eq!(
        refused(&exchange(&code, "http://127.0.0.1:1/other", secret).await),
        "invalid_grant"
    );
    // Nor did a client other than the one the code was issued to, which a code is bound to.
    let form = [
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("redirect_uri", REDIRECT),
        ("client_id", "axon-test-other"),
        ("code_verifier", secret),
    ];
    assert_eq!(
        refused(&post(&issuer, "/token", &form).await),
        "invalid_grant"
    );
    // None of the refusals used the code up.
    granted(exchange(&code, REDIRECT, secret).await);

    assert_eq!(
        refused(&exchange("no-such-code", REDIRECT, secret).await),
        "invalid_grant"
    );
}

#[tokio::test]
async fn refresh_rotates_and_refuses_reuse() {
    let issuer = TestIssuer::start().await.unwrap();
    let verifier = verifier(&issuer).await;
    let secret = "a-code-verifier-of-sufficient-length-0123456789";
    let code = issuer.authorization_code("alice", "axon-test-app", REDIRECT, &challenge(secret));
    let first = granted(
        post(
            &issuer,
            "/token",
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", REDIRECT),
                ("client_id", "axon-test-app"),
                ("code_verifier", secret),
            ],
        )
        .await,
    );
    assert_eq!(issuer.refresh_tokens_accepted().len(), 0);

    let mut chain = vec![first["refresh_token"].as_str().unwrap().to_owned()];
    for _ in 0..3 {
        let presented = chain.last().unwrap().clone();
        let tokens = granted(
            post(
                &issuer,
                "/token",
                &[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", &presented),
                    ("client_id", "axon-test-app"),
                ],
            )
            .await,
        );
        assert_access_token(&verifier, &tokens, "alice").await;
        let next = tokens["refresh_token"].as_str().unwrap().to_owned();
        assert!(!chain.contains(&next), "a refresh token is not reused");
        chain.push(next);
    }
    // The three that were presented, in order; the fourth is still unspent.
    assert_eq!(issuer.refresh_tokens_accepted(), chain[..3]);
    assert_eq!(issuer.refresh_reuse_attempts(), 0);

    let reused = post(
        &issuer,
        "/token",
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &chain[0]),
            ("client_id", "axon-test-app"),
        ],
    )
    .await;
    assert_eq!(refused(&reused), "invalid_grant");
    assert_eq!(issuer.refresh_reuse_attempts(), 1);
    assert_eq!(issuer.refresh_tokens_accepted(), chain[..3]);

    // A token that was never issued is refused too, but it is not a reuse.
    let unknown = post(
        &issuer,
        "/token",
        &[("grant_type", "refresh_token"), ("refresh_token", "nope")],
    )
    .await;
    assert_eq!(refused(&unknown), "invalid_grant");
    assert_eq!(issuer.refresh_reuse_attempts(), 1);
}
