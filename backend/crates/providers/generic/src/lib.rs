//! The generic OpenAI-compatible providers: `deepseek`, `mistral`, `together`, `fireworks`,
//! `cerebras`, `abacus` and `custom`.

mod presets;
mod rate_limit;

use std::sync::Arc;

use axon_core::Clock;
use axon_core::gateway::{EffortChoice, GatewayRequest};
use axon_http::{HttpClient, Url};
use axon_router::openai_chat::{build_chat_request, classify_check_error, classify_error};
use axon_router::provider_http::{ChatApi, Classify, address_refused};
use axon_router::{
    BoxFuture, OpenedCredential, Provider, ProviderCall, ProviderDescriptor, ProviderError,
    ProviderModel, ProviderRegistry, RegistryError,
};

pub use presets::GenericPreset;

use rate_limit::from_headers;

/// A provider of one generic preset.
pub struct GenericProvider {
    preset: GenericPreset,
    descriptor: ProviderDescriptor,
    base_url: Option<Url>,
    api: ChatApi,
}

impl GenericProvider {
    /// A provider of `preset` over `http` and `clock`, with its built-in base URL.
    #[must_use]
    pub fn new(preset: GenericPreset, http: HttpClient, clock: Arc<dyn Clock>) -> Self {
        Self {
            preset,
            descriptor: preset.descriptor(),
            base_url: preset.base_url(),
            api: ChatApi {
                http,
                clock,
                rate_limit: from_headers,
                retry_after: |_| None,
            },
        }
    }

    /// A provider of `preset` whose calls go to `base_url`. For tests.
    #[must_use]
    pub fn with_base_url(
        preset: GenericPreset,
        base_url: Url,
        http: HttpClient,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            base_url: Some(base_url),
            ..Self::new(preset, http, clock)
        }
    }

    fn base_url(&self, credential: &OpenedCredential) -> Result<Url, ProviderError> {
        if let Some(base) = &self.base_url {
            return Ok(base.clone());
        }
        credential
            .config
            .get("base_url")
            .and_then(|value| Url::parse(value).ok())
            .ok_or_else(address_refused)
    }

    /// The models of `GET /models`. `classify` names an error answer.
    async fn models(
        &self,
        credential: &OpenedCredential,
        classify: Classify,
    ) -> Result<Vec<ProviderModel>, ProviderError> {
        let base = self.base_url(credential)?;
        self.api.models(&base, credential, classify, |_| None).await
    }
}

impl Provider for GenericProvider {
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
            let base = self.base_url(credential)?;
            let profile = self.preset.profile();
            let (body, dropped_params) = build_chat_request(request, model, effort, &profile);
            self.api
                .complete(&base, credential, &body, dropped_params)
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

/// Registers every generic preset in `registry`.
///
/// # Errors
///
/// Returns the registry error when a provider cannot be registered.
pub fn register_all(
    registry: &mut ProviderRegistry,
    http: &HttpClient,
    clock: &Arc<dyn Clock>,
) -> Result<(), RegistryError> {
    for preset in GenericPreset::ALL {
        registry.register(Arc::new(GenericProvider::new(
            preset,
            http.clone(),
            Arc::clone(clock),
        )))?;
    }
    Ok(())
}
