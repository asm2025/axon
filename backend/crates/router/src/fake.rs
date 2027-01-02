//! The fake provider and its preset descriptors, for tests.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use std::collections::HashSet;

use axon_core::OwnerId;
use axon_core::gateway::{
    Content, EffortChoice, GatewayRequest, ProviderCapabilities, StreamEvent, WireFormat,
};
use futures_core::Stream;
use secrecy::SecretString;
use tokio::sync::Notify;

use crate::provider::{
    BoxFuture, KeyFieldKind, KeyFieldSpec, OpenedCredential, Provider, ProviderCall,
    ProviderDescriptor, ProviderError, ProviderModel, ProviderStream, RateLimitWindow,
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

/// One step of a scripted provider stream.
#[derive(Clone, Debug)]
pub enum CallStep {
    /// Yields one item of the stream.
    Event(Result<StreamEvent, ProviderError>),
    /// Waits before the next step.
    Sleep(Duration),
    /// Waits until [`FakeProvider::release_call_gate`].
    Gate,
    /// Never finishes; ends when the stream is dropped.
    Hang,
}

/// What one `call` of the fake provider does.
#[derive(Clone, Debug)]
pub enum CallOutcome {
    /// The call fails at once.
    Error(ProviderError),
    /// The call succeeds with the scripted stream and rate-limit window.
    Stream {
        /// The steps the stream runs in order.
        steps: Vec<CallStep>,
        /// The rate-limit window the call reports.
        rate_limit: Option<RateLimitWindow>,
        /// The request settings this call could not take.
        dropped_params: Vec<String>,
    },
}

impl CallOutcome {
    /// A successful call that yields `events` in order and then ends.
    #[must_use]
    pub fn events(events: Vec<Result<StreamEvent, ProviderError>>) -> Self {
        Self::Stream {
            steps: events.into_iter().map(CallStep::Event).collect(),
            rate_limit: None,
            dropped_params: Vec::new(),
        }
    }

    /// Sets the request settings this call reports as dropped.
    #[must_use]
    pub fn with_dropped_params(mut self, dropped_params: Vec<String>) -> Self {
        if let Self::Stream {
            dropped_params: current,
            ..
        } = &mut self
        {
            *current = dropped_params;
        }
        self
    }

    /// A call whose stream never finishes.
    #[must_use]
    pub fn hang() -> Self {
        Self::Stream {
            steps: vec![CallStep::Hang],
            rate_limit: None,
            dropped_params: Vec::new(),
        }
    }
}

/// What a recorded call saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedCall {
    /// The model id the call asked for.
    pub model: String,
    /// Whether the request asked for a stream.
    pub stream: bool,
    /// The effort the router chose for this step.
    pub effort: EffortChoice,
}

/// What `FakeProvider::list_models` answers.
#[derive(Clone, Debug)]
pub enum ListModelsBehavior {
    /// The provider returns these models.
    Ok(Vec<ProviderModel>),
    /// The provider fails with this error.
    Err(ProviderError),
    /// The provider never answers.
    Hang,
    /// The provider holds only the next call until [`FakeProvider::release_list_models_gate`], and
    /// lets later calls answer an empty list at once.
    Gate,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent gates for checks, calls and model listings"
)]
struct State {
    behavior: CheckBehavior,
    check_calls: usize,
    last_secret: Option<SecretString>,
    last_config: Option<BTreeMap<String, String>>,
    gate_claimed: bool,
    gate_waiting: bool,
    gate_released: bool,
    call_outcomes: VecDeque<CallOutcome>,
    default_call_outcome: CallOutcome,
    recorded_calls: Vec<RecordedCall>,
    call_gate_waiting: bool,
    call_gate_released: bool,
    list_behavior: ListModelsBehavior,
    list_calls: usize,
    stream_drops: usize,
    list_gate_claimed: bool,
    list_gate_waiting: bool,
    list_gate_released: bool,
}

/// A provider whose `check_key`, `call` and `list_models` answer the configured outcomes. For
/// tests.
pub struct FakeProvider {
    descriptor: ProviderDescriptor,
    state: Arc<Mutex<State>>,
    entered: Arc<Notify>,
    opened: Arc<Notify>,
    call_entered: Arc<Notify>,
    call_opened: Arc<Notify>,
    list_entered: Arc<Notify>,
    list_opened: Arc<Notify>,
}

impl FakeProvider {
    /// A fake provider with `descriptor` that accepts every check and returns empty success.
    #[must_use]
    pub fn new(descriptor: ProviderDescriptor) -> Self {
        Self {
            descriptor,
            state: Arc::new(Mutex::new(State {
                behavior: CheckBehavior::Ok,
                check_calls: 0,
                last_secret: None,
                last_config: None,
                gate_claimed: false,
                gate_waiting: false,
                gate_released: false,
                call_outcomes: VecDeque::new(),
                default_call_outcome: CallOutcome::events(Vec::new()),
                recorded_calls: Vec::new(),
                call_gate_waiting: false,
                call_gate_released: false,
                list_behavior: ListModelsBehavior::Ok(Vec::new()),
                list_calls: 0,
                stream_drops: 0,
                list_gate_claimed: false,
                list_gate_waiting: false,
                list_gate_released: false,
            })),
            entered: Arc::new(Notify::new()),
            opened: Arc::new(Notify::new()),
            call_entered: Arc::new(Notify::new()),
            call_opened: Arc::new(Notify::new()),
            list_entered: Arc::new(Notify::new()),
            list_opened: Arc::new(Notify::new()),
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

    /// Sets the outcome of calls when the queue is empty.
    pub fn set_call_outcome(&self, outcome: CallOutcome) {
        self.lock_state().default_call_outcome = outcome;
    }

    /// Queues the outcome of the next queued calls, ahead of the default.
    pub fn push_call_outcome(&self, outcome: CallOutcome) {
        self.lock_state().call_outcomes.push_back(outcome);
    }

    /// Every `call` so far, in order.
    #[must_use]
    pub fn recorded_calls(&self) -> Vec<RecordedCall> {
        self.lock_state().recorded_calls.clone()
    }

    /// Releases a call held at [`CallStep::Gate`].
    pub fn release_call_gate(&self) {
        self.lock_state().call_gate_released = true;
        self.call_opened.notify_one();
    }

    /// Waits until a call is held at [`CallStep::Gate`].
    pub async fn wait_until_call_gate(&self) {
        loop {
            let notified = self.call_entered.notified();
            if self.lock_state().call_gate_waiting {
                return;
            }
            notified.await;
        }
    }

    /// Changes the outcome of the following `list_models` calls. Choosing
    /// [`ListModelsBehavior::Gate`] starts a new gate that holds the next call.
    pub fn set_list_models_behavior(&self, behavior: ListModelsBehavior) {
        let mut state = self.lock_state();
        if matches!(behavior, ListModelsBehavior::Gate) {
            state.list_gate_claimed = false;
            state.list_gate_waiting = false;
            state.list_gate_released = false;
        }
        state.list_behavior = behavior;
    }

    /// How many times `list_models` was called.
    #[must_use]
    pub fn list_models_calls(&self) -> usize {
        self.lock_state().list_calls
    }

    /// How many provider streams were dropped, by a finished call or by a canceled one.
    #[must_use]
    pub fn dropped_streams(&self) -> usize {
        self.lock_state().stream_drops
    }

    /// Releases the `list_models` call that [`ListModelsBehavior::Gate`] holds.
    pub fn release_list_models_gate(&self) {
        self.lock_state().list_gate_released = true;
        self.list_opened.notify_one();
    }

    /// Waits until a `list_models` call is held by [`ListModelsBehavior::Gate`].
    pub async fn wait_until_list_models_gate(&self) {
        loop {
            let notified = self.list_entered.notified();
            if self.lock_state().list_gate_waiting {
                return;
            }
            notified.await;
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct ScriptStream {
    state: Arc<Mutex<State>>,
    entered: Arc<Notify>,
    opened: Arc<Notify>,
    steps: VecDeque<CallStep>,
    pending: Option<Pending>,
}

impl Drop for ScriptStream {
    fn drop(&mut self) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .stream_drops += 1;
    }
}

enum Pending {
    Sleep(Pin<Box<tokio::time::Sleep>>),
    Gate(Pin<Box<dyn Future<Output = ()> + Send>>),
    Hang,
}

impl Stream for ScriptStream {
    type Item = Result<StreamEvent, ProviderError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = &mut *self;
        loop {
            if let Some(mut pending) = this.pending.take() {
                match &mut pending {
                    Pending::Sleep(sleep) => {
                        if sleep.as_mut().poll(cx).is_pending() {
                            this.pending = Some(pending);
                            return Poll::Pending;
                        }
                    }
                    Pending::Gate(future) => {
                        if future.as_mut().poll(cx).is_pending() {
                            this.pending = Some(pending);
                            return Poll::Pending;
                        }
                    }
                    Pending::Hang => {
                        this.pending = Some(pending);
                        return Poll::Pending;
                    }
                }
            }
            let Some(step) = this.steps.pop_front() else {
                return Poll::Ready(None);
            };
            match step {
                CallStep::Event(item) => return Poll::Ready(Some(item)),
                CallStep::Sleep(duration) => {
                    this.pending = Some(Pending::Sleep(Box::pin(tokio::time::sleep(duration))));
                }
                CallStep::Gate => {
                    {
                        let mut state = this.state.lock().unwrap_or_else(PoisonError::into_inner);
                        state.call_gate_released = false;
                        state.call_gate_waiting = true;
                    }
                    this.entered.notify_one();
                    let state = Arc::clone(&this.state);
                    let opened = Arc::clone(&this.opened);
                    let wait = Box::pin(async move {
                        loop {
                            let notified = opened.notified();
                            if state
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .call_gate_released
                            {
                                break;
                            }
                            notified.await;
                        }
                        state
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .call_gate_waiting = false;
                    });
                    this.pending = Some(Pending::Gate(wait));
                }
                CallStep::Hang => {
                    this.pending = Some(Pending::Hang);
                }
            }
        }
    }
}

impl Provider for FakeProvider {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }

    fn call<'a>(
        &'a self,
        request: &'a GatewayRequest,
        model: &'a str,
        _credential: &'a OpenedCredential,
        effort: &'a EffortChoice,
    ) -> BoxFuture<'a, Result<ProviderCall, ProviderError>> {
        Box::pin(async move {
            let outcome = {
                let mut state = self.lock_state();
                state.recorded_calls.push(RecordedCall {
                    model: model.to_owned(),
                    stream: request.stream,
                    effort: effort.clone(),
                });
                state
                    .call_outcomes
                    .pop_front()
                    .unwrap_or_else(|| state.default_call_outcome.clone())
            };
            let (steps, rate_limit, dropped_params) = match outcome {
                CallOutcome::Error(error) => return Err(error),
                CallOutcome::Stream {
                    steps,
                    rate_limit,
                    dropped_params,
                } => (steps, rate_limit, dropped_params),
            };
            let stream = ScriptStream {
                state: Arc::clone(&self.state),
                entered: Arc::clone(&self.call_entered),
                opened: Arc::clone(&self.call_opened),
                steps: steps.into(),
                pending: None,
            };
            Ok(ProviderCall {
                stream: ProviderStream::new(stream),
                rate_limit,
                dropped_params,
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
                CheckBehavior::AuthFailed => Err(ProviderError::AuthFailed { status: 401 }),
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
        Box::pin(async move {
            let (behavior, wait) = {
                let mut state = self.lock_state();
                state.list_calls += 1;
                let behavior = state.list_behavior.clone();
                let wait = matches!(behavior, ListModelsBehavior::Gate) && !state.list_gate_claimed;
                if wait {
                    state.list_gate_claimed = true;
                    state.list_gate_waiting = true;
                }
                (behavior, wait)
            };
            if wait {
                self.list_entered.notify_one();
                loop {
                    let notified = self.list_opened.notified();
                    if self.lock_state().list_gate_released {
                        break;
                    }
                    notified.await;
                }
                self.lock_state().list_gate_waiting = false;
                return Ok(Vec::new());
            }
            match behavior {
                ListModelsBehavior::Ok(models) => Ok(models),
                ListModelsBehavior::Err(error) => Err(error),
                ListModelsBehavior::Hang => std::future::pending().await,
                ListModelsBehavior::Gate => Ok(Vec::new()),
            }
        })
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
        any_effort_value: false,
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
        requires_session: false,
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
        requires_session: false,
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
        capabilities: ProviderCapabilities {
            any_effort_value: true,
            ..capabilities()
        },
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
        requires_session: false,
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
        requires_session: false,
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
        requires_session: true,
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
        requires_session: false,
        notice: None,
        key_fields: Vec::new(),
        capabilities: capabilities(),
    }
}

/// A controllable in-memory session check for tests of the skip table.
#[derive(Default)]
pub struct FakeSessions {
    active: Mutex<HashSet<(OwnerId, String)>>,
}

impl FakeSessions {
    /// No active sessions.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets whether `owner` has an active session of `provider_id`.
    pub fn set(&self, owner: OwnerId, provider_id: &str, active: bool) {
        let mut sessions = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (owner, provider_id.to_owned());
        if active {
            sessions.insert(key);
        } else {
            sessions.remove(&key);
        }
    }
}

impl crate::routing::SessionAvailability for FakeSessions {
    fn has_active_session<'a>(
        &'a self,
        owner: OwnerId,
        provider_id: &'a str,
    ) -> BoxFuture<'a, Result<bool, crate::RouterError>> {
        Box::pin(async move {
            let sessions = self.active.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(sessions.contains(&(owner, provider_id.to_owned())))
        })
    }
}
