//! `axon-provider-groq`: Groq's OpenAI-compatible API.

mod rate_limit;

use std::sync::Arc;

use axon_core::Clock;
use axon_core::gateway::{
    EffortChoice, GatewayRequest, ModelCapabilities, ProviderCapabilities, ReasoningEffort,
    WireFormat,
};
use axon_http::{HttpClient, Url};
use axon_router::openai_chat::{
    ChatProfile, DocumentChunk, ExtraFields, ReasoningHistory, StreamUsage, ToolResultMedia,
    build_chat_request, classify_check_error, classify_error,
};
use axon_router::provider_http::{ChatApi, Classify, address_refused};
use axon_router::{
    BoxFuture, KeyFieldKind, KeyFieldSpec, OpenedCredential, Provider, ProviderCall,
    ProviderDescriptor, ProviderError, ProviderModel,
};
use serde_json::Value;

const BASE_URL: &str = "https://api.groq.com/openai/v1";
const PARSED_REASONING_MODELS: &[&str] = &[
    "qwen/qwen3.8-27b",
    "minimaxai/minimax-m2.7",
    "meta-models/muse-spark-open",
];

const PROFILE: ChatProfile = ChatProfile {
    stream_usage: StreamUsage::Always,
    max_tokens_field: "max_completion_tokens",
    seed_field: Some("seed"),
    top_k: false,
    reasoning_effort: groq_effort,
    reasoning_history: ReasoningHistory::Field("reasoning"),
    forced_tool_ends_thinking: false,
    tool_result_media: ToolResultMedia::UserMessage,
    documents: DocumentChunk::File,
    extra_fields: ExtraFields::Except(&["logit_bias"]),
};

#[expect(
    clippy::unnecessary_wraps,
    reason = "the profile function type returns Option"
)]
fn groq_effort(level: ReasoningEffort) -> Option<&'static str> {
    Some(match level {
        ReasoningEffort::Minimal => "low",
        ReasoningEffort::Max => "xhigh",
        other => other.as_str(),
    })
}

fn secret_field() -> KeyFieldSpec {
    KeyFieldSpec {
        name: "api_key",
        label: "API key",
        kind: KeyFieldKind::Secret,
        required: true,
        recheck_on_change: false,
        require_secret_on_change: false,
    }
}

fn descriptor() -> ProviderDescriptor {
    ProviderDescriptor {
        id: "groq",
        display_name: "Groq",
        experimental: false,
        personal_only: false,
        requires_session: false,
        notice: None,
        key_fields: vec![secret_field()],
        capabilities: ProviderCapabilities {
            remote_media: true,
            hosted_tools: std::collections::BTreeSet::new(),
            freeform_tools: false,
            tool_namespaces: false,
            mid_conversation_instructions: true,
            native_format: Some(WireFormat::OpenAiChat),
            any_effort_value: false,
        },
    }
}

/// The Groq provider.
pub struct GroqProvider {
    base_url: Option<Url>,
    api: ChatApi,
    descriptor: ProviderDescriptor,
}

impl GroqProvider {
    /// A provider calling `https://api.groq.com/openai/v1`.
    #[must_use]
    pub fn new(http: HttpClient, clock: Arc<dyn Clock>) -> Self {
        Self {
            base_url: Url::parse(BASE_URL).ok(),
            api: ChatApi {
                http,
                clock,
                rate_limit: rate_limit::from_headers,
                retry_after: rate_limit::retry_after,
            },
            descriptor: descriptor(),
        }
    }

    /// A provider calling `base_url`. For tests.
    #[must_use]
    pub fn with_base_url(base_url: Url, http: HttpClient, clock: Arc<dyn Clock>) -> Self {
        Self {
            base_url: Some(base_url),
            ..Self::new(http, clock)
        }
    }

    fn base_url(&self) -> Result<&Url, ProviderError> {
        self.base_url.as_ref().ok_or_else(address_refused)
    }

    /// The models of `GET /models`. `classify` names an error answer.
    async fn models(
        &self,
        credential: &OpenedCredential,
        classify: Classify,
    ) -> Result<Vec<ProviderModel>, ProviderError> {
        self.api
            .models(self.base_url()?, credential, classify, listed_capabilities)
            .await
    }
}

/// The context window that Groq's model list names.
fn listed_capabilities(entry: &Value) -> Option<ModelCapabilities> {
    let window = entry.get("context_window")?.as_u64()?;
    Some(ModelCapabilities {
        context_window: Some(u32::try_from(window).ok()?),
        ..ModelCapabilities::default()
    })
}

impl Provider for GroqProvider {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }

    fn call<'a>(
        &'a self,
        request: &'a GatewayRequest,
        model: &'a str,
        credential: &'a OpenedCredential,
        effort: &'a EffortChoice,
    ) -> BoxFuture<'a, Result<ProviderCall, ProviderError>> {
        Box::pin(async move {
            let base = self.base_url()?;
            let (mut body, dropped_params) = build_chat_request(request, model, effort, &PROFILE);
            if PARSED_REASONING_MODELS.contains(&model)
                && let Some(object) = body.as_object_mut()
                && !object.contains_key("reasoning_format")
                && !object.contains_key("include_reasoning")
            {
                object.insert("reasoning_format".into(), Value::String("parsed".into()));
            }
            self.api
                .complete(base, credential, &body, dropped_params)
                .await
        })
    }

    fn check_key<'a>(
        &'a self,
        credential: &'a OpenedCredential,
    ) -> BoxFuture<'a, Result<(), ProviderError>> {
        Box::pin(async move {
            self.models(credential, classify_check_error).await?;
            Ok(())
        })
    }

    fn list_models<'a>(
        &'a self,
        credential: &'a OpenedCredential,
    ) -> BoxFuture<'a, Result<Vec<ProviderModel>, ProviderError>> {
        Box::pin(self.models(credential, classify_error))
    }
}
