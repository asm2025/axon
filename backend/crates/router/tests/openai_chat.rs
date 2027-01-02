//! The shared `OpenAI` Chat wire module.

use std::collections::BTreeMap;
use std::time::Duration;

use axon_core::gateway::ContentPart;
use axon_core::gateway::{
    Content, EffortChoice, EffortValue, FinishReason, GatewayRequest, JsonContent, MediaSource,
    Message, MessageRole, ReasoningEffort, ReasoningPart, ReasoningSettings, RequestedEffort,
    ResponseFormat, SamplingSettings, StreamEvent, ToolChoice, ToolResultContent, ToolResultPart,
    WireFormat,
};
use axon_router::openai_chat::{
    ChatProfile, ChatStreamParser, DocumentChunk, ExtraFields, ReasoningHistory, StreamUsage,
    ToolResultMedia, build_chat_request, classify_check_error, classify_error,
    parse_chat_completion, parse_reset,
};
use axon_router::{ProviderError, RateLimitWindow};
use proptest::prelude::*;
use time::OffsetDateTime;

const PROFILE: ChatProfile = ChatProfile {
    stream_usage: StreamUsage::Never,
    max_tokens_field: "max_tokens",
    seed_field: None,
    top_k: false,
    reasoning_effort: |level| Some(level.as_str()),
    reasoning_history: ReasoningHistory::Field("reasoning_content"),
    forced_tool_ends_thinking: false,
    tool_result_media: ToolResultMedia::UserMessage,
    documents: DocumentChunk::File,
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
    assert!(!parser.is_done());
    let _ = parser.push("data ignored").unwrap();
    parser.push("[DONE]").unwrap();
    assert!(parser.is_done());
}

/// What an error inside a 200 answer is, before any content.
#[derive(Debug, PartialEq)]
enum Reported {
    StreamError(&'static str),
    Rejected,
    ContextLength,
}

#[test]
fn errors_inside_an_answer_stop_only_for_a_faulty_request() {
    use Reported::{ContextLength, Rejected, StreamError};
    for (error, expected) in [
        (
            r#"{"message":"m","type":"server_error","code":"overloaded"}"#,
            StreamError("overloaded"),
        ),
        (
            r#"{"message":"m","type":"overloaded_error"}"#,
            StreamError("overloaded_error"),
        ),
        (r#"{"message":"m","code":503}"#, StreamError("503")),
        (r#"{"message":"m","code":"429"}"#, StreamError("429")),
        (
            r#"{"message":"too many tokens per minute","type":"tokens","code":"rate_limit_exceeded"}"#,
            StreamError("rate_limit_exceeded"),
        ),
        (
            r#"{"message":"m","type":"invalid_request_error","code":"rate_limit_exceeded"}"#,
            StreamError("rate_limit_exceeded"),
        ),
        (
            r#"{"message":"too many tokens per minute","code":413}"#,
            StreamError("413"),
        ),
        (r#""too many tokens per minute""#, StreamError("")),
        (
            r#"{"message":"maximum context length is 8192 tokens","code":413}"#,
            ContextLength,
        ),
        (
            r#"{"message":"m","type":"invalid_request_error","code":"invalid_api_key"}"#,
            StreamError("invalid_api_key"),
        ),
        (
            r#"{"message":"m","type":"invalid_request_error","code":"model_not_found"}"#,
            StreamError("model_not_found"),
        ),
        (r#"{"message":"m"}"#, StreamError("")),
        (r#""down for maintenance""#, StreamError("")),
        (
            r#"{"message":"m","type":"invalid_request_error"}"#,
            Rejected,
        ),
        (
            r#"{"message":"m","type":"BadRequestError","code":400}"#,
            Rejected,
        ),
        (r#"{"message":"m","code":"422"}"#, Rejected),
        (
            r#"{"message":"m","type":"invalid_request_error","code":"context_length_exceeded"}"#,
            ContextLength,
        ),
        (
            r#"{"message":"maximum context length is 8192 tokens"}"#,
            ContextLength,
        ),
    ] {
        let body = format!(r#"{{"error":{error}}}"#);
        let mut parser = ChatStreamParser::new();
        for (path, result) in [
            ("stream", parser.push(&body)),
            ("json", parse_chat_completion(body.as_bytes())),
        ] {
            match &expected {
                StreamError(expected) => {
                    let events = result.unwrap();
                    assert!(
                        matches!(&events[..], [StreamEvent::Error { code, .. }] if code == expected),
                        "{path} {error}: {events:?}"
                    );
                }
                Rejected => assert!(
                    matches!(result, Err(ProviderError::Rejected { .. })),
                    "{path} {error}: {result:?}"
                ),
                ContextLength => assert_eq!(
                    result,
                    Err(ProviderError::ContextLengthExceeded),
                    "{path} {error}"
                ),
            }
        }
        assert!(parser.is_done(), "{error}: nothing follows an error");
    }
}

#[test]
fn a_late_error_never_carries_the_text_of_the_provider_as_a_rejection() {
    let mut parser = ChatStreamParser::new();
    parser
        .push(r#"{"id":"1","choices":[{"delta":{"content":"hi"}}]}"#)
        .unwrap();
    let events = parser
        .push(r#"{"error":{"message":"m","type":"invalid_request_error"}}"#)
        .unwrap();
    assert!(
        matches!(&events[..], [StreamEvent::Error { .. }]),
        "{events:?}"
    );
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
    let check = classify_check_error(405, b"", None, None);
    assert!(matches!(
        check,
        ProviderError::Transient {
            status: Some(405),
            ..
        }
    ));
    assert!(matches!(
        classify_check_error(401, b"", None, None),
        ProviderError::AuthFailed { status: 401 }
    ));
}

#[test]
fn a_413_about_the_token_rate_is_a_rate_limit() {
    let wait = Some(Duration::from_secs(7));
    let classify = |message: &str| {
        let body = serde_json::json!({"error": {"message": message}}).to_string();
        classify_error(413, body.as_bytes(), wait, None)
    };
    assert_eq!(
        classify("too many tokens per minute"),
        ProviderError::RateLimited {
            retry_after: wait,
            rate_limit: None
        }
    );
    assert_eq!(
        classify("maximum context length is 8192 tokens"),
        ProviderError::ContextLengthExceeded
    );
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
        parse_reset("1h2m3.5s", now),
        Some(now + time::Duration::milliseconds(3_723_500))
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
}

/// The text and the reasoning of `events`, in order.
fn texts(events: &[StreamEvent]) -> Vec<(&'static str, String)> {
    events
        .iter()
        .filter_map(|event| match event {
            StreamEvent::TextDelta { text, .. } => Some(("text", text.as_str().to_owned())),
            StreamEvent::ReasoningDelta { text, .. } => {
                Some(("reasoning", text.as_str().to_owned()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_call_always_streams_from_the_provider() {
    let mut req = request();
    for stream in [true, false] {
        req.stream = stream;
        let (body, _) = build_chat_request(
            &req,
            "m",
            &EffortChoice::Unset,
            &ChatProfile {
                stream_usage: StreamUsage::Always,
                ..PROFILE
            },
        );
        assert_eq!(body["stream"], true, "client stream: {stream}");
        assert_eq!(body["stream_options"]["include_usage"], true);
    }
}

#[test]
fn a_null_error_is_no_error() {
    let events = ChatStreamParser::new()
        .push(r#"{"id":"1","error":null,"choices":[{"delta":{"content":"hi"}}]}"#)
        .unwrap();
    assert_eq!(texts(&events), [("text", "hi".to_owned())]);
    let events = parse_chat_completion(
        br#"{"id":"1","error":null,"choices":[{"message":{"content":"hi"},"finish_reason":"stop"}]}"#,
    )
    .unwrap();
    assert_eq!(texts(&events), [("text", "hi".to_owned())]);
}

#[test]
fn a_whole_answer_keeps_its_reasoning() {
    let expected = [("reasoning", "why".to_owned()), ("text", "hi".to_owned())];
    for message in [
        r#"{"reasoning_content":"why","content":"hi"}"#,
        r#"{"reasoning":"why","content":"hi"}"#,
        r#"{"content":[{"type":"thinking","thinking":[{"type":"text","text":"why"}]},{"type":"text","text":"hi"}]}"#,
    ] {
        let body = format!(r#"{{"choices":[{{"message":{message},"finish_reason":"stop"}}]}}"#);
        let events = parse_chat_completion(body.as_bytes()).unwrap();
        assert_eq!(texts(&events), expected, "{message}");
    }
}

#[test]
fn every_text_of_a_thinking_chunk_is_read() {
    let events = ChatStreamParser::new()
        .push(r#"{"choices":[{"delta":{"content":[{"type":"thinking","thinking":[{"type":"text","text":"a"},{"type":"text","text":"b"}]}]}}]}"#)
        .unwrap();
    let joined: String = texts(&events).into_iter().map(|(_, text)| text).collect();
    assert_eq!(joined, "ab");
}

#[test]
fn finish_comes_before_usage_from_one_chunk() {
    let events = ChatStreamParser::new()
        .push(r#"{"choices":[{"delta":{"content":"hi"},"finish_reason":"stop"}],"usage":{"prompt_tokens":1,"completion_tokens":2}}"#)
        .unwrap();
    let finish = events.iter().position(|event| {
        matches!(
            event,
            StreamEvent::Finish {
                reason: FinishReason::Stop
            }
        )
    });
    let usage = events
        .iter()
        .position(|event| matches!(event, StreamEvent::Usage(_)));
    assert!(finish.unwrap() < usage.unwrap(), "{events:?}");
}

fn tool_result(id: &str, content: Vec<ToolResultContent>) -> ContentPart {
    ContentPart::ToolResult(ToolResultPart {
        tool_call_id: id.into(),
        name: None,
        content,
        is_error: false,
        cache_control: None,
        opaque: None,
    })
}

/// Two tool results in two messages, the first with an image and a document, then a user text.
fn request_with_tool_media() -> GatewayRequest {
    let mut req = request();
    let user = req.messages.remove(0);
    req.messages = vec![
        Message {
            role: MessageRole::Tool,
            parts: vec![tool_result(
                "c1",
                vec![
                    ToolResultContent::Text {
                        text: Content::new("shot"),
                    },
                    ToolResultContent::Image {
                        source: MediaSource::Base64 {
                            media_type: "image/png".into(),
                            data: Content::new("AAAA"),
                        },
                        detail: None,
                    },
                    ToolResultContent::Document {
                        source: MediaSource::Base64 {
                            media_type: "application/pdf".into(),
                            data: Content::new("BBBB"),
                        },
                        filename: Some(Content::new("a.pdf")),
                    },
                ],
            )],
        },
        Message {
            role: MessageRole::Tool,
            parts: vec![tool_result(
                "c2",
                vec![ToolResultContent::Text {
                    text: Content::new("two"),
                }],
            )],
        },
        user,
    ];
    req
}

#[test]
fn media_of_tool_results_follows_them_in_a_user_message() {
    let mut req = request_with_tool_media();
    let (body, _) = build_chat_request(&req, "m", &EffortChoice::Unset, &PROFILE);
    let messages = body["messages"].as_array().unwrap();
    let roles: Vec<&str> = messages
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    // No message may stand between the results of one assistant message.
    assert_eq!(roles, ["tool", "tool", "user", "user"]);
    assert_eq!(messages[0]["content"], "shot");
    let media = messages[2]["content"].as_array().unwrap();
    assert!(media[0]["text"].as_str().unwrap().contains("c1"), "{body}");
    assert_eq!(media[1]["image_url"]["url"], "data:image/png;base64,AAAA");
    assert_eq!(
        media[2]["file"]["file_data"],
        "data:application/pdf;base64,BBBB"
    );
    assert_eq!(media[2]["file"]["filename"], "a.pdf");

    // Also when the tool results are the last messages.
    req.messages.pop();
    let (body, _) = build_chat_request(&req, "m", &EffortChoice::Unset, &PROFILE);
    assert_eq!(body["messages"].as_array().unwrap().len(), 3);
    assert_eq!(body["messages"][2]["role"], "user");
}

#[test]
fn media_of_tool_results_stays_in_the_tool_message_when_the_provider_takes_it() {
    let (body, _) = build_chat_request(
        &request_with_tool_media(),
        "m",
        &EffortChoice::Unset,
        &ChatProfile {
            tool_result_media: ToolResultMedia::ToolMessage,
            ..PROFILE
        },
    );
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3, "{body}");
    assert_eq!(messages[0]["content"][0]["text"], "shot");
    assert_eq!(messages[0]["content"][1]["type"], "image_url");
    assert_eq!(messages[0]["content"][2]["type"], "file");
    assert_eq!(messages[1]["content"], "two");
}

#[test]
fn a_thinking_field_left_out_is_listed_for_every_source() {
    let mut req = request();
    req.tool_choice = ToolChoice::Required;
    req.extra_fields.insert(
        "thinking".into(),
        JsonContent::new(serde_json::json!({"type": "enabled"})),
    );
    for source in [WireFormat::OpenAiChat, WireFormat::AnthropicMessages] {
        req.source_format = Some(source);
        let (body, dropped) = build_chat_request(
            &req,
            "m",
            &EffortChoice::Unset,
            &ChatProfile {
                forced_tool_ends_thinking: true,
                ..PROFILE
            },
        );
        assert!(body.get("thinking").is_none(), "{source:?}");
        assert_eq!(dropped, ["reasoning_effort", "thinking"], "{source:?}");
    }
}

#[test]
fn a_rate_limited_check_keeps_its_wait_and_window() {
    let window = RateLimitWindow {
        remaining_requests: Some(0),
        remaining_tokens: None,
        reset_requests_at: None,
        reset_tokens_at: None,
    };
    let wait = Some(Duration::from_secs(7));
    assert_eq!(
        classify_check_error(429, b"", wait, Some(window)),
        classify_error(429, b"", wait, Some(window))
    );
}

/// JSON of any shape, with the field names that the parser reads.
fn any_json() -> impl Strategy<Value = serde_json::Value> {
    let leaf = prop_oneof![
        Just(serde_json::Value::Null),
        any::<bool>().prop_map(serde_json::Value::from),
        any::<i64>().prop_map(serde_json::Value::from),
        any::<f64>().prop_map(serde_json::Value::from),
        "(text|thinking|stop|length|[a-z]{0,4})".prop_map(serde_json::Value::from),
    ];
    leaf.prop_recursive(6, 64, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(serde_json::Value::from),
            prop::collection::btree_map(
                "(choices|delta|message|content|reasoning|reasoning_content|thinking|text|type|tool_calls|function|index|name|arguments|finish_reason|usage|x_groq|prompt_tokens|error)",
                inner,
                0..5,
            )
            .prop_map(|map| serde_json::Value::Object(map.into_iter().collect())),
        ]
    })
}

proptest! {
    #[test]
    fn prop_any_json_never_panics(chunks in prop::collection::vec(any_json(), 0..4)) {
        let mut parser = ChatStreamParser::new();
        for chunk in chunks {
            let text = chunk.to_string();
            let _ = parser.push(&text);
            let _ = parse_chat_completion(text.as_bytes());
            let _ = parser.push(&serde_json::json!({"choices": [{"delta": chunk}]}).to_string());
        }
    }

    #[test]
    fn prop_broken_json_never_panics(text in ".{0,64}", cut in 0_usize..200) {
        let chunk = r#"{"id":"1","choices":[{"delta":{"content":"h\u00e9","tool_calls":[{"index":0,"function":{"name":"f","arguments":"{}"}}]},"finish_reason":"stop"}],"usage":{"prompt_tokens":1}}"#;
        let cut = cut.min(chunk.len());
        for broken in [text.as_str(), &chunk[..cut], &chunk[cut..]] {
            let _ = ChatStreamParser::new().push(broken);
            let _ = parse_chat_completion(broken.as_bytes());
        }
    }

    #[test]
    fn prop_split_arguments_and_text_join_to_the_whole(
        text in "[a-z\u{e9} \"\\\\]{0,24}",
        cuts in prop::collection::vec(0_usize..32, 0..5),
    ) {
        let chars: Vec<char> = text.chars().collect();
        let mut bounds: Vec<usize> = cuts.into_iter().map(|cut| cut.min(chars.len())).collect();
        bounds.extend([0, chars.len()]);
        bounds.sort_unstable();
        let mut parser = ChatStreamParser::new();
        let (mut content, mut arguments, mut starts) = (String::new(), String::new(), 0);
        for pair in bounds.windows(2) {
            let piece: String = chars[pair[0]..pair[1]].iter().collect();
            let chunk = serde_json::json!({"choices": [{"delta": {
                "content": piece,
                "tool_calls": [{"index": 0, "id": "c", "function": {"name": "f", "arguments": piece}}],
            }}]});
            for event in parser.push(&chunk.to_string()).unwrap() {
                match event {
                    StreamEvent::TextDelta { text, .. } => content.push_str(text.as_str()),
                    StreamEvent::ToolCallDelta { arguments_delta, .. } => {
                        arguments.push_str(arguments_delta.as_str());
                    }
                    StreamEvent::ToolCallStart { .. } => starts += 1,
                    _ => {}
                }
            }
        }
        prop_assert_eq!(&content, &text);
        prop_assert_eq!(&arguments, &text);
        prop_assert_eq!(starts, 1);
    }
}

#[test]
fn a_reasoning_part_without_text_counts_as_lost() {
    let mut req = request();
    req.tools = vec![axon_core::gateway::ToolDefinition::Function(
        axon_core::gateway::FunctionTool {
            name: "read".into(),
            namespace: None,
            description: None,
            parameters: JsonContent::new(serde_json::json!({"type": "object"})),
            strict: None,
            deferred: false,
            cache_control: None,
        },
    )];
    let part = |text: Option<&str>| {
        ContentPart::Reasoning(ReasoningPart {
            text: text.map(Content::new),
            redacted: text.is_none(),
            cache_control: None,
            opaque: None,
        })
    };
    let profile = ChatProfile {
        reasoning_history: ReasoningHistory::RequiredField("reasoning_content"),
        ..PROFILE
    };
    for (parts, lost) in [
        (vec![part(Some("a")), part(Some("b"))], false),
        (vec![part(Some("a")), part(None)], true),
    ] {
        req.messages.push(Message {
            role: MessageRole::Assistant,
            parts,
        });
        let (body, _) = build_chat_request(&req, "m", &EffortChoice::Unset, &profile);
        assert_eq!(body.get("reasoning_effort").is_some(), lost, "{body}");
        req.messages.pop();
    }
}

#[test]
fn extra_fields_never_replace_what_axon_decides() {
    let mut req = request();
    req.source_format = Some(WireFormat::OpenAiChat);
    for name in ["model", "messages", "stream", "stream_options"] {
        req.extra_fields.insert(
            name.into(),
            JsonContent::new(serde_json::json!("from the client")),
        );
    }
    req.extra_fields
        .insert("store".into(), JsonContent::new(serde_json::json!(true)));
    for stream_usage in [StreamUsage::Always, StreamUsage::Never] {
        let (body, dropped) = build_chat_request(
            &req,
            "m",
            &EffortChoice::Unset,
            &ChatProfile {
                stream_usage,
                ..PROFILE
            },
        );
        assert!(!body.to_string().contains("from the client"), "{body}");
        assert_eq!(body["store"], true);
        assert_eq!(dropped, ["messages", "model", "stream", "stream_options"]);
    }
}
