//! The registry of the providers this build compiled in.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::provider::{KeyFieldKind, Provider, ProviderDescriptor};

/// Why a provider was not registered.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RegistryError {
    /// The provider id is empty.
    #[error("a provider id must not be empty")]
    EmptyProviderId,
    /// A provider with the same id is already registered.
    #[error("a provider with this id is already registered")]
    DuplicateProviderId,
    /// The provider declares more than one secret field.
    #[error("a provider must declare at most one secret field")]
    MultipleSecretFields,
    /// A key field name is empty.
    #[error("a key field name must not be empty")]
    EmptyFieldName,
    /// Two key fields of the provider share a name.
    #[error("a provider's key field names must be unique")]
    DuplicateFieldName,
}

/// The providers this build compiled in, in id order.
#[derive(Default)]
pub struct ProviderRegistry {
    providers: BTreeMap<String, Arc<dyn Provider>>,
}

impl ProviderRegistry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `provider`, refusing a descriptor the registry cannot serve.
    ///
    /// # Errors
    ///
    /// [`RegistryError`] when the id is empty or repeated, or the descriptor's key fields are not
    /// valid.
    pub fn register(&mut self, provider: Arc<dyn Provider>) -> Result<(), RegistryError> {
        let descriptor = provider.descriptor();
        if self.providers.contains_key(descriptor.id) {
            return Err(RegistryError::DuplicateProviderId);
        }
        validate_descriptor(descriptor)?;
        self.providers.insert(descriptor.id.to_owned(), provider);
        Ok(())
    }

    /// The provider `id`.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Arc<dyn Provider>> {
        self.providers.get(id)
    }

    /// Every provider, in id order.
    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn Provider>> {
        self.providers.values()
    }

    /// Every descriptor, in id order.
    pub fn descriptors(&self) -> impl Iterator<Item = &ProviderDescriptor> {
        self.providers
            .values()
            .map(|provider| provider.descriptor())
    }
}

fn validate_descriptor(descriptor: &ProviderDescriptor) -> Result<(), RegistryError> {
    if descriptor.id.is_empty() {
        return Err(RegistryError::EmptyProviderId);
    }
    let mut names = BTreeSet::new();
    let mut secrets = 0_u32;
    for field in &descriptor.key_fields {
        if field.name.is_empty() {
            return Err(RegistryError::EmptyFieldName);
        }
        if !names.insert(field.name) {
            return Err(RegistryError::DuplicateFieldName);
        }
        if field.kind == KeyFieldKind::Secret {
            secrets += 1;
            if secrets > 1 {
                return Err(RegistryError::MultipleSecretFields);
            }
        }
    }
    Ok(())
}
