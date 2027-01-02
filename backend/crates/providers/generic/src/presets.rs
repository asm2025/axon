//! The built-in generic presets.

use axon_core::gateway::{ProviderCapabilities, ReasoningEffort, WireFormat};
use axon_router::openai_chat::{
    ChatProfile, DocumentChunk, ExtraFields, ReasoningHistory, StreamUsage, ToolResultMedia,
};
use axon_router::{KeyFieldKind, KeyFieldSpec, ProviderDescriptor};
use url::Url;

/// The generic presets axon ships.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenericPreset {
    DeepSeek,
    Mistral,
    Together,
    Fireworks,
    Cerebras,
    Abacus,
    Custom,
}

const MISTRAL_FIELDS: &[&str] = &[
    "metadata",
    "min_tokens",
    "repetition_penalty",
    "prediction",
    "prompt_mode",
    "guardrails",
    "prompt_cache_key",
    "service_tier",
    "watermarking",
    "safe_prompt",
];

fn secret_field(name: &'static str, label: &'static str, required: bool) -> KeyFieldSpec {
    KeyFieldSpec {
        name,
        label,
        kind: KeyFieldKind::Secret,
        required,
        recheck_on_change: false,
        require_secret_on_change: false,
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the profile function type returns Option"
)]
fn deepseek_effort(level: ReasoningEffort) -> Option<&'static str> {
    Some(match level {
        ReasoningEffort::Minimal => "low",
        ReasoningEffort::Medium | ReasoningEffort::XHigh => "high",
        other => other.as_str(),
    })
}

fn together_effort(level: ReasoningEffort) -> Option<&'static str> {
    Some(match level {
        ReasoningEffort::None => return None,
        ReasoningEffort::Minimal => "low",
        ReasoningEffort::XHigh => "high",
        other => other.as_str(),
    })
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the profile function type returns Option"
)]
fn fireworks_effort(level: ReasoningEffort) -> Option<&'static str> {
    Some(match level {
        ReasoningEffort::Minimal => "low",
        other => other.as_str(),
    })
}

fn abacus_effort(_level: ReasoningEffort) -> Option<&'static str> {
    None
}

impl GenericPreset {
    /// Every preset in id order.
    pub const ALL: [Self; 7] = [
        Self::Abacus,
        Self::Cerebras,
        Self::Custom,
        Self::DeepSeek,
        Self::Fireworks,
        Self::Mistral,
        Self::Together,
    ];

    /// The provider id.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::DeepSeek => "deepseek",
            Self::Mistral => "mistral",
            Self::Together => "together",
            Self::Fireworks => "fireworks",
            Self::Cerebras => "cerebras",
            Self::Abacus => "abacus",
            Self::Custom => "custom",
        }
    }

    /// The name shown to users.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::DeepSeek => "DeepSeek",
            Self::Mistral => "Mistral",
            Self::Together => "Together",
            Self::Fireworks => "Fireworks",
            Self::Cerebras => "Cerebras",
            Self::Abacus => "Abacus RouteLLM",
            Self::Custom => "Custom",
        }
    }

    /// The provider's base URL, when it has a fixed one.
    #[must_use]
    pub fn base_url(self) -> Option<Url> {
        let url = match self {
            Self::DeepSeek => "https://api.deepseek.com/v1",
            Self::Mistral => "https://api.mistral.ai/v1",
            Self::Together => "https://api.together.xyz/v1",
            Self::Fireworks => "https://api.fireworks.ai/inference/v1",
            Self::Cerebras => "https://api.cerebras.ai/v1",
            Self::Abacus => "https://routellm.abacus.ai/v1",
            Self::Custom => return None,
        };
        Url::parse(url).ok()
    }

    /// Whether the provider fetches remote media itself.
    #[must_use]
    pub const fn remote_media(self) -> bool {
        !matches!(self, Self::DeepSeek | Self::Cerebras)
    }

    /// Whether the provider takes effort values axon does not know.
    #[must_use]
    pub const fn any_effort_value(self) -> bool {
        matches!(self, Self::Custom)
    }

    /// The `OpenAI` Chat profile of the preset.
    #[must_use]
    pub const fn profile(self) -> ChatProfile {
        match self {
            Self::DeepSeek => ChatProfile {
                stream_usage: StreamUsage::Always,
                max_tokens_field: "max_tokens",
                seed_field: None,
                top_k: false,
                reasoning_effort: deepseek_effort,
                reasoning_history: ReasoningHistory::RequiredField("reasoning_content"),
                forced_tool_ends_thinking: true,
                tool_result_media: ToolResultMedia::UserMessage,
                documents: DocumentChunk::File,
                extra_fields: ExtraFields::All,
            },
            Self::Mistral => ChatProfile {
                stream_usage: StreamUsage::Never,
                max_tokens_field: "max_tokens",
                seed_field: Some("random_seed"),
                top_k: true,
                reasoning_effort: identity_effort,
                reasoning_history: ReasoningHistory::ThinkingChunks,
                forced_tool_ends_thinking: false,
                tool_result_media: ToolResultMedia::ToolMessage,
                documents: DocumentChunk::DocumentUrl,
                extra_fields: ExtraFields::Only(MISTRAL_FIELDS),
            },
            Self::Together => ChatProfile {
                stream_usage: StreamUsage::Never,
                max_tokens_field: "max_tokens",
                seed_field: Some("seed"),
                top_k: true,
                reasoning_effort: together_effort,
                reasoning_history: ReasoningHistory::Field("reasoning_content"),
                forced_tool_ends_thinking: false,
                tool_result_media: ToolResultMedia::UserMessage,
                documents: DocumentChunk::File,
                extra_fields: ExtraFields::All,
            },
            Self::Fireworks => ChatProfile {
                stream_usage: StreamUsage::Always,
                max_tokens_field: "max_tokens",
                seed_field: Some("seed"),
                top_k: true,
                reasoning_effort: fireworks_effort,
                reasoning_history: ReasoningHistory::Field("reasoning_content"),
                forced_tool_ends_thinking: false,
                tool_result_media: ToolResultMedia::UserMessage,
                documents: DocumentChunk::File,
                extra_fields: ExtraFields::All,
            },
            Self::Cerebras => ChatProfile {
                stream_usage: StreamUsage::Always,
                max_tokens_field: "max_completion_tokens",
                seed_field: Some("seed"),
                top_k: false,
                reasoning_effort: identity_effort,
                reasoning_history: ReasoningHistory::Field("reasoning"),
                forced_tool_ends_thinking: false,
                tool_result_media: ToolResultMedia::UserMessage,
                documents: DocumentChunk::File,
                extra_fields: ExtraFields::All,
            },
            Self::Abacus => ChatProfile {
                stream_usage: StreamUsage::Never,
                max_tokens_field: "max_tokens",
                seed_field: None,
                top_k: false,
                reasoning_effort: abacus_effort,
                reasoning_history: ReasoningHistory::Omitted,
                forced_tool_ends_thinking: false,
                tool_result_media: ToolResultMedia::UserMessage,
                documents: DocumentChunk::File,
                extra_fields: ExtraFields::All,
            },
            Self::Custom => ChatProfile {
                stream_usage: StreamUsage::WhenRequested,
                max_tokens_field: "max_tokens",
                seed_field: Some("seed"),
                top_k: true,
                reasoning_effort: identity_effort,
                reasoning_history: ReasoningHistory::Field("reasoning_content"),
                forced_tool_ends_thinking: false,
                tool_result_media: ToolResultMedia::UserMessage,
                documents: DocumentChunk::File,
                extra_fields: ExtraFields::All,
            },
        }
    }

    /// The descriptor of the provider.
    #[must_use]
    pub fn descriptor(self) -> ProviderDescriptor {
        let key_fields = match self {
            Self::Custom => vec![
                KeyFieldSpec {
                    name: "base_url",
                    label: "Base URL",
                    kind: KeyFieldKind::Url,
                    required: true,
                    recheck_on_change: true,
                    require_secret_on_change: true,
                },
                secret_field("api_key", "API key", false),
            ],
            _ => vec![secret_field("api_key", "API key", true)],
        };
        ProviderDescriptor {
            id: self.id(),
            display_name: self.display_name(),
            experimental: false,
            personal_only: false,
            requires_session: false,
            notice: None,
            key_fields,
            capabilities: ProviderCapabilities {
                remote_media: self.remote_media(),
                hosted_tools: std::collections::BTreeSet::new(),
                freeform_tools: false,
                tool_namespaces: false,
                mid_conversation_instructions: true,
                native_format: Some(WireFormat::OpenAiChat),
                any_effort_value: self.any_effort_value(),
            },
        }
    }
}

/// The identity mapping of reasoning effort levels.
#[must_use]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the profile function type returns Option"
)]
fn identity_effort(level: ReasoningEffort) -> Option<&'static str> {
    Some(level.as_str())
}
