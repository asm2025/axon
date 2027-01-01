//! The shared `OpenAI` Chat wire module.

use std::collections::BTreeMap;
use std::time::Duration;

use axon_core::gateway::ContentPart;
use axon_core::gateway::{
    Content, EffortChoice, EffortValue, GatewayRequest, Message, MessageRole, ReasoningEffort,
    ReasoningEfforts, ReasoningPart, ReasoningSettings, RequestedEffort, ResponseFormat,
    SamplingSettings, StreamEvent, ToolChoice,
};
use axon_router::ProviderError;
use axon_router::openai_chat::{
    ChatProfile, ChatStreamParser, ExtraFields, ReasoningHistory, StreamUsage, build_chat_request,
    classify_check_error, classify_error, parse_chat_completion, parse_reset,
};
use time::OffsetDateTime;

const PROFILE: ChatProfile = ChatProfile {
    stream_usage: StreamUsage::Never,
    max_tokens_field: "max_tokens",
    seed_field: None,
    top_k: false,
    reasoning_effort: |level| Some(level.as_str()),
    reasoning_history: ReasoningHistory::Field("reasoning_content"),
    forced_tool_ends_thinking: false,
    extra_fields: ExtraFields::All,
};

fn request() -> GatewayRequest {
    GatewayRequest {
        model: "m".into(),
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
        source_format: None,
        extra_fields: BTreeMap::new(),
    }
}

#[test]
fn build_chat_request_serializes_messages_tools_and_settings() {
    let mut req = request();
    req.instructions = vec![axon_core::gateway::Instruction {
        text: Content::new("be brief"),
        cache_control: None,
    }];
    req.max_output_tokens = Some(64);
    req.sampling.top_k = Some(5);
    req.sampling.seed = Some(3);
    req.sampling.stop = vec![Content::new("END")];
    req.tools = vec![axon_core::gateway::ToolDefinition::Function(
        axon_core::gateway::FunctionTool {
            name: "read".into(),
            namespace: None,
            description: None,
            parameters: axon_core::gateway::JsonContent::new(serde_json::json!({"type": "object"})),
            strict: None,
            deferred: false,
            cache_control: None,
        },
    )];
    let (body, dropped) = build_chat_request(
        &req,
        "m",
        &EffortChoice::Level(ReasoningEffort::High),
        &PROFILE,
    );
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(body["messages"][0]["content"], "be brief");
    assert_eq!(body["messages"][1]["role"], "user");
    assert_eq!(body["tools"][0]["function"]["name"], "read");
    assert_eq!(body["max_tokens"], 64);
    assert_eq!(body["reasoning_effort"], "high");
    assert_eq!(body["stop"][0], "END");
    assert!(dropped.contains(&"top_k".to_owned()));
    assert!(dropped.contains(&"seed".to_owned()));
    assert!(body.get("stream_options").is_none());
}

#[test]
fn build_chat_request_sends_earlier_reasoning_and_drops_budget() {
    let mut req = request();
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
    req.reasoning = Some(ReasoningSettings {
        effort: Some(RequestedEffort::Level(ReasoningEffort::High)),
        budget_tokens: Some(100),
        required: false,
    });
    let (body, dropped) = build_chat_request(&req, "m", &EffortChoice::Dropped, &PROFILE);
    assert_eq!(body["messages"][1]["reasoning_content"], "thought");
    assert_eq!(body["messages"][1]["content"], "answer");
    assert!(dropped.contains(&"reasoning_budget_tokens".to_owned()));
    assert!(dropped.contains(&"reasoning_effort".to_owned()));
    let (_, dropped) = build_chat_request(
        &req,
        "m",
        &EffortChoice::Value(EffortValue::Number(4096.into())),
        &PROFILE,
    );
    assert!(dropped.contains(&"reasoning_budget_tokens".to_owned()));
}

#[test]
fn chat_stream_parser_reads_reasoning_tools_usage_and_errors() {
    let mut parser = ChatStreamParser::new();
    let first = parser
        .push(r#"{"id":"1","model":"m","choices":[{"delta":{"reasoning_content":"th","tool_calls":[{"index":0,"id":"c1","type":"function","function":{"name":"read","arguments":"{\"a\""}}]},"finish_reason":null}]}"#)
        .unwrap();
    assert!(
        first
            .iter()
            .any(|event| matches!(event, StreamEvent::Start { .. }))
    );
    assert!(
        first
            .iter()
            .any(|event| matches!(event, StreamEvent::ReasoningDelta { .. }))
    );
    assert!(
        first
            .iter()
            .any(|event| matches!(event, StreamEvent::ToolCallStart { .. }))
    );
    let second = parser
        .push(r#"{"id":"1","model":"m","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":":1}"}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":2,"completion_tokens":3,"prompt_tokens_details":{"cached_tokens":4}}}"#)
        .unwrap();
    assert!(
        second
            .iter()
            .any(|event| matches!(event, StreamEvent::ToolCallDelta { .. }))
    );
    assert!(
        second
            .iter()
            .any(|event| matches!(event, StreamEvent::Finish { .. }))
    );
    let usage = second
        .iter()
        .find_map(|event| match event {
            StreamEvent::Usage(usage) => Some(usage.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(usage.input_tokens, 4, "input is never below cached");
    assert_eq!(usage.cached_input_tokens, 4);
    assert_eq!(usage.output_tokens, 3);
    assert!(matches!(
        parser.push(r#"{"error":{"message":"LEAK"}}"#),
        Err(ProviderError::Rejected { .. })
    ));
    assert!(!parser.is_done());
    let _ = parser.push("data ignored").unwrap();
    parser.push("[DONE]").unwrap();
    assert!(parser.is_done());
}

#[test]
fn classify_error_and_check_error_follow_the_status_table() {
    let body = br#"{"error":{"code":"context_length_exceeded","message":"too long"}}"#;
    assert_eq!(
        classify_error(400, body, None, None),
        ProviderError::ContextLengthExceeded
    );
    assert_eq!(
        classify_error(401, b"", None, None),
        ProviderError::AuthFailed { status: 401 }
    );
    assert_eq!(
        classify_error(404, b"", None, None),
        ProviderError::ModelNotFound
    );
    assert!(matches!(
        classify_error(429, b"", Some(Duration::from_secs(2)), None),
        ProviderError::RateLimited { retry_after: Some(wait), .. } if wait == Duration::from_secs(2)
    ));
    assert!(matches!(
        classify_error(500, b"", None, None),
        ProviderError::Transient {
            status: Some(500),
            ..
        }
    ));
    let rejected = classify_error(400, br#"{"error":{"message":"bad"}}"#, None, None);
    assert!(matches!(rejected, ProviderError::Rejected { .. }));
    assert!(!format!("{rejected:?}").contains("bad"));
    let check = classify_check_error(405, b"");
    assert!(matches!(
        check,
        ProviderError::Transient {
            status: Some(405),
            ..
        }
    ));
    assert!(matches!(
        classify_check_error(401, b""),
        ProviderError::AuthFailed { status: 401 }
    ));
}

#[test]
fn parse_reset_reads_compound_durations_and_timestamps() {
    let now = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    assert_eq!(
        parse_reset("2m59.56s", now),
        Some(now + time::Duration::seconds(179) + time::Duration::milliseconds(560))
    );
    assert_eq!(
        parse_reset("500ms", now),
        Some(now + time::Duration::milliseconds(500))
    );
    assert_eq!(
        parse_reset("7.66", now),
        Some(now + time::Duration::milliseconds(7660))
    );
    let timestamp = "2027-01-15T08:00:07Z";
    let expected =
        OffsetDateTime::parse(timestamp, &time::format_description::well_known::Rfc3339).unwrap();
    assert_eq!(parse_reset(timestamp, now), Some(expected));
    assert_eq!(parse_reset("bogus", now), None);
    let _ = (
        ReasoningEfforts::EMPTY,
        parse_chat_completion(b"{}").is_ok(),
    );
}
