#![expect(
    clippy::expect_used,
    clippy::too_many_lines,
    clippy::collapsible_if,
    clippy::assertions_on_constants,
    clippy::needless_pass_by_value,
    reason = "the shared compliance suite is test code compiled only with provider-testkit"
)]

//! The shared provider compliance suite over `wiremock`. Providers implement
//! [`ProviderSuiteAdapter`] and call [`run_provider_suite`] from a current-thread `#[tokio::test]`.

use std::sync::Arc;

use axon_core::gateway::{
    Content, ContentPart, FinishReason, GatewayRequest, MediaSource, Message, MessageRole,
    ReasoningPart, ReasoningSettings, SamplingSettings, StreamEvent, ToolCallStartKind, ToolChoice,
    ToolDefinition, ToolResultContent, ToolResultPart, WireFormat,
};
use axon_core::gateway::{EffortChoice, JsonContent, ReasoningEffort, ResponseFormat};
use axon_http::testkit::capture_logs;
use serde_json::Value;
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::provider::{OpenedCredential, Provider, ProviderError};

/// What the suite needs from a provider crate.
pub trait ProviderSuiteAdapter: Sync {
    /// A provider whose calls go to `base_url`.
    fn provider(&self, base_url: Url) -> Arc<dyn Provider>;

    /// A credential for the provider, whose secret contains `axk_suite_secret_sentinel`.
    fn credential(&self) -> OpenedCredential;

    /// Checks a request body the provider built, for the fields its API requires.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with the body.
    fn check_request(&self, _body: &Value) -> Result<(), String> {
        Ok(())
    }
}

fn request(stream: bool) -> GatewayRequest {
    GatewayRequest {
        model: "m".into(),
        instructions: Vec::new(),
        messages: vec![Message {
            role: MessageRole::User,
            parts: vec![ContentPart::Text {
                text: Content::new("hello"),
                cache_control: None,
                opaque: None,
            }],
        }],
        tools: Vec::new(),
        tool_choice: ToolChoice::Auto,
        parallel_tool_calls: None,
        response_format: ResponseFormat::Text,
        sampling: SamplingSettings {
            temperature: None,
            top_p: None,
            top_k: None,
            frequency_penalty: None,
            presence_penalty: None,
            stop: Vec::new(),
            seed: None,
        },
        max_output_tokens: None,
        reasoning: None,
        stream,
        include_usage: false,
        source_format: Some(WireFormat::OpenAiChat),
        extra_fields: std::collections::BTreeMap::new(),
    }
}

fn sse(chunks: &[Value]) -> String {
    let mut text = String::new();
    for chunk in chunks {
        text.push_str("data: ");
        text.push_str(&chunk.to_string());
        text.push_str("\n\n");
    }
    text.push_str("data: [DONE]\n\n");
    text
}

fn stream_body(deltas: Value, finish: &str) -> String {
    sse(&[
        serde_json::json!({
            "id": "id-1",
            "model": "m",
            "choices": [{"index": 0, "delta": {"role": "assistant"}, "finish_reason": null}]
        }),
        serde_json::json!({
            "id": "id-1",
            "model": "m",
            "choices": [{"index": 0, "delta": deltas, "finish_reason": finish}]
        }),
    ])
}

async fn collect(
    mut stream: crate::provider::ProviderStream,
) -> Vec<Result<StreamEvent, ProviderError>> {
    let mut items = Vec::new();
    while let Some(item) = stream.next().await {
        items.push(item);
    }
    items
}

/// Runs every compliance scenario for `adapter`.
///
/// # Panics
///
/// Panics when the provider does not behave as the suite expects.
pub async fn run_provider_suite(adapter: &impl ProviderSuiteAdapter) {
    axon_http::testkit::bridge_log_records();
    let (logs, _guard) = capture_logs();
    let secret = "axk_suite_secret_sentinel";

    // 1. Plain text stream.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(stream_body(serde_json::json!({"content": "hello"}), "stop")),
        )
        .mount(&server)
        .await;
    let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
    let call = provider
        .call(
            &request(true),
            "m",
            &adapter.credential(),
            &EffortChoice::Unset,
        )
        .await
        .expect("text stream call");
    let items = collect(call.stream).await;
    assert!(
        items.iter().any(|item| matches!(item, Ok(StreamEvent::TextDelta { text, .. }) if text.as_str() == "hello")),
        "text stream: {items:?}"
    );
    assert!(
        items.iter().any(|item| matches!(
            item,
            Ok(StreamEvent::Finish {
                reason: FinishReason::Stop
            })
        )),
        "finish: {items:?}"
    );
    let requests = server.received_requests().await.unwrap_or_default();
    if let Some(body) = requests.first()
        && let Ok(value) = serde_json::from_slice::<Value>(&body.body)
    {
        if let Err(problem) = adapter.check_request(&value) {
            assert!(false, "request body: {problem}: {value}");
        }
    }

    // 2. Multimodal image.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(stream_body(serde_json::json!({"content": "seen"}), "stop")),
        )
        .mount(&server)
        .await;
    let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
    let mut multimodal = request(true);
    multimodal.messages = vec![Message {
        role: MessageRole::User,
        parts: vec![
            ContentPart::Text {
                text: Content::new("what is this"),
                cache_control: None,
                opaque: None,
            },
            ContentPart::Image {
                source: MediaSource::Base64 {
                    media_type: "image/png".into(),
                    data: Content::new("AAAA"),
                },
                detail: None,
                cache_control: None,
                opaque: None,
            },
        ],
    }];
    let call = provider
        .call(
            &multimodal,
            "m",
            &adapter.credential(),
            &EffortChoice::Unset,
        )
        .await
        .expect("multimodal call");
    let items = collect(call.stream).await;
    assert!(
        items
            .iter()
            .any(|item| matches!(item, Ok(StreamEvent::TextDelta { .. })))
    );

    // 3. Function tool call.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(stream_body(
                    serde_json::json!({"tool_calls": [{"index": 0, "id": "call_1", "type": "function", "function": {"name": "read", "arguments": "{\"path\":\"a\"}"}}]}),
                    "tool_calls",
                )),
        )
        .mount(&server)
        .await;
    let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
    let call = provider
        .call(
            &request(true),
            "m",
            &adapter.credential(),
            &EffortChoice::Unset,
        )
        .await
        .expect("tool call");
    let items = collect(call.stream).await;
    assert!(items.iter().any(|item| matches!(item, Ok(StreamEvent::ToolCallStart { name, kind: ToolCallStartKind::Function, .. }) if name == "read")), "{items:?}");
    assert!(
        items
            .iter()
            .any(|item| matches!(item, Ok(StreamEvent::ToolCallDelta { .. })))
    );

    // 4. Parallel tool calls.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(stream_body(
                    serde_json::json!({"tool_calls": [
                        {"index": 0, "id": "c1", "type": "function", "function": {"name": "a", "arguments": "{}"}},
                        {"index": 1, "id": "c2", "type": "function", "function": {"name": "b", "arguments": "{}"}}
                    ]}),
                    "tool_calls",
                )),
        )
        .mount(&server)
        .await;
    let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
    let call = provider
        .call(
            &request(true),
            "m",
            &adapter.credential(),
            &EffortChoice::Unset,
        )
        .await
        .expect("parallel tools");
    let items = collect(call.stream).await;
    let starts = items
        .iter()
        .filter(|item| matches!(item, Ok(StreamEvent::ToolCallStart { .. })))
        .count();
    assert_eq!(starts, 2, "{items:?}");

    // 5. Second turn with earlier reasoning, a tool call and its result.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(stream_body(serde_json::json!({"content": "done"}), "stop")),
        )
        .mount(&server)
        .await;
    let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
    let mut second_turn = request(true);
    second_turn.tools = vec![ToolDefinition::Function(axon_core::gateway::FunctionTool {
        name: "read".into(),
        namespace: None,
        description: None,
        parameters: JsonContent::new(serde_json::json!({"type": "object"})),
        strict: None,
        deferred: false,
        cache_control: None,
    })];
    second_turn.messages = vec![
        Message {
            role: MessageRole::User,
            parts: vec![ContentPart::Text {
                text: Content::new("read it"),
                cache_control: None,
                opaque: None,
            }],
        },
        Message {
            role: MessageRole::Assistant,
            parts: vec![
                ContentPart::Reasoning(ReasoningPart {
                    text: Some(Content::new("thinking")),
                    redacted: false,
                    cache_control: None,
                    opaque: None,
                }),
                ContentPart::ToolCall(axon_core::gateway::ToolCallPart {
                    id: "c1".into(),
                    name: "read".into(),
                    namespace: None,
                    kind: axon_core::gateway::ToolCallKind::Function {
                        arguments: Content::new("{}"),
                    },
                    cache_control: None,
                    opaque: None,
                }),
            ],
        },
        Message {
            role: MessageRole::Tool,
            parts: vec![ContentPart::ToolResult(ToolResultPart {
                tool_call_id: "c1".into(),
                name: None,
                content: vec![ToolResultContent::Text {
                    text: Content::new("result"),
                }],
                is_error: false,
                cache_control: None,
                opaque: None,
            })],
        },
    ];
    second_turn.reasoning = Some(ReasoningSettings {
        effort: Some(axon_core::gateway::RequestedEffort::Level(
            ReasoningEffort::High,
        )),
        budget_tokens: None,
        required: false,
    });
    let call = provider
        .call(
            &second_turn,
            "m",
            &adapter.credential(),
            &EffortChoice::Level(ReasoningEffort::High),
        )
        .await
        .expect("second turn");
    let items = collect(call.stream).await;
    assert!(
        items
            .iter()
            .any(|item| matches!(item, Ok(StreamEvent::TextDelta { .. })))
    );
    let requests = server.received_requests().await.unwrap_or_default();
    if let Some(body) = requests.first()
        && let Ok(value) = serde_json::from_slice::<Value>(&body.body)
    {
        if let Err(problem) = adapter.check_request(&value) {
            assert!(false, "second turn body: {problem}: {value}");
        }
    }

    // 6. 401 and 403 auth failures.
    for status in [401_u16, 403] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(status)
                    .set_body_json(serde_json::json!({"error": {"message": "bad key"}})),
            )
            .mount(&server)
            .await;
        let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
        let error = provider
            .call(
                &request(false),
                "m",
                &adapter.credential(),
                &EffortChoice::Unset,
            )
            .await
            .err()
            .expect("auth failure");
        assert_eq!(
            error,
            ProviderError::AuthFailed { status },
            "status {status}"
        );
    }

    // 7. 429 rate limit with Retry-After.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "2")
                .set_body_json(serde_json::json!({"error": {"message": "slow down"}})),
        )
        .mount(&server)
        .await;
    let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
    let error = provider
        .call(
            &request(false),
            "m",
            &adapter.credential(),
            &EffortChoice::Unset,
        )
        .await
        .err()
        .expect("rate limit");
    let ProviderError::RateLimited { retry_after, .. } = error else {
        assert!(false, "expected RateLimited, got {error:?}");
        return;
    };
    assert_eq!(retry_after, Some(std::time::Duration::from_secs(2)));

    // 8. 5xx transient.
    for status in [500_u16, 502, 503] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_string("boom"))
            .mount(&server)
            .await;
        let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
        let error = provider
            .call(
                &request(false),
                "m",
                &adapter.credential(),
                &EffortChoice::Unset,
            )
            .await
            .err()
            .expect("transient");
        assert!(
            matches!(error, ProviderError::Transient { status: Some(s), .. } if s == status),
            "{status}: {error:?}"
        );
    }

    // 9. 404 model not found and 400 context length exceeded.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_json(serde_json::json!({"error": {"message": "no model"}})),
        )
        .mount(&server)
        .await;
    let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
    assert_eq!(
        provider
            .call(
                &request(false),
                "m",
                &adapter.credential(),
                &EffortChoice::Unset
            )
            .await
            .err(),
        Some(ProviderError::ModelNotFound)
    );

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({"error": {"code": "context_length_exceeded", "message": "too long"}})))
        .mount(&server)
        .await;
    let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
    assert_eq!(
        provider
            .call(
                &request(false),
                "m",
                &adapter.credential(),
                &EffortChoice::Unset
            )
            .await
            .err(),
        Some(ProviderError::ContextLengthExceeded)
    );

    // 10. 400 rejected message holding the key: never shown in Display, Debug or logs.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(400).set_body_json(
                serde_json::json!({"error": {"message": format!("bad key {secret}")}}),
            ),
        )
        .mount(&server)
        .await;
    let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
    let error = provider
        .call(
            &request(false),
            "m",
            &adapter.credential(),
            &EffortChoice::Unset,
        )
        .await
        .err()
        .expect("rejected");
    assert!(matches!(error, ProviderError::Rejected { .. }));
    for text in [error.to_string(), format!("{error:?}")] {
        assert!(!text.contains(secret), "rejected leaked the key: {text}");
    }

    // 11. check_key: OK, 401, and 405 (not a refusal).
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"data": []})))
        .mount(&server)
        .await;
    let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
    assert!(provider.check_key(&adapter.credential()).await.is_ok());

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
    assert!(matches!(
        provider.check_key(&adapter.credential()).await,
        Err(ProviderError::AuthFailed { status: 401 })
    ));

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(405))
        .mount(&server)
        .await;
    let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
    let error = provider
        .check_key(&adapter.credential())
        .await
        .err()
        .unwrap_or(ProviderError::Timeout);
    assert!(
        matches!(
            error,
            ProviderError::Transient {
                status: Some(405),
                ..
            }
        ),
        "{error:?}"
    );

    // 12. list_models: OK and 401.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"data": [{"id": "m1"}]})),
        )
        .mount(&server)
        .await;
    let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
    let models = provider
        .list_models(&adapter.credential())
        .await
        .expect("models");
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "m1");

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    let provider = adapter.provider(Url::parse(&server.uri()).expect("server url"));
    assert!(matches!(
        provider.list_models(&adapter.credential()).await,
        Err(ProviderError::AuthFailed { status: 401 })
    ));

    // The secret never appears in any log line.
    assert!(
        !logs.text().contains(secret),
        "logs leaked the key: {}",
        logs.text()
    );
}
