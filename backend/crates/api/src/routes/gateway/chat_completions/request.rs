//! The `OpenAI` Chat Completions request DTO and its mapping to the normalized request.

use std::collections::{BTreeMap, BTreeSet};

use axon_core::gateway::{
    Content, ContentPart, FunctionTool, GatewayRequest, HostedTool, ImageDetail, Instruction,
    JsonContent, MediaSource, Message, MessageRole, OpaqueState, ReasoningPart, ReasoningSettings,
    RequestedEffort, ResponseFormat, SamplingSettings, ToolCallKind, ToolCallPart, ToolChoice,
    ToolDefinition, ToolResultContent, ToolResultPart, WireFormat,
};
use axon_core::wire::ErrorCode;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::ApiError;

/// The longest model name a gateway request may ask for.
const MAX_MODEL_CHARS: usize = 300;

/// The request body of `POST /v1/chat/completions`.
#[derive(Deserialize)]
pub(crate) struct ChatCompletionsRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub tools: Option<Vec<ToolDto>>,
    #[serde(default)]
    pub tool_choice: Option<Value>,
    #[serde(default)]
    pub parallel_tool_calls: Option<bool>,
    #[serde(default)]
    pub response_format: Option<Value>,
    #[serde(default)]
    pub temperature: Option<f64>,
    #[serde(default)]
    pub top_p: Option<f64>,
    #[serde(default)]
    pub top_k: Option<u32>,
    #[serde(default)]
    pub frequency_penalty: Option<f64>,
    #[serde(default)]
    pub presence_penalty: Option<f64>,
    #[serde(default)]
    pub stop: Option<Value>,
    #[serde(default)]
    pub seed: Option<i64>,
    #[serde(default)]
    pub max_completion_tokens: Option<u32>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub reasoning_effort: Option<Value>,
    #[serde(default)]
    pub stream: Option<bool>,
    #[serde(default)]
    pub stream_options: Option<StreamOptions>,
    #[serde(default)]
    pub n: Option<u32>,
    #[serde(default)]
    pub audio: Option<Value>,
    #[serde(default)]
    pub modalities: Option<Vec<String>>,
    #[serde(default)]
    pub functions: Option<Value>,
    #[serde(default)]
    pub function_call: Option<Value>,
    #[serde(default)]
    pub logprobs: Option<bool>,
    #[serde(default)]
    pub top_logprobs: Option<u32>,
    #[serde(flatten)]
    pub extra_fields: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
pub(crate) struct StreamOptions {
    #[serde(default)]
    pub include_usage: Option<bool>,
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
pub(crate) struct ChatMessage {
    pub role: String,
    #[serde(default)]
    pub content: Option<MessageContent>,
    #[serde(default)]
    pub reasoning_content: Option<String>,
    #[serde(default)]
    pub reasoning: Option<String>,
    #[serde(default)]
    pub reasoning_details: Option<Value>,
    #[serde(default)]
    pub tool_calls: Option<Vec<ToolCallDto>>,
    #[serde(default)]
    pub tool_call_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum MessageContent {
    Text(String),
    Parts(Vec<ContentPartDto>),
}

#[derive(Deserialize)]
pub(crate) struct ContentPartDto {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub image_url: Option<ImageUrlDto>,
    #[serde(default)]
    pub file: Option<FileDto>,
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
pub(crate) struct ImageUrlDto {
    pub url: String,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
pub(crate) struct FileDto {
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub file_data: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
pub(crate) struct ToolCallDto {
    pub id: String,
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    pub function: ToolCallFunctionDto,
    #[serde(default)]
    pub extra_content: Option<Value>,
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
pub(crate) struct ToolCallFunctionDto {
    pub name: String,
    #[serde(default)]
    pub arguments: String,
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
pub(crate) struct ToolDto {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub function: Option<FunctionToolDto>,
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
pub(crate) struct FunctionToolDto {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub parameters: Option<Value>,
    #[serde(default)]
    pub strict: Option<bool>,
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

impl ChatCompletionsRequest {
    /// The normalized request, and the settings the front door itself left out.
    ///
    /// # Errors
    ///
    /// 400 `unsupported_parameter`, or 422 `validation_failed`, all before admission.
    pub(crate) fn into_gateway_request(self) -> Result<(GatewayRequest, Vec<String>), ApiError> {
        let chars = self.model.chars().count();
        if !(1..=MAX_MODEL_CHARS).contains(&chars) || self.model.chars().any(char::is_control) {
            return Err(validation_failed());
        }
        self.refuse_unsupported()?;

        let mut dropped = self.nested_fields_left_out();
        if self.logprobs == Some(true) {
            dropped.insert("logprobs".to_owned());
        }
        if self.top_logprobs.is_some() {
            dropped.insert("top_logprobs".to_owned());
        }

        let max_output_tokens = self.max_completion_tokens.or(self.max_tokens);
        if max_output_tokens == Some(0) {
            return Err(validation_failed());
        }
        let stream = self.stream.unwrap_or(false);
        let include_usage = stream
            && self
                .stream_options
                .as_ref()
                .and_then(|options| options.include_usage)
                .unwrap_or(false);
        let reasoning = match self.reasoning_effort {
            None | Some(Value::Null) => None,
            Some(value) => match RequestedEffort::from_json(&value) {
                Some(effort) => Some(ReasoningSettings {
                    effort: Some(effort),
                    budget_tokens: None,
                    required: false,
                }),
                None => {
                    return Err(
                        ApiError::new(ErrorCode::ValidationFailed).with_param("reasoning_effort")
                    );
                }
            },
        };

        let (instructions, messages) = parse_messages(self.messages)?;
        let tools = parse_tools(self.tools.unwrap_or_default())?;
        let tool_choice = parse_tool_choice(self.tool_choice.as_ref())?;
        let response_format = parse_response_format(self.response_format.as_ref())?;
        let stop = parse_stop(self.stop.as_ref())?;
        let extra_fields = self
            .extra_fields
            .into_iter()
            .map(|(name, value)| (name, JsonContent::new(value)))
            .collect();

        let request = GatewayRequest {
            model: self.model,
            instructions,
            messages,
            tools,
            tool_choice,
            parallel_tool_calls: self.parallel_tool_calls,
            response_format,
            sampling: SamplingSettings {
                temperature: self.temperature,
                top_p: self.top_p,
                top_k: self.top_k,
                frequency_penalty: self.frequency_penalty,
                presence_penalty: self.presence_penalty,
                stop,
                seed: self.seed,
            },
            max_output_tokens,
            reasoning,
            stream,
            include_usage,
            source_format: Some(WireFormat::OpenAiChat),
            extra_fields,
        };
        Ok((request, dropped.into_iter().collect()))
    }

    /// Refuses what the answer or the normalized request could not carry.
    fn refuse_unsupported(&self) -> Result<(), ApiError> {
        match self.n {
            None | Some(1) => {}
            Some(0) => return Err(validation_failed()),
            Some(_) => return Err(unsupported_parameter("n")),
        }
        if self.audio.as_ref().is_some_and(|value| !value.is_null()) {
            return Err(unsupported_parameter("audio"));
        }
        if self
            .modalities
            .as_ref()
            .is_some_and(|modalities| modalities.iter().any(|kind| kind != "text"))
        {
            return Err(unsupported_parameter("modalities"));
        }
        if self
            .functions
            .as_ref()
            .is_some_and(|value| !value.is_null())
        {
            return Err(unsupported_parameter("functions"));
        }
        if self
            .function_call
            .as_ref()
            .is_some_and(|value| !value.is_null())
        {
            return Err(unsupported_parameter("function_call"));
        }

        // Both hold content, which is never dropped.
        for field in ["function_call", "audio"] {
            if self.messages.iter().any(|message| {
                message
                    .rest
                    .get(field)
                    .is_some_and(|value| !value.is_null())
            }) {
                return Err(unsupported_parameter(&format!("messages.{field}")));
            }
        }
        Ok(())
    }

    /// The fields inside messages, tools and `stream_options` that have no place in the normalized
    /// request, by path. Those at the top level are `extra_fields`, which a provider may take.
    fn nested_fields_left_out(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut note = |path: &str, rest: &BTreeMap<String, Value>| {
            for (name, _) in rest.iter().filter(|(_, value)| !value.is_null()) {
                out.insert(format!("{path}.{name}"));
            }
        };
        if let Some(options) = &self.stream_options {
            note("stream_options", &options.rest);
        }
        for message in &self.messages {
            note("messages", &message.rest);
            if let Some(MessageContent::Parts(parts)) = &message.content {
                for part in parts {
                    note("messages.content", &part.rest);
                    if let Some(image) = &part.image_url {
                        note("messages.content.image_url", &image.rest);
                    }
                    if let Some(file) = &part.file {
                        note("messages.content.file", &file.rest);
                    }
                }
            }
            for call in message.tool_calls.iter().flatten() {
                note("messages.tool_calls", &call.rest);
                note("messages.tool_calls.function", &call.function.rest);
            }
        }
        // The rest of a hosted tool goes into its configuration.
        for tool in self.tools.iter().flatten() {
            if let Some(function) = tool.function.as_ref().filter(|_| tool.kind == "function") {
                note("tools", &tool.rest);
                note("tools.function", &function.rest);
            }
        }
        // The name of a tool result is kept.
        if self
            .messages
            .iter()
            .any(|message| message.name.is_some() && message.role != "tool")
        {
            out.insert("messages.name".to_owned());
        }
        out
    }
}

fn validation_failed() -> ApiError {
    ApiError::new(ErrorCode::ValidationFailed)
}

fn unsupported_parameter(name: &str) -> ApiError {
    ApiError::new(ErrorCode::UnsupportedParameter)
        .with_param(name)
        .with_detail(format!("the parameter {name} is not supported"))
}

fn text_part(text: String) -> ContentPart {
    ContentPart::Text {
        text: Content::new(text),
        cache_control: None,
        opaque: None,
    }
}

/// The text of a message whose content may only be text.
fn join_text_only(content: Option<MessageContent>) -> Result<String, ApiError> {
    match content {
        None => Ok(String::new()),
        Some(MessageContent::Text(text)) => Ok(text),
        Some(MessageContent::Parts(parts)) => {
            let mut joined = String::new();
            for part in parts {
                if part.kind != "text" {
                    return Err(validation_failed());
                }
                joined.push_str(&part.text.ok_or_else(validation_failed)?);
            }
            Ok(joined)
        }
    }
}

/// The text parts of a message that takes only text parts.
fn text_only_parts(content: Option<MessageContent>) -> Result<Vec<ContentPart>, ApiError> {
    match content {
        None => Ok(Vec::new()),
        Some(MessageContent::Text(text)) => Ok(vec![text_part(text)]),
        Some(MessageContent::Parts(parts)) => parts
            .into_iter()
            .map(|part| {
                if part.kind != "text" {
                    return Err(validation_failed());
                }
                Ok(text_part(part.text.ok_or_else(validation_failed)?))
            })
            .collect(),
    }
}

fn parse_messages(
    messages: Vec<ChatMessage>,
) -> Result<(Vec<Instruction>, Vec<Message>), ApiError> {
    if messages.is_empty() {
        return Err(validation_failed());
    }
    let mut instructions = Vec::new();
    let mut out = Vec::new();
    let mut leading = true;
    for message in messages {
        match message.role.as_str() {
            "system" | "developer" if leading => {
                let text = join_text_only(message.content)?;
                instructions.push(Instruction {
                    text: Content::new(text),
                    cache_control: None,
                });
            }
            "system" | "developer" => {
                let parts = text_only_parts(message.content)?;
                out.push(Message {
                    role: MessageRole::System,
                    parts,
                });
            }
            "user" => {
                leading = false;
                let parts = parse_user_content(message.content)?;
                out.push(Message {
                    role: MessageRole::User,
                    parts,
                });
            }
            "assistant" => {
                leading = false;
                let parts = parse_assistant(message)?;
                out.push(Message {
                    role: MessageRole::Assistant,
                    parts,
                });
            }
            "tool" => {
                leading = false;
                out.push(parse_tool(message)?);
            }
            _ => return Err(validation_failed()),
        }
    }
    Ok((instructions, out))
}

fn parse_user_content(content: Option<MessageContent>) -> Result<Vec<ContentPart>, ApiError> {
    match content {
        None => Ok(Vec::new()),
        Some(MessageContent::Text(text)) => Ok(vec![text_part(text)]),
        Some(MessageContent::Parts(parts)) => parts.into_iter().map(parse_user_part).collect(),
    }
}

fn parse_user_part(part: ContentPartDto) -> Result<ContentPart, ApiError> {
    match part.kind.as_str() {
        "text" => Ok(text_part(part.text.ok_or_else(validation_failed)?)),
        "image_url" => {
            let image = part.image_url.ok_or_else(validation_failed)?;
            let source = parse_media(&image.url)?;
            let detail = match image.detail.as_deref() {
                None => None,
                Some("auto") => Some(ImageDetail::Auto),
                Some("low") => Some(ImageDetail::Low),
                Some("high") => Some(ImageDetail::High),
                Some(_) => return Err(validation_failed()),
            };
            Ok(ContentPart::Image {
                source,
                detail,
                cache_control: None,
                opaque: None,
            })
        }
        "file" => {
            let file = part.file.ok_or_else(validation_failed)?;
            let filename = file.filename.map(Content::new);
            let data = file.file_data.or(file.url).ok_or_else(validation_failed)?;
            Ok(ContentPart::Document {
                source: parse_media(&data)?,
                filename,
                cache_control: None,
                opaque: None,
            })
        }
        _ => Err(validation_failed()),
    }
}

fn parse_media(url: &str) -> Result<MediaSource, ApiError> {
    if let Some(rest) = url.strip_prefix("data:") {
        let (meta, data) = rest.split_once(',').ok_or_else(validation_failed)?;
        let (media_type, encoding) = meta.split_once(";base64").ok_or_else(validation_failed)?;
        if !encoding.is_empty() || media_type.is_empty() {
            return Err(validation_failed());
        }
        return Ok(MediaSource::Base64 {
            media_type: media_type.to_owned(),
            data: Content::new(data),
        });
    }
    if url::Url::parse(url).is_err() {
        return Err(validation_failed());
    }
    Ok(MediaSource::Url {
        url: Content::new(url),
    })
}

fn parse_assistant(message: ChatMessage) -> Result<Vec<ContentPart>, ApiError> {
    let mut parts = Vec::new();
    let opaque_reasoning = message.reasoning_details.as_ref().and_then(decode_opaque);
    let reasoning_text = message.reasoning_content.or(message.reasoning);
    if let Some(text) = reasoning_text {
        if !text.is_empty() || opaque_reasoning.is_some() {
            parts.push(ContentPart::Reasoning(ReasoningPart {
                text: (!text.is_empty()).then(|| Content::new(text)),
                redacted: false,
                cache_control: None,
                opaque: opaque_reasoning,
            }));
        }
    } else if let Some(opaque) = opaque_reasoning {
        parts.push(ContentPart::Reasoning(ReasoningPart {
            text: None,
            redacted: false,
            cache_control: None,
            opaque: Some(opaque),
        }));
    }
    parts.extend(text_only_parts(message.content)?);
    if let Some(tool_calls) = message.tool_calls {
        for call in tool_calls {
            if call.kind.as_deref().is_some_and(|kind| kind != "function") {
                return Err(validation_failed());
            }
            parts.push(ContentPart::ToolCall(ToolCallPart {
                id: call.id,
                name: call.function.name,
                namespace: None,
                kind: ToolCallKind::Function {
                    arguments: Content::new(call.function.arguments),
                },
                cache_control: None,
                opaque: call.extra_content.as_ref().and_then(decode_opaque),
            }));
        }
    }
    Ok(parts)
}

fn decode_opaque(value: &Value) -> Option<OpaqueState> {
    match value {
        Value::String(text) => OpaqueState::decode_envelope(text),
        Value::Object(map) => {
            if let (Some(provider), Some(data)) = (
                map.get("provider").and_then(Value::as_str),
                map.get("value").and_then(Value::as_str),
            ) {
                return Some(OpaqueState::new(provider, data));
            }
            map.values().find_map(|inner| match inner {
                Value::String(text) => OpaqueState::decode_envelope(text),
                _ => None,
            })
        }
        Value::Array(items) => items.iter().find_map(decode_opaque),
        _ => None,
    }
}

fn parse_tool(message: ChatMessage) -> Result<Message, ApiError> {
    let tool_call_id = message.tool_call_id.ok_or_else(validation_failed)?;
    let content = match message.content {
        None => Vec::new(),
        Some(MessageContent::Text(text)) => vec![ToolResultContent::Text {
            text: Content::new(text),
        }],
        Some(MessageContent::Parts(parts)) => parts
            .into_iter()
            .map(|part| {
                if part.kind != "text" {
                    return Err(validation_failed());
                }
                Ok(ToolResultContent::Text {
                    text: Content::new(part.text.ok_or_else(validation_failed)?),
                })
            })
            .collect::<Result<Vec<_>, ApiError>>()?,
    };
    Ok(Message {
        role: MessageRole::Tool,
        parts: vec![ContentPart::ToolResult(ToolResultPart {
            tool_call_id,
            name: message.name,
            content,
            is_error: false,
            cache_control: None,
            opaque: None,
        })],
    })
}

fn parse_tools(tools: Vec<ToolDto>) -> Result<Vec<ToolDefinition>, ApiError> {
    tools
        .into_iter()
        .map(|tool| {
            if tool.kind == "function" {
                let function = tool.function.ok_or_else(validation_failed)?;
                Ok(ToolDefinition::Function(FunctionTool {
                    name: function.name,
                    namespace: None,
                    description: function.description.map(Content::new),
                    parameters: JsonContent::new(
                        function
                            .parameters
                            .unwrap_or_else(|| json!({ "type": "object", "properties": {} })),
                    ),
                    strict: function.strict,
                    deferred: false,
                    cache_control: None,
                }))
            } else {
                let name = normalize_hosted_name(&tool.kind, &tool.rest);
                let mut config = serde_json::Map::new();
                config.insert("type".to_owned(), Value::String(tool.kind));
                for (key, value) in tool.rest {
                    config.insert(key, value);
                }
                Ok(ToolDefinition::Hosted(HostedTool {
                    name,
                    config: JsonContent::new(Value::Object(config)),
                    cache_control: None,
                }))
            }
        })
        .collect()
}

fn normalize_hosted_name(kind: &str, rest: &BTreeMap<String, Value>) -> String {
    if kind.starts_with("web_search") {
        return "web_search".to_owned();
    }
    rest.get("name")
        .and_then(Value::as_str)
        .unwrap_or(kind)
        .to_owned()
}

fn parse_tool_choice(value: Option<&Value>) -> Result<ToolChoice, ApiError> {
    let Some(value) = value else {
        return Ok(ToolChoice::Auto);
    };
    match value {
        Value::Null => Ok(ToolChoice::Auto),
        Value::String(text) => match text.as_str() {
            "auto" => Ok(ToolChoice::Auto),
            "none" => Ok(ToolChoice::None),
            "required" => Ok(ToolChoice::Required),
            _ => Err(validation_failed()),
        },
        Value::Object(map) => {
            if map.get("type").and_then(Value::as_str) != Some("function") {
                return Err(validation_failed());
            }
            let name = map
                .get("function")
                .and_then(|function| function.get("name"))
                .and_then(Value::as_str)
                .ok_or_else(validation_failed)?;
            Ok(ToolChoice::Specific {
                name: name.to_owned(),
                namespace: None,
            })
        }
        _ => Err(validation_failed()),
    }
}

fn parse_response_format(value: Option<&Value>) -> Result<ResponseFormat, ApiError> {
    let Some(value) = value else {
        return Ok(ResponseFormat::Text);
    };
    if value.is_null() {
        return Ok(ResponseFormat::Text);
    }
    let kind = value
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(validation_failed)?;
    match kind {
        "text" => Ok(ResponseFormat::Text),
        "json_object" => Ok(ResponseFormat::JsonObject),
        "json_schema" => {
            let spec = value.get("json_schema").ok_or_else(validation_failed)?;
            let name = spec
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(validation_failed)?;
            Ok(ResponseFormat::JsonSchema {
                name: name.to_owned(),
                description: spec
                    .get("description")
                    .and_then(Value::as_str)
                    .map(Content::new),
                schema: JsonContent::new(spec.get("schema").cloned().unwrap_or_else(|| json!({}))),
                strict: spec.get("strict").and_then(Value::as_bool),
            })
        }
        _ => Err(validation_failed()),
    }
}

fn parse_stop(value: Option<&Value>) -> Result<Vec<Content>, ApiError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    match value {
        Value::Null => Ok(Vec::new()),
        Value::String(text) => Ok(vec![Content::new(text)]),
        Value::Array(items) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(Content::new)
                    .ok_or_else(validation_failed)
            })
            .collect(),
        _ => Err(validation_failed()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: Value) -> Result<(GatewayRequest, Vec<String>), ApiError> {
        serde_json::from_value::<ChatCompletionsRequest>(body)
            .expect("a well-formed body")
            .into_gateway_request()
    }

    #[test]
    fn a_null_stream_is_as_if_left_out() {
        let (request, _) = read(json!({
            "model": "groq/m1",
            "messages": [{ "role": "user", "content": "hi" }],
            "stream": null
        }))
        .unwrap();
        assert!(!request.stream);
    }

    #[test]
    fn fields_left_out_inside_messages_and_tools_are_listed() {
        let (_, dropped) = read(json!({
            "model": "groq/m1",
            "stream_options": { "include_obfuscation": false },
            "messages": [
                { "role": "system", "name": "rules", "content": "be brief" },
                {
                    "role": "user",
                    "name": "ada",
                    "content": [
                        { "type": "text", "text": "hi", "cache_control": { "type": "ephemeral" } },
                        {
                            "type": "image_url",
                            "image_url": { "url": "https://example.com/a.png", "format": "png" }
                        },
                        {
                            "type": "file",
                            "file": { "file_data": "data:application/pdf;base64,AAAA", "pages": 2 }
                        }
                    ]
                },
                {
                    "role": "assistant",
                    "content": "ok",
                    "refusal": null,
                    "annotations": [],
                    "tool_calls": [{
                        "index": 0,
                        "id": "c1",
                        "type": "function",
                        "function": { "name": "f", "arguments": "{}", "output": "x" }
                    }]
                },
                { "role": "tool", "tool_call_id": "c1", "name": "f", "content": "done" }
            ],
            "tools": [{
                "type": "function",
                "cache_control": { "type": "ephemeral" },
                "function": { "name": "f", "returns": {} }
            }]
        }))
        .unwrap();
        assert_eq!(
            dropped,
            [
                "messages.annotations",
                "messages.content.cache_control",
                "messages.content.file.pages",
                "messages.content.image_url.format",
                "messages.name",
                "messages.tool_calls.function.output",
                "messages.tool_calls.index",
                "stream_options.include_obfuscation",
                "tools.cache_control",
                "tools.function.returns",
            ]
        );
    }

    #[test]
    fn a_plain_request_and_a_named_tool_result_list_nothing() {
        let (_, dropped) = read(json!({
            "model": "groq/m1",
            "messages": [
                { "role": "user", "name": null, "content": "hi" },
                { "role": "tool", "tool_call_id": "c1", "name": "f", "content": "done" }
            ],
            "tools": [{ "type": "web_search", "user_location": "here" }]
        }))
        .unwrap();
        assert!(dropped.is_empty(), "{dropped:?}");
    }

    #[test]
    fn content_in_a_legacy_message_field_is_refused() {
        for field in ["function_call", "audio"] {
            let mut message = json!({ "role": "assistant", "content": null });
            message[field] = json!({ "id": "x" });
            let error = read(json!({ "model": "groq/m1", "messages": [message] })).unwrap_err();
            assert_eq!(error.code(), ErrorCode::UnsupportedParameter, "{field}");
        }
    }
}
