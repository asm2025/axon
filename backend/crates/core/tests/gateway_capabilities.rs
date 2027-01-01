//! What a gateway request requires and what a model or provider lacks.

use std::collections::{BTreeMap, BTreeSet};

use axon_core::gateway::{
    Content, ContentPart, FreeformFormat, FreeformTool, FunctionTool, GatewayRequest, HostedTool,
    ImageDetail, Instruction, JsonContent, MediaSource, Message, MessageRole, MissingCapability,
    ModelCapabilities, ProviderCapabilities, ReasoningEffort, ReasoningEfforts, ReasoningPart,
    ReasoningSettings, RequiredCapabilities, ResponseFormat, SamplingSettings, ToolCallKind,
    ToolCallPart, ToolChoice, ToolDefinition, ToolResultContent, ToolResultPart,
    estimate_response_tokens, estimate_tokens, missing_capabilities,
};
use serde_json::json;

fn request() -> GatewayRequest {
    GatewayRequest {
        model: "model".into(),
        instructions: Vec::new(),
        messages: Vec::new(),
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
        stream: false,
        include_usage: false,
        source_format: None,
        extra_fields: BTreeMap::new(),
    }
}

fn text_message(text: &str) -> Message {
    Message {
        role: MessageRole::User,
        parts: vec![ContentPart::Text {
            text: Content::new(text),
            cache_control: None,
            opaque: None,
        }],
    }
}

fn image(source: MediaSource) -> ContentPart {
    ContentPart::Image {
        source,
        detail: Some(ImageDetail::Auto),
        cache_control: None,
        opaque: None,
    }
}

fn document(source: MediaSource) -> ContentPart {
    ContentPart::Document {
        source,
        filename: None,
        cache_control: None,
        opaque: None,
    }
}

fn function_tool() -> ToolDefinition {
    ToolDefinition::Function(FunctionTool {
        name: "read".into(),
        namespace: None,
        description: Some(Content::new("Reads a file")),
        parameters: JsonContent::new(json!({"type": "object"})),
        strict: None,
        deferred: false,
        cache_control: None,
    })
}

fn freeform_tool() -> ToolDefinition {
    ToolDefinition::Freeform(FreeformTool {
        name: "apply_patch".into(),
        namespace: None,
        description: None,
        format: Some(FreeformFormat {
            syntax: "lark".into(),
            definition: Content::new("grammar"),
        }),
        deferred: false,
        cache_control: None,
    })
}

fn hosted(name: &str) -> ToolDefinition {
    ToolDefinition::Hosted(HostedTool {
        name: name.into(),
        config: JsonContent::new(json!({})),
        cache_control: None,
    })
}

fn model_capable() -> ModelCapabilities {
    ModelCapabilities {
        vision: Some(true),
        documents: Some(true),
        tools: Some(true),
        json_schema: Some(true),
        reasoning: Some(true),
        context_window: Some(128_000),
        max_output_tokens: Some(8_192),
        reasoning_efforts: None,
    }
}

fn provider_capable() -> ProviderCapabilities {
    ProviderCapabilities {
        remote_media: true,
        hosted_tools: BTreeSet::from(["web_search".into()]),
        freeform_tools: true,
        tool_namespaces: true,
        mid_conversation_instructions: true,
        native_format: None,
        any_effort_value: false,
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one test exercises every message part and tool definition kind"
)]
fn required_capabilities_detects_all_parts_and_tool_results() {
    let mut plain = request();
    plain.instructions = vec![Instruction {
        text: Content::new("be brief"),
        cache_control: None,
    }];
    plain.messages = vec![text_message("hello")];
    let required = plain.required_capabilities();
    assert!(!required.vision && !required.documents && !required.tools);
    assert!(!required.json_schema && !required.reasoning && !required.remote_media);
    assert!(required.hosted_tools.is_empty());
    assert!(required.estimated_input_tokens > 0);

    let mut longer = plain.clone();
    longer.messages = vec![text_message(&"hello ".repeat(100))];
    assert!(
        longer.required_capabilities().estimated_input_tokens > required.estimated_input_tokens
    );

    let mut base64_image = request();
    base64_image.messages = vec![Message {
        role: MessageRole::User,
        parts: vec![image(MediaSource::Base64 {
            media_type: "image/png".into(),
            data: Content::new("AAAA"),
        })],
    }];
    let required = base64_image.required_capabilities();
    assert!(required.vision);
    assert!(!required.remote_media);

    let mut url_image = request();
    url_image.messages = vec![Message {
        role: MessageRole::User,
        parts: vec![image(MediaSource::Url {
            url: Content::new("https://img.example/a.png"),
        })],
    }];
    let required = url_image.required_capabilities();
    assert!(required.vision);
    assert!(required.remote_media);

    let mut base64_document = request();
    base64_document.messages = vec![Message {
        role: MessageRole::User,
        parts: vec![document(MediaSource::Base64 {
            media_type: "application/pdf".into(),
            data: Content::new("AAAA"),
        })],
    }];
    let required = base64_document.required_capabilities();
    assert!(required.documents);
    assert!(!required.remote_media);

    let mut tool_results = request();
    tool_results.messages = vec![Message {
        role: MessageRole::Tool,
        parts: vec![ContentPart::ToolResult(ToolResultPart {
            tool_call_id: "call_1".into(),
            name: None,
            content: vec![
                ToolResultContent::Text {
                    text: Content::new("ok"),
                },
                ToolResultContent::Image {
                    source: MediaSource::Url {
                        url: Content::new("https://img.example/b.png"),
                    },
                    detail: None,
                },
                ToolResultContent::Document {
                    source: MediaSource::Base64 {
                        media_type: "application/pdf".into(),
                        data: Content::new("BBBB"),
                    },
                    filename: None,
                },
            ],
            is_error: false,
            cache_control: None,
            opaque: None,
        })],
    }];
    let required = tool_results.required_capabilities();
    assert!(required.tools && required.vision && required.documents && required.remote_media);

    let mut tool_call = request();
    tool_call.messages = vec![Message {
        role: MessageRole::Assistant,
        parts: vec![ContentPart::ToolCall(ToolCallPart {
            id: "call_1".into(),
            name: "read".into(),
            namespace: None,
            kind: ToolCallKind::Function {
                arguments: Content::new("{}"),
            },
            cache_control: None,
            opaque: None,
        })],
    }];
    assert!(tool_call.required_capabilities().tools);

    let mut freeform_only = request();
    freeform_only.tools = vec![freeform_tool()];
    assert!(freeform_only.required_capabilities().tools);

    let mut function_only = request();
    function_only.tools = vec![function_tool()];
    assert!(function_only.required_capabilities().tools);

    let mut hosted_only = request();
    hosted_only.tools = vec![hosted("web_search"), hosted("code_interpreter")];
    let required = hosted_only.required_capabilities();
    assert!(!required.tools);
    assert_eq!(
        required.hosted_tools,
        BTreeSet::from(["web_search".into(), "code_interpreter".into()])
    );

    let mut json_schema = request();
    json_schema.response_format = ResponseFormat::JsonSchema {
        name: "answer".into(),
        description: None,
        schema: JsonContent::new(json!({"type": "object"})),
        strict: None,
    };
    assert!(json_schema.required_capabilities().json_schema);

    let mut json_object = request();
    json_object.response_format = ResponseFormat::JsonObject;
    assert!(!json_object.required_capabilities().json_schema);

    let mut reasoning = request();
    reasoning.messages = vec![Message {
        role: MessageRole::Assistant,
        parts: vec![ContentPart::Reasoning(ReasoningPart {
            text: Some(Content::new("thought")),
            redacted: false,
            cache_control: None,
            opaque: None,
        })],
    }];
    assert!(!reasoning.required_capabilities().reasoning);
}

#[test]
fn reasoning_tuning_alone_does_not_require_reasoning_capability() {
    let mut tuning = request();
    tuning.reasoning = Some(ReasoningSettings {
        effort: Some(axon_core::gateway::RequestedEffort::Level(
            ReasoningEffort::High,
        )),
        budget_tokens: Some(4096),
        required: false,
    });
    assert!(!tuning.required_capabilities().reasoning);

    tuning.reasoning = Some(ReasoningSettings {
        effort: Some(axon_core::gateway::RequestedEffort::Level(
            ReasoningEffort::High,
        )),
        budget_tokens: Some(4096),
        required: true,
    });
    assert!(tuning.required_capabilities().reasoning);
}

#[test]
fn unknown_model_still_checks_provider_capabilities() {
    let mut req = request();
    req.messages = vec![Message {
        role: MessageRole::User,
        parts: vec![
            image(MediaSource::Url {
                url: Content::new("https://img.example/a.png"),
            }),
            document(MediaSource::Base64 {
                media_type: "application/pdf".into(),
                data: Content::new("AAAA"),
            }),
        ],
    }];
    req.tools = vec![hosted("web_search"), function_tool()];
    req.response_format = ResponseFormat::JsonSchema {
        name: "answer".into(),
        description: None,
        schema: JsonContent::new(json!({})),
        strict: None,
    };
    req.reasoning = Some(ReasoningSettings {
        effort: None,
        budget_tokens: None,
        required: true,
    });
    let required = req.required_capabilities();
    assert!(required.vision && required.documents && required.tools);
    assert!(required.json_schema && required.reasoning && required.remote_media);

    let provider = ProviderCapabilities {
        remote_media: false,
        hosted_tools: BTreeSet::new(),
        freeform_tools: true,
        tool_namespaces: true,
        mid_conversation_instructions: true,
        native_format: None,
        any_effort_value: false,
    };
    let missing = missing_capabilities(&required, None, &provider);
    assert_eq!(
        missing,
        BTreeSet::from([
            MissingCapability::HostedTool("web_search".into()),
            MissingCapability::RemoteMedia,
        ])
    );
    assert_eq!(MissingCapability::RemoteMedia.as_str(), "remote_media");
    assert_eq!(
        MissingCapability::HostedTool("web_search".into()).as_str(),
        "web_search"
    );
}

type FlagCase = (fn(&mut ModelCapabilities), MissingCapability, &'static str);

#[test]
fn known_model_reports_exact_missing_capability_wire_names() {
    let required = RequiredCapabilities {
        vision: true,
        documents: true,
        tools: true,
        json_schema: true,
        reasoning: true,
        remote_media: false,
        hosted_tools: BTreeSet::new(),
        estimated_input_tokens: 1,
    };
    let provider = provider_capable();
    let cases: [FlagCase; 5] = [
        (
            |model| model.vision = Some(false),
            MissingCapability::Vision,
            "vision",
        ),
        (
            |model| model.documents = Some(false),
            MissingCapability::Documents,
            "documents",
        ),
        (
            |model| model.tools = Some(false),
            MissingCapability::Tools,
            "tools",
        ),
        (
            |model| model.json_schema = Some(false),
            MissingCapability::JsonSchema,
            "json_schema",
        ),
        (
            |model| model.reasoning = Some(false),
            MissingCapability::Reasoning,
            "reasoning",
        ),
    ];
    for (disable, expected, name) in cases {
        let mut model = model_capable();
        disable(&mut model);
        let missing = missing_capabilities(&required, Some(&model), &provider);
        assert_eq!(missing, BTreeSet::from([expected.clone()]), "{name}");
        assert_eq!(expected.as_str(), name);
    }
    let missing = missing_capabilities(&required, Some(&model_capable()), &provider);
    assert!(missing.is_empty());
}

#[test]
fn every_missing_capability_is_reported() {
    let mut req = request();
    req.messages = vec![Message {
        role: MessageRole::User,
        parts: vec![image(MediaSource::Url {
            url: Content::new("https://img.example/a.png"),
        })],
    }];
    req.tools = vec![hosted("web_search")];
    let required = req.required_capabilities();
    let neither = ProviderCapabilities {
        remote_media: false,
        hosted_tools: BTreeSet::new(),
        freeform_tools: true,
        tool_namespaces: true,
        mid_conversation_instructions: true,
        native_format: None,
        any_effort_value: false,
    };
    let both = missing_capabilities(&required, None, &neither);
    assert_eq!(
        both,
        BTreeSet::from([
            MissingCapability::HostedTool("web_search".into()),
            MissingCapability::RemoteMedia,
        ])
    );
    let only_hosted = ProviderCapabilities {
        remote_media: true,
        ..neither
    };
    let second = missing_capabilities(&required, None, &only_hosted);
    assert_eq!(
        second,
        BTreeSet::from([MissingCapability::HostedTool("web_search".into())])
    );
    let shared: BTreeSet<MissingCapability> = both.intersection(&second).cloned().collect();
    assert_eq!(
        shared,
        BTreeSet::from([MissingCapability::HostedTool("web_search".into())])
    );

    assert_eq!(estimate_tokens(""), 0);
    assert_eq!(estimate_tokens("abcd"), 1);
    assert_eq!(estimate_tokens("abcde"), 2);
}

#[test]
fn unknown_flags_are_not_missing() {
    let mut req = request();
    req.messages = vec![Message {
        role: MessageRole::User,
        parts: vec![
            image(MediaSource::Url {
                url: Content::new("https://img.example/a.png"),
            }),
            document(MediaSource::Base64 {
                media_type: "application/pdf".into(),
                data: Content::new("AAAA"),
            }),
        ],
    }];
    req.tools = vec![function_tool(), hosted("web_search")];
    req.response_format = ResponseFormat::JsonSchema {
        name: "answer".into(),
        description: None,
        schema: JsonContent::new(json!({})),
        strict: None,
    };
    req.reasoning = Some(ReasoningSettings {
        effort: None,
        budget_tokens: None,
        required: true,
    });
    let required = req.required_capabilities();
    let provider = ProviderCapabilities {
        remote_media: false,
        hosted_tools: BTreeSet::new(),
        freeform_tools: true,
        tool_namespaces: true,
        mid_conversation_instructions: true,
        native_format: None,
        any_effort_value: false,
    };
    let unknown = ModelCapabilities::default();
    assert_eq!(unknown.vision, None);
    assert_eq!(unknown.documents, None);
    assert_eq!(unknown.tools, None);
    assert_eq!(unknown.json_schema, None);
    assert_eq!(unknown.reasoning, None);
    assert_eq!(unknown.context_window, None);
    assert_eq!(unknown.max_output_tokens, None);
    let missing = missing_capabilities(&required, Some(&unknown), &provider);
    assert_eq!(
        missing,
        BTreeSet::from([
            MissingCapability::HostedTool("web_search".into()),
            MissingCapability::RemoteMedia,
        ])
    );
}

#[test]
fn known_capabilities_win_field_by_field() {
    let base = ModelCapabilities {
        vision: Some(false),
        documents: None,
        tools: Some(true),
        json_schema: None,
        reasoning: Some(false),
        context_window: Some(1_000),
        max_output_tokens: None,
        reasoning_efforts: None,
    };
    let fallback = ModelCapabilities {
        vision: Some(true),
        documents: Some(true),
        tools: Some(false),
        json_schema: Some(true),
        reasoning: Some(true),
        context_window: Some(2_000),
        max_output_tokens: Some(500),
        reasoning_efforts: None,
    };
    let merged = base.or(fallback);
    assert_eq!(
        merged,
        ModelCapabilities {
            vision: Some(false),
            documents: Some(true),
            tools: Some(true),
            json_schema: Some(true),
            reasoning: Some(false),
            context_window: Some(1_000),
            max_output_tokens: Some(500),
            reasoning_efforts: None,
        }
    );
}

#[test]
fn estimate_response_tokens_counts_text_reasoning_and_tool_calls() {
    assert_eq!(estimate_response_tokens(&[]), 0);
    let parts = vec![
        ContentPart::Text {
            text: Content::new("hello"),
            cache_control: None,
            opaque: None,
        },
        ContentPart::Reasoning(ReasoningPart {
            text: Some(Content::new("thought")),
            redacted: false,
            cache_control: None,
            opaque: None,
        }),
        ContentPart::ToolCall(ToolCallPart {
            id: "call_1".into(),
            name: "read".into(),
            namespace: None,
            kind: ToolCallKind::Function {
                arguments: Content::new("{}"),
            },
            cache_control: None,
            opaque: None,
        }),
    ];
    // 5 + 7 + 4 + 2 = 18 bytes, rounded up once for all parts together.
    assert_eq!(estimate_response_tokens(&parts), 5);
    let one_byte_each = vec![
        ContentPart::Text {
            text: Content::new("a"),
            cache_control: None,
            opaque: None,
        },
        ContentPart::Text {
            text: Content::new("b"),
            cache_control: None,
            opaque: None,
        },
    ];
    // Rounded once at the end: 2 bytes -> 1 token, not 2.
    assert_eq!(estimate_response_tokens(&one_byte_each), 1);
    let freeform = vec![ContentPart::ToolCall(ToolCallPart {
        id: "call_2".into(),
        name: "patch".into(),
        namespace: None,
        kind: ToolCallKind::Freeform {
            input: Content::new("input"),
        },
        cache_control: None,
        opaque: None,
    })];
    // name 5 + input 5 = 10 bytes -> 3 tokens.
    assert_eq!(estimate_response_tokens(&freeform), 3);
}

#[test]
fn choose_follows_the_rules_for_every_set_and_level() {
    use axon_core::gateway::ReasoningEffort::{
        self, High, Low, Max, Medium, Minimal, None as NoEffort, XHigh,
    };
    let set_of = |mask: u8| -> ReasoningEfforts {
        ReasoningEffort::ALL
            .into_iter()
            .enumerate()
            .filter(|(index, _)| mask & (1 << index) != 0)
            .map(|(_, level)| level)
            .collect()
    };
    for mask in 0_u8..128 {
        let set = set_of(mask);
        for level in ReasoningEffort::ALL {
            let chosen = set.choose(level);
            if let Some(result) = chosen {
                assert!(set.contains(result), "chosen level must be in the set");
            }
            if set.contains(level) {
                assert_eq!(chosen, Some(level));
            }
            if level == NoEffort {
                assert!(chosen.is_none() || chosen == Some(NoEffort));
            } else {
                assert_ne!(
                    chosen,
                    Some(NoEffort),
                    "a reasoning level never becomes none"
                );
                if chosen.is_none() {
                    assert!(
                        set.iter().all(|candidate| candidate == NoEffort),
                        "only a set without reasoning levels drops it"
                    );
                }
            }
        }
    }

    let cases: &[(&[ReasoningEffort], ReasoningEffort, Option<ReasoningEffort>)] = &[
        (&[Low, Medium, High], XHigh, Some(High)),
        (&[Low, Medium, High], Max, Some(High)),
        (&[Low, Medium, High], Minimal, Some(Low)),
        (&[Low, Medium, High], NoEffort, None),
        (&[Low, High, Max], Medium, Some(High)),
        (&[Low, High, Max], XHigh, Some(High)),
        (&[Low, Medium, XHigh], High, Some(Medium)),
        (&[NoEffort, High], Minimal, Some(High)),
        (&[NoEffort, High], Medium, Some(High)),
        (&[NoEffort, High], Low, Some(High)),
        (&[NoEffort], High, None),
        (&[Low, Medium, High], Low, Some(Low)),
    ];
    for (levels, level, expected) in cases {
        let set: ReasoningEfforts = levels.iter().copied().collect();
        assert_eq!(set.choose(*level), *expected, "{levels:?} on {level:?}");
    }
    assert_eq!(ReasoningEfforts::EMPTY.choose(High), None);
}

#[test]
fn or_keeps_known_levels_and_empty_set_counts_as_known() {
    let known: ReasoningEfforts = [axon_core::gateway::ReasoningEffort::Low]
        .into_iter()
        .collect();
    let empty: ReasoningEfforts = ReasoningEfforts::EMPTY;
    let base = ModelCapabilities {
        reasoning_efforts: Some(known),
        ..ModelCapabilities::default()
    };
    assert_eq!(
        base.or(ModelCapabilities::default()).reasoning_efforts,
        Some(known)
    );
    let empty_known = ModelCapabilities {
        reasoning_efforts: Some(empty),
        ..ModelCapabilities::default()
    };
    assert_eq!(
        empty_known.or(base).reasoning_efforts,
        Some(empty),
        "an empty set is known and wins"
    );
}
