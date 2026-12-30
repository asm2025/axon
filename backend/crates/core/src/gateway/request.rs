//! The normalized gateway request.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Content, JsonContent, WireFormat};

#[derive(Clone, Debug, PartialEq)]
pub struct GatewayRequest {
    pub model: String,
    pub instructions: Vec<Instruction>,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDefinition>,
    pub tool_choice: ToolChoice,
    pub parallel_tool_calls: Option<bool>,
    pub response_format: ResponseFormat,
    pub sampling: SamplingSettings,
    pub max_output_tokens: Option<u32>,
    pub reasoning: Option<ReasoningSettings>,
    pub stream: bool,
    pub include_usage: bool,
    pub source_format: Option<WireFormat>,
    pub extra_fields: BTreeMap<String, JsonContent>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instruction {
    pub text: Content,
    pub cache_control: Option<CacheControl>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageRole {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub role: MessageRole,
    pub parts: Vec<ContentPart>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentPart {
    Text {
        text: Content,
        cache_control: Option<CacheControl>,
        opaque: Option<OpaqueState>,
    },
    Image {
        source: MediaSource,
        detail: Option<ImageDetail>,
        cache_control: Option<CacheControl>,
        opaque: Option<OpaqueState>,
    },
    Document {
        source: MediaSource,
        filename: Option<Content>,
        cache_control: Option<CacheControl>,
        opaque: Option<OpaqueState>,
    },
    ToolCall(ToolCallPart),
    ToolResult(ToolResultPart),
    Reasoning(ReasoningPart),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MediaSource {
    Base64 { media_type: String, data: Content },
    Url { url: Content },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageDetail {
    Auto,
    Low,
    High,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolCallKind {
    Function { arguments: Content },
    Freeform { input: Content },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallPart {
    pub id: String,
    pub name: String,
    pub namespace: Option<String>,
    pub kind: ToolCallKind,
    pub cache_control: Option<CacheControl>,
    pub opaque: Option<OpaqueState>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolResultContent {
    Text {
        text: Content,
    },
    Image {
        source: MediaSource,
        detail: Option<ImageDetail>,
    },
    Document {
        source: MediaSource,
        filename: Option<Content>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolResultPart {
    pub tool_call_id: String,
    pub name: Option<String>,
    pub content: Vec<ToolResultContent>,
    pub is_error: bool,
    pub cache_control: Option<CacheControl>,
    pub opaque: Option<OpaqueState>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReasoningPart {
    pub text: Option<Content>,
    pub redacted: bool,
    pub cache_control: Option<CacheControl>,
    pub opaque: Option<OpaqueState>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheControl {
    pub ttl: Option<CacheTtl>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheTtl {
    FiveMinutes,
    OneHour,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpaqueState {
    pub provider: String,
    pub value: Content,
}

impl OpaqueState {
    #[must_use]
    pub fn new(provider: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            value: Content::new(value),
        }
    }

    #[must_use]
    pub fn for_provider(&self, provider: &str) -> Option<&str> {
        (self.provider == provider).then(|| self.value.as_str())
    }

    #[must_use]
    pub fn encode_envelope(&self) -> String {
        format!("axon:v1:{}:{}", self.provider, self.value.as_str())
    }

    #[must_use]
    pub fn decode_envelope(raw: &str) -> Option<Self> {
        let rest = raw.strip_prefix("axon:v1:")?;
        let (provider, value) = rest.split_once(':')?;
        if provider.is_empty() {
            return None;
        }
        Some(Self::new(provider, value))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToolDefinition {
    Function(FunctionTool),
    Freeform(FreeformTool),
    Hosted(HostedTool),
}

#[derive(Clone, Debug, PartialEq)]
pub struct FunctionTool {
    pub name: String,
    pub namespace: Option<String>,
    pub description: Option<Content>,
    pub parameters: JsonContent,
    pub strict: Option<bool>,
    pub deferred: bool,
    pub cache_control: Option<CacheControl>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreeformTool {
    pub name: String,
    pub namespace: Option<String>,
    pub description: Option<Content>,
    pub format: Option<FreeformFormat>,
    pub deferred: bool,
    pub cache_control: Option<CacheControl>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreeformFormat {
    pub syntax: String,
    pub definition: Content,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostedTool {
    pub name: String,
    pub config: JsonContent,
    pub cache_control: Option<CacheControl>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolChoice {
    Auto,
    None,
    Required,
    Specific {
        name: String,
        namespace: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ResponseFormat {
    Text,
    JsonObject,
    JsonSchema {
        name: String,
        description: Option<Content>,
        schema: JsonContent,
        strict: Option<bool>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SamplingSettings {
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub top_k: Option<u32>,
    pub frequency_penalty: Option<f64>,
    pub presence_penalty: Option<f64>,
    pub stop: Vec<Content>,
    pub seed: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReasoningEffort {
    None,
    Minimal,
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReasoningSettings {
    pub effort: Option<ReasoningEffort>,
    pub budget_tokens: Option<u32>,
    pub required: bool,
}
