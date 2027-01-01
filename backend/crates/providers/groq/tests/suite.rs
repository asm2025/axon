//! Groq's provider against the shared suite and its own behavior.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::collections::BTreeMap;
use std::sync::Arc;

use axon_core::SystemClock;
use axon_core::gateway::{
    Content, ContentPart, EffortChoice, FinishReason, GatewayRequest, Message, MessageRole,
    ReasoningEffort, ReasoningPart, ResponseFormat, SamplingSettings, StreamEvent, ToolChoice,
    WireFormat,
};
use axon_http::header::HeaderMap;
use axon_provider_groq::GroqProvider;
use axon_router::openai_chat::build_chat_request;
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

fn profile() -> axon_router::openai_chat::ChatProfile {
    static PROFILE: std::sync::OnceLock<axon_router::openai_chat::ChatProfile> =
        std::sync::OnceLock::new();
    *PROFILE.get_or_init(|| {
        let provider = GroqProvider::new(
            axon_http::testkit::test_client().unwrap(),
            Arc::new(SystemClock),
        );
        let _ = provider;
        axon_router::openai_chat::ChatProfile {
            stream_usage: axon_router::openai_chat::StreamUsage::Always,
            max_tokens_field: "max_completion_tokens",
            seed_field: Some("seed"),
            top_k: false,
            reasoning_effort: groq_effort,
            reasoning_history: axon_router::openai_chat::ReasoningHistory::Field("reasoning"),
            forced_tool_ends_thinking: false,
            extra_fields: axon_router::openai_chat::ExtraFields::Except(&["logit_bias"]),
        }
    })
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the profile function type returns Option"
)]
fn groq_effort(level: ReasoningEffort) -> Option<&'static str> {
    Some(match level {
        ReasoningEffort::Minimal => "low",
        ReasoningEffort::Max => "xhigh",
        other => other.as_str(),
    })
}

#[test]
fn groq_maps_reasoning_effort() {
    let (body, _dropped) = build_chat_request(
        &request("m"),
        "m",
        &EffortChoice::Level(ReasoningEffort::High),
        &profile(),
    );
    assert_eq!(body["reasoning_effort"], "high");
    let (body, dropped2) =
        build_chat_request(&request("m"), "m", &EffortChoice::Dropped, &profile());
    assert!(body.get("reasoning_effort").is_none());
    assert!(dropped2.contains(&"reasoning_effort".to_owned()));
    for (level, name) in [
        (ReasoningEffort::Minimal, "low"),
        (ReasoningEffort::Max, "xhigh"),
        (ReasoningEffort::XHigh, "xhigh"),
    ] {
        let (body, _) = build_chat_request(
            &request("m"),
            "m",
            &EffortChoice::Unknown(level),
            &profile(),
        );
        assert_eq!(body["reasoning_effort"], name);
    }
}

#[test]
fn groq_sends_earlier_reasoning_as_reasoning() {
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
    let (body, dropped) = build_chat_request(&req, "m", &EffortChoice::Unset, &profile());
    assert_eq!(body["messages"][1]["reasoning"], "thought");
    assert!(body["messages"][1].get("reasoning_content").is_none());
    assert!(body.get("logit_bias").is_none());
    assert!(dropped.contains(&"logit_bias".to_owned()));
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
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string("data: [DONE]\n\n"),
        )
        .mount(&server)
        .await;
    let provider = provider_with(&server);
    for (model, _expected) in [
        ("qwen/qwen3.8-27b", true),
        ("openai/gpt-oss-120b", false),
        ("unknown-model", false),
    ] {
        let call = provider
            .call(&request(model), model, &credential(), &EffortChoice::Unset)
            .await
            .unwrap();
        let _ = call;
    }
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 3);
    let bodies: Vec<serde_json::Value> = requests
        .iter()
        .map(|req| serde_json::from_slice(&req.body).unwrap())
        .collect();
    assert_eq!(bodies[0]["reasoning_format"], "parsed");
    assert!(bodies[1].get("reasoning_format").is_none());
    assert!(bodies[2].get("reasoning_format").is_none());

    // A client's own reasoning_format is sent alone.
    let mut req = request("qwen/qwen3.8-27b");
    req.extra_fields.insert(
        "reasoning_format".into(),
        axon_core::gateway::JsonContent::new(serde_json::json!("raw")),
    );
    let _ = provider
        .call(
            &req,
            "qwen/qwen3.8-27b",
            &credential(),
            &EffortChoice::Unset,
        )
        .await
        .unwrap();
    let requests = server.received_requests().await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&requests[3].body).unwrap();
    assert_eq!(body["reasoning_format"], "raw");
}

#[test]
fn groq_parses_compound_rate_limit_reset_durations() {
    let mut headers = HeaderMap::new();
    headers.insert("x-ratelimit-remaining-requests", "9".parse().unwrap());
    headers.insert("x-ratelimit-remaining-tokens", "1000".parse().unwrap());
    headers.insert("x-ratelimit-reset-requests", "2m59.56s".parse().unwrap());
    headers.insert("x-ratelimit-reset-tokens", "7.66s".parse().unwrap());
    let now = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    let window = axon_provider_groq::parse_rate_limit_headers(&headers, now).unwrap();
    assert_eq!(window.remaining_requests, Some(9));
    assert_eq!(window.remaining_tokens, Some(1000));
    assert_eq!(
        window.reset_requests_at,
        Some(now + time::Duration::seconds(179) + time::Duration::milliseconds(560))
    );
    assert_eq!(
        window.reset_tokens_at,
        Some(now + time::Duration::milliseconds(7660))
    );
    let _: Option<RateLimitWindow> = None;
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
