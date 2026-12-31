//! The fake provider and its preset descriptors, for tests.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use axon_core::gateway::{Content, GatewayRequest, ProviderCapabilities, WireFormat};
use secrecy::SecretString;
use tokio::sync::Notify;

use crate::provider::{
    BoxFuture, KeyFieldKind, KeyFieldSpec, OpenedCredential, Provider, ProviderCall,
    ProviderDescriptor, ProviderError, ProviderModel, ProviderStream,
};

/// What `FakeProvider::check_key` answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckBehavior {
    /// The provider accepts the key.
    Ok,
    /// The provider refuses the key with [`ProviderError::AuthFailed`].
    AuthFailed,
    /// The provider refuses the key with [`ProviderError::Rejected`].
    Rejected,
    /// The provider rate limits the call.
    RateLimited,
    /// The provider fails transiently.
    Transient,
    /// The provider times out.
    Timeout,
    /// The provider has no such model.
    ModelNotFound,
    /// The request exceeds the context length.
    ContextLengthExceeded,
    /// The provider never answers.
    Hang,
    /// The provider holds only the next check until [`FakeProvider::release_gate`], and lets later
    /// checks answer at once.
    Gate,
}

struct State {
    behavior: CheckBehavior,
    check_calls: usize,
    last_secret: Option<SecretString>,
    last_config: Option<BTreeMap<String, String>>,
    gate_claimed: bool,
    gate_waiting: bool,
    gate_released: bool,
}

/// A provider whose check answers the configured outcome. For tests.
pub struct FakeProvider {
    descriptor: ProviderDescriptor,
    state: Mutex<State>,
    entered: Notify,
    opened: Notify,
}

impl FakeProvider {
    /// A fake provider with `descriptor` that accepts every check.
    #[must_use]
    pub fn new(descriptor: ProviderDescriptor) -> Self {
        Self {
            descriptor,
            state: Mutex::new(State {
                behavior: CheckBehavior::Ok,
                check_calls: 0,
                last_secret: None,
                last_config: None,
                gate_claimed: false,
                gate_waiting: false,
                gate_released: false,
            }),
            entered: Notify::new(),
            opened: Notify::new(),
        }
    }

    /// A fake provider with `descriptor` and `behavior`.
    #[must_use]
    pub fn with_check_behavior(self, behavior: CheckBehavior) -> Self {
        self.set_check_behavior(behavior);
        self
    }

    /// Changes the outcome of the following checks. Choosing [`CheckBehavior::Gate`] starts a new
    /// gate that holds the next check.
    pub fn set_check_behavior(&self, behavior: CheckBehavior) {
        let mut state = self.lock_state();
        state.behavior = behavior;
        if behavior == CheckBehavior::Gate {
            state.gate_claimed = false;
            state.gate_waiting = false;
            state.gate_released = false;
        }
    }

    /// How many times `check_key` was called.
    #[must_use]
    pub fn check_calls(&self) -> usize {
        self.lock_state().check_calls
    }

    /// The secret of the last check, when the credential had one.
    #[must_use]
    pub fn last_secret(&self) -> Option<SecretString> {
        self.lock_state().last_secret.clone()
    }

    /// The non-secret fields of the last check, when a check ran.
    #[must_use]
    pub fn last_config(&self) -> Option<BTreeMap<String, String>> {
        self.lock_state().last_config.clone()
    }

    /// Releases the check that [`CheckBehavior::Gate`] holds.
    pub fn release_gate(&self) {
        self.lock_state().gate_released = true;
        self.opened.notify_one();
    }

    /// Waits until a check is held by [`CheckBehavior::Gate`].
    pub async fn wait_until_gate(&self) {
        loop {
            let notified = self.entered.notified();
            if self.lock_state().gate_waiting {
                return;
            }
            notified.await;
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Provider for FakeProvider {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }

    fn call<'a>(
        &'a self,
        _request: &'a GatewayRequest,
        _model: &'a str,
        _credential: &'a OpenedCredential,
    ) -> BoxFuture<'a, Result<ProviderCall, ProviderError>> {
        Box::pin(async {
            Ok(ProviderCall {
                stream: ProviderStream::empty(),
                rate_limit: None,
            })
        })
    }

    fn check_key<'a>(
        &'a self,
        credential: &'a OpenedCredential,
    ) -> BoxFuture<'a, Result<(), ProviderError>> {
        Box::pin(async move {
            let (behavior, wait) = {
                let mut state = self.lock_state();
                state.check_calls += 1;
                state.last_secret.clone_from(&credential.secret);
                state.last_config = Some(credential.config.clone());
                let behavior = state.behavior;
                let wait = behavior == CheckBehavior::Gate && !state.gate_claimed;
                if wait {
                    state.gate_claimed = true;
                    state.gate_waiting = true;
                }
                (behavior, wait)
            };
            if wait {
                self.entered.notify_one();
                loop {
                    let notified = self.opened.notified();
                    if self.lock_state().gate_released {
                        break;
                    }
                    notified.await;
                }
            }
            let behavior = if behavior == CheckBehavior::Gate {
                if wait {
                    self.lock_state().behavior
                } else {
                    return Ok(());
                }
            } else {
                behavior
            };
            match behavior {
                CheckBehavior::Ok | CheckBehavior::Gate => Ok(()),
                CheckBehavior::AuthFailed => Err(ProviderError::AuthFailed),
                CheckBehavior::Rejected => Err(ProviderError::Rejected {
                    message: Content::new("the provider rejected the request"),
                }),
                CheckBehavior::RateLimited => Err(ProviderError::RateLimited {
                    retry_after: None,
                    rate_limit: None,
                }),
                CheckBehavior::Transient => Err(ProviderError::Transient {
                    status: Some(503),
                    retry_after: None,
                }),
                CheckBehavior::Timeout => Err(ProviderError::Timeout),
                CheckBehavior::ModelNotFound => Err(ProviderError::ModelNotFound),
                CheckBehavior::ContextLengthExceeded => Err(ProviderError::ContextLengthExceeded),
                CheckBehavior::Hang => std::future::pending().await,
            }
        })
    }

    fn list_models<'a>(
        &'a self,
        _credential: &'a OpenedCredential,
    ) -> BoxFuture<'a, Result<Vec<ProviderModel>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

fn capabilities() -> ProviderCapabilities {
    ProviderCapabilities {
        remote_media: false,
        hosted_tools: BTreeSet::new(),
        freeform_tools: false,
        tool_namespaces: false,
        mid_conversation_instructions: false,
        native_format: Some(WireFormat::OpenAiChat),
    }
}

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

/// A provider with one required API key, like `groq`.
#[must_use]
pub fn api_key() -> ProviderDescriptor {
    ProviderDescriptor {
        id: "groq",
        display_name: "Groq",
        experimental: false,
        personal_only: false,
        notice: None,
        key_fields: vec![secret_field("api_key", "API key", true)],
        capabilities: capabilities(),
    }
}

/// An OpenAI-compatible endpoint with a required base URL and an optional API key.
#[must_use]
pub fn custom() -> ProviderDescriptor {
    ProviderDescriptor {
        id: "custom",
        display_name: "Custom",
        experimental: false,
        personal_only: false,
        notice: None,
        key_fields: vec![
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
        capabilities: capabilities(),
    }
}

/// An experimental provider with an optional secret and a notice, like `aihorde`.
#[must_use]
pub fn optional_secret_with_notice() -> ProviderDescriptor {
    ProviderDescriptor {
        id: "aihorde",
        display_name: "AI Horde",
        experimental: true,
        personal_only: false,
        notice: Some("AI Horde volunteers' machines read the prompts."),
        key_fields: vec![secret_field("api_key", "API key", false)],
        capabilities: capabilities(),
    }
}

/// A provider with a required account id that re-checks on change and a required secret, like
/// `cloudflare`.
#[must_use]
pub fn account_and_secret() -> ProviderDescriptor {
    ProviderDescriptor {
        id: "cloudflare",
        display_name: "Cloudflare",
        experimental: false,
        personal_only: false,
        notice: None,
        key_fields: vec![
            KeyFieldSpec {
                name: "account_id",
                label: "Account ID",
                kind: KeyFieldKind::Text,
                required: true,
                recheck_on_change: true,
                require_secret_on_change: false,
            },
            secret_field("api_token", "API token", true),
        ],
        capabilities: capabilities(),
    }
}

/// A provider only personal owners may use, like `kaggle`.
#[must_use]
pub fn personal_only() -> ProviderDescriptor {
    ProviderDescriptor {
        id: "kaggle",
        display_name: "Kaggle",
        experimental: true,
        personal_only: true,
        notice: None,
        key_fields: vec![secret_field("api_key", "API key", true)],
        capabilities: capabilities(),
    }
}

/// A provider with no key fields, like `ollama`.
#[must_use]
pub fn keyless() -> ProviderDescriptor {
    ProviderDescriptor {
        id: "ollama",
        display_name: "Ollama",
        experimental: false,
        personal_only: false,
        notice: None,
        key_fields: Vec::new(),
        capabilities: capabilities(),
    }
}
