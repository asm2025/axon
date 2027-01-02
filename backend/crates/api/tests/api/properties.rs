//! Property tests of the auth path through the router: hostile credentials never panic, always
//! answer one problem shape per input class and cell, and provision nobody.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr};

use axon_api::testkit::{LOCAL_KEY, TestApp, TestOptions, TestResponse};
use axon_core::wire::Problem;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Request, StatusCode};
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::string::string_regex;
use proptest::test_runner::{Config as ProptestConfig, RngAlgorithm, TestRng, TestRunner};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::auth::{api_key_options, loopback};
use crate::support::start;

const CASES: usize = 64;
const WWW_AUTHENTICATE: &str = r#"Bearer error="invalid_token""#;
const ME: &str = "/api/v1/me";
const WHOAMI: &str = "/v1/testkit/whoami";
const PROBLEM_FIELDS: [&str; 7] = [
    "type",
    "title",
    "status",
    "code",
    "request_id",
    "detail",
    "teams",
];

fn draw<S: Strategy>(runner: &mut TestRunner, strategy: &S) -> S::Value {
    strategy.new_tree(runner).unwrap().current()
}

fn peer(index: usize) -> IpAddr {
    let IpAddr::V4(base) = loopback() else {
        unreachable!("the test loopback address is IPv4");
    };
    let octets = base.octets();
    let n = usize::from(u16::from_be_bytes([octets[2], octets[3]])) + index;
    let n = u16::try_from(n).unwrap();
    let [high, low] = n.to_be_bytes();
    IpAddr::V4(Ipv4Addr::new(octets[0], octets[1], high, low))
}

fn bearer_request(path: &str, token: &str) -> Request<Body> {
    let value = format!("Bearer {token}");
    raw_request(
        path,
        Some(HeaderValue::from_bytes(value.as_bytes()).unwrap()),
    )
}

fn raw_request(path: &str, authorization: Option<HeaderValue>) -> Request<Body> {
    let mut request = Request::builder()
        .method("GET")
        .uri(path)
        .body(Body::empty())
        .unwrap();
    if let Some(value) = authorization {
        request.headers_mut().insert("authorization", value);
    }
    request
}

async fn counts(app: &TestApp) -> (i64, i64) {
    let users: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    let owners: i64 = sqlx::query_scalar("SELECT count(*) FROM owners")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    (users, owners)
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).map(|value| value.to_str().unwrap())
}

fn problem_of(label: &str, response: &TestResponse, gateway: bool) -> Problem {
    assert_eq!(
        header(&response.headers, "content-type"),
        Some("application/problem+json"),
        "{label}"
    );
    let body = response.body.as_object();
    assert!(body.is_some(), "{label}: body is not an object");
    let body = body.unwrap();
    for key in body.keys() {
        let allowed = PROBLEM_FIELDS.contains(&key.as_str()) || (gateway && key == "error");
        assert!(allowed, "{label}: unexpected body field {key:?}");
    }
    if gateway {
        assert!(
            body.get("error").is_some_and(serde_json::Value::is_object),
            "{label}: no error object"
        );
    } else {
        assert!(
            body.get("error").is_none(),
            "{label}: unexpected error object"
        );
    }
    let problem: Problem = serde_json::from_value(response.body.clone()).unwrap();
    assert_eq!(problem.status, response.status.as_u16(), "{label}");
    assert!(problem.request_id.is_some(), "{label}: no request_id");
    assert_eq!(
        header(&response.headers, "x-request-id"),
        problem.request_id.as_deref(),
        "{label}"
    );
    problem
}

/// Checks "the same error shape" across `answers` and names the first diverging input.
fn assert_one_shape(answers: &[(String, TestResponse)], gateway: bool) {
    let (first_label, first) = answers.first().unwrap();
    let first_problem = problem_of(first_label, first, gateway);
    let first_error = first.body.get("error").cloned();
    let first_challenge = header(&first.headers, "www-authenticate");
    let mut request_ids = HashSet::new();

    for (label, response) in answers {
        let problem = problem_of(label, response, gateway);
        assert_eq!(
            response.status, first.status,
            "{label}: status differs from {first_label}"
        );
        assert_eq!(
            problem.kind, first_problem.kind,
            "{label}: type differs from {first_label}"
        );
        assert_eq!(
            problem.title, first_problem.title,
            "{label}: title differs from {first_label}"
        );
        assert_eq!(
            problem.status, first_problem.status,
            "{label}: body status differs from {first_label}"
        );
        assert_eq!(
            problem.code, first_problem.code,
            "{label}: code differs from {first_label}"
        );
        assert_eq!(
            problem.detail, first_problem.detail,
            "{label}: detail differs from {first_label}"
        );
        assert_eq!(
            problem.teams, first_problem.teams,
            "{label}: teams differ from {first_label}"
        );
        assert_eq!(
            response.body.get("error"),
            first_error.as_ref(),
            "{label}: error differs from {first_label}"
        );
        if response.status == StatusCode::UNAUTHORIZED {
            assert_eq!(
                header(&response.headers, "www-authenticate"),
                first_challenge,
                "{label}: WWW-Authenticate differs from {first_label}"
            );
        }
        let request_id = problem.request_id.clone().unwrap();
        assert!(
            request_ids.insert(request_id.clone()),
            "{label}: request_id {request_id:?} was reused"
        );
    }
}

fn assert_problem(
    answers: &[(String, TestResponse)],
    expected_status: StatusCode,
    expected_code: &str,
    gateway: bool,
) {
    assert_one_shape(answers, gateway);
    for (label, response) in answers {
        assert_eq!(response.status, expected_status, "{label}");
        assert_eq!(response.body["code"], expected_code, "{label}");
        if expected_status == StatusCode::UNAUTHORIZED {
            assert_eq!(
                header(&response.headers, "www-authenticate"),
                Some(WWW_AUTHENTICATE),
                "{label}"
            );
        }
    }
}

fn small_string() -> BoxedStrategy<String> {
    string_regex(".{0,64}").unwrap().boxed()
}

fn json_value() -> BoxedStrategy<Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        small_string().prop_map(Value::String),
    ]
    .boxed();
    leaf.prop_recursive(3, 32, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            prop::collection::hash_map(small_string(), inner, 0..4)
                .prop_map(|map| Value::Object(map.into_iter().collect())),
        ]
    })
    .boxed()
}

fn base64url(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map_or(0, u32::from);
        let b2 = chunk.get(2).copied().map_or(0, u32::from);
        let n = (b0 << 16) | (b1 << 8) | b2;
        text.push(char::from(TABLE[((n >> 18) & 63) as usize]));
        text.push(char::from(TABLE[((n >> 12) & 63) as usize]));
        if chunk.len() > 1 {
            text.push(char::from(TABLE[((n >> 6) & 63) as usize]));
        }
        if chunk.len() > 2 {
            text.push(char::from(TABLE[(n & 63) as usize]));
        }
    }
    text
}

fn visible_ascii_tokens() -> BoxedStrategy<String> {
    prop::collection::vec(0x21u8..=0x7e, 0..=16_384)
        .prop_map(|bytes| String::from_utf8(bytes).unwrap())
        .prop_filter("not a gateway prefix", |token| !token.starts_with("axk_"))
        .boxed()
}

fn three_segments() -> BoxedStrategy<String> {
    let bytes = prop::collection::vec(any::<u8>(), 0..=4096).boxed();
    (bytes.clone(), bytes.clone(), bytes)
        .prop_map(|(first, second, third)| {
            format!(
                "{}.{}.{}",
                base64url(&first),
                base64url(&second),
                base64url(&third)
            )
        })
        .boxed()
}

fn hostile_header_tokens() -> BoxedStrategy<String> {
    let alg = prop_oneof![
        Just("none".to_owned()),
        Just("HS256".to_owned()),
        Just("hs256".to_owned()),
        Just("RS256".to_owned()),
        Just("ES256".to_owned()),
        Just("PS256".to_owned()),
        Just(String::new()),
    ]
    .boxed();
    let kid = prop_oneof![
        Just(String::new()),
        Just("rsa-1".to_owned()),
        string_regex(".{0,4096}").unwrap().boxed(),
    ]
    .boxed();
    let signature = prop::collection::vec(any::<u8>(), 0..=256)
        .prop_map(|bytes| base64url(&bytes))
        .boxed();
    (alg, kid, json_value(), signature)
        .prop_map(|(alg, kid, payload, signature)| {
            let header = json!({ "alg": alg, "kid": kid, "typ": "JWT" });
            format!(
                "{}.{}.{}",
                base64url(header.to_string().as_bytes()),
                base64url(payload.to_string().as_bytes()),
                signature
            )
        })
        .boxed()
}

fn huge_header_tokens() -> BoxedStrategy<String> {
    let pad = prop::collection::vec(b'a'..=b'z', 16_000..=16_384)
        .prop_map(|bytes| String::from_utf8(bytes).unwrap());
    let alg = prop_oneof![Just("RS256"), Just("ES256"), Just("none")];
    (alg, pad)
        .prop_map(|(alg, pad)| {
            let header = json!({ "alg": alg, "kid": "rsa-1", "typ": "JWT", "pad": pad });
            format!(
                "{}.{}.{}",
                base64url(header.to_string().as_bytes()),
                base64url(b"{}"),
                base64url(b"signature")
            )
        })
        .boxed()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn hostile_bearers_share_one_answer(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let jwks_before = app.issuer.jwks_requests();
    let before = counts(&app).await;
    let mut runner = TestRunner::new_with_rng(
        ProptestConfig::default(),
        TestRng::deterministic_rng(RngAlgorithm::ChaCha),
    );
    let mut answers = Vec::new();
    let mut index = 0usize;

    for strategy in [
        visible_ascii_tokens(),
        three_segments(),
        hostile_header_tokens(),
        huge_header_tokens(),
    ] {
        for _ in 0..CASES {
            let token = draw(&mut runner, &strategy);
            let label = format!("hostile bearer {token:?}");
            let answer = app.call_from(peer(index), bearer_request(ME, &token)).await;
            index += 1;
            answers.push((label, answer));
        }
    }

    let audience = string_regex(".{1,64}")
        .unwrap()
        .prop_filter("not the test audience", |audience| audience != "axon-test")
        .boxed();
    for _ in 0..CASES {
        let aud = draw(&mut runner, &audience);
        let token = app
            .issuer
            .token("alice")
            .audience(json!(aud))
            .sign()
            .unwrap();
        let label = format!("another audience {token:?}");
        let answer = app.call_from(peer(index), bearer_request(ME, &token)).await;
        index += 1;
        answers.push((label, answer));
    }

    let unknown_kid = string_regex(".{0,4096}")
        .unwrap()
        .prop_filter("not a held kid", |kid| {
            !kid.is_empty() && kid != "rsa-1" && kid != "ec-1"
        })
        .boxed();
    for _ in 0..CASES {
        let kid = draw(&mut runner, &unknown_kid);
        let token = app.issuer.token("alice").kid(Some(&kid)).sign().unwrap();
        let label = format!("unknown kid {token:?}");
        let answer = app.call_from(peer(index), bearer_request(ME, &token)).await;
        index += 1;
        answers.push((label, answer));
    }

    let nonce = small_string();
    for _ in 0..CASES {
        let nonce = json!(draw(&mut runner, &nonce));
        let alice = app
            .issuer
            .token("alice")
            .claim("nonce", nonce.clone())
            .sign()
            .unwrap();
        let bob = app
            .issuer
            .token("bob")
            .claim("nonce", nonce)
            .sign()
            .unwrap();
        let alice_parts: Vec<_> = alice.split('.').collect();
        let bob_parts: Vec<_> = bob.split('.').collect();
        let forged = format!("{}.{}.{}", alice_parts[0], alice_parts[1], bob_parts[2]);
        let label = format!("another signature {forged:?}");
        let answer = app
            .call_from(peer(index), bearer_request(ME, &forged))
            .await;
        index += 1;
        answers.push((label, answer));
    }

    assert_problem(&answers, StatusCode::UNAUTHORIZED, "unauthenticated", false);
    assert_eq!(app.issuer.jwks_requests(), jwks_before);
    assert_eq!(counts(&app).await, before);
}

fn near_gateway_tokens(runner: &mut TestRunner) -> Vec<(String, String)> {
    let short = string_regex("[A-Za-z0-9]{0,42}")
        .unwrap()
        .prop_map(|body| format!("axk_{body}"))
        .boxed();
    let long = string_regex("[A-Za-z0-9]{44,60}")
        .unwrap()
        .prop_map(|body| format!("axk_{body}"))
        .boxed();
    let punctuation = b"!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";
    let one_other = (0usize..43, prop::sample::select(punctuation.to_vec()))
        .prop_map(|(position, byte)| {
            let mut body = vec![b'A'; 43];
            body[position] = byte;
            format!("axk_{}", String::from_utf8(body).unwrap())
        })
        .boxed();
    let non_ascii_letters =
        prop::sample::select(vec!['é', 'Ö', 'ß', 'Ω', 'Ж', 'あ', '中', 'ñ', 'ü'])
            .prop_map(|letter| format!("axk_{}", letter.to_string().repeat(43)))
            .boxed();
    let well_formed = string_regex("[A-Za-z0-9]{43}")
        .unwrap()
        .prop_map(|body| format!("axk_{body}"))
        .prop_filter("unknown token", |token| token != LOCAL_KEY)
        .boxed();

    let strategies: [(&str, BoxedStrategy<String>); 5] = [
        ("short", short),
        ("long", long),
        ("one punctuation", one_other),
        ("non-ASCII letters", non_ascii_letters),
        ("well formed", well_formed),
    ];
    let mut tokens = Vec::with_capacity(strategies.len() * CASES);
    for (name, strategy) in strategies {
        for _ in 0..CASES {
            let token = draw(runner, &strategy);
            tokens.push((format!("{name}: {token:?}"), token));
        }
    }
    tokens
}

async fn check_near_gateway_cell(
    app: &TestApp,
    cell: &str,
    path: &str,
    expected_status: StatusCode,
    expected_code: &str,
    runner: &mut TestRunner,
    index: &mut usize,
) {
    let tokens = near_gateway_tokens(runner);
    let mut answers = Vec::with_capacity(tokens.len());
    for (label, token) in tokens {
        let answer = app
            .call_from(peer(*index), bearer_request(path, &token))
            .await;
        *index += 1;
        answers.push((format!("{cell} {label}"), answer));
    }
    assert_problem(
        &answers,
        expected_status,
        expected_code,
        path.starts_with("/v1/"),
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn near_gateway_tokens_share_one_answer(pool: PgPool) {
    let mut runner = TestRunner::new_with_rng(
        ProptestConfig::default(),
        TestRng::deterministic_rng(RngAlgorithm::ChaCha),
    );
    let mut index = 0usize;

    let mut app = start(pool.clone(), TestOptions::default()).await;
    let before = counts(&app).await;
    check_near_gateway_cell(
        &app,
        "oidc /api/v1/me",
        ME,
        StatusCode::FORBIDDEN,
        "gateway_token_not_allowed",
        &mut runner,
        &mut index,
    )
    .await;
    check_near_gateway_cell(
        &app,
        "oidc /v1/testkit/whoami",
        WHOAMI,
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
        &mut runner,
        &mut index,
    )
    .await;
    assert_eq!(counts(&app).await, before);
    app.stop_listener().await;
    drop(app);

    let app = start(pool, api_key_options()).await;
    let before = counts(&app).await;
    check_near_gateway_cell(
        &app,
        "api_key /api/v1/me",
        ME,
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
        &mut runner,
        &mut index,
    )
    .await;
    check_near_gateway_cell(
        &app,
        "api_key /v1/testkit/whoami",
        WHOAMI,
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
        &mut runner,
        &mut index,
    )
    .await;
    assert_eq!(counts(&app).await, before);
}

fn obs_text_values() -> BoxedStrategy<HeaderValue> {
    prop_oneof![
        prop::collection::vec(0x80u8..=0xff, 1..=64)
            .prop_map(|bytes| HeaderValue::from_bytes(&bytes).unwrap()),
        prop::collection::vec(0x80u8..=0xff, 1..=64).prop_map(|bytes| {
            let mut value = b"Bearer ".to_vec();
            value.extend(bytes);
            HeaderValue::from_bytes(&value).unwrap()
        }),
    ]
    .boxed()
}

fn basic_values() -> BoxedStrategy<HeaderValue> {
    string_regex("[A-Za-z0-9+/=]{1,32}")
        .unwrap()
        .prop_map(|credential| HeaderValue::from_str(&format!("Basic {credential}")).unwrap())
        .boxed()
}

fn lowercase_bearer_values() -> BoxedStrategy<HeaderValue> {
    string_regex("[A-Za-z0-9]{1,32}")
        .unwrap()
        .prop_map(|token| HeaderValue::from_str(&format!("bearer {token}")).unwrap())
        .boxed()
}

fn bearer_without_token_values() -> BoxedStrategy<HeaderValue> {
    Just(HeaderValue::from_static("Bearer")).boxed()
}

fn bearer_with_spaces_values() -> BoxedStrategy<HeaderValue> {
    (1usize..=8)
        .prop_map(|spaces| HeaderValue::from_str(&format!("Bearer{}", " ".repeat(spaces))).unwrap())
        .boxed()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn odd_authorization_values_share_one_answer(pool: PgPool) {
    let app = start(pool, TestOptions::default()).await;
    let before = counts(&app).await;
    let mut runner = TestRunner::new_with_rng(
        ProptestConfig::default(),
        TestRng::deterministic_rng(RngAlgorithm::ChaCha),
    );
    let mut answers = Vec::new();
    let mut index = 0usize;

    let classes: [(&str, BoxedStrategy<HeaderValue>); 5] = [
        ("obs-text", obs_text_values()),
        ("Basic", basic_values()),
        ("lowercase bearer", lowercase_bearer_values()),
        ("Bearer without token", bearer_without_token_values()),
        ("Bearer with spaces", bearer_with_spaces_values()),
    ];
    for (name, strategy) in classes {
        for _ in 0..CASES {
            let value = draw(&mut runner, &strategy);
            let label = format!("{name} {:?}", value.as_bytes());
            let answer = app
                .call_from(peer(index), raw_request(ME, Some(value)))
                .await;
            index += 1;
            answers.push((label, answer));
        }
    }

    let missing = app.call_from(peer(index), raw_request(ME, None)).await;
    answers.push(("missing Authorization".to_owned(), missing));

    assert_problem(&answers, StatusCode::UNAUTHORIZED, "unauthenticated", false);
    assert_eq!(counts(&app).await, before);
}
