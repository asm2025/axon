//! The generic provider presets against the shared compliance suite and their own profiles.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::sync::Arc;

use axon_core::gateway::{
    Content, ContentPart, EffortChoice, EffortValue, FinishReason, FunctionTool, GatewayRequest,
    JsonContent, Message, MessageRole, ReasoningEffort, ReasoningPart, ResponseFormat,
    SamplingSettings, StreamEvent, ToolCallKind, ToolCallPart, ToolChoice, ToolDefinition,
    ToolResultContent, ToolResultPart, WireFormat,
};
use axon_core::{ManualClock, SystemClock};
use axon_http::AddressPolicy;
use axon_provider_generic::{GenericPreset, GenericProvider};
use axon_router::openai_chat::{build_chat_request, join_path};
use axon_router::provider_testkit::{ProviderSuiteAdapter, run_provider_suite};
use axon_router::{MAX_COLLECTED_BYTES, OpenedCredential, Provider, ProviderError};
use secrecy::SecretString;
use time::{Duration, OffsetDateTime};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A body that streams, and whose assistant messages carry their reasoning in `field`.
fn check_body(body: &serde_json::Value, field: &str) -> Result<(), String> {
    if body["stream"] != true {
        return Err("it does not stream".to_owned());
    }
    let messages = body["messages"].as_array().ok_or("it has no messages")?;
    for message in messages.iter().filter(|m| m["role"] == "assistant") {
        if message[field] != "thinking" {
            return Err(format!("the assistant message has no {field}"));
        }
    }
    Ok(())
}

struct Adapter {
    preset: GenericPreset,
}

impl ProviderSuiteAdapter for Adapter {
    fn provider(&self, base_url: Url) -> Arc<dyn Provider> {
        let http = axon_http::testkit::test_client().unwrap();
        Arc::new(GenericProvider::with_base_url(
            self.preset,
            base_url,
            http,
            Arc::new(SystemClock),
        ))
    }

    fn credential(&self) -> OpenedCredential {
        OpenedCredential {
            secret: Some(SecretString::from("sk-SENTINEL_KEY_VALUE".to_owned())),
            config: BTreeMap::new(),
        }
    }

    fn check_request(&self, body: &serde_json::Value) -> Result<(), String> {
        check_body(body, "reasoning_content")
    }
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

#[tokio::test]
async fn deepseek_passes_shared_provider_suite() {
    let adapter = Adapter {
        preset: GenericPreset::DeepSeek,
    };
    run_provider_suite(&adapter).await;
}

#[tokio::test]
async fn custom_passes_shared_provider_suite() {
    let adapter = Adapter {
        preset: GenericPreset::Custom,
    };
    run_provider_suite(&adapter).await;
}

#[test]
fn stream_options_follow_each_preset() {
    for preset in GenericPreset::ALL {
        let profile = preset.profile();
        let mut req = request("m");
        let (body, _) = build_chat_request(&req, "m", &EffortChoice::Unset, &profile);
        match preset {
            GenericPreset::DeepSeek | GenericPreset::Fireworks | GenericPreset::Cerebras => {
                assert_eq!(body["stream_options"]["include_usage"], true, "{preset:?}");
            }
            GenericPreset::Mistral | GenericPreset::Together | GenericPreset::Abacus => {
                assert!(body.get("stream_options").is_none(), "{preset:?}");
            }
            GenericPreset::Custom => {
                assert!(body.get("stream_options").is_none());
                req.include_usage = true;
                let (body, _) = build_chat_request(&req, "m", &EffortChoice::Unset, &profile);
                assert_eq!(body["stream_options"]["include_usage"], true);
            }
        }
    }
}

#[test]
fn presets_name_settings_as_their_api_does() {
    let mut req = request("m");
    req.sampling.seed = Some(7);
    req.sampling.top_k = Some(5);
    req.max_output_tokens = Some(100);
    let (mistral, _) = build_chat_request(
        &req,
        "m",
        &EffortChoice::Unset,
        &GenericPreset::Mistral.profile(),
    );
    assert_eq!(mistral["random_seed"], 7);
    assert!(mistral.get("seed").is_none());
    let (deepseek, dropped) = build_chat_request(
        &req,
        "m",
        &EffortChoice::Unset,
        &GenericPreset::DeepSeek.profile(),
    );
    assert!(deepseek.get("seed").is_none());
    assert!(dropped.contains(&"seed".to_owned()));
    assert!(dropped.contains(&"top_k".to_owned()));
    let (abacus, dropped) = build_chat_request(
        &req,
        "m",
        &EffortChoice::Unknown(ReasoningEffort::High),
        &GenericPreset::Abacus.profile(),
    );
    assert!(abacus.get("reasoning_effort").is_none());
    assert!(dropped.contains(&"reasoning_effort".to_owned()));
    assert_eq!(mistral["max_tokens"], 100);
    let cerebras = build_chat_request(
        &req,
        "m",
        &EffortChoice::Unset,
        &GenericPreset::Cerebras.profile(),
    )
    .0;
    assert_eq!(cerebras["max_completion_tokens"], 100);
}

#[test]
fn reasoning_effort_follows_each_preset() {
    let cases: &[(GenericPreset, ReasoningEffort, Option<&str>)] = &[
        (
            GenericPreset::DeepSeek,
            ReasoningEffort::Minimal,
            Some("low"),
        ),
        (
            GenericPreset::DeepSeek,
            ReasoningEffort::Medium,
            Some("high"),
        ),
        (
            GenericPreset::DeepSeek,
            ReasoningEffort::XHigh,
            Some("high"),
        ),
        (
            GenericPreset::Mistral,
            ReasoningEffort::Medium,
            Some("medium"),
        ),
        (GenericPreset::Together, ReasoningEffort::None, None),
        (
            GenericPreset::Together,
            ReasoningEffort::Minimal,
            Some("low"),
        ),
        (
            GenericPreset::Together,
            ReasoningEffort::XHigh,
            Some("high"),
        ),
        (
            GenericPreset::Fireworks,
            ReasoningEffort::Minimal,
            Some("low"),
        ),
        (GenericPreset::Fireworks, ReasoningEffort::Max, Some("max")),
        (
            GenericPreset::Cerebras,
            ReasoningEffort::Minimal,
            Some("minimal"),
        ),
        (GenericPreset::Abacus, ReasoningEffort::Low, None),
    ];
    for (preset, level, expected) in cases {
        let (body, dropped) = build_chat_request(
            &request("m"),
            "m",
            &EffortChoice::Unknown(*level),
            &preset.profile(),
        );
        if let Some(name) = expected {
            assert_eq!(body["reasoning_effort"], *name, "{preset:?} {level:?}");
        } else {
            assert!(
                body.get("reasoning_effort").is_none(),
                "{preset:?} {level:?}"
            );
            assert!(
                dropped.contains(&"reasoning_effort".to_owned()),
                "{preset:?} {level:?}"
            );
        }
    }
    // The table is not used for any other choice.
    let (body, _) = build_chat_request(
        &request("m"),
        "m",
        &EffortChoice::Level(ReasoningEffort::High),
        &GenericPreset::Abacus.profile(),
    );
    assert_eq!(body["reasoning_effort"], "high");
}

#[test]
fn custom_sends_effort_values_with_their_type() {
    for value in [
        EffortValue::Text("ultra".into()),
        EffortValue::Number(8192.into()),
        EffortValue::Number(serde_json::Number::from_f64(0.5).unwrap()),
        EffortValue::Bool(true),
        EffortValue::Bool(false),
    ] {
        let (body, _) = build_chat_request(
            &request("m"),
            "m",
            &EffortChoice::Value(value.clone()),
            &GenericPreset::Custom.profile(),
        );
        assert_eq!(
            body["reasoning_effort"],
            serde_json::to_value(&value).unwrap()
        );
    }
}

fn thread_with_reasoning() -> GatewayRequest {
    let mut req = request("m");
    req.tools = vec![ToolDefinition::Function(FunctionTool {
        name: "read".into(),
        namespace: None,
        description: None,
        parameters: JsonContent::new(serde_json::json!({"type": "object"})),
        strict: None,
        deferred: false,
        cache_control: None,
    })];
    req.messages = vec![
        Message {
            role: MessageRole::User,
            parts: vec![ContentPart::Text {
                text: Content::new("go"),
                cache_control: None,
                opaque: None,
            }],
        },
        Message {
            role: MessageRole::Assistant,
            parts: vec![
                ContentPart::Reasoning(ReasoningPart {
                    text: Some(Content::new("think")),
                    redacted: false,
                    cache_control: None,
                    opaque: None,
                }),
                ContentPart::ToolCall(ToolCallPart {
                    id: "c1".into(),
                    name: "read".into(),
                    namespace: None,
                    kind: ToolCallKind::Function {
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
                    text: Content::new("res"),
                }],
                is_error: false,
                cache_control: None,
                opaque: None,
            })],
        },
    ];
    req
}

#[test]
fn reasoning_history_follows_each_preset() {
    let req = thread_with_reasoning();
    let assistant = |body: &serde_json::Value| body["messages"][1].clone();
    for preset in GenericPreset::ALL {
        let (body, _) = build_chat_request(&req, "m", &EffortChoice::Unset, &preset.profile());
        let message = assistant(&body);
        match preset {
            GenericPreset::DeepSeek
            | GenericPreset::Together
            | GenericPreset::Fireworks
            | GenericPreset::Custom => {
                assert_eq!(message["reasoning_content"], "think", "{preset:?}");
                assert!(message.get("reasoning").is_none(), "{preset:?}");
            }
            GenericPreset::Cerebras => {
                assert_eq!(message["reasoning"], "think", "{preset:?}");
                assert!(message.get("reasoning_content").is_none(), "{preset:?}");
            }
            GenericPreset::Mistral => {
                assert!(
                    message["content"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|part| part["type"] == "thinking"),
                    "{message}"
                );
            }
            GenericPreset::Abacus => {
                assert!(
                    message.get("reasoning").is_none()
                        && message.get("reasoning_content").is_none()
                );
            }
        }
    }
}

#[test]
fn deepseek_turns_thinking_off_when_reasoning_is_lost() {
    let mut req = thread_with_reasoning();
    // Remove the reasoning part from the assistant message.
    req.messages[1]
        .parts
        .retain(|part| !matches!(part, ContentPart::Reasoning(_)));
    let profile = GenericPreset::DeepSeek.profile();
    for effort in [
        EffortChoice::Unset,
        EffortChoice::Level(ReasoningEffort::High),
        EffortChoice::Value(EffortValue::Text("high".into())),
    ] {
        let (body, dropped) = build_chat_request(&req, "m", &effort, &profile);
        assert_eq!(body["reasoning_effort"], "none", "{effort:?}");
        assert!(
            dropped.contains(&"reasoning_effort".to_owned()),
            "{effort:?}"
        );
    }
    for none in [
        EffortChoice::Level(ReasoningEffort::None),
        EffortChoice::Value(EffortValue::Text("none".into())),
        EffortChoice::Unknown(ReasoningEffort::None),
    ] {
        let (body, dropped) = build_chat_request(&req, "m", &none, &profile);
        assert_eq!(body["reasoning_effort"], "none", "{none:?}");
        assert!(
            !dropped.contains(&"reasoning_effort".to_owned()),
            "{none:?}"
        );
    }
    // Without tools the chosen effort goes out.
    req.tools.clear();
    let (body, _) = build_chat_request(
        &req,
        "m",
        &EffortChoice::Level(ReasoningEffort::High),
        &profile,
    );
    assert_eq!(body["reasoning_effort"], "high");
}

#[test]
fn deepseek_turns_thinking_off_for_a_forced_tool() {
    let mut req = thread_with_reasoning();
    req.extra_fields.insert(
        "thinking".into(),
        JsonContent::new(serde_json::json!({"type": "enabled"})),
    );
    let profile = GenericPreset::DeepSeek.profile();
    for choice in [
        ToolChoice::Required,
        ToolChoice::Specific {
            name: "read".into(),
            namespace: None,
        },
    ] {
        req.tool_choice = choice;
        let (body, dropped) = build_chat_request(
            &req,
            "m",
            &EffortChoice::Level(ReasoningEffort::High),
            &profile,
        );
        assert_eq!(body["reasoning_effort"], "none");
        assert!(body.get("thinking").is_none());
        assert!(dropped.contains(&"reasoning_effort".to_owned()));
        assert!(dropped.contains(&"thinking".to_owned()));
        let (_, dropped) = build_chat_request(
            &req,
            "m",
            &EffortChoice::Level(ReasoningEffort::None),
            &profile,
        );
        assert!(!dropped.contains(&"reasoning_effort".to_owned()));
    }
    req.tool_choice = ToolChoice::Auto;
    let (body, dropped) = build_chat_request(
        &req,
        "m",
        &EffortChoice::Level(ReasoningEffort::High),
        &profile,
    );
    assert_eq!(body["reasoning_effort"], "high");
    assert_eq!(body["thinking"]["type"], "enabled");
    assert!(!dropped.contains(&"thinking".to_owned()));
    let (body, _) = build_chat_request(
        &req,
        "m",
        &EffortChoice::Level(ReasoningEffort::High),
        &GenericPreset::Custom.profile(),
    );
    assert_eq!(body["reasoning_effort"], "high");
}

#[test]
fn extra_fields_follow_each_preset() {
    let mut req = request("m");
    for name in ["store", "user", "metadata", "prompt_cache_key"] {
        req.extra_fields
            .insert(name.into(), JsonContent::new(serde_json::json!("v")));
    }
    let (mistral, dropped) = build_chat_request(
        &req,
        "m",
        &EffortChoice::Unset,
        &GenericPreset::Mistral.profile(),
    );
    assert!(mistral.get("metadata").is_some() && mistral.get("prompt_cache_key").is_some());
    assert!(mistral.get("store").is_none() && mistral.get("user").is_none());
    assert!(dropped.contains(&"store".to_owned()) && dropped.contains(&"user".to_owned()));
    let (fireworks, _) = build_chat_request(
        &req,
        "m",
        &EffortChoice::Unset,
        &GenericPreset::Fireworks.profile(),
    );
    for name in ["store", "user", "metadata", "prompt_cache_key"] {
        assert_eq!(fireworks[name], "v");
    }
    // Anthropic source never passes extra fields on.
    req.source_format = Some(WireFormat::AnthropicMessages);
    let (body, dropped) = build_chat_request(
        &req,
        "m",
        &EffortChoice::Unset,
        &GenericPreset::Fireworks.profile(),
    );
    assert!(body.get("store").is_none());
    assert!(dropped.contains(&"store".to_owned()));
}

#[test]
fn custom_base_url_works_with_and_without_a_trailing_slash() {
    for base in ["https://host/v1", "https://host/v1/"] {
        let url = Url::parse(base).unwrap();
        assert_eq!(
            join_path(&url, "chat/completions").as_str(),
            "https://host/v1/chat/completions"
        );
        assert_eq!(join_path(&url, "models").as_str(), "https://host/v1/models");
    }
}

#[tokio::test]
async fn custom_endpoint_reads_non_streaming_json_fallback() {
    let server = MockServer::start().await;
    let body = serde_json::json!({
        "id": "r1", "model": "m",
        "choices": [{"index": 0, "message": {
            "role": "assistant", "content": "hello",
            "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "read", "arguments": "{}"}}]
        }, "finish_reason": "tool_calls"}],
        "usage": {"prompt_tokens": 3, "completion_tokens": 4}
    });
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/json")
                .set_body_json(body),
        )
        .mount(&server)
        .await;
    let http = axon_http::testkit::test_client().unwrap();
    let provider = GenericProvider::with_base_url(
        GenericPreset::Custom,
        Url::parse(&format!("{}/v1", server.uri())).unwrap(),
        http,
        Arc::new(SystemClock),
    );
    let credential = OpenedCredential {
        secret: None,
        config: BTreeMap::new(),
    };
    let mut req = request("m");
    req.stream = false;
    let call = provider
        .call(&req, "m", &credential, &EffortChoice::Unset)
        .await
        .unwrap();
    let mut stream = call.stream;
    let mut events = Vec::new();
    while let Some(item) = stream.next().await {
        events.push(item.unwrap());
    }
    assert!(events.iter().any(
        |event| matches!(event, StreamEvent::TextDelta { text, .. } if text.as_str() == "hello")
    ));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, StreamEvent::ToolCallStart { .. }))
    );
    assert!(events.iter().any(|event| matches!(
        event,
        StreamEvent::Finish {
            reason: FinishReason::ToolCalls
        }
    )));
}

#[test]
fn capabilities_lists_are_consistent() {
    for preset in GenericPreset::ALL {
        let descriptor = preset.descriptor();
        assert_eq!(descriptor.id, preset.id());
        assert_eq!(
            descriptor.capabilities.any_effort_value,
            preset == GenericPreset::Custom
        );
    }
}

/// Every preset with what it sends for each level of a model whose levels axon does not know, in
/// the order of `ReasoningEffort::ALL`.
const EFFORT_TABLE: [(GenericPreset, [Option<&str>; 7]); 7] = {
    const SAME: [Option<&str>; 7] = [
        Some("none"),
        Some("minimal"),
        Some("low"),
        Some("medium"),
        Some("high"),
        Some("xhigh"),
        Some("max"),
    ];
    [
        (
            GenericPreset::DeepSeek,
            [
                Some("none"),
                Some("low"),
                Some("low"),
                Some("high"),
                Some("high"),
                Some("high"),
                Some("max"),
            ],
        ),
        (GenericPreset::Mistral, SAME),
        (
            GenericPreset::Together,
            [
                None,
                Some("low"),
                Some("low"),
                Some("medium"),
                Some("high"),
                Some("high"),
                Some("max"),
            ],
        ),
        (
            GenericPreset::Fireworks,
            [
                Some("none"),
                Some("low"),
                Some("low"),
                Some("medium"),
                Some("high"),
                Some("xhigh"),
                Some("max"),
            ],
        ),
        (GenericPreset::Cerebras, SAME),
        (GenericPreset::Abacus, [None; 7]),
        (GenericPreset::Custom, SAME),
    ]
};

#[test]
fn every_level_of_every_preset_follows_the_table() {
    let levels = [
        ReasoningEffort::None,
        ReasoningEffort::Minimal,
        ReasoningEffort::Low,
        ReasoningEffort::Medium,
        ReasoningEffort::High,
        ReasoningEffort::XHigh,
        ReasoningEffort::Max,
    ];
    for (preset, expected) in EFFORT_TABLE {
        for (level, expected) in levels.into_iter().zip(expected) {
            let (body, dropped) = build_chat_request(
                &request("m"),
                "m",
                &EffortChoice::Unknown(level),
                &preset.profile(),
            );
            let sent = body.get("reasoning_effort").and_then(|v| v.as_str());
            assert_eq!(sent, expected, "{preset:?} {level:?}");
            assert_eq!(
                dropped.contains(&"reasoning_effort".to_owned()),
                expected.is_none(),
                "{preset:?} {level:?}"
            );
        }
    }
}

fn keyless() -> OpenedCredential {
    OpenedCredential {
        secret: None,
        config: BTreeMap::new(),
    }
}

fn provider_at(preset: GenericPreset, server: &MockServer) -> GenericProvider {
    GenericProvider::with_base_url(
        preset,
        Url::parse(&server.uri()).unwrap(),
        axon_http::testkit::test_client().unwrap(),
        Arc::new(SystemClock),
    )
}

/// A server that answers every request with `answer`.
async fn answering(answer: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(answer)
        .mount(&server)
        .await;
    server
}

fn sse(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body.to_owned(), "text/event-stream")
}

#[tokio::test]
async fn custom_keyless_omits_authorization_and_refuses_blocked_private_host() {
    let server = answering(sse("data: [DONE]\n\n")).await;
    provider_at(GenericPreset::Custom, &server)
        .call(&request("m"), "m", &keyless(), &EffortChoice::Unset)
        .await
        .unwrap();
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(!requests[0].headers.contains_key("authorization"));

    // The real path of a user's URL: from the key's configuration, through the address rule.
    let options = axon_http::testkit::test_options().with_address_policy(AddressPolicy::default());
    let provider = GenericProvider::new(
        GenericPreset::Custom,
        axon_http::HttpClient::new(&options).unwrap(),
        Arc::new(SystemClock),
    );
    let mut credential = keyless();
    credential
        .config
        .insert("base_url".into(), "http://10.1.2.3:8080/v1".into());
    let refused = ProviderError::Rejected {
        message: Content::new("the address of this provider is not allowed"),
    };
    let error = provider
        .call(&request("m"), "m", &credential, &EffortChoice::Unset)
        .await
        .err();
    assert_eq!(error, Some(refused.clone()));
    assert_eq!(provider.check_key(&credential).await, Err(refused));
}

#[tokio::test]
async fn a_check_fails_a_key_only_when_it_is_refused() {
    for status in [400_u16, 401, 403, 404, 405, 500] {
        let server = answering(ResponseTemplate::new(status)).await;
        let error = provider_at(GenericPreset::Custom, &server)
            .check_key(&keyless())
            .await
            .unwrap_err();
        match status {
            401 | 403 => assert_eq!(error, ProviderError::AuthFailed { status }),
            _ => assert!(
                !matches!(
                    error,
                    ProviderError::AuthFailed { .. } | ProviderError::Rejected { .. }
                ),
                "{status}: {error:?}"
            ),
        }
    }
}

#[tokio::test]
async fn a_limited_check_and_model_list_keep_the_wait_and_the_window() {
    let server = answering(
        ResponseTemplate::new(429)
            .insert_header("retry-after", "7")
            .insert_header("x-ratelimit-remaining-requests", "0"),
    )
    .await;
    let provider = provider_at(GenericPreset::Custom, &server);
    for error in [
        provider.check_key(&keyless()).await.unwrap_err(),
        provider.list_models(&keyless()).await.unwrap_err(),
    ] {
        let ProviderError::RateLimited {
            retry_after,
            rate_limit,
        } = error
        else {
            unreachable!("{error:?}")
        };
        assert_eq!(retry_after, Some(std::time::Duration::from_secs(7)));
        assert_eq!(rate_limit.unwrap().remaining_requests, Some(0));
    }
}

#[tokio::test]
async fn a_page_that_is_no_model_list_does_not_validate_a_key() {
    for answer in [
        ResponseTemplate::new(200).set_body_raw("<html>maintenance</html>", "text/html"),
        ResponseTemplate::new(200).set_body_json(serde_json::json!({"status": "ok"})),
    ] {
        let server = answering(answer).await;
        let provider = provider_at(GenericPreset::Custom, &server);
        let transient = ProviderError::Transient {
            status: None,
            retry_after: None,
        };
        assert_eq!(provider.check_key(&keyless()).await, Err(transient.clone()));
        assert_eq!(
            provider.list_models(&keyless()).await.unwrap_err(),
            transient
        );
    }
}

#[tokio::test]
async fn a_model_list_that_stalls_is_a_timeout() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 100\r\n\r\n{")
            .unwrap();
        // The rest of the body never comes; this ends when the client hangs up.
        let _ = stream.read_to_end(&mut Vec::new());
    });
    let mut options = axon_http::testkit::test_options();
    options.request_timeout = std::time::Duration::from_millis(300);
    let provider = GenericProvider::with_base_url(
        GenericPreset::Custom,
        url,
        axon_http::HttpClient::new(&options).unwrap(),
        Arc::new(SystemClock),
    );
    assert_eq!(
        provider.list_models(&keyless()).await.unwrap_err(),
        ProviderError::Timeout
    );
}

#[tokio::test]
async fn a_model_list_over_one_mebibyte_is_read() {
    let padding = "x".repeat(1024);
    let data: Vec<_> = (0..2048)
        .map(|index| serde_json::json!({"id": format!("m{index}"), "description": padding}))
        .collect();
    let server =
        answering(ResponseTemplate::new(200).set_body_json(serde_json::json!({"data": data})))
            .await;
    let provider = provider_at(GenericPreset::Custom, &server);
    assert_eq!(provider.list_models(&keyless()).await.unwrap().len(), 2048);
    assert_eq!(provider.check_key(&keyless()).await, Ok(()));
}

#[tokio::test]
async fn usage_on_the_finish_chunk_is_read() {
    let server = answering(sse(concat!(
        r#"data: {"id":"1","model":"m","choices":[{"delta":{"content":"hi"},"finish_reason":"stop"}],"usage":{"prompt_tokens":9,"completion_tokens":2,"prompt_cache_hit_tokens":4}}"#,
        "\n\ndata: [DONE]\n\n"
    )))
    .await;
    let mut call = provider_at(GenericPreset::DeepSeek, &server)
        .call(&request("m"), "m", &keyless(), &EffortChoice::Unset)
        .await
        .unwrap();
    let mut events = Vec::new();
    while let Some(item) = call.stream.next().await {
        events.push(item.unwrap());
    }
    assert!(events.iter().any(|event| matches!(
        event,
        StreamEvent::Usage(usage) if usage.input_tokens == 9 && usage.output_tokens == 2
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        StreamEvent::Finish {
            reason: FinishReason::Stop
        }
    )));
}

/// A whole answer with `size` bytes of text.
fn completion(size: usize) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "choices": [{"message": {"content": "x".repeat(size)}, "finish_reason": "stop"}]
    }))
}

#[tokio::test]
async fn a_json_answer_is_read_up_to_the_collected_limit() {
    let size = 2 * 1024 * 1024;
    let server = answering(completion(size)).await;
    let mut call = provider_at(GenericPreset::Custom, &server)
        .call(&request("m"), "m", &keyless(), &EffortChoice::Unset)
        .await
        .unwrap();
    let mut read = 0;
    while let Some(item) = call.stream.next().await {
        if let StreamEvent::TextDelta { text, .. } = item.unwrap() {
            read += text.as_str().len();
        }
    }
    assert_eq!(read, size);

    let server = answering(completion(MAX_COLLECTED_BYTES + 1)).await;
    let error = provider_at(GenericPreset::Custom, &server)
        .call(&request("m"), "m", &keyless(), &EffortChoice::Unset)
        .await
        .err();
    assert_eq!(error, Some(ProviderError::AnswerTooLarge));
}

/// Headers, then the remaining requests and tokens, and when each resets.
type LimitCase = (
    &'static [(&'static str, &'static str)],
    (Option<u64>, Option<u64>),
    (Option<Duration>, Option<Duration>),
);

#[tokio::test]
async fn rate_limit_header_parsing_handles_standard_mistral_and_cerebras_headers() {
    let now = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    let cases: [LimitCase; 5] = [
        (
            &[
                ("x-ratelimit-remaining-requests", "9"),
                ("x-ratelimit-remaining-tokens", "1000"),
                ("x-ratelimit-reset-requests", "2m30s"),
                ("x-ratelimit-reset-tokens", "500ms"),
            ],
            (Some(9), Some(1000)),
            (
                Some(Duration::seconds(150)),
                Some(Duration::milliseconds(500)),
            ),
        ),
        (
            &[
                ("x-ratelimit-remaining-req-minute", "3"),
                ("x-ratelimit-remaining-tokens-minute", "70"),
            ],
            (Some(3), Some(70)),
            (None, None),
        ),
        (
            &[
                ("x-ratelimit-remaining-requests-day", "5"),
                ("x-ratelimit-remaining-tokens-minute", "60"),
                ("x-ratelimit-reset-requests-day", "33011.5"),
                ("x-ratelimit-reset-tokens-minute", "11"),
            ],
            (Some(5), Some(60)),
            (
                Some(Duration::milliseconds(33_011_500)),
                Some(Duration::seconds(11)),
            ),
        ),
        (
            &[("x-ratelimit-reset-requests", "2027-01-15T08:01:00Z")],
            (None, None),
            (Some(Duration::seconds(60)), None),
        ),
        (
            &[
                ("x-ratelimit-remaining-requests", "many"),
                ("x-ratelimit-remaining-tokens", "1"),
            ],
            (None, Some(1)),
            (None, None),
        ),
    ];
    for (headers, (requests, tokens), (reset_requests, reset_tokens)) in cases {
        let mut answer = sse("data: [DONE]\n\n");
        for (name, value) in headers {
            answer = answer.insert_header(*name, *value);
        }
        let server = answering(answer).await;
        let provider = GenericProvider::with_base_url(
            GenericPreset::Custom,
            Url::parse(&server.uri()).unwrap(),
            axon_http::testkit::test_client().unwrap(),
            Arc::new(ManualClock::new(now)),
        );
        let window = provider
            .call(&request("m"), "m", &keyless(), &EffortChoice::Unset)
            .await
            .unwrap()
            .rate_limit
            .unwrap();
        assert_eq!(window.remaining_requests, requests, "{headers:?}");
        assert_eq!(window.remaining_tokens, tokens, "{headers:?}");
        assert_eq!(
            window.reset_requests_at,
            reset_requests.map(|wait| now + wait),
            "{headers:?}"
        );
        assert_eq!(
            window.reset_tokens_at,
            reset_tokens.map(|wait| now + wait),
            "{headers:?}"
        );
    }
}

#[tokio::test]
async fn a_retry_after_date_is_counted_from_the_clock() {
    let server = answering(
        ResponseTemplate::new(429).insert_header("retry-after", "Fri, 15 Jan 2027 08:01:00 GMT"),
    )
    .await;
    let provider = GenericProvider::with_base_url(
        GenericPreset::Custom,
        Url::parse(&server.uri()).unwrap(),
        axon_http::testkit::test_client().unwrap(),
        Arc::new(ManualClock::new(
            OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap(),
        )),
    );
    let error = provider
        .call(&request("m"), "m", &keyless(), &EffortChoice::Unset)
        .await
        .err();
    assert!(
        matches!(
            &error,
            Some(ProviderError::RateLimited { retry_after: Some(wait), .. }) if wait.as_secs() == 60
        ),
        "{error:?}"
    );
}

#[test]
fn only_mistral_takes_media_in_a_tool_message() {
    let mut req = thread_with_reasoning();
    let ContentPart::ToolResult(result) = &mut req.messages[2].parts[0] else {
        unreachable!("the third message is a tool result");
    };
    result.content.push(ToolResultContent::Image {
        source: axon_core::gateway::MediaSource::Base64 {
            media_type: "image/png".into(),
            data: Content::new("AAAA"),
        },
        detail: None,
    });
    for preset in GenericPreset::ALL {
        let (body, _) = build_chat_request(&req, "m", &EffortChoice::Unset, &preset.profile());
        let messages = body["messages"].as_array().unwrap();
        assert!(body.to_string().contains("image/png"), "{preset:?}");
        assert_eq!(
            messages.len() == 3,
            preset == GenericPreset::Mistral,
            "{preset:?}"
        );
    }
}

#[test]
fn only_deepseek_turns_thinking_off_for_a_forced_tool() {
    let mut req = thread_with_reasoning();
    let sent = |req: &GatewayRequest, effort: &EffortChoice, preset: GenericPreset| {
        let (body, dropped) = build_chat_request(req, "m", effort, &preset.profile());
        (
            body.get("reasoning_effort").cloned(),
            dropped.contains(&"reasoning_effort".to_owned()),
        )
    };
    let high = EffortChoice::Level(ReasoningEffort::High);
    for choice in [
        ToolChoice::Required,
        ToolChoice::Specific {
            name: "read".into(),
            namespace: None,
        },
    ] {
        req.tool_choice = choice;
        for effort in [&high, &EffortChoice::Unset] {
            assert_eq!(
                sent(&req, effort, GenericPreset::DeepSeek),
                (Some("none".into()), true)
            );
        }
        for preset in GenericPreset::ALL {
            if preset != GenericPreset::DeepSeek {
                assert_eq!(sent(&req, &high, preset), (Some("high".into()), false));
            }
        }
    }
    for choice in [ToolChoice::Auto, ToolChoice::None] {
        req.tool_choice = choice;
        assert_eq!(
            sent(&req, &high, GenericPreset::DeepSeek),
            (Some("high".into()), false)
        );
    }
}

#[test]
fn documents_follow_each_preset_in_user_and_tool_messages() {
    let source = || axon_core::gateway::MediaSource::Base64 {
        media_type: "application/pdf".into(),
        data: Content::new("AAAA"),
    };
    let mut req = thread_with_reasoning();
    req.messages[0].parts.push(ContentPart::Document {
        source: source(),
        filename: Some(Content::new("a.pdf")),
        cache_control: None,
        opaque: None,
    });
    let ContentPart::ToolResult(result) = &mut req.messages[2].parts[0] else {
        unreachable!("the third message is a tool result");
    };
    result.content.push(ToolResultContent::Document {
        source: source(),
        filename: Some(Content::new("a.pdf")),
    });
    let data = "data:application/pdf;base64,AAAA";
    for preset in GenericPreset::ALL {
        let expected = if preset == GenericPreset::Mistral {
            serde_json::json!({"type": "document_url", "document_url": data, "document_name": "a.pdf"})
        } else {
            serde_json::json!({"type": "file", "file": {"file_data": data, "filename": "a.pdf"}})
        };
        let (body, _) = build_chat_request(&req, "m", &EffortChoice::Unset, &preset.profile());
        let chunks = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|message| message["content"].as_array())
            .flatten()
            .filter(|chunk| **chunk == expected)
            .count();
        assert_eq!(chunks, 2, "{preset:?}: {body}");
    }
}
