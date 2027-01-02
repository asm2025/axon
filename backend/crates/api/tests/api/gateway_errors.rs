//! Gateway error envelopes: every failure on `/v1/*` carries the problem fields and the format's
//! own `error` object.

use std::time::Duration;

use axon_api::ApiError;
use axon_api::testkit::{TestApp, TestOptions, TestResponse, with_outer_layers};
use axon_auth::testkit::capture_logs;
use axon_config::RateLimitSettings;
use axon_core::Clock as _;
use axon_core::gateway::{Content, MissingCapability};
use axon_core::wire::ErrorCode;
use axon_router::{AttemptReason, RouteError, StepAttempt};
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::routing::post;
use serde_json::Value;
use sqlx::PgPool;

use crate::support::{active_user, gateway_token, limit, send, start, with_headers};

const ORIGIN: &str = "https://web.test";

fn header<'a>(response: &'a TestResponse, name: &str) -> Option<&'a str> {
    response
        .headers
        .get(name)
        .and_then(|value| value.to_str().ok())
}

fn answer_header<'a>(answer: &'a crate::support::Answer, name: &str) -> Option<&'a str> {
    answer.header(name)
}

/// The members of an `OpenAI` `error` object, checked against the expected values.
fn assert_openai_envelope(
    response: &TestResponse,
    status: u16,
    code: &str,
    message: &str,
    error_type: &str,
    error_code: &str,
) {
    assert_eq!(response.status.as_u16(), status, "{:?}", response.body);
    assert_eq!(response.body["status"], status);
    assert_eq!(response.body["code"], code);
    assert_eq!(response.body["type"], format!("urn:axon:problem:{code}"));
    assert!(response.body["title"].is_string(), "{:?}", response.body);
    assert!(
        response.body["error"].is_object(),
        "no error object in {:?}",
        response.body
    );
    let error = &response.body["error"];
    assert_eq!(error["message"], message);
    assert_eq!(error["type"], error_type);
    assert_eq!(error["code"], error_code);
    assert!(error.get("param").is_some(), "{error}");
    assert!(error["param"].is_null(), "{error}");
    assert!(response.body["request_id"].is_string());
    assert_eq!(
        header(response, "x-request-id"),
        response.body["request_id"].as_str()
    );
}

fn assert_anthropic_envelope(
    response: &TestResponse,
    status: u16,
    code: &str,
    message: &str,
    error_type: &str,
) {
    assert_eq!(response.status.as_u16(), status, "{:?}", response.body);
    assert_eq!(response.body["status"], status);
    assert_eq!(response.body["code"], code);
    assert_eq!(response.body["type"], "error");
    assert!(response.body["title"].is_string(), "{:?}", response.body);
    assert!(
        response.body["error"].is_object(),
        "no error object in {:?}",
        response.body
    );
    let error = &response.body["error"];
    let fields = error.as_object().map_or(0, serde_json::Map::len);
    assert_eq!(fields, 2, "{error}");
    assert_eq!(error["type"], error_type);
    let starts = error["message"]
        .as_str()
        .is_some_and(|text| text.starts_with(message));
    assert!(
        starts,
        "{:?} does not start with {message:?}",
        error["message"]
    );
    assert!(response.body["request_id"].is_string());
}

async fn get(app: &TestApp, path: &str, headers: &[(&str, &str)]) -> TestResponse {
    app.call_from(crate::auth::loopback(), with_headers("GET", path, headers))
        .await
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn gateway_pre_handler_errors_carry_format_envelopes(pool: PgPool) {
    let mut app = start(pool.clone(), TestOptions::default()).await;
    let (alice, jwt) = active_user(&app, "alice").await;
    let gateway = gateway_token(&app, &alice).await;
    let missing_team = "0190e8a0-0000-7000-8000-000000000abc";

    // 401: no credential, OpenAI envelope.
    let answer = app.call(Method::GET, "/v1/models", None, None).await;
    assert_openai_envelope(
        &answer,
        401,
        "unauthenticated",
        "Unauthenticated",
        "authentication_error",
        "unauthenticated",
    );
    assert_eq!(
        header(&answer, "x-request-id"),
        answer.body["request_id"].as_str()
    );

    // Invalid credentials, in both formats, carry the envelope too.
    for headers in [
        vec![("authorization", "Bearer not-a-valid-token")],
        vec![("x-api-key", "not-a-valid-key")],
    ] {
        let answer = get(&app, "/v1/models", &headers).await;
        assert_openai_envelope(
            &answer,
            401,
            "unauthenticated",
            "Unauthenticated",
            "authentication_error",
            "unauthenticated",
        );
    }
    let answer = get(
        &app,
        "/v1/models",
        &[
            ("x-api-key", "not-a-valid-key"),
            ("anthropic-version", "2023-06-01"),
        ],
    )
    .await;
    assert_anthropic_envelope(
        &answer,
        401,
        "unauthenticated",
        "Unauthenticated",
        "authentication_error",
    );

    // 400 header_not_allowed: a gateway token with X-Axon-Owner.
    let answer = get(
        &app,
        "/v1/models",
        &[
            ("x-api-key", &gateway),
            ("x-axon-owner", missing_team),
            ("origin", ORIGIN),
        ],
    )
    .await;
    assert_openai_envelope(
        &answer,
        400,
        "header_not_allowed",
        "Header not allowed",
        "invalid_request_error",
        "header_not_allowed",
    );
    assert_eq!(header(&answer, "access-control-allow-origin"), Some(ORIGIN));
    let exposed = header(&answer, "access-control-expose-headers").unwrap_or_default();
    assert!(exposed.contains("x-gateway-provider"), "{exposed}");
    assert!(exposed.contains("x-should-retry"), "{exposed}");

    // 404: an X-Axon-Owner team the user is not a member of, OpenAI envelope.
    let bearer = format!("Bearer {jwt}");
    let answer = get(
        &app,
        "/v1/models",
        &[("authorization", &bearer), ("x-axon-owner", missing_team)],
    )
    .await;
    assert_openai_envelope(
        &answer,
        404,
        "not_found",
        "Not found",
        "invalid_request_error",
        "not_found",
    );

    // The same 404 with anthropic-version: Anthropic envelope.
    let answer = get(
        &app,
        "/v1/models",
        &[
            ("authorization", &bearer),
            ("x-axon-owner", missing_team),
            ("anthropic-version", "2023-06-01"),
            ("origin", ORIGIN),
        ],
    )
    .await;
    assert_anthropic_envelope(&answer, 404, "not_found", "Not found", "not_found_error");
    assert_eq!(header(&answer, "access-control-allow-origin"), Some(ORIGIN));

    // 429 rate_limited: a second app with a user limit of two requests at once (the sign-in
    // charged the first, the first models call the second).
    app.stop_listener().await;
    drop(app);
    let high = limit(1_000_000, 1_000_000);
    let options = TestOptions {
        rate_limit: RateLimitSettings {
            ip: high.clone(),
            provisioning: high.clone(),
            user: limit(1, 2),
        },
        ..TestOptions::default()
    };
    let mut app = start(pool.clone(), options).await;
    let (_alice, jwt) = active_user(&app, "alice").await;
    let bearer = format!("Bearer {jwt}");
    let first = get(&app, "/v1/models", &[("authorization", &bearer)]).await;
    assert_eq!(first.status, StatusCode::OK, "{:?}", first.body);
    let answer = get(&app, "/v1/models", &[("authorization", &bearer)]).await;
    assert_openai_envelope(
        &answer,
        429,
        "rate_limited",
        "Too many requests",
        "rate_limit_error",
        "rate_limited",
    );
    assert!(header(&answer, "retry-after").is_some());

    // 413 payload_too_large carries the OpenAI envelope, the request id and CORS headers.
    app.stop_listener().await;
    drop(app);
    let options = TestOptions {
        max_body_bytes: Some(256),
        ..TestOptions::default()
    };
    let app = start(pool, options).await;
    let (_alice, jwt) = active_user(&app, "alice").await;
    let oversized = serde_json::json!({
        "model": "groq/m1",
        "messages": [{ "role": "user", "content": "x".repeat(2000) }]
    });
    let request = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("authorization", format!("Bearer {jwt}"))
        .header("content-type", "application/json")
        .header("origin", ORIGIN)
        .header("x-request-id", "id-413")
        .body(Body::from(oversized.to_string()))
        .unwrap();
    let answer = app.call_from(crate::auth::loopback(), request).await;
    assert_eq!(answer.status, 413, "{:?}", answer.body);
    assert_eq!(answer.body["code"], "payload_too_large");
    assert_eq!(answer.body["error"]["code"], "payload_too_large");
    assert_eq!(answer.body["error"]["type"], "invalid_request_error");
    assert_eq!(answer.body["error"]["message"], "Payload too large");
    assert_eq!(header(&answer, "x-request-id"), Some("id-413"));
    assert_eq!(answer.body["request_id"], "id-413");
    assert_eq!(header(&answer, "access-control-allow-origin"), Some(ORIGIN));
}

/// A router that answers `error` on the `OpenAI` and Anthropic front doors, under the outer layers.
fn error_router(error: ApiError) -> Router {
    let openai = error.clone();
    with_outer_layers(
        Router::new()
            .route(
                "/v1/chat/completions",
                post(move || std::future::ready(openai.clone())),
            )
            .route(
                "/v1/messages",
                post(move || std::future::ready(error.clone())),
            ),
    )
}

async fn post_to(router: &Router, path: &str) -> crate::support::Answer {
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header("x-request-id", "test-request")
        .body(Body::empty())
        .unwrap();
    send(router, request).await
}

fn error_object(body: &Value) -> &Value {
    &body["error"]
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "covers the whole RouteError table in one place"
)]
async fn route_error_mapping_covers_answer_too_large_and_web_search_hint() {
    // AnswerTooLarge: 502 provider_failed with x-should-retry: false.
    let router = error_router(RouteError::AnswerTooLarge.into());
    let answer = post_to(&router, "/v1/chat/completions").await;
    assert_eq!(answer.status, 502);
    let body = answer.json();
    assert_eq!(body["code"], "provider_failed");
    assert_eq!(
        body["detail"],
        "the provider answer exceeded the size limit"
    );
    assert_eq!(error_object(&body)["type"], "server_error");
    assert_eq!(error_object(&body)["code"], "provider_failed");
    assert_eq!(
        error_object(&body)["message"],
        "the provider answer exceeded the size limit"
    );
    assert_eq!(answer_header(&answer, "x-should-retry"), Some("false"));
    assert_eq!(answer_header(&answer, "retry-after"), None);

    // CapabilityUnsupported(HostedTool("web_search")): 422 with the Codex hint.
    let router = error_router(
        RouteError::CapabilityUnsupported {
            capability: MissingCapability::HostedTool("web_search".to_owned()),
        }
        .into(),
    );
    let answer = post_to(&router, "/v1/chat/completions").await;
    assert_eq!(answer.status, 422);
    let body = answer.json();
    assert_eq!(body["code"], "capability_unsupported");
    assert_eq!(body["capability"], "web_search");
    let detail = body["detail"].as_str().unwrap();
    assert!(detail.contains("web_search = \"disabled\""), "{detail}");
    assert_eq!(error_object(&body)["type"], "invalid_request_error");
    assert_eq!(error_object(&body)["code"], "capability_unsupported");
    assert_eq!(error_object(&body)["message"], detail);

    // ContextLengthExceeded: 400 in OpenAI, and the Anthropic message prefix.
    let router = error_router(RouteError::ContextLengthExceeded.into());
    let answer = post_to(&router, "/v1/chat/completions").await;
    assert_eq!(answer.status, 400);
    let body = answer.json();
    assert_eq!(body["code"], "context_length_exceeded");
    assert_eq!(error_object(&body)["type"], "invalid_request_error");
    assert_eq!(error_object(&body)["code"], "context_length_exceeded");
    let answer = post_to(&router, "/v1/messages").await;
    assert_eq!(answer.status, 400);
    let body = answer.json();
    assert_eq!(body["type"], "error");
    assert_eq!(body["code"], "context_length_exceeded");
    assert_eq!(error_object(&body)["type"], "invalid_request_error");
    let message = error_object(&body)["message"].as_str().unwrap();
    assert!(message.starts_with("prompt is too long"), "{message}");

    // QuotaExceeded: OpenAI insufficient_quota, Anthropic rate_limit_error, retry headers.
    let now = axon_core::SystemClock.now();
    let quota = ApiError::new(ErrorCode::QuotaExceeded)
        .with_resets_at(now + time::Duration::seconds(90), now);
    let router = error_router(quota);
    let answer = post_to(&router, "/v1/chat/completions").await;
    assert_eq!(answer.status, 429);
    let body = answer.json();
    assert_eq!(body["code"], "quota_exceeded");
    assert_eq!(error_object(&body)["type"], "insufficient_quota");
    assert_eq!(error_object(&body)["code"], "insufficient_quota");
    assert_eq!(answer_header(&answer, "x-should-retry"), Some("false"));
    assert_eq!(answer_header(&answer, "retry-after"), Some("90"));
    let answer = post_to(&router, "/v1/messages").await;
    let body = answer.json();
    assert_eq!(error_object(&body)["type"], "rate_limit_error");
    assert_eq!(answer_header(&answer, "x-should-retry"), Some("false"));

    // NoCapableProvider: a passing reason carries Retry-After; a lasting one does not and is not
    // retried.
    let attempt = StepAttempt {
        provider_id: "groq".to_owned(),
        model_id: "m1".to_owned(),
        tried: true,
        reason: AttemptReason::RateLimited,
        retry_after: Some(Duration::from_secs(3)),
    };
    let passing = RouteError::NoCapableProvider {
        attempts: vec![attempt.clone()],
        retry_after: Some(Duration::from_secs(3)),
        should_retry: true,
    };
    let router = error_router(passing.into());
    let answer = post_to(&router, "/v1/chat/completions").await;
    assert_eq!(answer.status, 503);
    let body = answer.json();
    assert_eq!(body["code"], "no_capable_provider");
    assert_eq!(body["attempts"][0]["provider_id"], "groq");
    assert_eq!(body["attempts"][0]["model_id"], "m1");
    assert_eq!(body["attempts"][0]["tried"], true);
    assert_eq!(body["attempts"][0]["reason"], "rate_limited");
    assert_eq!(error_object(&body)["type"], "server_error");
    assert_eq!(answer_header(&answer, "retry-after"), Some("3"));
    assert_eq!(answer_header(&answer, "x-should-retry"), None);

    let lasting = RouteError::NoCapableProvider {
        attempts: vec![StepAttempt {
            reason: AttemptReason::NoKey,
            ..attempt
        }],
        retry_after: None,
        should_retry: false,
    };
    let router = error_router(lasting.into());
    let answer = post_to(&router, "/v1/messages").await;
    assert_eq!(answer.status, 503);
    let body = answer.json();
    assert_eq!(body["code"], "no_capable_provider");
    assert_eq!(body["attempts"][0]["reason"], "no_key");
    assert_eq!(error_object(&body)["type"], "overloaded_error");
    assert_eq!(answer_header(&answer, "retry-after"), None);
    assert_eq!(answer_header(&answer, "x-should-retry"), Some("false"));

    // InvalidEffort: 422 validation_failed with the parameter name and the fixed detail.
    let router = error_router(RouteError::InvalidEffort.into());
    let answer = post_to(&router, "/v1/chat/completions").await;
    assert_eq!(answer.status, 422);
    let body = answer.json();
    assert_eq!(body["code"], "validation_failed");
    assert_eq!(error_object(&body)["param"], "reasoning_effort");
    let detail = body["detail"].as_str().unwrap();
    for level in ["none", "minimal", "low", "medium", "high", "xhigh", "max"] {
        assert!(detail.contains(level), "{detail}");
    }
    assert!(detail.contains("defined on the key"), "{detail}");

    // ModelNotFound: 404 with the OpenAI and Anthropic types of the table.
    let router = error_router(RouteError::ModelNotFound.into());
    let answer = post_to(&router, "/v1/chat/completions").await;
    assert_eq!(answer.status, 404);
    let body = answer.json();
    assert_eq!(body["code"], "model_not_found");
    assert_eq!(error_object(&body)["type"], "invalid_request_error");
    assert_eq!(error_object(&body)["code"], "model_not_found");
    let answer = post_to(&router, "/v1/messages").await;
    let body = answer.json();
    assert_eq!(error_object(&body)["type"], "not_found_error");
}

#[tokio::test]
async fn provider_rejected_redacts_secrets_and_truncates() {
    let (buffer, _guard) = capture_logs();
    let sentinel = "axk_live_secret_0123456789";
    let message = format!(
        "bad request {sentinel} sk-proj-abc123 gsk_xyz789 Bearer bearer-secret api_key=qv key=kvv token=tv access_token=longname SECRET_KEY=skv api_key=\"dquoted\" token='squoted' Bearer \"bquoted\" key=\\\"escquoted\\\" token=\"two words\" Bearer base+sixty/four==\r\n\tsecond line"
    );
    let error = ApiError::from(RouteError::ProviderRejected {
        message: Content::new(message.clone()),
    });
    let router = error_router(error);
    let answer = post_to(&router, "/v1/chat/completions").await;
    assert_eq!(answer.status, 400);
    let body = answer.json();
    assert_eq!(body["code"], "provider_rejected");
    let detail = body["detail"].as_str().unwrap();
    let rendered = body.to_string();
    for secret in [
        sentinel,
        "sk-proj-abc123",
        "gsk_xyz789",
        "bearer-secret",
        "qv",
        "kvv",
        "tv",
        "longname",
        "skv",
        "dquoted",
        "squoted",
        "bquoted",
        "escquoted",
        "two",
        "words",
        "sixty",
        "four",
    ] {
        assert!(!rendered.contains(secret), "{secret} is in {rendered}");
    }
    assert!(detail.contains("[REDACTED]"), "{detail}");
    assert!(detail.contains("second line"), "{detail}");
    assert!(!detail.contains('\r') && !detail.contains('\n') && !detail.contains('\t'));
    assert_eq!(error_object(&body)["message"], detail);
    assert_eq!(error_object(&body)["code"], "provider_rejected");
    assert_eq!(error_object(&body)["type"], "invalid_request_error");
    let log = buffer.text();
    assert!(!log.contains(sentinel), "{log}");

    // An empty or blank provider message falls back to the fixed title.
    for empty in ["", "  \r\n  "] {
        let error = ApiError::from(RouteError::ProviderRejected {
            message: Content::new(empty),
        });
        let router = error_router(error);
        let body = post_to(&router, "/v1/chat/completions").await.json();
        assert_eq!(body["code"], "provider_rejected");
        assert!(body.get("detail").is_none(), "{empty:?}: {body}");
        assert_eq!(
            error_object(&body)["message"],
            "Provider rejected the request"
        );
    }

    // A message of exactly 512 bytes is kept whole.
    let exact = "a".repeat(512);
    let error = ApiError::from(RouteError::ProviderRejected {
        message: Content::new(exact.clone()),
    });
    let router = error_router(error);
    let body = post_to(&router, "/v1/chat/completions").await.json();
    assert_eq!(body["detail"], exact);

    // Longer messages are cut on a character boundary to 512 bytes and end with "...".
    let oversized = format!("{}é{} sk-late-secret", "a".repeat(511), "b".repeat(20));
    let error = ApiError::from(RouteError::ProviderRejected {
        message: Content::new(oversized),
    });
    let router = error_router(error);
    let body = post_to(&router, "/v1/chat/completions").await.json();
    let detail = body["detail"].as_str().unwrap();
    assert!(detail.ends_with("..."), "{detail}");
    assert!(detail.len() <= 515, "{}", detail.len());
    assert!(!detail.contains("sk-late-secret"), "{detail}");

    let wide = "é".repeat(400);
    let error = ApiError::from(RouteError::ProviderRejected {
        message: Content::new(wide),
    });
    let router = error_router(error);
    let body = post_to(&router, "/v1/chat/completions").await.json();
    let detail = body["detail"].as_str().unwrap();
    assert!(detail.ends_with("..."), "{detail}");
    assert!(detail.len() <= 515, "{}", detail.len());
}
