//! The `OpenAI` Chat Completions wire format shared by the provider crates. Pure: bytes and JSON in,
//! normalized types out, with no HTTP types.

use std::collections::{BTreeSet, VecDeque};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use axon_core::gateway::{
    Content, ContentPart, EffortChoice, EffortValue, FinishReason, GatewayRequest, MessageRole,
    ReasoningEffort, StreamEvent, TokenUsage, ToolCallStartKind, ToolChoice, ToolDefinition,
    ToolResultContent, WireFormat,
};
use futures_core::Stream;
use serde_json::{Map, Value, json};
use time::OffsetDateTime;

use crate::provider::{ProviderError, ProviderStream, RateLimitWindow};

/// How a provider takes `stream_options.include_usage`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamUsage {
    Always,
    WhenRequested,
    Never,
}

/// How a provider takes earlier assistant reasoning in a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReasoningHistory {
    Field(&'static str),
    RequiredField(&'static str),
    ThinkingChunks,
    Omitted,
}

/// Which request fields outside the normalized model a provider passes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtraFields {
    All,
    Except(&'static [&'static str]),
    Only(&'static [&'static str]),
}

impl ExtraFields {
    fn takes(self, name: &str) -> bool {
        match self {
            Self::All => true,
            Self::Except(names) => !names.contains(&name),
            Self::Only(names) => names.contains(&name),
        }
    }
}

/// What differs between OpenAI-compatible providers.
#[derive(Clone, Copy, Debug)]
pub struct ChatProfile {
    pub stream_usage: StreamUsage,
    pub max_tokens_field: &'static str,
    pub seed_field: Option<&'static str>,
    pub top_k: bool,
    pub reasoning_effort: fn(ReasoningEffort) -> Option<&'static str>,
    pub reasoning_history: ReasoningHistory,
    pub forced_tool_ends_thinking: bool,
    pub extra_fields: ExtraFields,
}

/// The body of an `OpenAI` Chat request and the settings the provider could not take.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one builder walks every part of the normalized request"
)]
pub fn build_chat_request(
    request: &GatewayRequest,
    model: &str,
    effort: &EffortChoice,
    profile: &ChatProfile,
) -> (Value, Vec<String>) {
    let mut dropped: Vec<String> = Vec::new();
    let mut turn_thinking_off = false;
    let mut thinking_was_requested_none = false;
    if let EffortChoice::Level(ReasoningEffort::None) = effort {
        thinking_was_requested_none = true;
    }

    let required_history = matches!(
        profile.reasoning_history,
        ReasoningHistory::RequiredField(_)
    );
    let has_tools = !request.tools.is_empty();
    let mut assistant_lost_reasoning = false;
    let mut messages: Vec<Value> = Vec::new();
    for instruction in &request.instructions {
        messages.push(json!({"role": "system", "content": instruction.text.as_str()}));
    }
    for message in &request.messages {
        match message.role {
            MessageRole::Tool => {
                for part in &message.parts {
                    if let ContentPart::ToolResult(result) = part {
                        let mut text = String::new();
                        for content in &result.content {
                            if let ToolResultContent::Text { text: content } = content {
                                text.push_str(content.as_str());
                            }
                        }
                        messages.push(json!({
                            "role": "tool",
                            "tool_call_id": result.tool_call_id,
                            "content": text,
                        }));
                    }
                }
            }
            role => {
                let role_name = match role {
                    MessageRole::System => "system",
                    MessageRole::User => "user",
                    MessageRole::Assistant => "assistant",
                    MessageRole::Tool => "tool",
                };
                let mut texts: Vec<String> = Vec::new();
                let mut reasoning_text = String::new();
                let mut reasoning_present = false;
                let mut tool_calls: Vec<Value> = Vec::new();
                let mut extra_content_parts: Vec<Value> = Vec::new();
                let mut saw_image_or_doc = false;
                for part in &message.parts {
                    match part {
                        ContentPart::Text { text, .. } => {
                            texts.push(text.as_str().to_owned());
                            extra_content_parts
                                .push(json!({"type": "text", "text": text.as_str()}));
                        }
                        ContentPart::Image { source, detail, .. } => {
                            saw_image_or_doc = true;
                            {
                                let mut image_url = Map::new();
                                image_url.insert("url".into(), Value::String(media_url(source)));
                                if let Some(detail) = detail {
                                    image_url.insert(
                                        "detail".into(),
                                        Value::String(
                                            match detail {
                                                axon_core::gateway::ImageDetail::Auto => "auto",
                                                axon_core::gateway::ImageDetail::Low => "low",
                                                axon_core::gateway::ImageDetail::High => "high",
                                            }
                                            .to_owned(),
                                        ),
                                    );
                                }
                                extra_content_parts.push(json!({
                                    "type": "image_url",
                                    "image_url": Value::Object(image_url),
                                }));
                            }
                        }
                        ContentPart::Document {
                            source, filename, ..
                        } => {
                            saw_image_or_doc = true;
                            {
                                let mut file = Map::new();
                                file.insert("file_data".into(), Value::String(media_url(source)));
                                if let Some(name) = filename {
                                    file.insert(
                                        "filename".into(),
                                        Value::String(name.as_str().to_owned()),
                                    );
                                }
                                extra_content_parts
                                    .push(json!({"type": "file", "file": Value::Object(file)}));
                            }
                        }
                        ContentPart::Reasoning(reasoning) => {
                            if let Some(text) = &reasoning.text
                                && !text.is_empty()
                            {
                                reasoning_present = true;
                                reasoning_text.push_str(text.as_str());
                            }
                        }
                        ContentPart::ToolCall(call) => {
                            let arguments = match &call.kind {
                                axon_core::gateway::ToolCallKind::Function { arguments } => {
                                    arguments.as_str().to_owned()
                                }
                                axon_core::gateway::ToolCallKind::Freeform { input } => {
                                    input.as_str().to_owned()
                                }
                            };
                            tool_calls.push(json!({
                                "id": call.id,
                                "type": "function",
                                "function": {"name": call.name, "arguments": arguments},
                            }));
                        }
                        ContentPart::ToolResult(_) => {}
                    }
                }
                let mut object = Map::new();
                object.insert("role".into(), Value::String(role_name.to_owned()));
                if role == MessageRole::Assistant {
                    if has_tools && !reasoning_present {
                        assistant_lost_reasoning = true;
                    }
                    if let ReasoningHistory::Field(name) | ReasoningHistory::RequiredField(name) =
                        profile.reasoning_history
                        && reasoning_present
                    {
                        object.insert(name.to_owned(), Value::String(reasoning_text.clone()));
                    }
                    let content = assistant_content(
                        &texts,
                        &reasoning_text,
                        reasoning_present,
                        profile.reasoning_history,
                    );
                    object.insert("content".into(), content);
                    if !tool_calls.is_empty() {
                        object.insert("tool_calls".into(), Value::Array(tool_calls));
                    }
                } else if saw_image_or_doc {
                    object.insert("content".into(), Value::Array(extra_content_parts));
                } else {
                    object.insert("content".into(), Value::String(texts.join("")));
                }
                messages.push(Value::Object(object));
            }
        }
    }

    if required_history && has_tools && assistant_lost_reasoning {
        turn_thinking_off = true;
    }
    if profile.forced_tool_ends_thinking
        && matches!(
            request.tool_choice,
            ToolChoice::Required | ToolChoice::Specific { .. }
        )
    {
        turn_thinking_off = true;
    }

    let mut body = Map::new();
    body.insert("model".into(), Value::String(model.to_owned()));
    body.insert("messages".into(), Value::Array(messages));
    if !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|tool| match tool {
                ToolDefinition::Function(function) => {
                    let mut f = Map::new();
                    f.insert("name".into(), Value::String(function.name.clone()));
                    if let Some(description) = &function.description {
                        f.insert(
                            "description".into(),
                            Value::String(description.as_str().to_owned()),
                        );
                    }
                    f.insert("parameters".into(), function.parameters.as_value().clone());
                    if let Some(strict) = function.strict {
                        f.insert("strict".into(), Value::Bool(strict));
                    }
                    json!({"type": "function", "function": Value::Object(f)})
                }
                ToolDefinition::Freeform(freeform) => json!({
                    "type": "function",
                    "function": {"name": freeform.name},
                }),
                ToolDefinition::Hosted(hosted) => json!({
                    "type": hosted.name,
                    "config": hosted.config.as_value().clone(),
                }),
            })
            .collect();
        body.insert("tools".into(), Value::Array(tools));
    }
    match &request.tool_choice {
        ToolChoice::Auto => {}
        ToolChoice::None => {
            body.insert("tool_choice".into(), Value::String("none".into()));
        }
        ToolChoice::Required => {
            body.insert("tool_choice".into(), Value::String("required".into()));
        }
        ToolChoice::Specific { name, .. } => {
            body.insert(
                "tool_choice".into(),
                json!({"type": "function", "function": {"name": name}}),
            );
        }
    }
    if let Some(parallel) = request.parallel_tool_calls {
        body.insert("parallel_tool_calls".into(), Value::Bool(parallel));
    }
    match &request.response_format {
        axon_core::gateway::ResponseFormat::Text => {}
        axon_core::gateway::ResponseFormat::JsonObject => {
            body.insert("response_format".into(), json!({"type": "json_object"}));
        }
        axon_core::gateway::ResponseFormat::JsonSchema {
            name,
            description,
            schema,
            strict,
        } => {
            let mut value = Map::new();
            value.insert("name".into(), Value::String(name.clone()));
            if let Some(description) = description {
                value.insert(
                    "description".into(),
                    Value::String(description.as_str().to_owned()),
                );
            }
            value.insert("schema".into(), schema.as_value().clone());
            if let Some(strict) = strict {
                value.insert("strict".into(), Value::Bool(*strict));
            }
            body.insert(
                "response_format".into(),
                json!({"type": "json_schema", "json_schema": value}),
            );
        }
    }
    let s = &request.sampling;
    if let Some(temperature) = s.temperature {
        body.insert("temperature".into(), json!(temperature));
    }
    if let Some(top_p) = s.top_p {
        body.insert("top_p".into(), json!(top_p));
    }
    if let Some(top_k) = s.top_k {
        if profile.top_k {
            body.insert("top_k".into(), json!(top_k));
        } else {
            dropped.push("top_k".into());
        }
    }
    if let Some(frequency) = s.frequency_penalty {
        body.insert("frequency_penalty".into(), json!(frequency));
    }
    if let Some(presence) = s.presence_penalty {
        body.insert("presence_penalty".into(), json!(presence));
    }
    if !s.stop.is_empty() {
        let stops: Vec<&str> = s.stop.iter().map(Content::as_str).collect();
        body.insert("stop".into(), json!(stops));
    }
    if let Some(seed) = s.seed {
        if let Some(field) = profile.seed_field {
            body.insert(field.into(), json!(seed));
        } else {
            dropped.push("seed".into());
        }
    }
    if let Some(max) = request.max_output_tokens {
        body.insert(profile.max_tokens_field.into(), json!(max));
    }
    if request.stream {
        body.insert("stream".into(), Value::Bool(true));
        let include = match profile.stream_usage {
            StreamUsage::Always => true,
            StreamUsage::WhenRequested => request.include_usage,
            StreamUsage::Never => false,
        };
        if include {
            body.insert("stream_options".into(), json!({"include_usage": true}));
        }
    }
    if request
        .reasoning
        .as_ref()
        .is_some_and(|reasoning| reasoning.budget_tokens.is_some())
    {
        dropped.push("reasoning_budget_tokens".into());
    }
    if let Some(value) = effort_value(
        effort,
        profile,
        turn_thinking_off,
        thinking_was_requested_none,
        &mut dropped,
    ) {
        body.insert("reasoning_effort".into(), value);
    }
    // Apply extra_fields.
    let openai_source = request.source_format == Some(WireFormat::OpenAiChat);
    for (name, value) in &request.extra_fields {
        let name = name.as_str();
        if !openai_source || !profile.extra_fields.takes(name) || body.contains_key(name) {
            if !(name == "thinking" && turn_thinking_off) {
                dropped.push(name.to_owned());
            }
            continue;
        }
        if turn_thinking_off && name == "thinking" {
            dropped.push(name.to_owned());
            continue;
        }
        body.insert(name.to_owned(), value.as_value().clone());
    }
    if turn_thinking_off {
        body.remove("thinking");
    }
    dropped.sort();
    dropped.dedup();
    (Value::Object(body), dropped)
}

fn media_url(source: &axon_core::gateway::MediaSource) -> String {
    match source {
        axon_core::gateway::MediaSource::Url { url } => url.as_str().to_owned(),
        axon_core::gateway::MediaSource::Base64 { media_type, data } => {
            format!("data:{media_type};base64,{}", data.as_str())
        }
    }
}

fn assistant_content(
    texts: &[String],
    reasoning: &str,
    reasoning_present: bool,
    history: ReasoningHistory,
) -> Value {
    let text = texts.join("");
    if matches!(history, ReasoningHistory::ThinkingChunks)
        && reasoning_present
        && !reasoning.is_empty()
    {
        let mut chunks = vec![json!({
            "type": "thinking",
            "thinking": [{"type": "text", "text": reasoning}],
        })];
        if !text.is_empty() {
            chunks.push(json!({"type": "text", "text": text}));
        }
        Value::Array(chunks)
    } else if text.is_empty() {
        Value::Null
    } else {
        Value::String(text)
    }
}

fn effort_value(
    effort: &EffortChoice,
    profile: &ChatProfile,
    turn_thinking_off: bool,
    requested_none: bool,
    dropped: &mut Vec<String>,
) -> Option<Value> {
    if turn_thinking_off {
        let was_none = requested_none
            || matches!(effort, EffortChoice::Level(ReasoningEffort::None))
            || matches!(effort, EffortChoice::Value(EffortValue::Text(text)) if text == "none");
        if !was_none {
            dropped.push("reasoning_effort".into());
        }
        return Some(Value::String("none".into()));
    }
    match effort {
        EffortChoice::Unset => None,
        EffortChoice::Level(level) => Some(Value::String(level.as_str().to_owned())),
        EffortChoice::Value(value) => serde_json::to_value(value).ok(),
        EffortChoice::Dropped => {
            dropped.push("reasoning_effort".into());
            None
        }
        EffortChoice::Unknown(level) => {
            let name = (profile.reasoning_effort)(*level);
            if let Some(name) = name {
                Some(Value::String(name.to_owned()))
            } else {
                dropped.push("reasoning_effort".into());
                None
            }
        }
    }
}

/// Parses the SSE JSON chunks of an `OpenAI` Chat stream.
pub struct ChatStreamParser {
    started: bool,
    done: bool,
    tool_indexes: BTreeSet<u32>,
}

impl ChatStreamParser {
    /// A fresh parser.
    #[must_use]
    pub fn new() -> Self {
        Self {
            started: false,
            done: false,
            tool_indexes: BTreeSet::new(),
        }
    }

    /// Whether `[DONE]` arrived.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Reads one `data:` payload and returns its normalized events.
    ///
    /// # Errors
    ///
    /// Returns [`ProviderError::Rejected`] for a top-level error object.
    #[expect(
        clippy::too_many_lines,
        reason = "one parser handles every chunk field"
    )]
    pub fn push(&mut self, data: &str) -> Result<Vec<StreamEvent>, ProviderError> {
        let mut events = Vec::new();
        if self.done || data.trim().is_empty() {
            return Ok(events);
        }
        if data.trim() == "[DONE]" {
            self.done = true;
            return Ok(events);
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            return Ok(events);
        };
        if let Some(error) = value.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("the provider reported an error")
                .to_owned();
            return Err(ProviderError::Rejected {
                message: Content::new(message),
            });
        }
        if !self.started {
            self.started = true;
            events.push(StreamEvent::Start {
                id: value.get("id").and_then(Value::as_str).map(str::to_owned),
                model: value
                    .get("model")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            });
        }
        if let Some(choices) = value.get("choices").and_then(Value::as_array) {
            for choice in choices {
                if let Some(delta) = choice.get("delta") {
                    if let Some(text) = delta.get("reasoning_content").and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        events.push(StreamEvent::ReasoningDelta {
                            text: Content::new(text),
                            redacted: false,
                            opaque: None,
                        });
                    } else if let Some(text) = delta.get("reasoning").and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        events.push(StreamEvent::ReasoningDelta {
                            text: Content::new(text),
                            redacted: false,
                            opaque: None,
                        });
                    }
                    match delta.get("content") {
                        Some(Value::String(text)) if !text.is_empty() => {
                            events.push(StreamEvent::TextDelta {
                                text: Content::new(text.clone()),
                                opaque: None,
                            });
                        }
                        Some(Value::Array(parts)) => {
                            for part in parts {
                                match part.get("type").and_then(Value::as_str) {
                                    Some("text") => {
                                        if let Some(text) = part.get("text").and_then(Value::as_str)
                                            && !text.is_empty()
                                        {
                                            events.push(StreamEvent::TextDelta {
                                                text: Content::new(text),
                                                opaque: None,
                                            });
                                        }
                                    }
                                    Some("thinking") => {
                                        let thinking = part
                                            .get("thinking")
                                            .and_then(Value::as_array)
                                            .and_then(|items| items.first())
                                            .and_then(|item| item.get("text"))
                                            .and_then(Value::as_str)
                                            .or_else(|| part.get("text").and_then(Value::as_str));
                                        if let Some(text) = thinking
                                            && !text.is_empty()
                                        {
                                            events.push(StreamEvent::ReasoningDelta {
                                                text: Content::new(text),
                                                redacted: false,
                                                opaque: None,
                                            });
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                    if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
                        for call in calls {
                            let index = u32::try_from(
                                call.get("index").and_then(Value::as_u64).unwrap_or(0),
                            )
                            .unwrap_or(u32::MAX);
                            let name = call
                                .get("function")
                                .and_then(|f| f.get("name"))
                                .and_then(Value::as_str);
                            if let Some(name) = name
                                && self.tool_indexes.insert(index)
                            {
                                events.push(StreamEvent::ToolCallStart {
                                    index,
                                    id: call
                                        .get("id")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_owned(),
                                    name: name.to_owned(),
                                    namespace: None,
                                    kind: ToolCallStartKind::Function,
                                    opaque: None,
                                });
                            }
                            if let Some(arguments) = call
                                .get("function")
                                .and_then(|f| f.get("arguments"))
                                .and_then(Value::as_str)
                                && !arguments.is_empty()
                            {
                                events.push(StreamEvent::ToolCallDelta {
                                    index,
                                    arguments_delta: Content::new(arguments),
                                });
                            }
                        }
                    }
                }
                if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
                    events.push(StreamEvent::Finish {
                        reason: finish_reason(reason),
                    });
                }
            }
        }
        let usage_value = value.get("usage").filter(|v| !v.is_null()).or_else(|| {
            value
                .get("x_groq")
                .and_then(|g| g.get("usage"))
                .filter(|v| !v.is_null())
        });
        if let Some(usage) = usage_value {
            events.push(StreamEvent::Usage(parse_usage(usage)));
        }
        Ok(events)
    }
}

impl Default for ChatStreamParser {
    fn default() -> Self {
        Self::new()
    }
}

fn finish_reason(reason: &str) -> FinishReason {
    match reason {
        "length" => FinishReason::Length,
        "tool_calls" | "function_call" => FinishReason::ToolCalls,
        "content_filter" => FinishReason::ContentFilter,
        _ => FinishReason::Stop,
    }
}

fn parse_usage(value: &Value) -> TokenUsage {
    let input = value
        .get("prompt_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output = value
        .get("completion_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cached = value
        .get("prompt_tokens_details")
        .and_then(|d| d.get("cached_tokens"))
        .and_then(Value::as_u64)
        .or_else(|| value.get("prompt_cache_hit_tokens").and_then(Value::as_u64))
        .unwrap_or(0);
    let reasoning = value
        .get("completion_tokens_details")
        .and_then(|d| d.get("reasoning_tokens"))
        .and_then(Value::as_u64);
    TokenUsage {
        input_tokens: input.max(cached),
        output_tokens: output,
        cached_input_tokens: cached,
        cache_creation_input_tokens: 0,
        reasoning_tokens: reasoning,
        estimated: false,
    }
}

/// Turns a source stream into normalized events with `ChatStreamParser`.
pub fn chat_stream<S, F>(source: S, data: F) -> ProviderStream
where
    S: Stream + Send + Unpin + 'static,
    F: FnMut(S::Item) -> Result<String, ProviderError> + Send + Unpin + 'static,
{
    ProviderStream::new(ChatStream {
        source,
        data,
        parser: ChatStreamParser::new(),
        pending: VecDeque::new(),
        ended: false,
    })
}

struct ChatStream<S, F> {
    source: S,
    data: F,
    parser: ChatStreamParser,
    pending: VecDeque<StreamEvent>,
    ended: bool,
}

impl<S, F> Stream for ChatStream<S, F>
where
    S: Stream + Unpin,
    F: FnMut(S::Item) -> Result<String, ProviderError> + Unpin,
{
    type Item = Result<StreamEvent, ProviderError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = &mut *self;
        loop {
            if let Some(event) = this.pending.pop_front() {
                return Poll::Ready(Some(Ok(event)));
            }
            if this.ended || this.parser.is_done() {
                this.ended = true;
                return Poll::Ready(None);
            }
            match Pin::new(&mut this.source).poll_next(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => {
                    this.ended = true;
                    return Poll::Ready(None);
                }
                Poll::Ready(Some(item)) => {
                    let data = match (this.data)(item) {
                        Ok(data) => data,
                        Err(error) => {
                            this.ended = true;
                            return Poll::Ready(Some(Err(error)));
                        }
                    };
                    match this.parser.push(&data) {
                        Ok(events) => this.pending.extend(events),
                        Err(error) => {
                            this.ended = true;
                            return Poll::Ready(Some(Err(error)));
                        }
                    }
                }
            }
        }
    }
}

/// Parses a non-streamed `chat.completion` object into normalized events.
///
/// # Errors
///
/// Returns [`ProviderError::Rejected`] when the object is not a chat completion.
pub fn parse_chat_completion(bytes: &[u8]) -> Result<Vec<StreamEvent>, ProviderError> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| ProviderError::Transient {
        status: None,
        retry_after: None,
    })?;
    if let Some(error) = value.get("error") {
        return Err(ProviderError::Rejected {
            message: Content::new(
                error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("the provider rejected the request")
                    .to_owned(),
            ),
        });
    }
    let mut events = Vec::new();
    events.push(StreamEvent::Start {
        id: value.get("id").and_then(Value::as_str).map(str::to_owned),
        model: value
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_owned),
    });
    let choice = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .ok_or(ProviderError::Transient {
            status: None,
            retry_after: None,
        })?;
    let message = choice.get("message").cloned().unwrap_or(Value::Null);
    if let Some(reasoning) = message.get("reasoning_content").and_then(Value::as_str)
        && !reasoning.is_empty()
    {
        events.push(StreamEvent::ReasoningDelta {
            text: Content::new(reasoning),
            redacted: false,
            opaque: None,
        });
    }
    match message.get("content") {
        Some(Value::String(text)) if !text.is_empty() => events.push(StreamEvent::TextDelta {
            text: Content::new(text.clone()),
            opaque: None,
        }),
        Some(Value::Array(parts)) => {
            for part in parts {
                if let Some(text) = part.get("text").and_then(Value::as_str)
                    && !text.is_empty()
                {
                    events.push(StreamEvent::TextDelta {
                        text: Content::new(text),
                        opaque: None,
                    });
                }
            }
        }
        _ => {}
    }
    if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
        for (index, call) in calls.iter().enumerate() {
            let index = u32::try_from(index).unwrap_or(u32::MAX);
            let function = call.get("function").cloned().unwrap_or(Value::Null);
            events.push(StreamEvent::ToolCallStart {
                index,
                id: call
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                name: function
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                namespace: None,
                kind: ToolCallStartKind::Function,
                opaque: None,
            });
            if let Some(arguments) = function.get("arguments").and_then(Value::as_str)
                && !arguments.is_empty()
            {
                events.push(StreamEvent::ToolCallDelta {
                    index,
                    arguments_delta: Content::new(arguments),
                });
            }
        }
    }
    if let Some(usage) = value.get("usage").filter(|v| !v.is_null()) {
        events.push(StreamEvent::Usage(parse_usage(usage)));
    }
    events.push(StreamEvent::Finish {
        reason: choice
            .get("finish_reason")
            .and_then(Value::as_str)
            .map_or(FinishReason::Stop, finish_reason),
    });
    Ok(events)
}

/// The largest model list axon reads from a provider.
pub const MAX_MODEL_LIST_BYTES: usize = 8 * 1024 * 1024;

/// The largest provider error message axon keeps.
const MAX_ERROR_MESSAGE_BYTES: usize = 4096;

fn truncate_message(text: &str) -> Content {
    if text.len() <= MAX_ERROR_MESSAGE_BYTES {
        return Content::new(text);
    }
    let mut end = MAX_ERROR_MESSAGE_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Content::new(&text[..end])
}

fn error_details(body: &[u8]) -> (String, String) {
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return (String::from_utf8_lossy(body).into_owned(), String::new());
    };
    let error = value.get("error").unwrap_or(&value);
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let code = error
        .get("code")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if message.is_empty() {
        (String::from_utf8_lossy(body).into_owned(), code)
    } else {
        (message, code)
    }
}

fn is_context_length(message: &str, code: &str) -> bool {
    let combined = format!("{code} {message}").to_ascii_lowercase();
    combined.contains("context_length_exceeded")
        || combined.contains("context length")
        || combined.contains("maximum context")
        || combined.contains("too many tokens")
        || combined.contains("prompt is too long")
}

/// Classifies a failed provider answer for a call.
#[must_use]
pub fn classify_error(
    status: u16,
    body: &[u8],
    retry_after: Option<Duration>,
    rate_limit: Option<RateLimitWindow>,
) -> ProviderError {
    let (message, code) = error_details(body);
    match status {
        401 | 403 => ProviderError::AuthFailed { status },
        404 => ProviderError::ModelNotFound,
        429 => ProviderError::RateLimited {
            retry_after,
            rate_limit,
        },
        400 | 413 | 422 => {
            if is_context_length(&message, &code) {
                ProviderError::ContextLengthExceeded
            } else {
                ProviderError::Rejected {
                    message: truncate_message(&message),
                }
            }
        }
        402 | 408 | 500..=599 => ProviderError::Transient {
            status: Some(status),
            retry_after,
        },
        _ => ProviderError::Rejected {
            message: truncate_message(&message),
        },
    }
}

/// Classifies a failed provider answer for `check_key`: what would be `Rejected` is `Transient`,
/// so a 400 or 405 for `GET /models` never marks a key as refused.
#[must_use]
pub fn classify_check_error(status: u16, body: &[u8]) -> ProviderError {
    match classify_error(status, body, None, None) {
        ProviderError::Rejected { .. } => ProviderError::Transient {
            status: Some(status),
            retry_after: None,
        },
        other => other,
    }
}

/// Parses a reset time: a compound duration such as `2m59.56s` or `500ms`, plain seconds, or an
/// RFC 3339 timestamp.
#[must_use]
pub fn parse_reset(value: &str, now: OffsetDateTime) -> Option<OffsetDateTime> {
    let text = value.trim();
    if text.is_empty() {
        return None;
    }
    if let Ok(timestamp) =
        OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339)
    {
        return Some(timestamp);
    }
    if let Ok(seconds) = text.parse::<f64>()
        && seconds.is_finite()
        && seconds >= 0.0
    {
        return Some(now + duration_from_seconds(seconds));
    }
    let mut rest = text;
    let mut total = 0.0_f64;
    let mut matched = false;
    while !rest.is_empty() {
        let number_len = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        if number_len == 0 {
            return None;
        }
        let number: f64 = rest[..number_len].parse().ok()?;
        rest = &rest[number_len..];
        let unit_len = rest
            .find(|c: char| c.is_ascii_digit() || c == '.')
            .unwrap_or(rest.len());
        let unit = &rest[..unit_len];
        rest = &rest[unit_len..];
        let multiplier = match unit {
            "ms" => 0.001,
            "s" => 1.0,
            "m" => 60.0,
            "h" => 3600.0,
            "d" => 86_400.0,
            _ => return None,
        };
        total += number * multiplier;
        matched = true;
    }
    if !matched || !total.is_finite() {
        return None;
    }
    Some(now + duration_from_seconds(total))
}

fn duration_from_seconds(seconds: f64) -> time::Duration {
    let total = (seconds * 1_000_000_000.0).round();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the value is a non-negative count of nanoseconds within i64"
    )]
    let total = total as i64;
    let whole = total / 1_000_000_000;
    let nanos = (total % 1_000_000_000) as i32;
    time::Duration::new(whole, nanos)
}
