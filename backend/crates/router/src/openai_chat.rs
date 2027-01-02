//! The `OpenAI` Chat Completions wire format shared by the provider crates. Pure: bytes and JSON in,
//! normalized types out, with no HTTP types.

use std::collections::{BTreeSet, VecDeque};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use axon_core::gateway::{
    Content, ContentPart, EffortChoice, EffortValue, FinishReason, GatewayRequest, ImageDetail,
    MediaSource, MessageRole, ModelCapabilities, ReasoningEffort, StreamEvent, TokenUsage,
    ToolCallStartKind, ToolChoice, ToolDefinition, ToolResultContent, ToolResultPart, WireFormat,
};
use futures_core::Stream;
use serde_json::{Map, Value, json};
use time::OffsetDateTime;
use url::Url;

use crate::provider::{ProviderError, ProviderModel, ProviderStream, RateLimitWindow};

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

/// Where the images and documents of a tool result go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolResultMedia {
    /// In the `content` of the tool message, next to its text.
    ToolMessage,
    /// In a user message after the tool results, for a provider whose tool messages take text only.
    UserMessage,
}

/// How a provider takes a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentChunk {
    /// `{"type": "file", "file": {"file_data", "filename"}}`, as `OpenAI` defines it.
    File,
    /// `{"type": "document_url", "document_url", "document_name"}`, as Mistral defines it.
    DocumentUrl,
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
    pub tool_result_media: ToolResultMedia,
    pub documents: DocumentChunk,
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

    let required_history = matches!(
        profile.reasoning_history,
        ReasoningHistory::RequiredField(_)
    );
    let has_tools = !request.tools.is_empty();
    let mut assistant_lost_reasoning = false;
    let mut messages: Vec<Value> = Vec::new();
    let mut tool_media: Vec<Value> = Vec::new();
    for instruction in &request.instructions {
        messages.push(json!({"role": "system", "content": instruction.text.as_str()}));
    }
    for message in &request.messages {
        match message.role {
            MessageRole::Tool => {
                for part in &message.parts {
                    if let ContentPart::ToolResult(result) = part {
                        messages.push(tool_message(result, profile, &mut tool_media));
                    }
                }
            }
            role => {
                push_tool_media(&mut messages, &mut tool_media);
                let role_name = match role {
                    MessageRole::System => "system",
                    MessageRole::User => "user",
                    MessageRole::Assistant => "assistant",
                    MessageRole::Tool => "tool",
                };
                let mut texts: Vec<String> = Vec::new();
                let mut reasoning_text = String::new();
                let mut reasoning_present = false;
                let mut reasoning_lost = false;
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
                            extra_content_parts.push(image_part(source, *detail));
                        }
                        ContentPart::Document {
                            source, filename, ..
                        } => {
                            saw_image_or_doc = true;
                            extra_content_parts.push(document_part(
                                source,
                                filename.as_ref(),
                                profile.documents,
                            ));
                        }
                        ContentPart::Reasoning(reasoning) => {
                            match &reasoning.text {
                                Some(text) if !text.is_empty() => {
                                    reasoning_present = true;
                                    reasoning_text.push_str(text.as_str());
                                }
                                // Redacted, or from a provider that keeps its text.
                                _ => reasoning_lost = true,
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
                    if has_tools && (reasoning_lost || !reasoning_present) {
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

    push_tool_media(&mut messages, &mut tool_media);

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
    // Also for a client that does not stream: the timeouts, the circuit and the collector all work on
    // events.
    body.insert("stream".into(), Value::Bool(true));
    let include_usage = match profile.stream_usage {
        StreamUsage::Always => true,
        StreamUsage::WhenRequested => request.include_usage,
        StreamUsage::Never => false,
    };
    if include_usage {
        body.insert("stream_options".into(), json!({"include_usage": true}));
    }
    if request
        .reasoning
        .as_ref()
        .is_some_and(|reasoning| reasoning.budget_tokens.is_some())
    {
        dropped.push("reasoning_budget_tokens".into());
    }
    if let Some(value) = effort_value(effort, profile, turn_thinking_off, &mut dropped) {
        body.insert("reasoning_effort".into(), value);
    }
    // Apply extra_fields.
    let openai_source = request.source_format == Some(WireFormat::OpenAiChat);
    for (name, value) in &request.extra_fields {
        let name = name.as_str();
        if !openai_source
            || !profile.extra_fields.takes(name)
            || body.contains_key(name)
            // The profile decided against it when the builder left it out.
            || name == "stream_options"
            || (turn_thinking_off && name == "thinking")
        {
            dropped.push(name.to_owned());
            continue;
        }
        body.insert(name.to_owned(), value.as_value().clone());
    }
    dropped.sort();
    dropped.dedup();
    (Value::Object(body), dropped)
}

/// The `tool` message of `result`. Its images and documents go into the message or to `media`, as
/// the profile says.
fn tool_message(result: &ToolResultPart, profile: &ChatProfile, media: &mut Vec<Value>) -> Value {
    let mut text = String::new();
    let mut files = Vec::new();
    for content in &result.content {
        match content {
            ToolResultContent::Text { text: content } => text.push_str(content.as_str()),
            ToolResultContent::Image { source, detail } => files.push(image_part(source, *detail)),
            ToolResultContent::Document { source, filename } => {
                files.push(document_part(source, filename.as_ref(), profile.documents));
            }
        }
    }
    let content = if files.is_empty() {
        Value::String(text)
    } else if profile.tool_result_media == ToolResultMedia::ToolMessage {
        if !text.is_empty() {
            files.insert(0, json!({"type": "text", "text": text}));
        }
        Value::Array(files)
    } else {
        let label = format!("Files of the tool result {}:", result.tool_call_id);
        media.push(json!({"type": "text", "text": label}));
        media.append(&mut files);
        Value::String(text)
    };
    json!({"role": "tool", "tool_call_id": result.tool_call_id, "content": content})
}

/// Sends the collected media of tool results as one user message. It follows the last result,
/// because no other message may stand between the results of one assistant message.
fn push_tool_media(messages: &mut Vec<Value>, media: &mut Vec<Value>) {
    if !media.is_empty() {
        messages.push(json!({"role": "user", "content": std::mem::take(media)}));
    }
}

fn image_part(source: &MediaSource, detail: Option<ImageDetail>) -> Value {
    let mut image_url = Map::new();
    image_url.insert("url".into(), Value::String(media_url(source)));
    if let Some(detail) = detail {
        let detail = match detail {
            ImageDetail::Auto => "auto",
            ImageDetail::Low => "low",
            ImageDetail::High => "high",
        };
        image_url.insert("detail".into(), Value::String(detail.to_owned()));
    }
    json!({"type": "image_url", "image_url": image_url})
}

fn document_part(source: &MediaSource, filename: Option<&Content>, form: DocumentChunk) -> Value {
    let (data, name) = match form {
        DocumentChunk::File => ("file_data", "filename"),
        DocumentChunk::DocumentUrl => ("document_url", "document_name"),
    };
    let mut document = Map::new();
    document.insert(data.into(), Value::String(media_url(source)));
    if let Some(filename) = filename {
        document.insert(name.into(), Value::String(filename.as_str().to_owned()));
    }
    match form {
        DocumentChunk::File => json!({"type": "file", "file": document}),
        DocumentChunk::DocumentUrl => {
            document.insert("type".into(), Value::String("document_url".to_owned()));
            Value::Object(document)
        }
    }
}

fn media_url(source: &MediaSource) -> String {
    match source {
        MediaSource::Url { url } => url.as_str().to_owned(),
        MediaSource::Base64 { media_type, data } => {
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
    dropped: &mut Vec<String>,
) -> Option<Value> {
    if turn_thinking_off {
        let was_none = match effort {
            EffortChoice::Level(level) | EffortChoice::Unknown(level) => {
                *level == ReasoningEffort::None
            }
            EffortChoice::Value(EffortValue::Text(text)) => text == "none",
            _ => false,
        };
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
    content_started: bool,
    done: bool,
    tool_indexes: BTreeSet<u32>,
}

impl ChatStreamParser {
    /// A fresh parser.
    #[must_use]
    pub fn new() -> Self {
        Self {
            started: false,
            content_started: false,
            done: false,
            tool_indexes: BTreeSet::new(),
        }
    }

    /// Whether the answer is over: `[DONE]` or an error arrived.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Reads one `data:` payload and returns its normalized events.
    ///
    /// # Errors
    ///
    /// Returns [`ProviderError::ContextLengthExceeded`] or [`ProviderError::Rejected`] for a
    /// top-level error object that blames the request. Any other one is a [`StreamEvent::Error`].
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
        if let Some(error) = reported_error(&value) {
            self.done = true;
            events.push(read_error(error, self.content_started)?);
            return Ok(events);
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
                    push_content_events(delta, &mut events);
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
        if let Some(usage) = reported_usage(&value) {
            events.push(StreamEvent::Usage(parse_usage(usage)));
        }
        self.content_started |= events.iter().any(StreamEvent::is_content_start);
        Ok(events)
    }
}

impl Default for ChatStreamParser {
    fn default() -> Self {
        Self::new()
    }
}

/// The error a chunk or an answer reports. Some servers send `"error": null` with every answer.
fn reported_error(value: &Value) -> Option<&Value> {
    value.get("error").filter(|error| !error.is_null())
}

/// The codes of an `invalid_request_error` that do not blame the request itself, so another
/// provider may still serve it.
const NOT_THE_REQUEST: [&str; 4] = [
    "insufficient_quota",
    "invalid_api_key",
    "model_not_found",
    "rate_limit_exceeded",
];

/// Classifies an error that a 200 answer reports. Only a fault of the request is an `Err`, which
/// ends an alias; anything else is a [`StreamEvent::Error`], after which the router may take the
/// next step. Once content has arrived the provider has accepted the request, so its message is
/// never passed on as a rejection.
fn read_error(error: &Value, content_started: bool) -> Result<StreamEvent, ProviderError> {
    let text = |name: &str| error.get(name).and_then(Value::as_str).unwrap_or_default();
    let message = error.as_str().unwrap_or_else(|| text("message"));
    let kind = text("type");
    let code = match error.get("code") {
        Some(Value::String(code)) if !code.is_empty() => code.clone(),
        Some(Value::Number(code)) => code.to_string(),
        _ => kind.to_owned(),
    };
    // Some servers put the HTTP status in `code`; other numbers are codes of their own.
    let status = code
        .parse::<u16>()
        .ok()
        .filter(|status| (100..600).contains(status));
    // Passes by itself, although it can come with 413 and reads like a context that is too long.
    let token_rate = is_token_rate_limit(&error.to_string());
    let blames_request = match status {
        _ if token_rate => false,
        Some(status) => matches!(status, 400 | 413 | 422),
        None => {
            (kind.eq_ignore_ascii_case("invalid_request_error")
                || kind.eq_ignore_ascii_case("BadRequestError"))
                && !NOT_THE_REQUEST.contains(&code.as_str())
        }
    };
    let may_be_length =
        blames_request || (status.is_none() && !token_rate && !code.contains("rate_limit"));
    if may_be_length && is_context_length(message, &code) {
        return Err(ProviderError::ContextLengthExceeded);
    }
    if blames_request && !content_started {
        return Err(ProviderError::Rejected {
            message: truncate_message(message),
        });
    }
    Ok(StreamEvent::Error {
        code,
        message: Content::new(message),
    })
}

/// Adds the reasoning and the text of a `delta` or a whole `message` to `events`.
fn push_content_events(message: &Value, events: &mut Vec<StreamEvent>) {
    let field = |name: &str| {
        message
            .get(name)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
    };
    if let Some(text) = field("reasoning_content").or_else(|| field("reasoning")) {
        events.push(reasoning_event(text));
    }
    match message.get("content") {
        Some(Value::String(text)) if !text.is_empty() => events.push(text_event(text)),
        Some(Value::Array(parts)) => {
            for part in parts {
                let text = part.get("text").and_then(Value::as_str);
                match part.get("type").and_then(Value::as_str) {
                    Some("text") => events.extend(text.filter(|t| !t.is_empty()).map(text_event)),
                    Some("thinking") => {
                        let thinking: String = part
                            .get("thinking")
                            .and_then(Value::as_array)
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(|item| item.get("text").and_then(Value::as_str))
                                    .collect()
                            })
                            .or_else(|| text.map(str::to_owned))
                            .unwrap_or_default();
                        if !thinking.is_empty() {
                            events.push(reasoning_event(&thinking));
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

fn text_event(text: &str) -> StreamEvent {
    StreamEvent::TextDelta {
        text: Content::new(text),
        opaque: None,
    }
}

fn reasoning_event(text: &str) -> StreamEvent {
    StreamEvent::ReasoningDelta {
        text: Content::new(text),
        redacted: false,
        opaque: None,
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

/// The usage of a chunk or an answer; Groq can send it in `x_groq`.
fn reported_usage(value: &Value) -> Option<&Value> {
    let usage = |value: &'_ Value| value.get("usage").is_some_and(|usage| !usage.is_null());
    if usage(value) {
        return value.get("usage");
    }
    value.get("x_groq").filter(|groq| usage(groq))?.get("usage")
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

/// A stream of events that are all known already, from [`parse_chat_completion`].
#[must_use]
pub fn ready_stream(events: Vec<StreamEvent>) -> ProviderStream {
    ProviderStream::new(ReadyStream(events.into()))
}

struct ReadyStream(VecDeque<StreamEvent>);

impl Stream for ReadyStream {
    type Item = Result<StreamEvent, ProviderError>;

    fn poll_next(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(self.0.pop_front().map(Ok))
    }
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
/// Returns [`ProviderError::Transient`] when the body is not a chat completion, and what
/// [`ChatStreamParser::push`] returns for an error object.
pub fn parse_chat_completion(bytes: &[u8]) -> Result<Vec<StreamEvent>, ProviderError> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| ProviderError::Transient {
        status: None,
        retry_after: None,
    })?;
    if let Some(error) = reported_error(&value) {
        return read_error(error, false).map(|event| vec![event]);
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
    push_content_events(&message, &mut events);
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
    events.push(StreamEvent::Finish {
        reason: choice
            .get("finish_reason")
            .and_then(Value::as_str)
            .map_or(FinishReason::Stop, finish_reason),
    });
    if let Some(usage) = reported_usage(&value) {
        events.push(StreamEvent::Usage(parse_usage(usage)));
    }
    Ok(events)
}

/// The largest model list axon reads from a provider.
pub const MAX_MODEL_LIST_BYTES: usize = 8 * 1024 * 1024;

/// Joins `path` onto the path of `base`, with or without a trailing slash.
#[must_use]
pub fn join_path(base: &Url, path: &str) -> Url {
    let mut joined = base.clone();
    joined.set_path(&format!("{}/{path}", base.path().trim_end_matches('/')));
    joined.set_query(None);
    joined.set_fragment(None);
    joined
}

/// The active models of a `GET /models` answer. `capabilities` reads what the provider tells about
/// one model.
///
/// # Errors
///
/// Returns [`ProviderError::Transient`] for an answer that is no model list, such as a maintenance
/// page: it says nothing about the key.
pub fn parse_model_list(
    value: &Value,
    capabilities: fn(&Value) -> Option<ModelCapabilities>,
) -> Result<Vec<ProviderModel>, ProviderError> {
    let data = value
        .get("data")
        .and_then(Value::as_array)
        .ok_or(ProviderError::Transient {
            status: None,
            retry_after: None,
        })?;
    Ok(data
        .iter()
        .filter(|entry| entry.get("active").and_then(Value::as_bool) != Some(false))
        .filter_map(|entry| {
            let id = entry.get("id").and_then(Value::as_str)?;
            Some(ProviderModel {
                id: id.to_owned(),
                display_name: entry
                    .get("display_name")
                    .or_else(|| entry.get("name"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                capabilities: capabilities(entry),
            })
        })
        .collect())
}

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

/// Whether the error `text` is about the tokens that a key may use per minute, and not about the
/// size of the request. Groq answers 413 for both.
fn is_token_rate_limit(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("tokens per minute")
        || (lower.contains("token")
            && (lower.contains("rate limit")
                || lower.contains("rate_limit")
                || lower.contains("tpm")))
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
        413 if is_token_rate_limit(&String::from_utf8_lossy(body)) => ProviderError::RateLimited {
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
pub fn classify_check_error(
    status: u16,
    body: &[u8],
    retry_after: Option<Duration>,
    rate_limit: Option<RateLimitWindow>,
) -> ProviderError {
    match classify_error(status, body, retry_after, rate_limit) {
        ProviderError::Rejected { .. } => ProviderError::Transient {
            status: Some(status),
            retry_after,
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
