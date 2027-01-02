//! Router services: the `Provider` contract, the provider registry, the key service and the admin
//! provider service.

mod admin_providers;
pub mod catalog;
mod error;
#[cfg(any(test, feature = "testkit"))]
mod fake;
mod health;
mod keys;
mod models;
pub mod openai_chat;
mod provider;
pub mod provider_http;
#[cfg(feature = "provider-testkit")]
pub mod provider_testkit;
mod registry;
mod routes;
mod routing;

pub use admin_providers::{AdminProviderView, AdminProviders};
pub use catalog::Catalog;
pub use error::RouterError;
pub use health::{CallPermit, CircuitBreaker, KeyIdentity, RateLimitTracker};
pub use keys::{CreateKeyInput, KEY_CHECK_TIMEOUT, ProviderKeys, UpdateKeyInput};
pub use models::{CatalogModelView, GatewayModelEntry, ModelCatalog};
pub use provider::{
    BoxFuture, KeyFieldKind, KeyFieldSpec, OpenedCredential, Provider, ProviderCall,
    ProviderDescriptor, ProviderError, ProviderModel, ProviderStream, RateLimitWindow,
};
pub use registry::{ProviderRegistry, RegistryError};
pub use routes::{RouteStepDraft, RouteStepView, RouteView, Routes};
pub use routing::{
    AttemptReason, GatewayRouter, MAX_COLLECTED_BYTES, NoActiveSessions, RouteError, RouteProgress,
    RouteResult, RoutedResponse, RoutedStream, RoutingOptions, SessionAvailability, StepAttempt,
    TRAILING_USAGE_WAIT, format_attempts_header, header_text,
};

/// The fake provider and its preset descriptors, for tests.
#[cfg(any(test, feature = "testkit"))]
pub mod testkit {
    pub use crate::fake::{
        CallOutcome, CallStep, CheckBehavior, FakeProvider, FakeSessions, ListModelsBehavior,
        RecordedCall, account_and_secret, api_key, custom, keyless, optional_secret_with_notice,
        personal_only,
    };
}
