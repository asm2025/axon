//! In-memory health state of provider keys: circuit breakers per key and model, and rate-limit
//! windows per key.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axon_core::{Clock, OwnerId, ProviderCredentialId};
use time::OffsetDateTime;

use crate::provider::RateLimitWindow;

/// The default cap on entries of a circuit map or a window map.
pub const DEFAULT_MAX_ENTRIES: usize = 10_000;

/// The window of consecutive failures that opens a circuit.
const FAILURE_WINDOW_SECONDS: i64 = 60;
/// The failures in a row that open a circuit.
const FAILURES_TO_OPEN: usize = 5;
/// The first wait of an open circuit and the first backoff step.
const OPEN_WAIT_SECONDS: i64 = 30;
/// The longest wait of an open circuit.
const MAX_OPEN_WAIT_SECONDS: i64 = 300;
/// How long an open circuit nobody tries is kept, and one that has closed after its last failure.
const STALE_OPEN_SECONDS: i64 = 300;
/// The longest time a provider's rate limit blocks a key. A provider can report any wait, a broken
/// one included; past this, one call finds out whether the limit still holds.
const MAX_BLOCK: time::Duration = time::Duration::hours(24);
/// The wait reported to other callers while a trial runs.
const TRIAL_WAIT: Duration = Duration::from_secs(1);

/// Which key a circuit or a window belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum KeyIdentity {
    /// A stored credential at one revision. A new secret or base URL raises the revision, so it
    /// starts without the circuits and windows of the old one.
    Credential {
        /// The credential's id.
        id: ProviderCredentialId,
        /// The credential's revision.
        revision: i64,
    },
    /// A keyless provider used by an owner.
    Keyless {
        /// The owner of the call.
        owner: OwnerId,
        /// The provider's id.
        provider_id: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Closed,
    Open,
    HalfOpen,
}

struct Circuit {
    /// The last admission before the newest change of state. The results of that call and of older
    /// ones are ignored.
    changed_after: u64,
    phase: Phase,
    failures: Vec<OffsetDateTime>,
    open_until: OffsetDateTime,
    open_wait_seconds: i64,
    last_failure: OffsetDateTime,
}

type CircuitMap = HashMap<(KeyIdentity, String), Circuit>;

#[derive(Default)]
struct Circuits {
    /// The number of the newest admission, over all circuits. It outlives the entries, so a call
    /// keeps its place in the order when its circuit's entry expires.
    admissions: u64,
    entries: CircuitMap,
}

impl Circuits {
    fn next_admission(&mut self) -> u64 {
        self.admissions += 1;
        self.admissions
    }
}

struct CircuitInner {
    clock: Arc<dyn Clock>,
    max_entries: usize,
    circuits: Mutex<Circuits>,
}

/// Circuit breakers per key and model. A circuit opens after five transient failures in a row
/// within 60 s, for 30 s; after that one trial call is admitted, and a failed trial doubles the
/// wait up to 5 minutes.
#[derive(Clone)]
pub struct CircuitBreaker {
    inner: Arc<CircuitInner>,
}

impl CircuitBreaker {
    /// A breaker reading time from `clock`.
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self::with_max_entries(clock, DEFAULT_MAX_ENTRIES)
    }

    /// A breaker holding at most `max_entries` circuits.
    #[must_use]
    pub fn with_max_entries(clock: Arc<dyn Clock>, max_entries: usize) -> Self {
        Self {
            inner: Arc::new(CircuitInner {
                clock,
                max_entries,
                circuits: Mutex::new(Circuits::default()),
            }),
        }
    }

    /// Admits a call to `model_id` for `key`, or gives how long to wait before trying again.
    ///
    /// # Errors
    ///
    /// Returns how long the circuit still refuses calls.
    pub fn admit(&self, key: &KeyIdentity, model_id: &str) -> Result<CallPermit, Duration> {
        let now = self.inner.clock.now();
        let mut circuits = lock(&self.inner.circuits);
        prune_expired(&mut circuits.entries, now);
        let map_key = (key.clone(), model_id.to_owned());
        let changed_after = circuits.admissions;
        let trial = match circuits.entries.get_mut(&map_key) {
            None => false,
            Some(circuit) => match circuit.phase {
                Phase::Closed => false,
                Phase::Open if now < circuit.open_until => {
                    return Err(wait_until(circuit.open_until, now));
                }
                Phase::Open => {
                    circuit.phase = Phase::HalfOpen;
                    circuit.open_until = now;
                    circuit.changed_after = changed_after;
                    true
                }
                Phase::HalfOpen => return Err(TRIAL_WAIT),
            },
        };
        Ok(CallPermit {
            breaker: self.clone(),
            key: key.clone(),
            model_id: model_id.to_owned(),
            admission: circuits.next_admission(),
            trial,
            settled: false,
        })
    }

    /// How many circuits are held. For tests and monitoring.
    #[must_use]
    pub fn entry_count(&self) -> usize {
        lock(&self.inner.circuits).entries.len()
    }

    /// Records an answer and gives a new admission number, for a call that goes on after it.
    fn on_answer(&self, key: &KeyIdentity, model_id: &str, admission: u64, trial: bool) -> u64 {
        let now = self.inner.clock.now();
        let mut circuits = lock(&self.inner.circuits);
        let changed_after = circuits.admissions;
        let map_key = (key.clone(), model_id.to_owned());
        if let Some(circuit) = circuits.entries.get_mut(&map_key)
            && admission > circuit.changed_after
        {
            match circuit.phase {
                Phase::Closed => circuit.failures.clear(),
                Phase::HalfOpen if trial => {
                    circuit.phase = Phase::Closed;
                    circuit.failures.clear();
                    circuit.changed_after = changed_after;
                    circuit.last_failure = now;
                }
                Phase::Open | Phase::HalfOpen => {}
            }
        }
        prune_expired(&mut circuits.entries, now);
        circuits.next_admission()
    }

    fn on_failure(&self, key: &KeyIdentity, model_id: &str, admission: u64, trial: bool) {
        let now = self.inner.clock.now();
        let mut circuits = lock(&self.inner.circuits);
        prune_expired(&mut circuits.entries, now);
        let changed_after = circuits.admissions;
        let map_key = (key.clone(), model_id.to_owned());
        let circuit = circuits.entries.entry(map_key).or_insert_with(|| Circuit {
            changed_after: 0,
            phase: Phase::Closed,
            failures: Vec::new(),
            open_until: now,
            open_wait_seconds: OPEN_WAIT_SECONDS,
            last_failure: now,
        });
        if admission <= circuit.changed_after {
            return;
        }
        match circuit.phase {
            Phase::Closed => {
                let window = time::Duration::seconds(FAILURE_WINDOW_SECONDS);
                circuit.failures.retain(|at| now - *at <= window);
                circuit.failures.push(now);
                circuit.last_failure = now;
                if circuit.failures.len() >= FAILURES_TO_OPEN {
                    circuit.phase = Phase::Open;
                    circuit.open_wait_seconds = OPEN_WAIT_SECONDS;
                    circuit.open_until = now + time::Duration::seconds(OPEN_WAIT_SECONDS);
                    circuit.changed_after = changed_after;
                    circuit.failures.clear();
                }
            }
            Phase::HalfOpen if trial => {
                let wait = (circuit.open_wait_seconds * 2).min(MAX_OPEN_WAIT_SECONDS);
                circuit.open_wait_seconds = wait;
                circuit.phase = Phase::Open;
                circuit.open_until = now + time::Duration::seconds(wait);
                circuit.changed_after = changed_after;
                circuit.last_failure = now;
            }
            Phase::Open | Phase::HalfOpen => {}
        }
        enforce_cap(&mut circuits.entries, self.inner.max_entries);
    }

    fn on_trial_dropped(&self, key: &KeyIdentity, model_id: &str, admission: u64) {
        let now = self.inner.clock.now();
        let mut circuits = lock(&self.inner.circuits);
        let changed_after = circuits.admissions;
        let map_key = (key.clone(), model_id.to_owned());
        if let Some(circuit) = circuits.entries.get_mut(&map_key)
            && admission > circuit.changed_after
            && circuit.phase == Phase::HalfOpen
        {
            circuit.phase = Phase::Open;
            circuit.open_until = now;
            circuit.changed_after = changed_after;
        }
    }
}

/// One admitted call of a [`CircuitBreaker`]. It must be settled with [`CallPermit::answered`] or
/// [`CallPermit::transient_failure`]; dropping a trial permit without a result gives the trial
/// slot back.
pub struct CallPermit {
    breaker: CircuitBreaker,
    key: KeyIdentity,
    model_id: String,
    admission: u64,
    trial: bool,
    settled: bool,
}

impl CallPermit {
    /// The provider began to answer. Closes the circuit of a trial at once, so a long answer does
    /// not hold back the other calls, and lets the rest of the call settle like any other.
    pub fn content_started(&mut self) {
        if self.trial {
            self.admission =
                self.breaker
                    .on_answer(&self.key, &self.model_id, self.admission, self.trial);
            self.trial = false;
        }
    }

    /// The provider answered, successfully or not. Resets the failure count and closes the circuit
    /// of a trial.
    pub fn answered(mut self) {
        self.settled = true;
        self.breaker
            .on_answer(&self.key, &self.model_id, self.admission, self.trial);
    }

    /// The call failed transiently. Counts a failure, opens the circuit at the fifth within 60 s,
    /// or doubles the wait of a failed trial.
    pub fn transient_failure(mut self) {
        self.settled = true;
        self.breaker
            .on_failure(&self.key, &self.model_id, self.admission, self.trial);
    }
}

impl std::fmt::Debug for CircuitBreaker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CircuitBreaker")
            .field("entries", &self.entry_count())
            .finish()
    }
}

impl std::fmt::Debug for CallPermit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallPermit")
            .field("breaker", &self.breaker)
            .field("key", &self.key)
            .field("model_id", &self.model_id)
            .field("admission", &self.admission)
            .field("trial", &self.trial)
            .field("settled", &self.settled)
            .finish()
    }
}

impl Drop for CallPermit {
    fn drop(&mut self) {
        if !self.settled && self.trial {
            self.breaker
                .on_trial_dropped(&self.key, &self.model_id, self.admission);
        }
    }
}

fn wait_until(until: OffsetDateTime, now: OffsetDateTime) -> Duration {
    let milliseconds = (until - now).whole_milliseconds();
    match u64::try_from(milliseconds) {
        Ok(milliseconds) => Duration::from_millis(milliseconds),
        Err(_) => Duration::ZERO,
    }
}

fn prune_expired(circuits: &mut CircuitMap, now: OffsetDateTime) {
    let failure_window = time::Duration::seconds(FAILURE_WINDOW_SECONDS);
    let stale_open = time::Duration::seconds(STALE_OPEN_SECONDS);
    circuits.retain(|_, circuit| match circuit.phase {
        // Kept for a while after it closed, to ignore the calls from before it opened.
        Phase::Closed if circuit.changed_after != 0 => now - circuit.last_failure <= stale_open,
        Phase::Closed => {
            !circuit.failures.is_empty() && now - circuit.last_failure <= failure_window
        }
        Phase::Open => now <= circuit.open_until + stale_open,
        Phase::HalfOpen => true,
    });
}

fn enforce_cap(circuits: &mut CircuitMap, max_entries: usize) {
    while circuits.len() > max_entries {
        let oldest = circuits
            .iter()
            .min_by_key(|(_, circuit)| circuit.last_failure)
            .map(|(key, _)| key.clone());
        let Some(oldest) = oldest else {
            break;
        };
        circuits.remove(&oldest);
    }
}

#[derive(Clone, Copy)]
struct Window {
    remaining_requests: Option<u64>,
    reset_requests_at: Option<OffsetDateTime>,
    remaining_tokens: Option<u64>,
    reset_tokens_at: Option<OffsetDateTime>,
    blocked_until: Option<OffsetDateTime>,
    updated_at: OffsetDateTime,
}

impl Window {
    fn new(now: OffsetDateTime) -> Self {
        Self {
            remaining_requests: None,
            reset_requests_at: None,
            remaining_tokens: None,
            reset_tokens_at: None,
            blocked_until: None,
            updated_at: now,
        }
    }

    fn apply(&mut self, window: &RateLimitWindow, now: OffsetDateTime) {
        let bounded = |at: OffsetDateTime| at.min(now + MAX_BLOCK);
        if window.remaining_requests.is_some() || window.reset_requests_at.is_some() {
            self.remaining_requests = window.remaining_requests;
            self.reset_requests_at = window.reset_requests_at.map(bounded);
        }
        if window.remaining_tokens.is_some() || window.reset_tokens_at.is_some() {
            self.remaining_tokens = window.remaining_tokens;
            self.reset_tokens_at = window.reset_tokens_at.map(bounded);
        }
    }

    fn active(&self, now: OffsetDateTime) -> bool {
        self.blocked_until.is_some_and(|until| until > now)
            || (self.remaining_requests == Some(0)
                && self.reset_requests_at.is_some_and(|at| at > now))
            || (self.remaining_tokens == Some(0) && self.reset_tokens_at.is_some_and(|at| at > now))
    }
}

struct TrackerInner {
    clock: Arc<dyn Clock>,
    max_entries: usize,
    windows: Mutex<HashMap<KeyIdentity, Window>>,
}

/// Rate-limit windows per key. The request and token limits of a window are kept apart.
#[derive(Clone)]
pub struct RateLimitTracker {
    inner: Arc<TrackerInner>,
}

impl RateLimitTracker {
    /// A tracker reading time from `clock`.
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self::with_max_entries(clock, DEFAULT_MAX_ENTRIES)
    }

    /// A tracker holding at most `max_entries` windows.
    #[must_use]
    pub fn with_max_entries(clock: Arc<dyn Clock>, max_entries: usize) -> Self {
        Self {
            inner: Arc::new(TrackerInner {
                clock,
                max_entries,
                windows: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// How long a call with `key` should wait, or `None` when no limit blocks it.
    #[must_use]
    pub fn wait_for(&self, key: &KeyIdentity) -> Option<Duration> {
        let now = self.inner.clock.now();
        let windows = lock(&self.inner.windows);
        let window = windows.get(key)?;
        let mut wait: Option<Duration> = None;
        let mut consider = |until: OffsetDateTime| {
            if until > now {
                let duration = wait_until(until, now);
                wait = Some(wait.map_or(duration, |current| current.max(duration)));
            }
        };
        if let Some(blocked) = window.blocked_until {
            consider(blocked);
        }
        if window.remaining_requests == Some(0)
            && let Some(reset) = window.reset_requests_at
        {
            consider(reset);
        }
        if window.remaining_tokens == Some(0)
            && let Some(reset) = window.reset_tokens_at
        {
            consider(reset);
        }
        wait
    }

    /// Records the window a provider reported. A dimension is replaced only when `window` reports
    /// it, and a running `blocked_until` stays.
    pub fn record_window(&self, key: KeyIdentity, window: RateLimitWindow) {
        let now = self.inner.clock.now();
        let mut windows = lock(&self.inner.windows);
        {
            let entry = windows.entry(key).or_insert_with(|| Window::new(now));
            entry.apply(&window, now);
            entry.updated_at = now;
        }
        prune_windows(&mut windows, now, self.inner.max_entries);
    }

    /// Records that the provider rate limited `key`, blocking it for `retry_after` when given, and
    /// for a day at most.
    pub fn record_rate_limited(
        &self,
        key: KeyIdentity,
        retry_after: Option<Duration>,
        window: Option<RateLimitWindow>,
    ) {
        let now = self.inner.clock.now();
        let mut windows = lock(&self.inner.windows);
        {
            let entry = windows.entry(key).or_insert_with(|| Window::new(now));
            if let Some(window) = &window {
                entry.apply(window, now);
            }
            if let Some(wait) = retry_after {
                let wait = time::Duration::try_from(wait).unwrap_or(MAX_BLOCK);
                let until = now + wait.min(MAX_BLOCK);
                entry.blocked_until = Some(
                    entry
                        .blocked_until
                        .map_or(until, |existing| existing.max(until)),
                );
            }
            entry.updated_at = now;
        }
        prune_windows(&mut windows, now, self.inner.max_entries);
    }

    /// How many windows are held. For tests and monitoring.
    #[must_use]
    pub fn entry_count(&self) -> usize {
        lock(&self.inner.windows).len()
    }
}

fn prune_windows(
    windows: &mut HashMap<KeyIdentity, Window>,
    now: OffsetDateTime,
    max_entries: usize,
) {
    windows.retain(|_, window| window.active(now));
    while windows.len() > max_entries {
        let oldest = windows
            .iter()
            .min_by_key(|(_, window)| window.updated_at)
            .map(|(key, _)| key.clone());
        let Some(oldest) = oldest else {
            break;
        };
        windows.remove(&oldest);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
