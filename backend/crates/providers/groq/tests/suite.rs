//! Groq's provider against the shared suite and its own behavior.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axon_core::gateway::{
    Content, ContentPart, EffortChoice, FinishReason, FunctionTool, GatewayRequest, JsonContent,
    Message, MessageRole, ReasoningEffort, ReasoningPart, ResponseFormat, SamplingSettings,
    StreamEvent, ToolChoice, ToolDefinition, WireFormat,
};
use axon_core::{ManualClock, SystemClock};
use axon_provider_groq::GroqProvider;
use axon_router::provider_testkit::{ProviderSuiteAdapter, run_provider_suite};
use axon_router::{OpenedCredential, Provider, ProviderError, RateLimitWindow, RoutingOptions};
use secrecy::SecretString;
use time::OffsetDateTime;
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct Adapter;

impl ProviderSuiteAdapter for Adapter {
    fn provider(&self, base_url: Url) -> Arc<dyn Provider> {
        let http = axon_http::testkit::test_client().unwrap();
        Arc::new(GroqProvider::with_base_url(
            base_url,
            http,
            Arc::new(SystemClock),
        ))
    }

    fn credential(&self) -> OpenedCredential {
        OpenedCredential {
            secret: Some(SecretString::from("gsk_SENTINEL_VALUE".to_owned())),
            config: BTreeMap::new(),
        }
    }

    fn check_request(&self, body: &serde_json::Value) -> Result<(), String> {
        if body["stream"] != true {
            return Err("it does not stream".to_owned());
        }
        let messages = body["messages"].as_array().ok_or("it has no messages")?;
        for message in messages.iter().filter(|m| m["role"] == "assistant") {
            if message["reasoning"] != "thinking" || message.get("reasoning_content").is_some() {
                return Err("the assistant message has its reasoning elsewhere".to_owned());
            }
        }
        Ok(())
    }
}

#[tokio::test]
async fn groq_passes_shared_provider_suite() {
    let _ = RoutingOptions::from_settings;
    run_provider_suite(&Adapter).await;
}

fn request(model: &str) -> GatewayRequest {
    GatewayRequest {
        model: model.into(),
        instructions: Vec::new(),
        messages: vec![Message {
            role: MessageRole::User,
            parts: vec![ContentPart::Text {
                text: Content::new("hi"),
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
        stream: true,
        include_usage: false,
        source_format: Some(WireFormat::OpenAiChat),
        extra_fields: BTreeMap::new(),
    }
}

/// The body and the dropped parameters of a call that `GroqProvider` really sends.
async fn sent(req: &GatewayRequest, effort: &EffortChoice) -> (serde_json::Value, Vec<String>) {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw("data: [DONE]\n\n", "text/event-stream"),
        )
        .mount(&server)
        .await;
    let call = provider_with(&server)
        .call(req, &req.model, &credential(), effort)
        .await
        .unwrap();
    let requests = server.received_requests().await.unwrap();
    (
        serde_json::from_slice(&requests[0].body).unwrap(),
        call.dropped_params,
    )
}

#[tokio::test]
async fn groq_maps_reasoning_effort() {
    let req = request("m");
    let (body, _) = sent(&req, &EffortChoice::Level(ReasoningEffort::High)).await;
    assert_eq!(body["reasoning_effort"], "high");
    let (body, dropped) = sent(&req, &EffortChoice::Dropped).await;
    assert!(body.get("reasoning_effort").is_none());
    assert_eq!(dropped, ["reasoning_effort"]);
    for (level, name) in [
        (ReasoningEffort::None, "none"),
        (ReasoningEffort::Minimal, "low"),
        (ReasoningEffort::Low, "low"),
        (ReasoningEffort::Medium, "medium"),
        (ReasoningEffort::High, "high"),
        (ReasoningEffort::XHigh, "xhigh"),
        (ReasoningEffort::Max, "xhigh"),
    ] {
        let (body, dropped) = sent(&req, &EffortChoice::Unknown(level)).await;
        assert_eq!(body["reasoning_effort"], name, "{level:?}");
        assert!(dropped.is_empty(), "{level:?}");
    }
}

#[tokio::test]
async fn groq_sends_earlier_reasoning_as_reasoning() {
    let mut req = request("m");
    req.messages.push(Message {
        role: MessageRole::Assistant,
        parts: vec![
            ContentPart::Reasoning(ReasoningPart {
                text: Some(Content::new("thought")),
                redacted: false,
                cache_control: None,
                opaque: None,
            }),
            ContentPart::Text {
                text: Content::new("answer"),
                cache_control: None,
                opaque: None,
            },
        ],
    });
    req.extra_fields.insert(
        "logit_bias".into(),
        axon_core::gateway::JsonContent::new(serde_json::json!({"1": 2})),
    );
    let (body, dropped) = sent(&req, &EffortChoice::Unset).await;
    assert_eq!(body["messages"][1]["reasoning"], "thought");
    assert!(body["messages"][1].get("reasoning_content").is_none());
    assert!(body.get("logit_bias").is_none());
    assert_eq!(dropped, ["logit_bias"]);
}

#[tokio::test]
async fn groq_reads_retry_after_without_trusting_it() {
    let now = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    for (value, expected) in [
        ("1.5", Some(Duration::from_millis(1500))),
        (
            "Fri, 15 Jan 2027 08:01:00 GMT",
            Some(Duration::from_secs(60)),
        ),
        ("1e30", None),
        ("-1", None),
        ("NaN", None),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", value))
            .mount(&server)
            .await;
        let provider = GroqProvider::with_base_url(
            Url::parse(&server.uri()).unwrap(),
            axon_http::testkit::test_client().unwrap(),
            Arc::new(ManualClock::new(now)),
        );
        let error = provider
            .call(&request("m"), "m", &credential(), &EffortChoice::Unset)
            .await
            .err();
        assert_eq!(
            error,
            Some(ProviderError::RateLimited {
                retry_after: expected,
                rate_limit: None
            }),
            "{value}"
        );
    }
}

fn provider_with(server: &MockServer) -> GroqProvider {
    let http = axon_http::testkit::test_client().unwrap();
    GroqProvider::with_base_url(
        Url::parse(&server.uri()).unwrap(),
        http,
        Arc::new(SystemClock),
    )
}

fn credential() -> OpenedCredential {
    OpenedCredential {
        secret: Some(SecretString::from("gsk_test".to_owned())),
        config: BTreeMap::new(),
    }
}

#[tokio::test]
async fn groq_asks_for_parsed_reasoning() {
    let (body, _) = sent(&request("qwen/qwen3.8-27b"), &EffortChoice::Unset).await;
    assert_eq!(body["reasoning_format"], "parsed");

    // The parameter stays for a request with tools.
    let mut with_tools = request("qwen/qwen3.8-27b");
    with_tools
        .tools
        .push(ToolDefinition::Function(FunctionTool {
            name: "lookup".to_owned(),
            namespace: None,
            description: None,
            parameters: JsonContent::new(serde_json::json!({
                "type": "object",
                "properties": {}
            })),
            strict: None,
            deferred: false,
            cache_control: None,
        }));
    let (body, _) = sent(&with_tools, &EffortChoice::Unset).await;
    assert_eq!(body["reasoning_format"], "parsed");
    assert_eq!(body["tools"][0]["function"]["name"], "lookup");

    for model in ["openai/gpt-oss-120b", "unknown-model"] {
        let (body, _) = sent(&request(model), &EffortChoice::Unset).await;
        assert!(body.get("reasoning_format").is_none(), "{model}: {body}");
    }

    // A client's own reasoning_format or include_reasoning is sent alone.
    let mut own_format = request("qwen/qwen3.8-27b");
    own_format.extra_fields.insert(
        "reasoning_format".into(),
        JsonContent::new(serde_json::json!("raw")),
    );
    let (body, _) = sent(&own_format, &EffortChoice::Unset).await;
    assert_eq!(body["reasoning_format"], "raw");

    let mut own_include = request("qwen/qwen3.8-27b");
    own_include.extra_fields.insert(
        "include_reasoning".into(),
        JsonContent::new(serde_json::json!(true)),
    );
    let (body, _) = sent(&own_include, &EffortChoice::Unset).await;
    assert_eq!(body["include_reasoning"], true);
    assert!(body.get("reasoning_format").is_none(), "{body}");
}

#[tokio::test]
async fn groq_parses_compound_rate_limit_reset_durations() {
    let now = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    for (requests, tokens, requests_ms, tokens_ms) in [
        ("2m59.56s", "7.66s", 179_560, 7_660),
        ("1h2m3.5s", "500ms", 3_723_500, 500),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(429)
                    .insert_header("x-ratelimit-remaining-requests", "9")
                    .insert_header("x-ratelimit-remaining-tokens", "1000")
                    .insert_header("x-ratelimit-reset-requests", requests)
                    .insert_header("x-ratelimit-reset-tokens", tokens),
            )
            .mount(&server)
            .await;
        let provider = GroqProvider::with_base_url(
            Url::parse(&server.uri()).unwrap(),
            axon_http::testkit::test_client().unwrap(),
            Arc::new(ManualClock::new(now)),
        );
        let error = provider
            .call(&request("m"), "m", &credential(), &EffortChoice::Unset)
            .await
            .err();
        assert_eq!(
            error,
            Some(ProviderError::RateLimited {
                retry_after: None,
                rate_limit: Some(RateLimitWindow {
                    remaining_requests: Some(9),
                    remaining_tokens: Some(1000),
                    reset_requests_at: Some(now + time::Duration::milliseconds(requests_ms)),
                    reset_tokens_at: Some(now + time::Duration::milliseconds(tokens_ms)),
                }),
            }),
            "{requests} {tokens}"
        );
    }
}

#[tokio::test]
async fn groq_streams_parsed_reasoning_and_x_groq_usage() {
    let server = MockServer::start().await;
    let body = concat!(
        "data: {\"id\":\"1\",\"model\":\"m\",\"choices\":[{\"delta\":{\"reasoning\":\"th\"},\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"1\",\"model\":\"m\",\"choices\":[{\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}],\"x_groq\":{\"usage\":{\"prompt_tokens\":2,\"completion_tokens\":3}}}\n\n",
        "data: [DONE]\n\n"
    );
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let provider = provider_with(&server);
    let mut call = provider
        .call(&request("m"), "m", &credential(), &EffortChoice::Unset)
        .await
        .unwrap();
    let mut events = Vec::new();
    while let Some(item) = call.stream.next().await {
        events.push(item.unwrap());
    }
    assert!(events.iter().any(
        |event| matches!(event, StreamEvent::ReasoningDelta { text, .. } if text.as_str() == "th")
    ));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, StreamEvent::Usage(usage) if usage.output_tokens == 3))
    );
    assert!(events.iter().any(|event| matches!(
        event,
        StreamEvent::Finish {
            reason: FinishReason::Stop
        }
    )));
}

#[tokio::test]
async fn groq_maps_400_and_413_context_and_rate_limits() {
    for (status, body, expected) in [
        (
            400,
            serde_json::json!({"error":{"code":"context_length_exceeded","message":"too long"}}),
            "context",
        ),
        (
            413,
            serde_json::json!({"error":{"message":"Request too large: context length exceeded"}}),
            "context",
        ),
        (
            413,
            serde_json::json!({"error":{"message":"Request too large for tokens per minute rate limit"}}),
            "rate",
        ),
        (
            400,
            serde_json::json!({"error":{"message":"SENTINEL_REJECTED_TEXT"}}),
            "rejected",
        ),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&server)
            .await;
        let provider = provider_with(&server);
        let error = provider
            .call(&request("m"), "m", &credential(), &EffortChoice::Unset)
            .await
            .err()
            .unwrap();
        match expected {
            "context" => assert_eq!(error, ProviderError::ContextLengthExceeded),
            "rate" => assert!(matches!(error, ProviderError::RateLimited { .. })),
            _ => {
                assert!(matches!(error, ProviderError::Rejected { .. }));
                for text in [error.to_string(), format!("{error:?}")] {
                    assert!(!text.contains("SENTINEL"), "{text}");
                }
            }
        }
    }
}

#[tokio::test]
async fn groq_list_models_filters_inactive_and_extracts_context_window() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [
                {"id": "active-m", "active": true, "context_window": 8192},
                {"id": "inactive-m", "active": false, "context_window": 4096},
                {"id": "plain-m"}
            ]
        })))
        .mount(&server)
        .await;
    let provider = provider_with(&server);
    let models = provider.list_models(&credential()).await.unwrap();
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, ["active-m", "plain-m"]);
    assert_eq!(
        models[0]
            .capabilities
            .as_ref()
            .and_then(|caps| caps.context_window),
        Some(8192)
    );
    assert!(models[1].capabilities.is_none());
}
