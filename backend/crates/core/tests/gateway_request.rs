//! The normalized gateway request types and their redacting content newtypes.

use std::collections::BTreeMap;

use axon_core::gateway::{
    CacheControl, CacheTtl, Content, ContentPart, FreeformFormat, FreeformTool, FunctionTool,
    GatewayRequest, HostedTool, ImageDetail, Instruction, JsonContent, MediaSource, Message,
    MessageRole, OpaqueState, ReasoningPart, ReasoningSettings, ResponseFormat, SamplingSettings,
    ToolCallKind, ToolCallPart, ToolChoice, ToolDefinition, ToolResultContent, ToolResultPart,
    WireFormat,
};
use serde_json::json;

#[test]
fn content_types_print_no_content() {
    let content = Content::new("SENTINEL_TEXT");
    let debug = format!("{content:?}");
    assert!(debug.contains(&content.len().to_string()), "{debug}");
    assert!(!debug.contains("SENTINEL_TEXT"), "{debug}");
    assert_eq!(
        serde_json::to_string(&content).unwrap(),
        "\"SENTINEL_TEXT\""
    );
    assert_eq!(content.as_str(), "SENTINEL_TEXT");
    assert!(!content.is_empty());
    assert!(Content::default().is_empty());
    let mut pushed = Content::default();
    pushed.push_str("ab");
    assert_eq!(pushed.len(), 2);
    assert_eq!(pushed.into_string(), "ab");

    let json = JsonContent::new(json!({"key": "SENTINEL_JSON"}));
    let debug = format!("{json:?}");
    assert!(debug.contains("object"), "{debug}");
    assert!(!debug.contains("SENTINEL_JSON"), "{debug}");
    assert_eq!(json.as_value(), &json!({"key": "SENTINEL_JSON"}));
    assert_eq!(
        serde_json::to_value(&json).unwrap(),
        json!({"key": "SENTINEL_JSON"})
    );
    let debug = format!("{:?}", JsonContent::new(json!("SENTINEL_STRING")));
    assert!(debug.contains("string"), "{debug}");
    assert!(!debug.contains("SENTINEL_STRING"), "{debug}");
}

#[test]
fn opaque_state_round_trips_envelope_and_isolates_by_provider() {
    let state = OpaqueState::new("gemini", "sig:with:colons");
    assert_eq!(state.encode_envelope(), "axon:v1:gemini:sig:with:colons");
    let decoded = OpaqueState::decode_envelope(&state.encode_envelope()).unwrap();
    assert_eq!(decoded, state);
    assert_eq!(state.for_provider("gemini"), Some("sig:with:colons"));
    assert_eq!(state.for_provider("anthropic"), None);
    assert_eq!(OpaqueState::decode_envelope("not-an-envelope"), None);
    assert_eq!(OpaqueState::decode_envelope("axon:v1::sig"), None);
    assert_eq!(OpaqueState::decode_envelope("axon:v2:gemini:sig"), None);
}

#[expect(
    clippy::too_many_lines,
    reason = "one fixture holds every message part kind in one value"
)]
fn every_part_message() -> Message {
    Message {
        role: MessageRole::Assistant,
        parts: vec![
            ContentPart::Text {
                text: Content::new("hello"),
                cache_control: Some(CacheControl {
                    ttl: Some(CacheTtl::FiveMinutes),
                }),
                opaque: Some(OpaqueState::new("gemini", "sig-text")),
            },
            ContentPart::Image {
                source: MediaSource::Base64 {
                    media_type: "image/png".into(),
                    data: Content::new("AAAA"),
                },
                detail: Some(ImageDetail::High),
                cache_control: Some(CacheControl {
                    ttl: Some(CacheTtl::OneHour),
                }),
                opaque: None,
            },
            ContentPart::Image {
                source: MediaSource::Url {
                    url: Content::new("https://img.example/a.png"),
                },
                detail: Some(ImageDetail::Auto),
                cache_control: None,
                opaque: None,
            },
            ContentPart::Document {
                source: MediaSource::Base64 {
                    media_type: "application/pdf".into(),
                    data: Content::new("BBBB"),
                },
                filename: Some(Content::new("doc.pdf")),
                cache_control: None,
                opaque: None,
            },
            ContentPart::Document {
                source: MediaSource::Url {
                    url: Content::new("https://doc.example/a.pdf"),
                },
                filename: None,
                cache_control: None,
                opaque: None,
            },
            ContentPart::ToolCall(ToolCallPart {
                id: "call_1".into(),
                name: "read".into(),
                namespace: Some("fs".into()),
                kind: ToolCallKind::Function {
                    arguments: Content::new("{\"path\":\"a\"}"),
                },
                cache_control: None,
                opaque: None,
            }),
            ContentPart::ToolCall(ToolCallPart {
                id: "call_2".into(),
                name: "apply_patch".into(),
                namespace: None,
                kind: ToolCallKind::Freeform {
                    input: Content::new("*** Begin Patch"),
                },
                cache_control: None,
                opaque: Some(OpaqueState::new("gemini", "sig-call")),
            }),
            ContentPart::ToolResult(ToolResultPart {
                tool_call_id: "call_1".into(),
                name: Some("read".into()),
                content: vec![
                    ToolResultContent::Text {
                        text: Content::new("out"),
                    },
                    ToolResultContent::Image {
                        source: MediaSource::Url {
                            url: Content::new("https://img.example/b.png"),
                        },
                        detail: Some(ImageDetail::Low),
                    },
                    ToolResultContent::Document {
                        source: MediaSource::Base64 {
                            media_type: "application/pdf".into(),
                            data: Content::new("CCCC"),
                        },
                        filename: Some(Content::new("result.pdf")),
                    },
                ],
                is_error: true,
                cache_control: None,
                opaque: None,
            }),
            ContentPart::Reasoning(ReasoningPart {
                text: Some(Content::new("thinking")),
                redacted: false,
                cache_control: None,
                opaque: Some(OpaqueState::new("anthropic", "sig-reasoning")),
            }),
            ContentPart::Reasoning(ReasoningPart {
                text: None,
                redacted: true,
                cache_control: None,
                opaque: None,
            }),
        ],
    }
}

#[test]
fn messages_round_trip_through_json() {
    let message = every_part_message();
    let value = serde_json::to_value(&message).unwrap();
    let text = serde_json::to_string(&value).unwrap();
    assert!(text.contains("\"role\":\"assistant\""), "{text}");
    for needle in [
        "\"type\":\"text\"",
        "\"type\":\"image\"",
        "\"type\":\"document\"",
        "\"type\":\"tool_call\"",
        "\"type\":\"tool_result\"",
        "\"type\":\"reasoning\"",
        "\"type\":\"base64\"",
        "\"type\":\"url\"",
        "\"type\":\"function\"",
        "\"type\":\"freeform\"",
        "\"media_type\":\"image/png\"",
        "\"five_minutes\"",
        "\"one_hour\"",
        "\"detail\":\"high\"",
        "\"detail\":\"auto\"",
        "\"detail\":\"low\"",
    ] {
        assert!(text.contains(needle), "{needle} missing in {text}");
    }
    let back: Message = serde_json::from_value(value).unwrap();
    assert_eq!(back, message);

    for (role, text) in [
        (MessageRole::System, "\"system\""),
        (MessageRole::User, "\"user\""),
        (MessageRole::Assistant, "\"assistant\""),
        (MessageRole::Tool, "\"tool\""),
    ] {
        assert_eq!(serde_json::to_string(&role).unwrap(), text);
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one fixture places a sentinel in every content field of one request"
)]
fn debug_output_redacts_all_request_content() {
    let request = GatewayRequest {
        model: "model-name".into(),
        instructions: vec![Instruction {
            text: Content::new("SENTINEL_INSTRUCTION"),
            cache_control: None,
        }],
        messages: vec![
            Message {
                role: MessageRole::User,
                parts: vec![
                    ContentPart::Text {
                        text: Content::new("SENTINEL_USER_TEXT"),
                        cache_control: None,
                        opaque: None,
                    },
                    ContentPart::Image {
                        source: MediaSource::Base64 {
                            media_type: "image/png".into(),
                            data: Content::new("SENTINEL_IMAGE_BASE64"),
                        },
                        detail: None,
                        cache_control: None,
                        opaque: None,
                    },
                    ContentPart::Image {
                        source: MediaSource::Url {
                            url: Content::new("SENTINEL_IMAGE_URL"),
                        },
                        detail: None,
                        cache_control: None,
                        opaque: None,
                    },
                    ContentPart::Document {
                        source: MediaSource::Base64 {
                            media_type: "application/pdf".into(),
                            data: Content::new("SENTINEL_DOC_BASE64"),
                        },
                        filename: Some(Content::new("SENTINEL_DOC_FILENAME")),
                        cache_control: None,
                        opaque: None,
                    },
                ],
            },
            Message {
                role: MessageRole::Assistant,
                parts: vec![
                    ContentPart::Text {
                        text: Content::new("SENTINEL_ASSISTANT_TEXT"),
                        cache_control: None,
                        opaque: None,
                    },
                    ContentPart::ToolCall(ToolCallPart {
                        id: "call_visible".into(),
                        name: "function_visible".into(),
                        namespace: None,
                        kind: ToolCallKind::Function {
                            arguments: Content::new("SENTINEL_FUNCTION_ARGS"),
                        },
                        cache_control: None,
                        opaque: None,
                    }),
                    ContentPart::ToolCall(ToolCallPart {
                        id: "call_free".into(),
                        name: "freeform_visible".into(),
                        namespace: None,
                        kind: ToolCallKind::Freeform {
                            input: Content::new("SENTINEL_FREEFORM_INPUT"),
                        },
                        cache_control: None,
                        opaque: None,
                    }),
                    ContentPart::ToolResult(ToolResultPart {
                        tool_call_id: "result_visible".into(),
                        name: Some("result_name".into()),
                        content: vec![
                            ToolResultContent::Text {
                                text: Content::new("SENTINEL_RESULT_TEXT"),
                            },
                            ToolResultContent::Image {
                                source: MediaSource::Url {
                                    url: Content::new("SENTINEL_RESULT_IMAGE"),
                                },
                                detail: None,
                            },
                            ToolResultContent::Document {
                                source: MediaSource::Url {
                                    url: Content::new("SENTINEL_RESULT_DOCUMENT_URL"),
                                },
                                filename: Some(Content::new("SENTINEL_RESULT_DOCUMENT_FILENAME")),
                            },
                        ],
                        is_error: false,
                        cache_control: None,
                        opaque: None,
                    }),
                    ContentPart::Reasoning(ReasoningPart {
                        text: Some(Content::new("SENTINEL_REASONING")),
                        redacted: false,
                        cache_control: None,
                        opaque: Some(OpaqueState::new("gemini", "SENTINEL_OPAQUE_VALUE")),
                    }),
                ],
            },
        ],
        tools: vec![
            ToolDefinition::Function(FunctionTool {
                name: "function_tool".into(),
                namespace: None,
                description: Some(Content::new("SENTINEL_TOOL_DESCRIPTION")),
                parameters: JsonContent::new(json!({"desc": "SENTINEL_FUNCTION_PARAMETERS"})),
                strict: None,
                deferred: false,
                cache_control: None,
            }),
            ToolDefinition::Freeform(FreeformTool {
                name: "freeform_tool".into(),
                namespace: None,
                description: None,
                format: Some(FreeformFormat {
                    syntax: "lark".into(),
                    definition: Content::new("SENTINEL_FREEFORM_DEFINITION"),
                }),
                deferred: false,
                cache_control: None,
            }),
            ToolDefinition::Hosted(HostedTool {
                name: "web_search".into(),
                config: JsonContent::new(json!({"query": "SENTINEL_HOSTED_CONFIG"})),
                cache_control: None,
            }),
        ],
        tool_choice: ToolChoice::Auto,
        parallel_tool_calls: None,
        response_format: ResponseFormat::JsonSchema {
            name: "schema_name".into(),
            description: Some(Content::new("SENTINEL_SCHEMA_DESCRIPTION")),
            schema: JsonContent::new(json!({"title": "SENTINEL_SCHEMA"})),
            strict: Some(true),
        },
        sampling: SamplingSettings {
            temperature: Some(0.7),
            top_p: None,
            top_k: None,
            frequency_penalty: None,
            presence_penalty: None,
            stop: vec![Content::new("SENTINEL_STOP")],
            seed: None,
        },
        max_output_tokens: None,
        reasoning: Some(ReasoningSettings {
            effort: None,
            budget_tokens: None,
            required: false,
        }),
        stream: false,
        include_usage: false,
        source_format: Some(WireFormat::OpenAiChat),
        extra_fields: BTreeMap::from([(
            "extra".to_owned(),
            JsonContent::new(json!({"x": "SENTINEL_EXTRA"})),
        )]),
    };
    let debug = format!("{request:?}");
    assert!(!debug.contains("SENTINEL"), "{debug}");
    for visible in [
        "model-name",
        "Assistant",
        "User",
        "function_tool",
        "freeform_tool",
        "call_visible",
        "call_free",
        "result_visible",
    ] {
        assert!(debug.contains(visible), "{visible} missing in {debug}");
    }
}

#[test]
fn requested_effort_from_json_reads_levels_values_and_refuses_bad_shapes() {
    use axon_core::gateway::{EffortValue, ReasoningEffort, RequestedEffort};
    for level in ReasoningEffort::ALL {
        assert_eq!(
            RequestedEffort::from_json(&serde_json::json!(level.as_str())),
            Some(RequestedEffort::Level(level))
        );
    }
    assert_eq!(
        RequestedEffort::from_json(&serde_json::json!("ultra")),
        Some(RequestedEffort::Other(EffortValue::Text("ultra".into())))
    );
    assert_eq!(
        RequestedEffort::from_json(&serde_json::json!(8192)),
        Some(RequestedEffort::Other(EffortValue::Number(8192.into())))
    );
    assert_eq!(
        RequestedEffort::from_json(&serde_json::json!(true)),
        Some(RequestedEffort::Other(EffortValue::Bool(true)))
    );
    for bad in [
        serde_json::json!({"level": "high"}),
        serde_json::json!(["high"]),
        serde_json::json!(""),
        serde_json::json!("a".repeat(65)),
        serde_json::json!("bad\u{7}name"),
        serde_json::json!(null),
    ] {
        assert_eq!(RequestedEffort::from_json(&bad), None, "{bad}");
    }
    let debug = format!("{:?}", EffortValue::Text("SENTINEL".into()));
    assert!(!debug.contains("SENTINEL"), "{debug}");
    let debug = format!("{:?}", RequestedEffort::Other(EffortValue::Bool(true)));
    assert!(!debug.contains("true"), "{debug}");
}
