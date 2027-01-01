//! What a request needs and what a model or provider offers.

use std::collections::BTreeSet;

use super::{
    ContentPart, GatewayRequest, JsonContent, MediaSource, ReasoningEfforts, ResponseFormat,
    ToolCallKind, ToolDefinition, ToolResultContent, WireFormat,
};

/// What a catalog model can do. A flag that is `None` is unknown, not missing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelCapabilities {
    pub vision: Option<bool>,
    pub documents: Option<bool>,
    pub tools: Option<bool>,
    pub json_schema: Option<bool>,
    pub reasoning: Option<bool>,
    pub reasoning_efforts: Option<ReasoningEfforts>,
    pub context_window: Option<u32>,
    pub max_output_tokens: Option<u32>,
}

impl ModelCapabilities {
    /// Each field of `self` when known, else that of `other`.
    #[must_use]
    pub fn or(self, other: Self) -> Self {
        Self {
            vision: self.vision.or(other.vision),
            documents: self.documents.or(other.documents),
            tools: self.tools.or(other.tools),
            json_schema: self.json_schema.or(other.json_schema),
            reasoning: self.reasoning.or(other.reasoning),
            reasoning_efforts: self.reasoning_efforts.or(other.reasoning_efforts),
            context_window: self.context_window.or(other.context_window),
            max_output_tokens: self.max_output_tokens.or(other.max_output_tokens),
        }
    }
}

/// What a provider can do.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the capability flags are independent booleans"
)]
pub struct ProviderCapabilities {
    pub remote_media: bool,
    pub hosted_tools: BTreeSet<String>,
    pub freeform_tools: bool,
    pub tool_namespaces: bool,
    pub mid_conversation_instructions: bool,
    pub native_format: Option<WireFormat>,
    /// Whether the provider takes effort values axon does not know as they are.
    pub any_effort_value: bool,
}

/// What a request needs.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the capability flags are independent booleans"
)]
pub struct RequiredCapabilities {
    pub vision: bool,
    pub documents: bool,
    pub tools: bool,
    pub json_schema: bool,
    pub reasoning: bool,
    pub remote_media: bool,
    pub hosted_tools: BTreeSet<String>,
    pub estimated_input_tokens: u64,
}

/// One capability a request needs that the model or provider lacks.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MissingCapability {
    HostedTool(String),
    RemoteMedia,
    Vision,
    Documents,
    Tools,
    JsonSchema,
    Reasoning,
}

impl MissingCapability {
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::HostedTool(name) => name,
            Self::RemoteMedia => "remote_media",
            Self::Vision => "vision",
            Self::Documents => "documents",
            Self::Tools => "tools",
            Self::JsonSchema => "json_schema",
            Self::Reasoning => "reasoning",
        }
    }
}

/// A rough token estimate of `text`: one token per four bytes, rounded up.
#[must_use]
pub fn estimate_tokens(text: &str) -> u64 {
    let length = u64::try_from(text.len()).unwrap_or(u64::MAX);
    length.div_ceil(4)
}

/// A rough output token estimate of `parts`: one token per four bytes of text, reasoning and
/// tool-call names and arguments, rounded up once for all parts together.
#[must_use]
pub fn estimate_response_tokens(parts: &[ContentPart]) -> u64 {
    let mut bytes = 0_u64;
    let mut add = |text: &str| {
        bytes = bytes.saturating_add(u64::try_from(text.len()).unwrap_or(u64::MAX));
    };
    for part in parts {
        match part {
            ContentPart::Text { text, .. } => add(text.as_str()),
            ContentPart::Reasoning(reasoning) => {
                if let Some(text) = &reasoning.text {
                    add(text.as_str());
                }
            }
            ContentPart::ToolCall(call) => {
                add(&call.name);
                match &call.kind {
                    ToolCallKind::Function { arguments } => add(arguments.as_str()),
                    ToolCallKind::Freeform { input } => add(input.as_str()),
                }
            }
            ContentPart::Image { .. }
            | ContentPart::Document { .. }
            | ContentPart::ToolResult(_) => {}
        }
    }
    bytes.div_ceil(4)
}

fn json_tokens(value: &JsonContent) -> u64 {
    estimate_tokens(&value.as_value().to_string())
}

impl GatewayRequest {
    /// Everything this request needs, with all missing capabilities reported.
    #[must_use]
    #[expect(
        clippy::too_many_lines,
        reason = "one pass over every message part and tool definition"
    )]
    pub fn required_capabilities(&self) -> RequiredCapabilities {
        let mut required = RequiredCapabilities {
            vision: false,
            documents: false,
            tools: false,
            json_schema: false,
            reasoning: false,
            remote_media: false,
            hosted_tools: BTreeSet::new(),
            estimated_input_tokens: 0,
        };
        let mut tokens = 0_u64;
        for instruction in &self.instructions {
            tokens += estimate_tokens(instruction.text.as_str());
        }
        for message in &self.messages {
            for part in &message.parts {
                match part {
                    ContentPart::Text { text, .. } => {
                        tokens += estimate_tokens(text.as_str());
                    }
                    ContentPart::Image { source, .. } => {
                        required.vision = true;
                        tokens += 256;
                        note_media(source, &mut required);
                    }
                    ContentPart::Document { source, .. } => {
                        required.documents = true;
                        tokens += 512;
                        note_media(source, &mut required);
                    }
                    ContentPart::ToolCall(call) => {
                        required.tools = true;
                        match &call.kind {
                            ToolCallKind::Function { arguments } => {
                                tokens += estimate_tokens(arguments.as_str());
                            }
                            ToolCallKind::Freeform { input } => {
                                tokens += estimate_tokens(input.as_str());
                            }
                        }
                    }
                    ContentPart::ToolResult(result) => {
                        required.tools = true;
                        for content in &result.content {
                            match content {
                                ToolResultContent::Text { text } => {
                                    tokens += estimate_tokens(text.as_str());
                                }
                                ToolResultContent::Image { source, .. } => {
                                    required.vision = true;
                                    tokens += 256;
                                    note_media(source, &mut required);
                                }
                                ToolResultContent::Document { source, .. } => {
                                    required.documents = true;
                                    tokens += 512;
                                    note_media(source, &mut required);
                                }
                            }
                        }
                    }
                    ContentPart::Reasoning(reasoning) => {
                        if let Some(text) = &reasoning.text {
                            tokens += estimate_tokens(text.as_str());
                        }
                    }
                }
            }
        }
        for tool in &self.tools {
            match tool {
                ToolDefinition::Function(function) => {
                    required.tools = true;
                    tokens += estimate_tokens(&function.name);
                    if let Some(namespace) = &function.namespace {
                        tokens += estimate_tokens(namespace);
                    }
                    if let Some(description) = &function.description {
                        tokens += estimate_tokens(description.as_str());
                    }
                    tokens += json_tokens(&function.parameters);
                }
                ToolDefinition::Freeform(freeform) => {
                    required.tools = true;
                    tokens += estimate_tokens(&freeform.name);
                    if let Some(namespace) = &freeform.namespace {
                        tokens += estimate_tokens(namespace);
                    }
                    if let Some(description) = &freeform.description {
                        tokens += estimate_tokens(description.as_str());
                    }
                    if let Some(format) = &freeform.format {
                        tokens += estimate_tokens(&format.syntax);
                        tokens += estimate_tokens(format.definition.as_str());
                    }
                }
                ToolDefinition::Hosted(hosted) => {
                    required.hosted_tools.insert(hosted.name.clone());
                    tokens += estimate_tokens(&hosted.name);
                    tokens += json_tokens(&hosted.config);
                }
            }
        }
        if matches!(self.response_format, ResponseFormat::JsonSchema { .. }) {
            required.json_schema = true;
            if let ResponseFormat::JsonSchema {
                name,
                description,
                schema,
                ..
            } = &self.response_format
            {
                tokens += estimate_tokens(name);
                if let Some(description) = description {
                    tokens += estimate_tokens(description.as_str());
                }
                tokens += json_tokens(schema);
            }
        }
        if self
            .reasoning
            .as_ref()
            .is_some_and(|reasoning| reasoning.required)
        {
            required.reasoning = true;
        }
        required.estimated_input_tokens = tokens;
        required
    }
}

fn note_media(source: &MediaSource, required: &mut RequiredCapabilities) {
    if matches!(source, MediaSource::Url { .. }) {
        required.remote_media = true;
    }
}

/// The capabilities `required` needs that `model` or `provider` lacks.
#[must_use]
pub fn missing_capabilities(
    required: &RequiredCapabilities,
    model: Option<&ModelCapabilities>,
    provider: &ProviderCapabilities,
) -> BTreeSet<MissingCapability> {
    let mut missing = BTreeSet::new();
    for tool in &required.hosted_tools {
        if !provider.hosted_tools.contains(tool) {
            missing.insert(MissingCapability::HostedTool(tool.clone()));
        }
    }
    if required.remote_media && !provider.remote_media {
        missing.insert(MissingCapability::RemoteMedia);
    }
    if let Some(model) = model {
        if required.vision && model.vision == Some(false) {
            missing.insert(MissingCapability::Vision);
        }
        if required.documents && model.documents == Some(false) {
            missing.insert(MissingCapability::Documents);
        }
        if required.tools && model.tools == Some(false) {
            missing.insert(MissingCapability::Tools);
        }
        if required.json_schema && model.json_schema == Some(false) {
            missing.insert(MissingCapability::JsonSchema);
        }
        if required.reasoning && model.reasoning == Some(false) {
            missing.insert(MissingCapability::Reasoning);
        }
    }
    missing
}
