//! `POST /v1/chat/completions`: the `OpenAI` Chat front door, streaming and not.

use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use axon_api::testkit::{TestApp, TestOptions, TestResponse};
use axon_auth::testkit::capture_logs;
use axon_core::gateway::{
    Content, ContentPart, EffortChoice, EffortValue, FinishReason, GatewayRequest, ImageDetail,
    MediaSource, MessageRole, ReasoningEffort, RequestedEffort, StreamEvent, TokenUsage,
    ToolCallKind, ToolCallStartKind, ToolChoice, ToolDefinition, WireFormat,
};
use axon_core::{OwnerId, TeamId};
use axon_data::usage_events::{self, UsageOutcome};
use axon_data::users::UserRow;
use axon_router::openai_chat;
use axon_router::testkit::{CallOutcome, CallStep, FakeProvider, api_key, custom};
use axon_router::{
    BoxFuture, OpenedCredential, Provider, ProviderCall, ProviderDescriptor, ProviderError,
    ProviderModel, ProviderRegistry,
};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use bytes::Bytes;
use futures_core::Stream as FuturesStream;
use http_body_util::BodyExt as _;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt as _;

const SECRET: &str = "sk_test_secret_key_for_chat";

fn loopback_peer() -> SocketAddr {
    SocketAddr::new(IpAddr::from([127, 0, 0, 1]), 40_000)
}

fn usage(input: u64, output: u64, cached: u64) -> TokenUsage {
    TokenUsage {
        input_tokens: input,
        output_tokens: output,
        cached_input_tokens: cached,
        cache_creation_input_tokens: 0,
        reasoning_tokens: None,
        estimated: false,
    }
}

fn quick_steps() -> Vec<CallStep> {
    vec![
        ev(StreamEvent::Start {
            id: Some("chatcmpl-default".to_owned()),
            model: Some("m1".to_owned()),
        }),
        text("ok"),
        ev(StreamEvent::Usage(usage(3, 1, 0))),
        ev(StreamEvent::Finish {
            reason: FinishReason::Stop,
        }),
    ]
}

fn quick_outcome() -> CallOutcome {
    stream_outcome(quick_steps(), vec![])
}

fn stream_outcome(steps: Vec<CallStep>, dropped: Vec<&str>) -> CallOutcome {
    CallOutcome::Stream {
        steps,
        rate_limit: None,
        dropped_params: dropped.into_iter().map(str::to_owned).collect(),
    }
}

fn ev(event: StreamEvent) -> CallStep {
    CallStep::Event(Ok(event))
}

fn text(value: &str) -> CallStep {
    ev(StreamEvent::TextDelta {
        text: Content::new(value),
        opaque: None,
    })
}

struct Session {
    app: TestApp,
    user: UserRow,
    jwt: String,
    token: String,
}

fn fake_registry(groq: &Arc<FakeProvider>, custom: &Arc<FakeProvider>) -> Arc<ProviderRegistry> {
    let mut registry = ProviderRegistry::new();
    registry.register(groq.clone()).unwrap();
    registry.register(custom.clone()).unwrap();
    Arc::new(registry)
}

async fn session(
    pool: PgPool,
    registry: Arc<ProviderRegistry>,
    tweak: impl FnOnce(&mut TestOptions),
) -> Session {
    let mut options = TestOptions {
        registry: Some(registry),
        ..TestOptions::default()
    };
    tweak(&mut options);
    let app = crate::support::start(pool, options).await;
    let (user, jwt) = crate::support::active_user(&app, "alice").await;
    let token = crate::support::gateway_token(&app, &user).await;
    Session {
        app,
        user,
        jwt,
        token,
    }
}

async fn create_key(app: &TestApp, jwt: &str, body: Value) -> TestResponse {
    crate::support::call_as(app, Method::POST, "/api/v1/keys", jwt, Some(body)).await
}

/// A session with a groq and a custom key, and both fakes answering a quick success by default.
struct Setup {
    app: TestApp,
    user: UserRow,
    jwt: String,
    token: String,
    groq_key: String,
    groq: Arc<FakeProvider>,
    custom: Arc<FakeProvider>,
}

async fn setup(pool: PgPool, tweak: impl FnOnce(&mut TestOptions)) -> Setup {
    let groq = Arc::new(FakeProvider::new(api_key()));
    let custom = Arc::new(FakeProvider::new(custom()));
    groq.set_call_outcome(quick_outcome());
    custom.set_call_outcome(quick_outcome());
    let session = session(pool, fake_registry(&groq, &custom), tweak).await;
    let key = create_key(
        &session.app,
        &session.jwt,
        json!({ "provider_id": "groq", "label": "groq key", "secret": SECRET }),
    )
    .await;
    assert_eq!(key.status, 201, "{:?}", key.body);
    let groq_key = key.body["id"].as_str().unwrap().to_owned();
    let custom_key = create_key(
        &session.app,
        &session.jwt,
        json!({
            "provider_id": "custom",
            "label": "custom key",
            "config": { "base_url": "https://custom.example/v1" }
        }),
    )
    .await;
    assert_eq!(custom_key.status, 201, "{:?}", custom_key.body);
    Setup {
        app: session.app,
        user: session.user,
        jwt: session.jwt,
        token: session.token,
        groq_key,
        groq,
        custom,
    }
}

async fn create_route(
    app: &TestApp,
    jwt: &str,
    alias: &str,
    steps: &[(&str, &str)],
) -> TestResponse {
    let steps: Vec<Value> = steps
        .iter()
        .map(|(provider_id, model_id)| json!({ "provider_id": provider_id, "model_id": model_id }))
        .collect();
    crate::support::call_as(
        app,
        Method::POST,
        "/api/v1/routes",
        jwt,
        Some(json!({ "alias": alias, "steps": steps })),
    )
    .await
}

fn chat_body(model: &str) -> Value {
    json!({
        "model": model,
        "messages": [{ "role": "user", "content": "hi" }]
    })
}

async fn chat(app: &TestApp, token: &str, body: Value) -> TestResponse {
    app.call(
        Method::POST,
        "/v1/chat/completions",
        Some(token),
        Some(body),
    )
    .await
}

fn chat_request(token: &str, body: &Value) -> Request<Body> {
    chat_request_with_body(token, Body::from(body.to_string()))
}

fn chat_request_with_body(token: &str, body: Body) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body)
        .unwrap()
}

async fn chat_raw(app: &TestApp, token: &str, body: &Value) -> axum::response::Response {
    app.send_raw(loopback_peer(), chat_request(token, body))
        .await
}

async fn response_json(response: axum::response::Response) -> (StatusCode, HeaderMap, Value) {
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (parts.status, parts.headers, body)
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

fn response_header<'a>(response: &'a TestResponse, name: &str) -> Option<&'a str> {
    header(&response.headers, name)
}

/// Reads the next frame of `body` into `text`, if one arrives within three seconds.
async fn next_frame(body: &mut Body, text: &mut String) -> bool {
    match tokio::time::timeout(Duration::from_secs(3), body.frame()).await {
        Ok(Some(Ok(frame))) => {
            if let Some(data) = frame.data_ref() {
                text.push_str(std::str::from_utf8(data).unwrap());
            }
            true
        }
        Ok(Some(Err(_)) | None) | Err(_) => false,
    }
}

async fn read_until(body: &mut Body, text: &mut String, needle: &str) -> bool {
    let started = Instant::now();
    while !text.contains(needle) && started.elapsed() < Duration::from_secs(4) {
        if !next_frame(body, text).await {
            break;
        }
    }
    text.contains(needle)
}

async fn read_finished(body: &mut Body, text: &mut String, within: Duration) -> bool {
    let started = Instant::now();
    while !text.contains("[DONE]") && started.elapsed() < within {
        if !next_frame(body, text).await {
            break;
        }
    }
    text.contains("[DONE]")
}

async fn read_to_end(body: &mut Body) -> String {
    let mut text = String::new();
    while next_frame(body, &mut text).await {}
    text
}

/// The `data:` payloads of an SSE body, without the `data:` prefix.
fn data_payloads(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(|rest| rest.strip_prefix(' ').unwrap_or(rest).to_owned())
        .collect()
}

fn json_payloads(text: &str) -> Vec<Value> {
    data_payloads(text)
        .into_iter()
        .filter(|payload| payload != "[DONE]")
        .map(|payload| serde_json::from_str(&payload).unwrap())
        .collect()
}

fn has_done(text: &str) -> bool {
    data_payloads(text)
        .iter()
        .any(|payload| payload == "[DONE]")
}

fn error_payloads(text: &str) -> Vec<Value> {
    json_payloads(text)
        .into_iter()
        .filter(|value| value.get("error").is_some())
        .collect()
}

async fn usage_rows(app: &TestApp, owner: OwnerId) -> Vec<usage_events::UsageEventRow> {
    app.flush_usage().await;
    let mut connection = app.pool.acquire().await.unwrap();
    usage_events::list_for_owner(&mut connection, owner, 100)
        .await
        .unwrap()
}

fn personal(user: &UserRow) -> OwnerId {
    OwnerId::from(user.id)
}

async fn wait_for_until(condition: impl Fn() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(2) {
        if condition() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    condition()
}

/// A provider that records every normalized request and answers a quick text.
struct RecordingProvider {
    descriptor: ProviderDescriptor,
    requests: Arc<Mutex<Vec<GatewayRequest>>>,
}

impl RecordingProvider {
    fn new(descriptor: ProviderDescriptor) -> (Arc<Self>, Arc<Mutex<Vec<GatewayRequest>>>) {
        let requests = Arc::new(Mutex::new(Vec::new()));
        (
            Arc::new(Self {
                descriptor,
                requests: requests.clone(),
            }),
            requests,
        )
    }
}

impl Provider for RecordingProvider {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }

    fn call<'a>(
        &'a self,
        request: &'a GatewayRequest,
        _model: &'a str,
        _credential: &'a OpenedCredential,
        _effort: &'a EffortChoice,
    ) -> BoxFuture<'a, Result<ProviderCall, ProviderError>> {
        let request = request.clone();
        Box::pin(async move {
            self.requests.lock().unwrap().push(request);
            let stream = openai_chat::ready_stream(vec![
                StreamEvent::Start {
                    id: Some("resp-1".to_owned()),
                    model: Some("m1".to_owned()),
                },
                StreamEvent::TextDelta {
                    text: Content::new("ok"),
                    opaque: None,
                },
                StreamEvent::Usage(usage(3, 1, 0)),
                StreamEvent::Finish {
                    reason: FinishReason::Stop,
                },
            ]);
            Ok(ProviderCall {
                stream,
                rate_limit: None,
                dropped_params: Vec::new(),
            })
        })
    }

    fn check_key<'a>(
        &'a self,
        _credential: &'a OpenedCredential,
    ) -> BoxFuture<'a, Result<(), ProviderError>> {
        Box::pin(async { Ok(()) })
    }

    fn list_models<'a>(
        &'a self,
        _credential: &'a OpenedCredential,
    ) -> BoxFuture<'a, Result<Vec<ProviderModel>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

async fn recording_session(pool: PgPool) -> (Session, Arc<Mutex<Vec<GatewayRequest>>>) {
    let (provider, requests) = RecordingProvider::new(api_key());
    let mut registry = ProviderRegistry::new();
    registry.register(provider).unwrap();
    let session = session(pool, Arc::new(registry), |_| {}).await;
    let key = create_key(
        &session.app,
        &session.jwt,
        json!({ "provider_id": "groq", "label": "groq key", "secret": SECRET }),
    )
    .await;
    assert_eq!(key.status, 201, "{:?}", key.body);
    (session, requests)
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn opencode_fixtures_round_trip_through_chat_completions(pool: PgPool) {
    let (session, requests) = recording_session(pool).await;
    let route = create_route(&session.app, &session.jwt, "test-model", &[("groq", "m1")]).await;
    assert_eq!(route.status, 201, "{:?}", route.body);

    let fixtures = [
        include_str!("../fixtures/opencode/basic_chat.json"),
        include_str!("../fixtures/opencode/tool_roundtrip.json"),
        include_str!("../fixtures/opencode/multimodal_vision.json"),
    ];
    for fixture in fixtures {
        let body: Value = serde_json::from_str(fixture).unwrap();
        let answer = chat(&session.app, &session.token, body).await;
        assert_eq!(answer.status, 200, "{:?}", answer.body);
        let text = answer.body.as_str().expect("SSE text body");
        let chunks = json_payloads(text);
        assert!(!chunks.is_empty(), "{text}");
        assert!(has_done(text), "{text}");
        for chunk in &chunks {
            assert_eq!(chunk["object"], "chat.completion.chunk", "{chunk}");
            assert!(chunk["choices"].is_array(), "{chunk}");
        }
    }

    let recorded = requests.lock().unwrap().clone();
    assert_eq!(recorded.len(), 3);

    // basic_chat.json
    let basic = &recorded[0];
    assert_eq!(basic.instructions.len(), 1);
    assert_eq!(
        basic.instructions[0].text.as_str(),
        "You are a concise assistant."
    );
    assert_eq!(basic.messages.len(), 1);
    assert_eq!(basic.messages[0].role, MessageRole::User);
    assert_eq!(
        basic.messages[0].parts,
        vec![ContentPart::Text {
            text: Content::new("Say hello in one sentence."),
            cache_control: None,
            opaque: None,
        }]
    );
    assert!(basic.stream);
    assert!(basic.include_usage);
    assert_eq!(basic.max_output_tokens, Some(32_000));
    assert!(basic.reasoning.is_none());
    assert_eq!(basic.source_format, Some(WireFormat::OpenAiChat));

    // tool_roundtrip.json
    let tool = &recorded[1];
    assert_eq!(tool.instructions.len(), 1);
    assert_eq!(tool.instructions[0].text.as_str(), "You can call tools.");
    assert_eq!(tool.messages.len(), 3);
    assert_eq!(tool.messages[0].role, MessageRole::User);
    assert_eq!(tool.messages[1].role, MessageRole::Assistant);
    let parts = &tool.messages[1].parts;
    assert_eq!(parts.len(), 1);
    assert!(parts.iter().any(|part| matches!(
        part,
        ContentPart::ToolCall(call)
            if call.id == "call_read"
                && call.name == "read"
                && matches!(&call.kind, ToolCallKind::Function { arguments } if arguments.as_str() == "{\"path\":\"sample.txt\"}")
    )));
    assert_eq!(tool.messages[2].role, MessageRole::Tool);
    assert!(matches!(
        &tool.messages[2].parts[0],
        ContentPart::ToolResult(result)
            if result.tool_call_id == "call_read"
                && result.content.len() == 1
    ));
    assert_eq!(tool.tools.len(), 1);
    let ToolDefinition::Function(function) = &tool.tools[0] else {
        unreachable!("a function tool");
    };
    assert_eq!(function.name, "read");
    assert_eq!(function.parameters.as_value()["required"], json!(["path"]));
    assert_eq!(tool.tool_choice, ToolChoice::Auto);
    assert_eq!(tool.parallel_tool_calls, None);

    // multimodal_vision.json
    let vision = &recorded[2];
    assert_eq!(vision.instructions.len(), 1);
    assert_eq!(vision.messages.len(), 1);
    let parts = &vision.messages[0].parts;
    assert_eq!(parts.len(), 2);
    assert!(matches!(
        &parts[0],
        ContentPart::Text { text, .. } if text.as_str() == "What is in this image?"
    ));
    assert!(matches!(
        &parts[1],
        ContentPart::Image {
            source: MediaSource::Base64 { media_type, data },
            detail: None,
            ..
        } if media_type == "image/png" && data.as_str().starts_with("iVBORw0KGgo")
    ));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn explicit_chat_options_and_assistant_history_survive_normalization(pool: PgPool) {
    let (session, requests) = recording_session(pool).await;
    let body = json!({
        "model": "groq/m1",
        "reasoning_effort": "medium",
        "parallel_tool_calls": true,
        "messages": [
            {"role": "user", "content": [{"type": "image_url", "image_url": {
                "url": "data:image/png;base64,iVBORw0KGgo=", "detail": "high"
            }}]},
            {"role": "assistant", "reasoning_content": "inspect the image", "content": "A pixel."},
            {"role": "user", "content": "What color?"}
        ]
    });
    let answer = chat(&session.app, &session.token, body).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    let recorded = requests.lock().unwrap();
    let request = &recorded[0];
    assert_eq!(request.parallel_tool_calls, Some(true));
    assert_eq!(
        request.reasoning.as_ref().and_then(|r| r.effort.clone()),
        Some(RequestedEffort::Level(ReasoningEffort::Medium))
    );
    assert!(matches!(
        request.messages[0].parts[0],
        ContentPart::Image {
            detail: Some(ImageDetail::High),
            ..
        }
    ));
    let parts = &request.messages[1].parts;
    assert!(parts.iter().any(|part| matches!(
        part,
        ContentPart::Reasoning(reasoning)
            if reasoning.text.as_ref().is_some_and(|text| text.as_str() == "inspect the image")
    )));
    assert!(parts.iter().any(|part| matches!(
        part,
        ContentPart::Text { text, .. } if text.as_str() == "A pixel."
    )));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn request_fields_follow_the_format(pool: PgPool) {
    let (session, requests) = recording_session(pool).await;

    let string_body = json!({
        "model": "groq/m1",
        "messages": [
            { "role": "system", "content": "s" },
            { "role": "developer", "content": "d" },
            { "role": "user", "content": "u" },
            { "role": "assistant", "content": "a" },
            { "role": "tool", "tool_call_id": "c1", "content": "r" }
        ]
    });
    let array_body = json!({
        "model": "groq/m1",
        "messages": [
            { "role": "system", "content": [{ "type": "text", "text": "s" }] },
            { "role": "developer", "content": [{ "type": "text", "text": "d" }] },
            { "role": "user", "content": [{ "type": "text", "text": "u" }] },
            { "role": "assistant", "content": [{ "type": "text", "text": "a" }] },
            { "role": "tool", "tool_call_id": "c1", "content": [{ "type": "text", "text": "r" }] }
        ]
    });
    for body in [string_body, array_body] {
        let answer = chat(&session.app, &session.token, body).await;
        assert_eq!(answer.status, 200, "{:?}", answer.body);
    }

    let limits = json!({
        "model": "groq/m1",
        "messages": [{ "role": "user", "content": "hi" }],
        "max_tokens": 10,
        "max_completion_tokens": 20
    });
    assert_eq!(chat(&session.app, &session.token, limits).await.status, 200);

    let ignored_options = json!({
        "model": "groq/m1",
        "messages": [{ "role": "user", "content": "hi" }],
        "stream_options": { "include_usage": true }
    });
    assert_eq!(
        chat(&session.app, &session.token, ignored_options)
            .await
            .status,
        200
    );

    let null_effort = json!({
        "model": "groq/m1",
        "messages": [{ "role": "user", "content": "hi" }],
        "reasoning_effort": null
    });
    let answer = chat(&session.app, &session.token, null_effort).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    assert_eq!(response_header(&answer, "x-gateway-dropped-params"), None);

    let recorded = requests.lock().unwrap().clone();
    assert_eq!(recorded.len(), 5);
    let (string_req, array_req) = (&recorded[0], &recorded[1]);
    assert_eq!(string_req.instructions, array_req.instructions);
    assert_eq!(string_req.messages, array_req.messages);
    assert_eq!(string_req.instructions.len(), 2);
    assert_eq!(string_req.instructions[0].text.as_str(), "s");
    assert_eq!(string_req.instructions[1].text.as_str(), "d");
    assert_eq!(string_req.messages.len(), 3);
    assert_eq!(string_req.messages[0].role, MessageRole::User);
    assert_eq!(string_req.messages[1].role, MessageRole::Assistant);
    assert_eq!(string_req.messages[2].role, MessageRole::Tool);
    assert_eq!(recorded[2].max_output_tokens, Some(20));
    assert!(!recorded[3].include_usage);
    assert!(!recorded[3].stream);
    assert!(recorded[4].reasoning.is_none());
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn golden_streaming_sse_order_and_shape(pool: PgPool) {
    let groq = Arc::new(FakeProvider::new(api_key()));
    let custom = Arc::new(FakeProvider::new(custom()));
    groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: Some("chatcmpl-test".to_owned()),
                model: Some("m1".to_owned()),
            }),
            ev(StreamEvent::ReasoningDelta {
                text: Content::new("think"),
                redacted: false,
                opaque: None,
            }),
            text("Hel"),
            text("lo"),
            ev(StreamEvent::ToolCallStart {
                index: 0,
                id: "call_a".to_owned(),
                name: "tool_a".to_owned(),
                namespace: None,
                kind: ToolCallStartKind::Function,
                opaque: None,
            }),
            ev(StreamEvent::ToolCallStart {
                index: 1,
                id: "call_b".to_owned(),
                name: "tool_b".to_owned(),
                namespace: None,
                kind: ToolCallStartKind::Function,
                opaque: None,
            }),
            ev(StreamEvent::ToolCallDelta {
                index: 0,
                arguments_delta: Content::new("{\"a\":"),
            }),
            ev(StreamEvent::ToolCallDelta {
                index: 1,
                arguments_delta: Content::new("{\"b\":1}"),
            }),
            ev(StreamEvent::ToolCallDelta {
                index: 0,
                arguments_delta: Content::new("1}"),
            }),
            ev(StreamEvent::Usage(usage(5, 6, 1))),
            ev(StreamEvent::Finish {
                reason: FinishReason::ToolCalls,
            }),
        ],
        vec![],
    ));
    let session = session(pool, fake_registry(&groq, &custom), |_| {}).await;
    let key = create_key(
        &session.app,
        &session.jwt,
        json!({ "provider_id": "groq", "label": "groq key", "secret": SECRET }),
    )
    .await;
    assert_eq!(key.status, 201, "{:?}", key.body);

    let body = json!({
        "model": "groq/m1",
        "messages": [{ "role": "user", "content": "hi" }],
        "stream": true,
        "stream_options": { "include_usage": true }
    });
    let response = chat_raw(&session.app, &session.token, &body).await;
    let (parts, mut body_stream) = response.into_parts();
    assert_eq!(parts.status, 200);
    let text = read_to_end(&mut body_stream).await;
    let payloads = data_payloads(&text);
    assert_eq!(
        payloads.last().map(String::as_str),
        Some("[DONE]"),
        "{text}"
    );

    let chunks = json_payloads(&text);
    let expected = vec![
        (json!({ "role": "assistant" }), Value::Null),
        (json!({ "reasoning_content": "think" }), Value::Null),
        (json!({ "content": "Hel" }), Value::Null),
        (json!({ "content": "lo" }), Value::Null),
        (
            json!({ "tool_calls": [{ "index": 0, "id": "call_a", "type": "function", "function": { "name": "tool_a", "arguments": "" } }] }),
            Value::Null,
        ),
        (
            json!({ "tool_calls": [{ "index": 1, "id": "call_b", "type": "function", "function": { "name": "tool_b", "arguments": "" } }] }),
            Value::Null,
        ),
        (
            json!({ "tool_calls": [{ "index": 0, "function": { "arguments": "{\"a\":" } }] }),
            Value::Null,
        ),
        (
            json!({ "tool_calls": [{ "index": 1, "function": { "arguments": "{\"b\":1}" } }] }),
            Value::Null,
        ),
        (
            json!({ "tool_calls": [{ "index": 0, "function": { "arguments": "1}" } }] }),
            Value::Null,
        ),
        (json!({}), json!("tool_calls")),
    ];
    assert_eq!(chunks.len(), expected.len() + 1, "{text}");
    for (index, (chunk, (delta, finish))) in chunks.iter().zip(expected).enumerate() {
        assert_eq!(chunk["id"], "chatcmpl-test", "chunk {index}");
        assert_eq!(chunk["object"], "chat.completion.chunk", "chunk {index}");
        assert!(chunk["created"].is_number(), "chunk {index}");
        assert_eq!(chunk["model"], "m1", "chunk {index}");
        assert_eq!(chunk["choices"][0]["index"], 0, "chunk {index}");
        assert_eq!(chunk["choices"][0]["delta"], delta, "chunk {index}");
        assert_eq!(
            chunk["choices"][0]["finish_reason"], finish,
            "chunk {index}"
        );
    }
    let final_chunk = chunks.last().unwrap();
    assert_eq!(final_chunk["choices"], json!([]));
    assert_eq!(
        final_chunk["usage"],
        json!({
            "prompt_tokens": 5,
            "completion_tokens": 6,
            "total_tokens": 11,
            "prompt_tokens_details": { "cached_tokens": 1 }
        })
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn streaming_usage_chunk_respects_include_usage_and_estimates_missing_usage(pool: PgPool) {
    let groq = Arc::new(FakeProvider::new(api_key()));
    let custom = Arc::new(FakeProvider::new(custom()));
    let session = session(pool, fake_registry(&groq, &custom), |_| {}).await;
    let key = create_key(
        &session.app,
        &session.jwt,
        json!({ "provider_id": "groq", "label": "groq key", "secret": SECRET }),
    )
    .await;
    assert_eq!(key.status, 201, "{:?}", key.body);

    let no_usage = || {
        stream_outcome(
            vec![
                ev(StreamEvent::Start {
                    id: None,
                    model: None,
                }),
                text("wxyz"),
                ev(StreamEvent::Finish {
                    reason: FinishReason::Stop,
                }),
            ],
            vec![],
        )
    };

    // include_usage false: no usage chunk, but the row records the estimate.
    groq.push_call_outcome(no_usage());
    let body = json!({
        "model": "groq/no-chunk",
        "messages": [{ "role": "user", "content": "abcd" }],
        "stream": true,
        "stream_options": { "include_usage": false }
    });
    let response = chat_raw(&session.app, &session.token, &body).await;
    let (_, mut stream) = response.into_parts();
    let text_out = read_to_end(&mut stream).await;
    assert!(has_done(&text_out), "{text_out}");
    assert!(
        json_payloads(&text_out)
            .iter()
            .all(|chunk| chunk.get("usage").is_none()),
        "{text_out}"
    );

    // include_usage true with no provider usage: the final chunk carries the estimate.
    groq.push_call_outcome(no_usage());
    let body = json!({
        "model": "groq/with-chunk",
        "messages": [{ "role": "user", "content": "abcd" }],
        "stream": true,
        "stream_options": { "include_usage": true }
    });
    let response = chat_raw(&session.app, &session.token, &body).await;
    let (_, mut stream) = response.into_parts();
    let text_out = read_to_end(&mut stream).await;
    let chunks = json_payloads(&text_out);
    let usage_chunk = chunks
        .iter()
        .find(|chunk| chunk.get("usage").is_some())
        .unwrap_or_else(|| panic!("no usage chunk in {text_out}"));
    assert_eq!(usage_chunk["usage"]["prompt_tokens"], 1);
    assert_eq!(usage_chunk["usage"]["completion_tokens"], 1);
    assert_eq!(usage_chunk["usage"]["total_tokens"], 2);

    let rows = usage_rows(&session.app, personal(&session.user)).await;
    for model in ["no-chunk", "with-chunk"] {
        let row = rows
            .iter()
            .find(|row| row.model_id.as_deref() == Some(model))
            .unwrap_or_else(|| panic!("no row for {model}"));
        assert!(row.tokens_estimated, "{model}");
        assert_eq!(row.input_tokens, 1, "{model}");
        assert_eq!(row.output_tokens, 1, "{model}");
    }

    // A streamed tool-call-only answer estimates the same as the collected one.
    let tool_events = || {
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            ev(StreamEvent::ToolCallStart {
                index: 0,
                id: "c1".to_owned(),
                name: "lookup".to_owned(),
                namespace: None,
                kind: ToolCallStartKind::Function,
                opaque: None,
            }),
            ev(StreamEvent::ToolCallDelta {
                index: 0,
                arguments_delta: Content::new("{\"q\":1}"),
            }),
            ev(StreamEvent::Finish {
                reason: FinishReason::ToolCalls,
            }),
        ]
    };
    groq.push_call_outcome(stream_outcome(tool_events(), vec![]));
    let streamed = chat(
        &session.app,
        &session.token,
        json!({
            "model": "groq/tool-stream",
            "messages": [{ "role": "user", "content": "abcd" }],
            "stream": true,
            "stream_options": { "include_usage": true }
        }),
    )
    .await;
    assert_eq!(streamed.status, 200, "{:?}", streamed.body);
    let streamed_text = streamed.body.as_str().unwrap();
    let usage_chunk = json_payloads(streamed_text)
        .into_iter()
        .find(|chunk| chunk.get("usage").is_some())
        .unwrap_or_else(|| panic!("no usage chunk in {streamed_text}"));
    assert_eq!(usage_chunk["usage"]["completion_tokens"], 4);

    groq.push_call_outcome(stream_outcome(tool_events(), vec![]));
    let collected = chat(
        &session.app,
        &session.token,
        json!({
            "model": "groq/tool-collect",
            "messages": [{ "role": "user", "content": "abcd" }]
        }),
    )
    .await;
    assert_eq!(collected.status, 200, "{:?}", collected.body);
    assert_eq!(collected.body["usage"]["completion_tokens"], 4);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn stream_emits_keep_alive_during_silence(pool: PgPool) {
    let groq = Arc::new(FakeProvider::new(api_key()));
    let custom = Arc::new(FakeProvider::new(custom()));
    groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text("first"),
            CallStep::Sleep(Duration::from_millis(300)),
            text("second"),
            ev(StreamEvent::Finish {
                reason: FinishReason::Stop,
            }),
        ],
        vec![],
    ));
    let session = session(pool, fake_registry(&groq, &custom), |options| {
        options.keep_alive_interval = Some(Duration::from_millis(50));
    })
    .await;
    let key = create_key(
        &session.app,
        &session.jwt,
        json!({ "provider_id": "groq", "label": "groq key", "secret": SECRET }),
    )
    .await;
    assert_eq!(key.status, 201, "{:?}", key.body);

    let body = json!({
        "model": "groq/m1",
        "messages": [{ "role": "user", "content": "hi" }],
        "stream": true
    });
    let response = chat_raw(&session.app, &session.token, &body).await;
    let (_, mut stream) = response.into_parts();
    let mut text_out = String::new();
    assert!(read_until(&mut stream, &mut text_out, "first").await);
    assert!(read_until(&mut stream, &mut text_out, ": keep-alive").await);
    assert!(read_until(&mut stream, &mut text_out, "second").await);
    let first = text_out.find("first").unwrap();
    let keep_alive = text_out.find(": keep-alive").unwrap();
    let second = text_out.find("second").unwrap();
    assert!(first < keep_alive && keep_alive < second, "{text_out}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn stream_post_first_chunk_error_emits_error_event_without_done(pool: PgPool) {
    let (buffer, _guard) = capture_logs();
    let groq = Arc::new(FakeProvider::new(api_key()));
    let custom = Arc::new(FakeProvider::new(custom()));
    groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text("part"),
            CallStep::Event(Ok(StreamEvent::Error {
                code: "provider-secret-code".to_owned(),
                message: Content::new("provider-secret-message"),
            })),
        ],
        vec![],
    ));
    let leaked = format!("provider rejected {SECRET} and sk-upstream-secret");
    groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text("part"),
            CallStep::Event(Err(ProviderError::Rejected {
                message: Content::new(leaked.clone()),
            })),
        ],
        vec![],
    ));
    let session = session(pool, fake_registry(&groq, &custom), |_| {}).await;
    let key = create_key(
        &session.app,
        &session.jwt,
        json!({ "provider_id": "groq", "label": "groq key", "secret": SECRET }),
    )
    .await;
    assert_eq!(key.status, 201, "{:?}", key.body);

    // StreamEvent::Error becomes provider_failed, and its text reaches neither client nor log.
    let body = json!({
        "model": "groq/first",
        "messages": [{ "role": "user", "content": "hi" }],
        "stream": true,
        "stream_options": { "include_usage": true }
    });
    let response = chat_raw(&session.app, &session.token, &body).await;
    let (_, mut stream) = response.into_parts();
    let text_out = read_to_end(&mut stream).await;
    assert!(!has_done(&text_out), "{text_out}");
    assert!(!text_out.contains("provider-secret"), "{text_out}");
    let errors = error_payloads(&text_out);
    assert_eq!(errors.len(), 1, "{text_out}");
    assert_eq!(errors[0]["error"]["code"], "provider_failed");
    assert_eq!(errors[0]["error"]["type"], "server_error");
    assert_eq!(errors[0]["error"]["message"], "Provider request failed");

    // Err(ProviderError::Rejected) reaches the client sanitized and never the log.
    let body = json!({
        "model": "groq/second",
        "messages": [{ "role": "user", "content": "hi" }],
        "stream": true
    });
    let response = chat_raw(&session.app, &session.token, &body).await;
    let (_, mut stream) = response.into_parts();
    let text_out = read_to_end(&mut stream).await;
    assert!(!has_done(&text_out), "{text_out}");
    let errors = error_payloads(&text_out);
    assert_eq!(errors.len(), 1, "{text_out}");
    assert_eq!(errors[0]["error"]["code"], "provider_rejected");
    let message = errors[0]["error"]["message"].as_str().unwrap();
    assert!(message.contains("[REDACTED]"), "{message}");
    assert!(!message.contains(SECRET), "{message}");
    assert!(!message.contains("sk-upstream-secret"), "{message}");
    assert!(!text_out.contains(SECRET), "{text_out}");
    assert!(!text_out.contains("sk-upstream-secret"), "{text_out}");

    let recorded = groq.recorded_calls();
    assert_eq!(recorded.len(), 2, "a streamed failure never falls back");
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    for (model, code) in [
        ("first", "provider_failed"),
        ("second", "provider_rejected"),
    ] {
        let row = rows
            .iter()
            .find(|row| row.model_id.as_deref() == Some(model))
            .unwrap_or_else(|| panic!("no row for {model}"));
        assert_eq!(row.outcome, UsageOutcome::Failed, "{model}");
        assert_eq!(row.error_code.as_deref(), Some(code), "{model}");
    }
    let log = buffer.text();
    assert!(!log.contains("provider-secret"), "{log}");
    assert!(!log.contains(SECRET), "{log}");
    assert!(!log.contains("sk-upstream-secret"), "{log}");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn stream_ends_with_done_when_the_provider_stays_open_after_finish(pool: PgPool) {
    let groq = Arc::new(FakeProvider::new(api_key()));
    let custom = Arc::new(FakeProvider::new(custom()));
    groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text("hi"),
            ev(StreamEvent::Finish {
                reason: FinishReason::Stop,
            }),
            CallStep::Hang,
        ],
        vec![],
    ));
    groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text("hi"),
            ev(StreamEvent::Finish {
                reason: FinishReason::Stop,
            }),
            CallStep::Event(Err(ProviderError::Transient {
                status: None,
                retry_after: None,
            })),
        ],
        vec![],
    ));
    groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text("hi"),
            ev(StreamEvent::Finish {
                reason: FinishReason::Stop,
            }),
            ev(StreamEvent::Usage(usage(7, 3, 0))),
            CallStep::Hang,
        ],
        vec![],
    ));
    let session = session(pool, fake_registry(&groq, &custom), |_| {}).await;
    let key = create_key(
        &session.app,
        &session.jwt,
        json!({ "provider_id": "groq", "label": "groq key", "secret": SECRET }),
    )
    .await;
    assert_eq!(key.status, 201, "{:?}", key.body);

    for (model, limit) in [
        ("groq/after-hang", Duration::from_secs(4)),
        ("groq/after-error", Duration::from_secs(4)),
    ] {
        let body = json!({
            "model": model,
            "messages": [{ "role": "user", "content": "hi" }],
            "stream": true
        });
        let started = Instant::now();
        let response = chat_raw(&session.app, &session.token, &body).await;
        let (_, mut stream) = response.into_parts();
        let mut text_out = String::new();
        assert!(
            read_finished(&mut stream, &mut text_out, limit).await,
            "{model}: {text_out}"
        );
        assert!(started.elapsed() < limit, "{model}");
        assert!(error_payloads(&text_out).is_empty(), "{model}: {text_out}");
    }

    // Usage after the Finish ends the wait at once, and its counts are used.
    let body = json!({
        "model": "groq/after-usage",
        "messages": [{ "role": "user", "content": "hi" }],
        "stream": true,
        "stream_options": { "include_usage": true }
    });
    let started = Instant::now();
    let response = chat_raw(&session.app, &session.token, &body).await;
    let (_, mut stream) = response.into_parts();
    let mut text_out = String::new();
    assert!(
        read_finished(&mut stream, &mut text_out, Duration::from_secs(1)).await,
        "{text_out}"
    );
    assert!(started.elapsed() < Duration::from_secs(1));
    let usage_chunk = json_payloads(&text_out)
        .into_iter()
        .find(|chunk| chunk.get("usage").is_some())
        .unwrap_or_else(|| panic!("no usage chunk in {text_out}"));
    assert_eq!(usage_chunk["usage"]["prompt_tokens"], 7);
    assert_eq!(usage_chunk["usage"]["completion_tokens"], 3);

    // A provider that keeps sending content after the Finish does not hold the stream open past
    // the trailing usage wait.
    let mut late_steps = vec![
        ev(StreamEvent::Start {
            id: None,
            model: None,
        }),
        text("hi"),
        ev(StreamEvent::Finish {
            reason: FinishReason::Stop,
        }),
    ];
    for _ in 0..14 {
        late_steps.push(CallStep::Sleep(Duration::from_millis(300)));
        late_steps.push(text("late"));
    }
    groq.push_call_outcome(stream_outcome(late_steps, vec![]));
    let body = json!({
        "model": "groq/after-streaming",
        "messages": [{ "role": "user", "content": "hi" }],
        "stream": true
    });
    let started = Instant::now();
    let response = chat_raw(&session.app, &session.token, &body).await;
    let (_, mut stream) = response.into_parts();
    let mut text_out = String::new();
    assert!(
        read_finished(&mut stream, &mut text_out, Duration::from_secs(4)).await,
        "{text_out}"
    );
    assert!(
        started.elapsed() < Duration::from_millis(3400),
        "the stream stayed open past the trailing usage wait: {:?}",
        started.elapsed()
    );
    assert!(error_payloads(&text_out).is_empty(), "{text_out}");

    let rows = usage_rows(&session.app, personal(&session.user)).await;
    for model in [
        "after-hang",
        "after-error",
        "after-usage",
        "after-streaming",
    ] {
        let row = rows
            .iter()
            .find(|row| row.model_id.as_deref() == Some(model))
            .unwrap_or_else(|| panic!("no row for {model}"));
        assert_eq!(row.outcome, UsageOutcome::Succeeded, "{model}");
    }
    let usage_row = rows
        .iter()
        .find(|row| row.model_id.as_deref() == Some("after-usage"))
        .unwrap();
    assert!(!usage_row.tokens_estimated);
    assert_eq!(usage_row.input_tokens, 7);
    assert_eq!(usage_row.output_tokens, 3);
}

/// A body that never yields a byte.
struct OpenBody;

impl FuturesStream for OpenBody {
    type Item = Result<Bytes, std::io::Error>;

    fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Pending
    }
}

/// A body that yields a prefix of JSON and then stalls.
struct StalledBody {
    sent: bool,
}

impl FuturesStream for StalledBody {
    type Item = Result<Bytes, std::io::Error>;

    fn poll_next(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.sent {
            Poll::Pending
        } else {
            self.sent = true;
            Poll::Ready(Some(Ok(Bytes::from_static(b"{\"model\":\"groq/m1\""))))
        }
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn non_streaming_chat_completions_returns_json_headers_and_usage_event(pool: PgPool) {
    let session = setup(pool, |_| {}).await;
    session.groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: Some("resp-2".to_owned()),
                model: Some("m1".to_owned()),
            }),
            ev(StreamEvent::ReasoningDelta {
                text: Content::new("thinking..."),
                redacted: false,
                opaque: None,
            }),
            text("The answer"),
            ev(StreamEvent::ToolCallStart {
                index: 0,
                id: "call_1".to_owned(),
                name: "get_weather".to_owned(),
                namespace: None,
                kind: ToolCallStartKind::Function,
                opaque: None,
            }),
            ev(StreamEvent::ToolCallDelta {
                index: 0,
                arguments_delta: Content::new("{\"city\":"),
            }),
            ev(StreamEvent::ToolCallDelta {
                index: 0,
                arguments_delta: Content::new("\"Paris\"}"),
            }),
            ev(StreamEvent::Usage(usage(10, 20, 4))),
            ev(StreamEvent::Finish {
                reason: FinishReason::ToolCalls,
            }),
        ],
        vec!["top_k"],
    ));
    let answer = chat(
        &session.app,
        &session.token,
        json!({
            "model": "groq/m1",
            "messages": [{ "role": "user", "content": "weather?" }]
        }),
    )
    .await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    assert_eq!(response_header(&answer, "x-gateway-provider"), Some("groq"));
    assert_eq!(response_header(&answer, "x-gateway-model"), Some("m1"));
    assert_eq!(
        response_header(&answer, "x-gateway-dropped-params"),
        Some("top_k")
    );
    let body = &answer.body;
    assert_eq!(body["object"], "chat.completion");
    assert_eq!(body["id"], "resp-2");
    assert_eq!(body["model"], "m1");
    assert!(body["created"].is_number());
    assert_eq!(body["choices"][0]["index"], 0);
    assert_eq!(body["choices"][0]["message"]["role"], "assistant");
    assert_eq!(body["choices"][0]["message"]["content"], "The answer");
    assert_eq!(
        body["choices"][0]["message"]["reasoning_content"],
        "thinking..."
    );
    assert_eq!(
        body["choices"][0]["message"]["tool_calls"][0]["id"],
        "call_1"
    );
    assert_eq!(
        body["choices"][0]["message"]["tool_calls"][0]["type"],
        "function"
    );
    assert_eq!(
        body["choices"][0]["message"]["tool_calls"][0]["function"]["name"],
        "get_weather"
    );
    assert_eq!(
        body["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"],
        "{\"city\":\"Paris\"}"
    );
    assert_eq!(body["choices"][0]["finish_reason"], "tool_calls");
    assert_eq!(body["usage"]["prompt_tokens"], 10);
    assert_eq!(body["usage"]["completion_tokens"], 20);
    assert_eq!(body["usage"]["total_tokens"], 30);
    assert_eq!(body["usage"]["prompt_tokens_details"]["cached_tokens"], 4);

    let rows = usage_rows(&session.app, personal(&session.user)).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(row.outcome, UsageOutcome::Succeeded);
    assert_eq!(row.provider_id.as_deref(), Some("groq"));
    assert_eq!(row.model_id.as_deref(), Some("m1"));
    assert_eq!(row.input_tokens, 10);
    assert_eq!(row.output_tokens, 20);
    assert_eq!(row.cached_input_tokens, 4);
    assert!(!row.tokens_estimated);
    assert!(row.ttft_ms.is_some());
    assert!(row.total_ms >= 0);
    assert_eq!(row.steps_tried, 1);
    assert_eq!(row.front_door, "openai_chat");
    assert_eq!(row.requested_model, "groq/m1");
    assert_eq!(row.error_code, None);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn model_names_are_bounded_recorded_and_safe_in_headers(pool: PgPool) {
    let session = setup(pool, |_| {}).await;
    let long_id = "a".repeat(200);
    let model = format!("custom/{long_id}");
    let answer = chat(&session.app, &session.token, chat_body(&model)).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    assert_eq!(
        response_header(&answer, "x-gateway-provider"),
        Some("custom")
    );
    assert_eq!(
        response_header(&answer, "x-gateway-model"),
        Some(long_id.as_str())
    );
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    let row = rows
        .iter()
        .find(|row| row.requested_model == model)
        .unwrap_or_else(|| panic!("no row for the long model: {rows:?}"));
    assert_eq!(row.model_id.as_deref(), Some(long_id.as_str()));
    let count = rows.len();

    for bad in ["x".repeat(301), "groq/m\u{0}".to_owned()] {
        let answer = chat(&session.app, &session.token, chat_body(&bad)).await;
        assert_eq!(answer.status, 422, "{bad:?}: {:?}", answer.body);
        assert_eq!(answer.body["code"], "validation_failed", "{bad:?}");
    }
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    assert_eq!(rows.len(), count, "a refused model records no row");

    let model = "custom/é,model";
    let answer = chat(&session.app, &session.token, chat_body(model)).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    assert_eq!(
        response_header(&answer, "x-gateway-provider"),
        Some("custom")
    );
    assert_eq!(
        response_header(&answer, "x-gateway-model"),
        Some("%C3%A9%2Cmodel")
    );
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    assert!(
        rows.iter().any(|row| row.requested_model == model),
        "{rows:?}"
    );
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn compiled_catalog_chooses_effort_for_gpt_oss(pool: PgPool) {
    let session = setup(pool, |_| {}).await;
    let model = "groq/openai/gpt-oss-120b";
    for (requested, expected) in [
        (json!("high"), EffortChoice::Level(ReasoningEffort::High)),
        (json!("xhigh"), EffortChoice::Level(ReasoningEffort::High)),
        (json!("none"), EffortChoice::Dropped),
    ] {
        let mut body = chat_body(model);
        body["reasoning_effort"] = requested.clone();
        let answer = chat(&session.app, &session.token, body).await;
        assert_eq!(answer.status, 200, "{requested}: {:?}", answer.body);
        assert_eq!(
            session.groq.recorded_calls().last().unwrap().effort,
            expected,
            "{requested}"
        );
    }
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn fields_without_a_place_are_refused_or_listed(pool: PgPool) {
    let session = setup(pool, |_| {}).await;

    for (field, value) in [
        ("n", json!(2)),
        ("audio", json!({ "format": "wav" })),
        ("modalities", json!(["text", "audio"])),
        ("functions", json!([{ "name": "f" }])),
        ("function_call", json!("auto")),
    ] {
        let mut body = chat_body("groq/m1");
        body[field] = value;
        let answer = chat(&session.app, &session.token, body).await;
        assert_eq!(answer.status, 400, "{field}: {:?}", answer.body);
        assert_eq!(answer.body["code"], "unsupported_parameter", "{field}");
        assert_eq!(answer.body["error"]["param"], field, "{field}");
        let message = answer.body["error"]["message"].as_str().unwrap();
        assert!(message.contains(field), "{field}: {message}");
    }

    let mut body = chat_body("groq/m1");
    body["n"] = json!(1);
    body["modalities"] = json!(["text"]);
    let answer = chat(&session.app, &session.token, body).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);

    let mut body = chat_body("groq/m1");
    body["n"] = json!(0);
    let answer = chat(&session.app, &session.token, body).await;
    assert_eq!(answer.status, 422, "{:?}", answer.body);
    assert_eq!(answer.body["code"], "validation_failed");

    for stop in [json!("END"), json!(["END", "STOP"])] {
        let mut body = chat_body("groq/m1");
        body["stop"] = stop.clone();
        let answer = chat(&session.app, &session.token, body).await;
        assert_eq!(answer.status, 200, "{stop}: {:?}", answer.body);
    }

    let answer = chat(
        &session.app,
        &session.token,
        json!({
            "model": "groq/m1",
            "messages": [
                { "role": "user", "content": "hi" },
                {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": { "name": "f", "arguments": "{}" }
                    }]
                }
            ]
        }),
    )
    .await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);

    // logprobs and the provider's own dropped setting are listed once each, sorted.
    session
        .groq
        .push_call_outcome(stream_outcome(quick_steps(), vec!["top_k", "logprobs"]));
    let mut body = chat_body("groq/m1");
    body["logprobs"] = json!(true);
    body["top_logprobs"] = json!(2);
    let answer = chat(&session.app, &session.token, body).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    assert_eq!(
        response_header(&answer, "x-gateway-dropped-params"),
        Some("logprobs,top_k,top_logprobs")
    );

    // One dropped field with a name of 5000 characters is only "...".
    let huge = "x".repeat(5000);
    session
        .groq
        .push_call_outcome(stream_outcome(quick_steps(), vec![huge.as_str()]));
    let answer = chat(&session.app, &session.token, chat_body("groq/m1")).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    assert_eq!(
        response_header(&answer, "x-gateway-dropped-params"),
        Some("...")
    );

    // A header over 4096 bytes keeps whole names only and ends with ",...".
    let first = "a".repeat(4091);
    session
        .groq
        .push_call_outcome(stream_outcome(quick_steps(), vec![first.as_str(), "tailx"]));
    let answer = chat(&session.app, &session.token, chat_body("groq/m1")).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    let dropped = response_header(&answer, "x-gateway-dropped-params").unwrap();
    assert_eq!(dropped, format!("{first},..."));
    assert!(dropped.len() <= 4096);

    let answer = chat(
        &session.app,
        &session.token,
        json!({
            "model": "groq/m1",
            "messages": [{
                "role": "user",
                "content": [{
                    "type": "input_audio",
                    "input_audio": { "data": "AAAA", "format": "wav" }
                }]
            }]
        }),
    )
    .await;
    assert_eq!(answer.status, 422, "{:?}", answer.body);
    assert_eq!(answer.body["code"], "validation_failed");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn unknown_effort_values_reach_custom_only(pool: PgPool) {
    let session = setup(pool, |_| {}).await;
    let route = create_route(
        &session.app,
        &session.jwt,
        "custom-first",
        &[("custom", "m1"), ("groq", "m1")],
    )
    .await;
    assert_eq!(route.status, 201, "{:?}", route.body);
    let route = create_route(
        &session.app,
        &session.jwt,
        "groq-first",
        &[("groq", "m1"), ("custom", "m1")],
    )
    .await;
    assert_eq!(route.status, 201, "{:?}", route.body);

    for (requested, expected) in [
        (json!("ultra"), EffortValue::Text("ultra".to_owned())),
        (
            json!(8192),
            EffortValue::Number(serde_json::Number::from(8192)),
        ),
        (json!(true), EffortValue::Bool(true)),
    ] {
        let mut body = chat_body("custom/m1");
        body["reasoning_effort"] = requested.clone();
        let answer = chat(&session.app, &session.token, body).await;
        assert_eq!(answer.status, 200, "{requested}: {:?}", answer.body);
        let recorded = session.custom.recorded_calls();
        assert_eq!(
            recorded.last().unwrap().effort,
            EffortChoice::Value(expected),
            "{requested}"
        );
    }

    let groq_calls = session.groq.recorded_calls().len();
    for value in [json!("ultra"), json!(8192), json!(true)] {
        let mut body = chat_body("groq/m1");
        body["reasoning_effort"] = value.clone();
        let answer = chat(&session.app, &session.token, body).await;
        assert_eq!(answer.status, 422, "{value}: {:?}", answer.body);
        assert_eq!(answer.body["code"], "validation_failed", "{value}");
        assert_eq!(answer.body["error"]["param"], "reasoning_effort", "{value}");
    }
    assert_eq!(
        session.groq.recorded_calls().len(),
        groq_calls,
        "an unknown effort is refused before the provider is called"
    );

    // custom-first serves the unknown value through custom.
    let mut body = chat_body("custom-first");
    body["reasoning_effort"] = json!("ultra");
    let answer = chat(&session.app, &session.token, body).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    assert_eq!(
        response_header(&answer, "x-gateway-provider"),
        Some("custom")
    );
    assert_eq!(response_header(&answer, "x-gateway-dropped-params"), None);
    assert_eq!(
        session.custom.recorded_calls().last().unwrap().effort,
        EffortChoice::Value(EffortValue::Text("ultra".to_owned()))
    );

    // groq-first sends the groq step Dropped and lists reasoning_effort.
    session
        .groq
        .push_call_outcome(stream_outcome(quick_steps(), vec!["reasoning_effort"]));
    let mut body = chat_body("groq-first");
    body["reasoning_effort"] = json!("ultra");
    let answer = chat(&session.app, &session.token, body).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    assert_eq!(response_header(&answer, "x-gateway-provider"), Some("groq"));
    assert_eq!(
        response_header(&answer, "x-gateway-dropped-params"),
        Some("reasoning_effort")
    );
    assert_eq!(
        session.groq.recorded_calls().last().unwrap().effort,
        EffortChoice::Dropped
    );

    // An object is 422 for both kinds of provider.
    for model in ["custom/m1", "groq/m1"] {
        let mut body = chat_body(model);
        body["reasoning_effort"] = json!({ "level": "high" });
        let answer = chat(&session.app, &session.token, body).await;
        assert_eq!(answer.status, 422, "{model}: {:?}", answer.body);
        assert_eq!(answer.body["code"], "validation_failed", "{model}");
        assert_eq!(answer.body["error"]["param"], "reasoning_effort", "{model}");
    }

    // Once the groq key defines the level, "ultra" reaches groq too.
    let patch = crate::support::call_as(
        &session.app,
        Method::PATCH,
        &format!("/api/v1/keys/{}", session.groq_key),
        &session.jwt,
        Some(json!({ "settings": { "reasoning_efforts": { "ultra": null } } })),
    )
    .await;
    assert_eq!(patch.status, 200, "{:?}", patch.body);
    let mut body = chat_body("groq/m1");
    body["reasoning_effort"] = json!("ultra");
    let answer = chat(&session.app, &session.token, body).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    assert_eq!(
        session.groq.recorded_calls().last().unwrap().effort,
        EffortChoice::Value(EffortValue::Text("ultra".to_owned()))
    );
}

fn descriptor_with_id(mut descriptor: ProviderDescriptor, id: &'static str) -> ProviderDescriptor {
    descriptor.id = id;
    descriptor
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn chat_completions_enforces_owner_isolation_and_fallback_headers(pool: PgPool) {
    let p1 = Arc::new(FakeProvider::new(descriptor_with_id(api_key(), "p1")));
    let p2 = Arc::new(FakeProvider::new(descriptor_with_id(api_key(), "p2")));
    p1.set_call_outcome(quick_outcome());
    p2.set_call_outcome(quick_outcome());
    let mut registry = ProviderRegistry::new();
    registry.register(p1.clone()).unwrap();
    registry.register(p2.clone()).unwrap();
    let session = session(pool, Arc::new(registry), |_| {}).await;
    let mut p1_key_id = String::new();
    for provider in ["p1", "p2"] {
        let key = create_key(
            &session.app,
            &session.jwt,
            json!({ "provider_id": provider, "label": provider, "secret": SECRET }),
        )
        .await;
        assert_eq!(key.status, 201, "{provider}: {:?}", key.body);
        if provider == "p1" {
            p1_key_id = key.body["id"].as_str().unwrap().to_owned();
        }
    }
    let route = create_route(
        &session.app,
        &session.jwt,
        "fallback",
        &[("p1", "m1"), ("p2", "m1")],
    )
    .await;
    assert_eq!(route.status, 201, "{:?}", route.body);
    let team_response = crate::support::call_as(
        &session.app,
        Method::POST,
        "/api/v1/teams",
        &session.jwt,
        Some(json!({ "name": "Team" })),
    )
    .await;
    assert_eq!(team_response.status, 201, "{:?}", team_response.body);
    let team: TeamId = team_response.body["id"].as_str().unwrap().parse().unwrap();
    let team_token = crate::support::team_gateway_token(&session.app, &session.user, team).await;

    p1.push_call_outcome(CallOutcome::Error(ProviderError::RateLimited {
        retry_after: Some(Duration::from_secs(1)),
        rate_limit: None,
    }));
    let answer = chat(&session.app, &session.token, chat_body("fallback")).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    assert_eq!(
        response_header(&answer, "x-gateway-attempts"),
        Some("p1/m1;429")
    );
    assert_eq!(response_header(&answer, "x-gateway-provider"), Some("p2"));
    assert_eq!(response_header(&answer, "x-gateway-model"), Some("m1"));
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    let row = rows
        .iter()
        .find(|row| row.requested_model == "fallback")
        .unwrap_or_else(|| panic!("no fallback row: {rows:?}"));
    assert_eq!(row.steps_tried, 2);
    assert_eq!(row.outcome, UsageOutcome::Succeeded);
    assert_eq!(row.provider_id.as_deref(), Some("p2"));
    assert_eq!(row.model_id.as_deref(), Some("m1"));

    // The team scope has no keys of its own and never borrows the personal ones.
    let p1_calls = p1.recorded_calls().len();
    let p2_calls = p2.recorded_calls().len();
    for model in ["p1/m1", "p2/m1"] {
        let answer = chat(&session.app, &team_token, chat_body(model)).await;
        assert_eq!(answer.status, 503, "{model}: {:?}", answer.body);
        assert_eq!(answer.body["code"], "no_capable_provider", "{model}");
        assert_eq!(answer.body["attempts"][0]["reason"], "no_key", "{model}");
    }
    assert_eq!(p1.recorded_calls().len(), p1_calls);
    assert_eq!(p2.recorded_calls().len(), p2_calls);

    // The personal scope still reaches its own keys.
    let answer = chat(&session.app, &session.token, chat_body("p2/m1")).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    assert_eq!(p1.recorded_calls().len(), p1_calls);
    assert_eq!(p2.recorded_calls().len(), p2_calls + 1);

    // A team with its own key uses it and never one of the personal keys.
    let team_key = crate::support::call_as(
        &session.app,
        Method::POST,
        &format!("/api/v1/teams/{team}/keys"),
        &session.jwt,
        Some(json!({ "provider_id": "p1", "label": "team p1", "secret": SECRET })),
    )
    .await;
    assert_eq!(team_key.status, 201, "{:?}", team_key.body);
    let deleted = crate::support::call_as(
        &session.app,
        Method::DELETE,
        &format!("/api/v1/keys/{p1_key_id}"),
        &session.jwt,
        None,
    )
    .await;
    assert_eq!(deleted.status, 204, "{:?}", deleted.body);
    let p1_calls = p1.recorded_calls().len();
    let p2_calls = p2.recorded_calls().len();

    let answer = chat(&session.app, &team_token, chat_body("p1/m1")).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    assert_eq!(response_header(&answer, "x-gateway-provider"), Some("p1"));
    assert_eq!(p1.recorded_calls().len(), p1_calls + 1);
    assert_eq!(p2.recorded_calls().len(), p2_calls);

    let answer = chat(&session.app, &session.token, chat_body("p1/m1")).await;
    assert_eq!(answer.status, 503, "{:?}", answer.body);
    assert_eq!(answer.body["attempts"][0]["reason"], "no_key");
    assert_eq!(p1.recorded_calls().len(), p1_calls + 1);

    let answer = chat(&session.app, &team_token, chat_body("p2/m1")).await;
    assert_eq!(answer.status, 503, "{:?}", answer.body);
    assert_eq!(answer.body["attempts"][0]["reason"], "no_key");
    assert_eq!(p2.recorded_calls().len(), p2_calls);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn chat_completions_enforces_max_body_bytes_and_records_failed_calls(pool: PgPool) {
    let session = setup(pool, |options| options.max_body_bytes = Some(400)).await;
    let oversized = json!({
        "model": "groq/m1",
        "messages": [{ "role": "user", "content": "x".repeat(500) }]
    });
    let answer = chat(&session.app, &session.token, oversized).await;
    assert_eq!(answer.status, 413, "{:?}", answer.body);
    assert_eq!(answer.body["code"], "payload_too_large");
    assert_eq!(answer.body["error"]["code"], "payload_too_large");
    assert_eq!(answer.body["error"]["type"], "invalid_request_error");
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    assert!(rows.is_empty(), "a refused body records no row: {rows:?}");

    let answer = chat(&session.app, &session.token, chat_body("missing-alias")).await;
    assert_eq!(answer.status, 404, "{:?}", answer.body);
    assert_eq!(answer.body["code"], "model_not_found");
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(row.outcome, UsageOutcome::Failed);
    assert_eq!(row.error_code.as_deref(), Some("model_not_found"));
    assert_eq!(row.provider_id, None);
    assert_eq!(row.model_id, None);
    assert_eq!(row.steps_tried, 0);
    assert_eq!(row.requested_model, "missing-alias");
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_call_over_the_limit_is_refused_before_its_body_is_read(pool: PgPool) {
    let session = setup(pool, |options| {
        options.max_concurrent_calls = Some(std::num::NonZeroU32::new(1).unwrap());
    })
    .await;
    session.groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text("first"),
            CallStep::Gate,
            ev(StreamEvent::Finish {
                reason: FinishReason::Stop,
            }),
        ],
        vec![],
    ));
    let body = json!({
        "model": "groq/open",
        "messages": [{ "role": "user", "content": "hi" }],
        "stream": true
    });
    let response = chat_raw(&session.app, &session.token, &body).await;
    let (parts, mut open_stream) = response.into_parts();
    assert_eq!(parts.status, 200);
    let mut seen = String::new();
    assert!(
        read_until(&mut open_stream, &mut seen, "first").await,
        "{seen}"
    );

    let second = chat_request_with_body(&session.token, Body::from_stream(OpenBody));
    let response = tokio::time::timeout(
        Duration::from_secs(1),
        session.app.send_raw(loopback_peer(), second),
    )
    .await
    .expect("the 429 comes without reading the body");
    let (status, _, body) = response_json(response).await;
    assert_eq!(status, 429, "{body}");
    assert_eq!(body["code"], "rate_limited");
    assert_eq!(body["error"]["type"], "rate_limit_error");

    drop(open_stream);
    assert!(wait_for_until(|| session.groq.dropped_streams() >= 1).await);
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].outcome, UsageOutcome::Canceled);

    let malformed = chat_request_with_body(&session.token, Body::from("{not json"));
    let (status, _, body) =
        response_json(session.app.send_raw(loopback_peer(), malformed).await).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["code"], "bad_request");
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    assert_eq!(rows.len(), 1, "a malformed body records no row: {rows:?}");

    let answer = chat(&session.app, &session.token, chat_body("groq/m1")).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_stalled_body_frees_its_slot(pool: PgPool) {
    let session = setup(pool, |options| {
        options.max_concurrent_calls = Some(std::num::NonZeroU32::new(1).unwrap());
        options.body_read_timeout = Some(Duration::from_millis(100));
    })
    .await;
    let request = chat_request_with_body(
        &session.token,
        Body::from_stream(StalledBody { sent: false }),
    );
    let response = tokio::time::timeout(
        Duration::from_secs(2),
        session.app.send_raw(loopback_peer(), request),
    )
    .await
    .expect("a stalled body is answered in time");
    let (status, _, body) = response_json(response).await;
    assert_eq!(status, 504, "{body}");
    assert_eq!(body["code"], "request_timeout");
    assert_eq!(body["error"]["code"], "request_timeout");
    assert_eq!(body["error"]["type"], "server_error");
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    assert!(rows.is_empty(), "a stalled body records no row: {rows:?}");

    let answer = chat(&session.app, &session.token, chat_body("groq/m1")).await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);
}

async fn start_and_abort(app: &TestApp, token: &str, body: Value, provider: &FakeProvider) {
    let before = provider.recorded_calls().len();
    let router = app.router.clone();
    let request = chat_request(token, &body);
    let handle = tokio::spawn(async move {
        let mut request = request;
        request.extensions_mut().insert(ConnectInfo(SocketAddr::new(
            IpAddr::from([127, 0, 0, 1]),
            40_000,
        )));
        let _ = router.oneshot(request).await;
    });
    assert!(
        wait_for_until(|| provider.recorded_calls().len() > before).await,
        "the provider was not called"
    );
    tokio::time::sleep(Duration::from_millis(20)).await;
    handle.abort();
    let _ = handle.await;
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn disconnect_before_the_answer_records_canceled(pool: PgPool) {
    let session = setup(pool, |options| {
        options.max_concurrent_calls = Some(std::num::NonZeroU32::new(1).unwrap());
    })
    .await;
    let cases = [
        (
            "groq/stream-hang",
            json!({
                "model": "groq/stream-hang",
                "messages": [{ "role": "user", "content": "hi" }],
                "stream": true
            }),
            CallOutcome::hang(),
        ),
        (
            "groq/collect-hang",
            json!({
                "model": "groq/collect-hang",
                "messages": [{ "role": "user", "content": "hi" }]
            }),
            CallOutcome::hang(),
        ),
        (
            "groq/half",
            json!({
                "model": "groq/half",
                "messages": [{ "role": "user", "content": "hi" }]
            }),
            stream_outcome(
                vec![
                    ev(StreamEvent::Start {
                        id: None,
                        model: None,
                    }),
                    text("half"),
                    CallStep::Hang,
                ],
                vec![],
            ),
        ),
    ];
    for (model, body, outcome) in cases {
        session.groq.set_call_outcome(outcome);
        start_and_abort(&session.app, &session.token, body, &session.groq).await;
        let rows = usage_rows(&session.app, personal(&session.user)).await;
        let row = rows
            .iter()
            .find(|row| row.requested_model == model)
            .unwrap_or_else(|| panic!("no row for {model}: {rows:?}"));
        assert_eq!(row.outcome, UsageOutcome::Canceled, "{model}");
        assert_eq!(row.steps_tried, 1, "{model}");
        assert_eq!(row.provider_id, None, "{model}");
        assert_eq!(row.model_id, None, "{model}");
        assert_eq!(row.ttft_ms, None, "{model}");
        assert_eq!(row.input_tokens, 0, "{model}");
        assert_eq!(row.output_tokens, 0, "{model}");
        assert!(!row.tokens_estimated, "{model}");
        assert_eq!(row.error_code, None, "{model}");
    }

    session.groq.set_call_outcome(quick_outcome());
    let answer = chat(&session.app, &session.token, chat_body("groq/m1")).await;
    assert_eq!(answer.status, 200, "the slot is free: {:?}", answer.body);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn stream_disconnect_cancels_upstream_releases_slot_and_records_canceled(pool: PgPool) {
    let session = setup(pool, |options| {
        options.max_concurrent_calls = Some(std::num::NonZeroU32::new(1).unwrap());
    })
    .await;
    session.groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text("first"),
            CallStep::Gate,
            ev(StreamEvent::Finish {
                reason: FinishReason::Stop,
            }),
        ],
        vec![],
    ));
    let body = json!({
        "model": "groq/disconnect",
        "messages": [{ "role": "user", "content": "hi" }],
        "stream": true
    });
    let response = chat_raw(&session.app, &session.token, &body).await;
    let (parts, mut first_stream) = response.into_parts();
    assert_eq!(parts.status, 200);
    let mut seen = String::new();
    assert!(
        read_until(&mut first_stream, &mut seen, "first").await,
        "{seen}"
    );

    let second = chat(&session.app, &session.token, chat_body("groq/m1")).await;
    assert_eq!(second.status, 429, "{:?}", second.body);
    assert_eq!(second.body["code"], "rate_limited");

    let dropped_before = session.groq.dropped_streams();
    drop(first_stream);
    assert!(
        wait_for_until(|| session.groq.dropped_streams() > dropped_before).await,
        "the upstream stream was not dropped"
    );
    let answer = chat(&session.app, &session.token, chat_body("groq/m1")).await;
    assert_eq!(answer.status, 200, "the slot is free: {:?}", answer.body);

    let rows = usage_rows(&session.app, personal(&session.user)).await;
    let row = rows
        .iter()
        .find(|row| row.requested_model == "groq/disconnect")
        .unwrap_or_else(|| panic!("no row for the disconnected stream: {rows:?}"));
    assert_eq!(row.outcome, UsageOutcome::Canceled);
    assert_eq!(row.steps_tried, 1);
    assert_eq!(row.model_id.as_deref(), Some("disconnect"));
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_client_that_stops_reading_is_ended_at_the_total_timeout(pool: PgPool) {
    let total = Duration::from_millis(600);
    let session = setup(pool, |options| {
        options.max_concurrent_calls = Some(std::num::NonZeroU32::new(1).unwrap());
        options.total_timeout = Some(total);
    })
    .await;
    let stream_body = |model: &str| {
        json!({
            "model": model,
            "messages": [{ "role": "user", "content": "hi" }],
            "stream": true
        })
    };
    let wait = total + Duration::from_millis(400);

    // Provider hangs after the first chunk.
    session.groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text("first"),
            CallStep::Hang,
        ],
        vec![],
    ));
    let response = chat_raw(
        &session.app,
        &session.token,
        &stream_body("groq/hang-after"),
    )
    .await;
    let (_, mut hanging) = response.into_parts();
    let mut seen = String::new();
    assert!(read_until(&mut hanging, &mut seen, "first").await, "{seen}");
    let dropped_before = session.groq.dropped_streams();
    tokio::time::sleep(wait).await;
    assert!(
        session.groq.dropped_streams() > dropped_before,
        "hanging provider stream was not dropped"
    );
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    let row = rows
        .iter()
        .find(|row| row.requested_model == "groq/hang-after")
        .unwrap();
    assert_eq!(row.outcome, UsageOutcome::Failed);
    assert_eq!(row.error_code.as_deref(), Some("provider_timeout"));
    let answer = chat(&session.app, &session.token, chat_body("groq/m1")).await;
    assert_eq!(answer.status, 200, "slot free: {:?}", answer.body);
    let rest = read_to_end(&mut hanging).await;
    let all = format!("{seen}{rest}");
    assert!(
        error_payloads(&all)
            .iter()
            .any(|event| event["error"]["code"] == "provider_timeout"),
        "{all}"
    );
    assert!(!has_done(&all), "{all}");
    drop(hanging);

    // Provider keeps sending after the first chunk.
    session.groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text("first"),
            text("more1"),
            text("more2"),
            text("more3"),
            CallStep::Hang,
        ],
        vec![],
    ));
    let response = chat_raw(&session.app, &session.token, &stream_body("groq/sending")).await;
    let (_, mut sending) = response.into_parts();
    let mut seen = String::new();
    assert!(read_until(&mut sending, &mut seen, "first").await, "{seen}");
    let dropped_before = session.groq.dropped_streams();
    tokio::time::sleep(wait).await;
    assert!(session.groq.dropped_streams() > dropped_before);
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    let row = rows
        .iter()
        .find(|row| row.requested_model == "groq/sending")
        .unwrap();
    assert_eq!(row.outcome, UsageOutcome::Failed);
    assert_eq!(row.error_code.as_deref(), Some("provider_timeout"));
    let rest = read_to_end(&mut sending).await;
    let all = format!("{seen}{rest}");
    assert!(
        error_payloads(&all)
            .iter()
            .any(|event| event["error"]["code"] == "provider_timeout"),
        "{all}"
    );
    assert!(!has_done(&all), "{all}");

    // Client stops reading after the chunk with the finish_reason; the provider stays open.
    session.groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text("done"),
            ev(StreamEvent::Finish {
                reason: FinishReason::Stop,
            }),
            CallStep::Hang,
        ],
        vec![],
    ));
    let response = chat_raw(
        &session.app,
        &session.token,
        &stream_body("groq/after-finish"),
    )
    .await;
    let (_, mut finished) = response.into_parts();
    let mut seen = String::new();
    assert!(
        read_until(&mut finished, &mut seen, "\"finish_reason\":\"stop\"").await,
        "{seen}"
    );
    tokio::time::sleep(wait).await;
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    let row = rows
        .iter()
        .find(|row| row.requested_model == "groq/after-finish")
        .unwrap();
    assert_eq!(row.outcome, UsageOutcome::Succeeded);
    let rest = read_to_end(&mut finished).await;
    let all = format!("{seen}{rest}");
    assert!(has_done(&all), "{all}");
    assert!(error_payloads(&all).is_empty(), "{all}");

    // One delta and then the Finish left unread: the end carries the finish_reason.
    session.groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text("keep"),
            ev(StreamEvent::Finish {
                reason: FinishReason::Stop,
            }),
            CallStep::Hang,
        ],
        vec![],
    ));
    let response = chat_raw(&session.app, &session.token, &stream_body("groq/one-delta")).await;
    let (_, mut one_delta) = response.into_parts();
    let mut seen = String::new();
    assert!(
        read_until(&mut one_delta, &mut seen, "\"role\":\"assistant\"").await,
        "{seen}"
    );
    tokio::time::sleep(wait).await;
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    let row = rows
        .iter()
        .find(|row| row.requested_model == "groq/one-delta")
        .unwrap();
    assert_eq!(row.outcome, UsageOutcome::Succeeded);
    let rest = read_to_end(&mut one_delta).await;
    let all = format!("{seen}{rest}");
    let payloads = data_payloads(&all);
    let keep = payloads
        .iter()
        .position(|payload| payload.contains("\"content\":\"keep\""))
        .unwrap_or_else(|| panic!("no delta in {all}"));
    let finish = payloads
        .iter()
        .position(|payload| payload.contains("\"finish_reason\":\"stop\""))
        .unwrap_or_else(|| panic!("no finish in {all}"));
    let done = payloads
        .iter()
        .position(|payload| payload == "[DONE]")
        .unwrap_or_else(|| panic!("no DONE in {all}"));
    assert!(keep < finish && finish < done, "{all}");
    assert!(error_payloads(&all).is_empty(), "{all}");

    // Two deltas left unread: the task never reads the Finish, so the call fails.
    session.groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text("keep1"),
            text("keep2"),
            ev(StreamEvent::Finish {
                reason: FinishReason::Stop,
            }),
            CallStep::Hang,
        ],
        vec![],
    ));
    let response = chat_raw(
        &session.app,
        &session.token,
        &stream_body("groq/two-deltas"),
    )
    .await;
    let (_, mut two_deltas) = response.into_parts();
    let mut seen = String::new();
    assert!(
        read_until(&mut two_deltas, &mut seen, "\"role\":\"assistant\"").await,
        "{seen}"
    );
    tokio::time::sleep(wait).await;
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    let row = rows
        .iter()
        .find(|row| row.requested_model == "groq/two-deltas")
        .unwrap();
    assert_eq!(row.outcome, UsageOutcome::Failed);
    assert_eq!(row.error_code.as_deref(), Some("provider_timeout"));
    let rest = read_to_end(&mut two_deltas).await;
    let all = format!("{seen}{rest}");
    assert!(
        error_payloads(&all)
            .iter()
            .any(|event| event["error"]["code"] == "provider_timeout"),
        "{all}"
    );
    assert!(!has_done(&all), "{all}");

    // Dropped early: canceled once, and no second row after the timeout.
    session.groq.push_call_outcome(stream_outcome(
        vec![
            ev(StreamEvent::Start {
                id: None,
                model: None,
            }),
            text("early"),
            CallStep::Hang,
        ],
        vec![],
    ));
    let response = chat_raw(&session.app, &session.token, &stream_body("groq/early")).await;
    let (_, mut early) = response.into_parts();
    let mut seen = String::new();
    assert!(read_until(&mut early, &mut seen, "early").await, "{seen}");
    drop(early);
    tokio::time::sleep(wait).await;
    let rows = usage_rows(&session.app, personal(&session.user)).await;
    let early_rows: Vec<_> = rows
        .iter()
        .filter(|row| row.requested_model == "groq/early")
        .collect();
    assert_eq!(early_rows.len(), 1, "{early_rows:?}");
    assert_eq!(early_rows[0].outcome, UsageOutcome::Canceled);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn chat_completions_redacts_prompts_answers_and_keys_from_logs(pool: PgPool) {
    let session = setup(pool, |_| {}).await;
    let prompt = "PROMPT-SENTINEL-abc123";
    let tool_args = "ARGS-SENTINEL-def456";
    let answer_text = "ANSWER-SENTINEL-ghi789";
    let rich = || {
        stream_outcome(
            vec![
                ev(StreamEvent::Start {
                    id: None,
                    model: None,
                }),
                text(answer_text),
                ev(StreamEvent::ToolCallStart {
                    index: 0,
                    id: "call_1".to_owned(),
                    name: "lookup".to_owned(),
                    namespace: None,
                    kind: ToolCallStartKind::Function,
                    opaque: None,
                }),
                ev(StreamEvent::ToolCallDelta {
                    index: 0,
                    arguments_delta: Content::new(tool_args),
                }),
                ev(StreamEvent::Usage(usage(1, 1, 0))),
                ev(StreamEvent::Finish {
                    reason: FinishReason::ToolCalls,
                }),
            ],
            vec![],
        )
    };
    let (buffer, _guard) = capture_logs();

    session.groq.push_call_outcome(rich());
    let answer = chat(
        &session.app,
        &session.token,
        json!({
            "model": "groq/m1",
            "messages": [{ "role": "user", "content": prompt }]
        }),
    )
    .await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);

    session.groq.push_call_outcome(rich());
    let answer = chat(
        &session.app,
        &session.token,
        json!({
            "model": "groq/m1",
            "messages": [{ "role": "user", "content": prompt }],
            "stream": true
        }),
    )
    .await;
    assert_eq!(answer.status, 200, "{:?}", answer.body);

    let rows = usage_rows(&session.app, personal(&session.user)).await;
    let rendered_rows = format!("{rows:?}");
    let log = buffer.text();
    assert!(log.contains("request finished"), "{log}");
    for sentinel in [prompt, tool_args, answer_text, SECRET] {
        assert!(!log.contains(sentinel), "log holds {sentinel}:\n{log}");
        assert!(
            !rendered_rows.contains(sentinel),
            "rows hold {sentinel}: {rendered_rows}"
        );
    }
}
