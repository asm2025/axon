//! The `Provider` contract: what a provider declares, the errors it reports and its streamed
//! events.

use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use axon_core::gateway::{
    Content, EffortChoice, GatewayRequest, ModelCapabilities, ProviderCapabilities, StreamEvent,
};
use futures_core::Stream;
use secrecy::SecretString;
use time::OffsetDateTime;

/// How a key field is validated and stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyFieldKind {
    /// A secret, sealed and never returned after it is saved.
    Secret,
    /// Plain text.
    Text,
    /// A URL the provider calls, checked by the address policy.
    Url,
}

/// One field a provider key carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyFieldSpec {
    /// The field's name in the key's config or on the wire.
    pub name: &'static str,
    /// The name shown to a user.
    pub label: &'static str,
    /// How the field is validated and stored.
    pub kind: KeyFieldKind,
    /// Whether every key of the provider must carry the field.
    pub required: bool,
    /// Whether changing the field checks the key again.
    pub recheck_on_change: bool,
    /// Whether changing the field requires a new secret in a patch.
    pub require_secret_on_change: bool,
}

/// What a provider declares about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderDescriptor {
    /// The provider's id.
    pub id: &'static str,
    /// The name shown to a user.
    pub display_name: &'static str,
    /// Whether the provider starts turned off and is experimental.
    pub experimental: bool,
    /// Whether only personal owners may store a key for the provider.
    pub personal_only: bool,
    /// Whether a call needs an active session of the provider, as `kaggle` does.
    pub requires_session: bool,
    /// A notice a user must accept before a key is saved.
    pub notice: Option<&'static str>,
    /// The fields a key of the provider carries.
    pub key_fields: Vec<KeyFieldSpec>,
    /// What the provider can do.
    pub capabilities: ProviderCapabilities,
}

/// A provider key opened for one call or one check. Its `Debug` never shows the secret or a
/// config value, only the config names.
pub struct OpenedCredential {
    /// The opened secret, `None` for a key without one.
    pub secret: Option<SecretString>,
    /// The key's non-secret fields.
    pub config: BTreeMap<String, String>,
}

impl fmt::Debug for OpenedCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenedCredential")
            .field("secret", &self.secret.as_ref().map(|_| "[REDACTED]"))
            .field("config", &self.config.keys().collect::<Vec<_>>())
            .finish()
    }
}

/// What a provider reported of its rate-limit window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RateLimitWindow {
    /// Requests left in the window.
    pub remaining_requests: Option<u64>,
    /// Tokens left in the window.
    pub remaining_tokens: Option<u64>,
    /// When the request window resets.
    pub reset_requests_at: Option<OffsetDateTime>,
    /// When the token window resets.
    pub reset_tokens_at: Option<OffsetDateTime>,
}

/// A model a key can reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderModel {
    /// The model's id.
    pub id: String,
    /// The name shown to a user.
    pub display_name: Option<String>,
    /// What the model can do, where the provider reports it.
    pub capabilities: Option<ModelCapabilities>,
}

/// Why a provider call failed. The `Display` of [`ProviderError::Rejected`] never shows the
/// provider's message.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    /// The provider rate limited the call.
    #[error("the provider rate limited the call")]
    RateLimited {
        /// The wait the provider asked for.
        retry_after: Option<Duration>,
        /// The rate-limit window the provider reported.
        rate_limit: Option<RateLimitWindow>,
    },
    /// The provider failed transiently.
    #[error("the provider failed transiently")]
    Transient {
        /// The HTTP status the provider answered, when there was one.
        status: Option<u16>,
        /// The wait the provider asked for.
        retry_after: Option<Duration>,
    },
    /// The provider did not answer in time.
    #[error("the provider timed out")]
    Timeout,
    /// The provider refused the key, with the status it answered.
    #[error("the provider refused the key")]
    AuthFailed {
        /// The 401 or 403 the provider answered.
        status: u16,
    },
    /// The provider has no such model.
    #[error("the provider has no such model")]
    ModelNotFound,
    /// The request exceeds the provider's context length.
    #[error("the request exceeds the context length")]
    ContextLengthExceeded,
    /// The provider refused the request itself.
    #[error("the provider rejected the request")]
    Rejected {
        /// The provider's message. Never shown in logs or errors.
        message: Content,
    },
    /// The provider answered with more bytes than axon accepts.
    #[error("the provider answer is too large")]
    AnswerTooLarge,
}

/// A provider's normalized event stream.
pub struct ProviderStream {
    inner: Pin<Box<dyn Stream<Item = Result<StreamEvent, ProviderError>> + Send>>,
}

impl ProviderStream {
    /// Wraps `stream`.
    #[must_use]
    pub fn new<S>(stream: S) -> Self
    where
        S: Stream<Item = Result<StreamEvent, ProviderError>> + Send + 'static,
    {
        Self {
            inner: Box::pin(stream),
        }
    }

    /// A stream that ends at once.
    #[must_use]
    pub fn empty() -> Self {
        Self::new(EmptyStream)
    }

    /// The next event, or `None` when the stream ended.
    pub async fn next(&mut self) -> Option<Result<StreamEvent, ProviderError>> {
        std::future::poll_fn(|cx| Pin::new(&mut *self).poll_next(cx)).await
    }
}

impl Stream for ProviderStream {
    type Item = Result<StreamEvent, ProviderError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.inner.as_mut().poll_next(cx)
    }
}

struct EmptyStream;

impl Stream for EmptyStream {
    type Item = Result<StreamEvent, ProviderError>;

    fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(None)
    }
}

/// A call a provider accepted, with its stream and the rate-limit window it reported.
pub struct ProviderCall {
    /// The normalized events of the answer.
    pub stream: ProviderStream,
    /// The rate-limit window the provider reported, when it did.
    pub rate_limit: Option<RateLimitWindow>,
    /// Request settings the provider left out, in the names the client used.
    pub dropped_params: Vec<String>,
}

/// A boxed future a [`Provider`] method returns.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One provider crate's implementation of this contract.
pub trait Provider: Send + Sync {
    /// What the provider declares about itself.
    fn descriptor(&self) -> &ProviderDescriptor;

    /// Starts a call for `model` with `credential`.
    ///
    /// The provider sends `effort` as its request format takes it: `Unset` sends no effort,
    /// `Level` and `Value` send that level or value, `Dropped` leaves the field out and lists
    /// `reasoning_effort` in its dropped parameters, and `Unknown` uses the provider's own table
    /// of levels. It never reads `request.reasoning.effort` itself.
    fn call<'a>(
        &'a self,
        request: &'a GatewayRequest,
        model: &'a str,
        credential: &'a OpenedCredential,
        effort: &'a EffortChoice,
    ) -> BoxFuture<'a, Result<ProviderCall, ProviderError>>;

    /// Checks `credential` with the cheapest request the provider has.
    fn check_key<'a>(
        &'a self,
        credential: &'a OpenedCredential,
    ) -> BoxFuture<'a, Result<(), ProviderError>>;

    /// Lists the models `credential` can reach.
    fn list_models<'a>(
        &'a self,
        credential: &'a OpenedCredential,
    ) -> BoxFuture<'a, Result<Vec<ProviderModel>, ProviderError>>;
}
