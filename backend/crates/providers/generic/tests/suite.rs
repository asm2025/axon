//! The generic provider presets against the shared compliance suite and their own profiles.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of an integration test are test code, outside a `#[test]` function"
)]

use std::collections::BTreeMap;
use std::sync::Arc;

use axon_core::SystemClock;
use axon_core::gateway::{
    Content, ContentPart, EffortChoice, EffortValue, FinishReason, FunctionTool, GatewayRequest,
    JsonContent, Message, MessageRole, ReasoningEffort, ReasoningPart, ResponseFormat,
    SamplingSettings, StreamEvent, ToolCallKind, ToolCallPart, ToolChoice, ToolDefinition,
    ToolResultContent, ToolResultPart, WireFormat,
};
use axon_provider_generic::{GenericPreset, GenericProvider, join_path};
use axon_router::openai_chat::build_chat_request;
use axon_router::provider_testkit::{ProviderSuiteAdapter, run_provider_suite};
use axon_router::{OpenedCredential, Provider};
use secrecy::SecretString;
use url::Url;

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
    let (body, dropped) = build_chat_request(
        &req,
        "m",
        &EffortChoice::Level(ReasoningEffort::None),
        &profile,
    );
    assert_eq!(body["reasoning_effort"], "none");
    assert!(!dropped.contains(&"reasoning_effort".to_owned()));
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
fn custom_keyless_omits_authorization_and_presets_join_paths() {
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
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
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
