//! Stream events and the bounded collector.

use axon_core::gateway::{
    CollectError, Content, ContentPart, FinishReason, GatewayResponse, OpaqueState,
    PART_OVERHEAD_BYTES, ReasoningPart, StreamCollector, StreamEvent, TokenUsage, ToolCallKind,
    ToolCallPart, ToolCallStartKind,
};

fn usage(input: u64, output: u64) -> TokenUsage {
    TokenUsage {
        input_tokens: input,
        output_tokens: output,
        cached_input_tokens: 0,
        cache_creation_input_tokens: 0,
        reasoning_tokens: None,
        estimated: false,
    }
}

fn finish_stop() -> StreamEvent {
    StreamEvent::Finish {
        reason: FinishReason::Stop,
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one test assembles every event kind into the exact expected answer"
)]
fn collector_assembles_text_reasoning_and_parallel_tool_calls() {
    let sig = OpaqueState::new("gemini", "sig");
    let mut collector = StreamCollector::new(4096);
    let events = vec![
        StreamEvent::Start {
            id: Some("resp_1".into()),
            model: Some("model-x".into()),
        },
        StreamEvent::ReasoningDelta {
            text: Content::new("think"),
            redacted: false,
            opaque: None,
        },
        StreamEvent::ReasoningDelta {
            text: Content::new(""),
            redacted: false,
            opaque: Some(sig.clone()),
        },
        StreamEvent::TextDelta {
            text: Content::new("Hel"),
            opaque: None,
        },
        StreamEvent::TextDelta {
            text: Content::new("lo"),
            opaque: None,
        },
        StreamEvent::ToolCallStart {
            index: 0,
            id: "call_0".into(),
            name: "read".into(),
            namespace: None,
            kind: ToolCallStartKind::Function,
            opaque: None,
        },
        StreamEvent::ToolCallStart {
            index: 1,
            id: "call_1".into(),
            name: "patch".into(),
            namespace: Some("fs".into()),
            kind: ToolCallStartKind::Freeform,
            opaque: None,
        },
        StreamEvent::ToolCallDelta {
            index: 0,
            arguments_delta: Content::new("{\"path\":"),
        },
        StreamEvent::ToolCallDelta {
            index: 1,
            arguments_delta: Content::new("*** patch"),
        },
        StreamEvent::ToolCallDelta {
            index: 0,
            arguments_delta: Content::new("\"a\"}"),
        },
        StreamEvent::Finish {
            reason: FinishReason::ToolCalls,
        },
        StreamEvent::Usage(usage(10, 5)),
    ];
    for event in events {
        collector.push(event).unwrap();
    }
    let response = collector.finish().unwrap();
    assert_eq!(
        response,
        GatewayResponse {
            id: Some("resp_1".into()),
            model: Some("model-x".into()),
            parts: vec![
                ContentPart::Reasoning(ReasoningPart {
                    text: Some(Content::new("think")),
                    redacted: false,
                    cache_control: None,
                    opaque: Some(sig),
                }),
                ContentPart::Text {
                    text: Content::new("Hello"),
                    cache_control: None,
                    opaque: None,
                },
                ContentPart::ToolCall(ToolCallPart {
                    id: "call_0".into(),
                    name: "read".into(),
                    namespace: None,
                    kind: ToolCallKind::Function {
                        arguments: Content::new("{\"path\":\"a\"}"),
                    },
                    cache_control: None,
                    opaque: None,
                }),
                ContentPart::ToolCall(ToolCallPart {
                    id: "call_1".into(),
                    name: "patch".into(),
                    namespace: Some("fs".into()),
                    kind: ToolCallKind::Freeform {
                        input: Content::new("*** patch"),
                    },
                    cache_control: None,
                    opaque: None,
                }),
            ],
            usage: Some(usage(10, 5)),
            finish_reason: FinishReason::ToolCalls,
        }
    );
}

#[test]
fn an_opaque_value_on_text_is_kept() {
    let sig = OpaqueState::new("gemini", "sig");

    let mut collector = StreamCollector::new(4096);
    collector
        .push(StreamEvent::TextDelta {
            text: Content::new("a"),
            opaque: None,
        })
        .unwrap();
    collector
        .push(StreamEvent::TextDelta {
            text: Content::new(""),
            opaque: Some(sig.clone()),
        })
        .unwrap();
    collector
        .push(StreamEvent::TextDelta {
            text: Content::new("b"),
            opaque: None,
        })
        .unwrap();
    collector.push(finish_stop()).unwrap();
    let response = collector.finish().unwrap();
    assert_eq!(
        response.parts,
        vec![
            ContentPart::Text {
                text: Content::new("a"),
                cache_control: None,
                opaque: Some(sig.clone()),
            },
            ContentPart::Text {
                text: Content::new("b"),
                cache_control: None,
                opaque: None,
            },
        ]
    );

    let mut collector = StreamCollector::new(4096);
    collector
        .push(StreamEvent::TextDelta {
            text: Content::new(""),
            opaque: Some(sig.clone()),
        })
        .unwrap();
    collector.push(finish_stop()).unwrap();
    let response = collector.finish().unwrap();
    assert_eq!(
        response.parts,
        vec![ContentPart::Text {
            text: Content::new(""),
            cache_control: None,
            opaque: Some(sig),
        }]
    );
}

#[test]
fn late_tool_arguments_land_in_their_call() {
    let mut collector = StreamCollector::new(4096);
    collector
        .push(StreamEvent::ToolCallStart {
            index: 0,
            id: "call_0".into(),
            name: "read".into(),
            namespace: None,
            kind: ToolCallStartKind::Function,
            opaque: None,
        })
        .unwrap();
    collector
        .push(StreamEvent::ToolCallDelta {
            index: 0,
            arguments_delta: Content::new("{\"a\":"),
        })
        .unwrap();
    collector
        .push(StreamEvent::TextDelta {
            text: Content::new("mid"),
            opaque: None,
        })
        .unwrap();
    collector
        .push(StreamEvent::ToolCallStart {
            index: 1,
            id: "call_1".into(),
            name: "free".into(),
            namespace: None,
            kind: ToolCallStartKind::Freeform,
            opaque: None,
        })
        .unwrap();
    collector
        .push(StreamEvent::ToolCallDelta {
            index: 0,
            arguments_delta: Content::new("1}"),
        })
        .unwrap();
    collector.push(finish_stop()).unwrap();
    let response = collector.finish().unwrap();
    assert_eq!(response.parts.len(), 3);
    assert!(
        matches!(
            &response.parts[0],
            ContentPart::ToolCall(ToolCallPart {
                kind: ToolCallKind::Function { arguments },
                ..
            }) if arguments.as_str() == "{\"a\":1}"
        ),
        "{:?}",
        response.parts
    );
    assert!(matches!(
        &response.parts[1],
        ContentPart::Text { text, .. } if text.as_str() == "mid"
    ));
    assert!(matches!(
        &response.parts[2],
        ContentPart::ToolCall(ToolCallPart { id, .. }) if id == "call_1"
    ));
}

#[test]
fn unknown_index_and_missing_finish_are_errors() {
    let mut collector = StreamCollector::new(4096);
    let error = collector
        .push(StreamEvent::ToolCallDelta {
            index: 7,
            arguments_delta: Content::new("x"),
        })
        .unwrap_err();
    assert_eq!(error, CollectError::UnknownToolCall { index: 7 });

    let mut collector = StreamCollector::new(4096);
    collector
        .push(StreamEvent::TextDelta {
            text: Content::new("hi"),
            opaque: None,
        })
        .unwrap();
    assert_eq!(collector.finish().unwrap_err(), CollectError::Incomplete);
}

#[test]
fn collector_enforces_byte_cap_and_surfaces_stream_error() {
    let limit = PART_OVERHEAD_BYTES + 8;
    let mut collector = StreamCollector::new(limit);
    collector
        .push(StreamEvent::TextDelta {
            text: Content::new("1234"),
            opaque: None,
        })
        .unwrap();
    collector
        .push(StreamEvent::TextDelta {
            text: Content::new("5678"),
            opaque: None,
        })
        .unwrap();
    assert_eq!(
        collector
            .push(StreamEvent::TextDelta {
                text: Content::new("9"),
                opaque: None,
            })
            .unwrap_err(),
        CollectError::TooLarge { limit }
    );

    let limit = PART_OVERHEAD_BYTES + 8;
    let mut collector = StreamCollector::new(limit);
    collector
        .push(StreamEvent::ReasoningDelta {
            text: Content::new("12345"),
            redacted: false,
            opaque: None,
        })
        .unwrap();
    assert_eq!(
        collector
            .push(StreamEvent::ReasoningDelta {
                text: Content::new("6789"),
                redacted: false,
                opaque: None,
            })
            .unwrap_err(),
        CollectError::TooLarge { limit }
    );

    let limit = PART_OVERHEAD_BYTES + 16;
    let mut collector = StreamCollector::new(limit);
    collector
        .push(StreamEvent::ToolCallStart {
            index: 0,
            id: "id".into(),
            name: "fn".into(),
            namespace: None,
            kind: ToolCallStartKind::Function,
            opaque: None,
        })
        .unwrap();
    collector
        .push(StreamEvent::ToolCallDelta {
            index: 0,
            arguments_delta: Content::new("aaaaaaaaaa"),
        })
        .unwrap();
    assert_eq!(
        collector
            .push(StreamEvent::ToolCallDelta {
                index: 0,
                arguments_delta: Content::new("bbb"),
            })
            .unwrap_err(),
        CollectError::TooLarge { limit }
    );

    let limit = PART_OVERHEAD_BYTES + 5;
    let mut collector = StreamCollector::new(limit);
    collector
        .push(StreamEvent::TextDelta {
            text: Content::new("a"),
            opaque: None,
        })
        .unwrap();
    assert_eq!(
        collector
            .push(StreamEvent::TextDelta {
                text: Content::new(""),
                opaque: Some(OpaqueState::new("p", "xxxxxxxxxx")),
            })
            .unwrap_err(),
        CollectError::TooLarge { limit }
    );

    let mut collector = StreamCollector::new(4096);
    let error = collector
        .push(StreamEvent::Error {
            code: "provider_failed".into(),
            message: Content::new("SENTINEL_MESSAGE"),
        })
        .unwrap_err();
    assert_eq!(
        error,
        CollectError::StreamError {
            code: "provider_failed".into(),
            message: Content::new("SENTINEL_MESSAGE"),
        }
    );
}

#[test]
fn content_start_is_the_first_text_reasoning_or_tool_call() {
    let opaque = OpaqueState::new("gemini", "sig");
    let starts = [
        StreamEvent::ToolCallStart {
            index: 0,
            id: "id".into(),
            name: "name".into(),
            namespace: None,
            kind: ToolCallStartKind::Function,
            opaque: None,
        },
        StreamEvent::TextDelta {
            text: Content::new("a"),
            opaque: None,
        },
        StreamEvent::TextDelta {
            text: Content::new("a"),
            opaque: Some(opaque.clone()),
        },
        StreamEvent::ReasoningDelta {
            text: Content::new("r"),
            redacted: false,
            opaque: None,
        },
        StreamEvent::ReasoningDelta {
            text: Content::new(""),
            redacted: false,
            opaque: Some(opaque.clone()),
        },
    ];
    for event in starts {
        assert!(event.is_content_start(), "{event:?}");
    }
    let not_starts = [
        StreamEvent::Start {
            id: None,
            model: None,
        },
        StreamEvent::Usage(usage(1, 1)),
        finish_stop(),
        StreamEvent::Error {
            code: "code".into(),
            message: Content::new("m"),
        },
        StreamEvent::ToolCallDelta {
            index: 0,
            arguments_delta: Content::new("x"),
        },
        StreamEvent::TextDelta {
            text: Content::new(""),
            opaque: None,
        },
        StreamEvent::TextDelta {
            text: Content::new(""),
            opaque: Some(opaque),
        },
    ];
    for event in not_starts {
        assert!(!event.is_content_start(), "{event:?}");
    }
}

#[test]
fn uncached_input_tokens_leaves_out_cache_reads_and_writes() {
    let counted = TokenUsage {
        input_tokens: 1000,
        output_tokens: 10,
        cached_input_tokens: 700,
        cache_creation_input_tokens: 200,
        reasoning_tokens: None,
        estimated: false,
    };
    assert_eq!(counted.uncached_input_tokens(), 100);
    let malformed = TokenUsage {
        input_tokens: 100,
        output_tokens: 0,
        cached_input_tokens: 200,
        cache_creation_input_tokens: 50,
        reasoning_tokens: None,
        estimated: false,
    };
    assert_eq!(malformed.uncached_input_tokens(), 0);
}

#[test]
fn stream_and_collector_output_redacts_content() {
    let events = [
        StreamEvent::TextDelta {
            text: Content::new("SENTINEL_TEXT"),
            opaque: None,
        },
        StreamEvent::TextDelta {
            text: Content::new(""),
            opaque: Some(OpaqueState::new("gemini", "SENTINEL_TEXT_OPAQUE")),
        },
        StreamEvent::ReasoningDelta {
            text: Content::new("SENTINEL_REASONING"),
            redacted: false,
            opaque: Some(OpaqueState::new("gemini", "SENTINEL_REASONING_OPAQUE")),
        },
        StreamEvent::ToolCallStart {
            index: 0,
            id: "call_visible".into(),
            name: "name_visible".into(),
            namespace: None,
            kind: ToolCallStartKind::Function,
            opaque: Some(OpaqueState::new("gemini", "SENTINEL_CALL_OPAQUE")),
        },
        StreamEvent::ToolCallDelta {
            index: 0,
            arguments_delta: Content::new("SENTINEL_ARGUMENTS"),
        },
        StreamEvent::Error {
            code: "provider_failed".into(),
            message: Content::new("SENTINEL_ERROR_MESSAGE"),
        },
    ];
    for event in &events {
        let debug = format!("{event:?}");
        assert!(!debug.contains("SENTINEL"), "{debug}");
    }

    let mut collector = StreamCollector::new(4096);
    collector
        .push(StreamEvent::TextDelta {
            text: Content::new("SENTINEL_ANSWER"),
            opaque: None,
        })
        .unwrap();
    collector
        .push(StreamEvent::ReasoningDelta {
            text: Content::new("SENTINEL_THINK"),
            redacted: true,
            opaque: Some(OpaqueState::new("anthropic", "SENTINEL_SIG")),
        })
        .unwrap();
    collector
        .push(StreamEvent::ToolCallStart {
            index: 0,
            id: "call_visible".into(),
            name: "name_visible".into(),
            namespace: None,
            kind: ToolCallStartKind::Freeform,
            opaque: Some(OpaqueState::new("gemini", "SENTINEL_CALL_SIG")),
        })
        .unwrap();
    collector
        .push(StreamEvent::ToolCallDelta {
            index: 0,
            arguments_delta: Content::new("SENTINEL_INPUT"),
        })
        .unwrap();
    collector.push(finish_stop()).unwrap();
    let response = collector.finish().unwrap();
    let debug = format!("{response:?}");
    assert!(!debug.contains("SENTINEL"), "{debug}");
    assert!(debug.contains("call_visible"), "{debug}");

    let error = CollectError::StreamError {
        code: "provider_failed".into(),
        message: Content::new("SENTINEL_COLLECT_MESSAGE"),
    };
    let rendered = format!("{error} {error:?}");
    assert!(!rendered.contains("SENTINEL"), "{rendered}");
    assert!(error.to_string().contains("provider_failed"));
}

#[test]
fn empty_deltas_without_opaque_add_no_parts() {
    let mut collector = StreamCollector::new(4096);
    collector
        .push(StreamEvent::ToolCallStart {
            index: 0,
            id: "call_0".into(),
            name: "read".into(),
            namespace: None,
            kind: ToolCallStartKind::Function,
            opaque: None,
        })
        .unwrap();
    collector
        .push(StreamEvent::TextDelta {
            text: Content::new(""),
            opaque: None,
        })
        .unwrap();
    collector
        .push(StreamEvent::ReasoningDelta {
            text: Content::new(""),
            redacted: false,
            opaque: None,
        })
        .unwrap();
    collector.push(finish_stop()).unwrap();
    let response = collector.finish().unwrap();
    assert_eq!(response.parts.len(), 1, "{:?}", response.parts);
    assert!(matches!(response.parts[0], ContentPart::ToolCall(_)));
}

#[test]
fn empty_parts_count_toward_the_cap() {
    let limit = 4096;
    let events: [fn(u32) -> StreamEvent; 3] = [
        |index| StreamEvent::ToolCallStart {
            index,
            id: String::new(),
            name: String::new(),
            namespace: None,
            kind: ToolCallStartKind::Function,
            opaque: None,
        },
        |_| StreamEvent::TextDelta {
            text: Content::new(""),
            opaque: Some(OpaqueState::new("", "")),
        },
        |_| StreamEvent::ReasoningDelta {
            text: Content::new(""),
            redacted: false,
            opaque: Some(OpaqueState::new("", "")),
        },
    ];
    for event in events {
        let mut collector = StreamCollector::new(limit);
        let error = (0..1000).find_map(|index| collector.push(event(index)).err());
        assert_eq!(error, Some(CollectError::TooLarge { limit }));
    }
}

#[test]
fn the_provider_of_an_opaque_value_counts_toward_the_cap() {
    let limit = 4096;
    let provider = "p".repeat(limit);
    let opaque = || Some(OpaqueState::new(provider.clone(), "v"));
    for event in [
        StreamEvent::TextDelta {
            text: Content::new("a"),
            opaque: opaque(),
        },
        StreamEvent::ReasoningDelta {
            text: Content::new("a"),
            redacted: false,
            opaque: opaque(),
        },
        StreamEvent::ToolCallStart {
            index: 0,
            id: "id".into(),
            name: "fn".into(),
            namespace: None,
            kind: ToolCallStartKind::Function,
            opaque: opaque(),
        },
    ] {
        let mut collector = StreamCollector::new(limit);
        assert_eq!(collector.push(event), Err(CollectError::TooLarge { limit }));
    }
}
