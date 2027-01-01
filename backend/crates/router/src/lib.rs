//! Router services: the `Provider` contract, the provider registry, the key service and the admin
//! provider service.

mod admin_providers;
pub mod catalog;
mod error;
#[cfg(any(test, feature = "testkit"))]
mod fake;
mod keys;
mod provider;
mod registry;

pub use admin_providers::{AdminProviderView, AdminProviders};
pub use catalog::Catalog;
pub use error::RouterError;
pub use keys::{CreateKeyInput, KEY_CHECK_TIMEOUT, ProviderKeys, UpdateKeyInput};
pub use provider::{
    BoxFuture, KeyFieldKind, KeyFieldSpec, OpenedCredential, Provider, ProviderCall,
    ProviderDescriptor, ProviderError, ProviderModel, ProviderStream, RateLimitWindow,
};
pub use registry::{ProviderRegistry, RegistryError};

/// The fake provider and its preset descriptors, for tests.
#[cfg(any(test, feature = "testkit"))]
pub mod testkit {
    pub use crate::fake::{
        CheckBehavior, FakeProvider, account_and_secret, api_key, custom, keyless,
        optional_secret_with_notice, personal_only,
    };
}
