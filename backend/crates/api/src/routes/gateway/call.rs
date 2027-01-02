//! What the gateway front doors share: admission, usage rows, gateway headers, body reading, and
//! the task that owns a streamed call.

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axon_core::gateway::{FinishReason, StreamEvent, TokenUsage, WireFormat};
use axon_core::wire::ErrorCode;
use axon_core::{IdGenerator, OwnerId, UsageEventId, UserId};
use axon_data::usage_events::{NewUsageEvent, UsageOutcome};
use axon_router::{
    ProviderError, ProviderStream, RouteError, RouteProgress, StepAttempt, TRAILING_USAGE_WAIT,
    format_attempts_header, header_text,
};
use axum::extract::{FromRequest as _, Request};
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use futures_core::Stream;
use serde::de::DeserializeOwned;
use time::OffsetDateTime;
use tokio::sync::mpsc::{self, OwnedPermit, Receiver, Sender};
use tokio::time::Instant;
use tracing::Instrument as _;

use crate::error::{ApiError, code_name};
use crate::input::ApiJson;
use crate::layers::concurrency::CallGuard;
use crate::state::ApiState;
use crate::usage::UsageRecorder;

const GATEWAY_PROVIDER: HeaderName = HeaderName::from_static("x-gateway-provider");
const GATEWAY_MODEL: HeaderName = HeaderName::from_static("x-gateway-model");
const GATEWAY_ATTEMPTS: HeaderName = HeaderName::from_static("x-gateway-attempts");
const GATEWAY_DROPPED_PARAMS: HeaderName = HeaderName::from_static("x-gateway-dropped-params");

/// The most bytes that `X-Gateway-Dropped-Params` may hold, whole names included.
const MAX_DROPPED_PARAMS_HEADER: usize = 4096;

/// What a finished call records besides the fields of [`AdmittedCall`].
#[derive(Clone, Debug)]
pub(crate) struct CallRecord {
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    pub usage: UsageCounts,
    pub ttft: Option<Duration>,
    pub outcome: UsageOutcome,
    pub error_code: Option<String>,
}

/// Token counts of a call, in the form the usage row stores them.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct UsageCounts {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: u64,
    pub estimated: bool,
}

impl UsageCounts {
    /// The counts of a provider's usage.
    #[must_use]
    pub(crate) const fn from_tokens(usage: &TokenUsage) -> Self {
        Self {
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            cached_input_tokens: usage.cached_input_tokens,
            estimated: usage.estimated,
        }
    }
}

/// Who made an admitted call, what they asked for and when.
pub(crate) struct CallMeta {
    pub actor_id: UserId,
    pub owner_id: OwnerId,
    pub front_door: WireFormat,
    pub requested_model: String,
    pub occurred_at: OffsetDateTime,
    pub started: Instant,
}

/// The guard of an admitted call: its concurrency place, the usage recorder, the route progress
/// and the metrics it records when it ends.
pub(crate) struct AdmittedCall {
    _guard: CallGuard,
    recorder: UsageRecorder,
    progress: RouteProgress,
    ids: Arc<dyn IdGenerator>,
    meta: CallMeta,
    recorded: bool,
}

impl AdmittedCall {
    /// Admits a call that already holds its concurrency place and has a parsed body.
    #[must_use]
    pub(crate) fn new(
        guard: CallGuard,
        recorder: UsageRecorder,
        progress: RouteProgress,
        ids: Arc<dyn IdGenerator>,
        meta: CallMeta,
    ) -> Self {
        Self {
            _guard: guard,
            recorder,
            progress,
            ids,
            meta,
            recorded: false,
        }
    }

    /// Records the outcome of an admitted call.
    pub(crate) fn finish(mut self, record: CallRecord) {
        self.recorded = true;
        self.write(record);
    }

    fn write(&self, record: CallRecord) {
        let total_ms = i32::try_from(self.meta.started.elapsed().as_millis()).unwrap_or(i32::MAX);
        let event = NewUsageEvent {
            id: UsageEventId::generate(self.ids.as_ref()),
            occurred_at: self.meta.occurred_at,
            actor_id: self.meta.actor_id,
            owner_id: self.meta.owner_id,
            front_door: self.meta.front_door,
            requested_model: self.meta.requested_model.clone(),
            provider_id: record.provider_id,
            model_id: record.model_id,
            input_tokens: i64::try_from(record.usage.input_tokens).unwrap_or(i64::MAX),
            output_tokens: i64::try_from(record.usage.output_tokens).unwrap_or(i64::MAX),
            cached_input_tokens: i64::try_from(record.usage.cached_input_tokens)
                .unwrap_or(i64::MAX),
            tokens_estimated: record.usage.estimated,
            ttft_ms: record
                .ttft
                .map(|duration| i32::try_from(duration.as_millis()).unwrap_or(i32::MAX)),
            total_ms,
            steps_tried: i32::try_from(self.progress.steps_tried()).unwrap_or(i32::MAX),
            outcome: record.outcome,
            error_code: record.error_code,
        };
        self.recorder.record(event);
    }
}

impl Drop for AdmittedCall {
    fn drop(&mut self) {
        if !self.recorded {
            self.recorded = true;
            self.write(CallRecord {
                provider_id: None,
                model_id: None,
                usage: UsageCounts::default(),
                ttft: None,
                outcome: UsageOutcome::Canceled,
                error_code: None,
            });
        }
    }
}

/// Reads the request body as `T` within `state`'s `body_read_timeout`.
///
/// # Errors
///
/// What [`ApiJson`] refuses, and 504 `request_timeout` when the body does not arrive in time.
pub(crate) async fn read_body<T: DeserializeOwned>(
    request: Request,
    state: &ApiState,
) -> Result<T, ApiError> {
    let timeout = state.parts().body_read_timeout;
    match tokio::time::timeout(timeout, ApiJson::<T>::from_request(request, state)).await {
        Ok(Ok(ApiJson(value))) => Ok(value),
        Ok(Err(error)) => Err(error),
        Err(_) => Err(ApiError::new(ErrorCode::RequestTimeout)),
    }
}

/// The `X-Gateway-*` response headers of a served call.
#[must_use]
pub(crate) fn gateway_headers(
    provider_id: &str,
    model_id: &str,
    attempts: &[StepAttempt],
    dropped_params: &[String],
) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let mut insert = |name: HeaderName, value: String| {
        if let Ok(value) = HeaderValue::from_str(&value) {
            headers.insert(name, value);
        }
    };
    insert(GATEWAY_PROVIDER, header_text(provider_id));
    insert(GATEWAY_MODEL, header_text(model_id));
    if let Some(attempts) = format_attempts_header(attempts) {
        insert(GATEWAY_ATTEMPTS, attempts);
    }
    if let Some(dropped) = format_dropped_params(dropped_params) {
        insert(GATEWAY_DROPPED_PARAMS, dropped);
    }
    headers
}

/// `X-Gateway-Dropped-Params`: the sorted whole names, at most 4096 bytes, with `,...` or `...`
/// when not every name fits.
#[must_use]
pub(crate) fn format_dropped_params(params: &[String]) -> Option<String> {
    if params.is_empty() {
        return None;
    }
    let mut names: Vec<String> = params.iter().map(|name| header_text(name)).collect();
    names.sort();
    names.dedup();
    let whole = names.join(",");
    if whole.len() <= MAX_DROPPED_PARAMS_HEADER {
        return Some(whole);
    }
    let mut value = String::new();
    for name in &names {
        if value.len() + name.len() + ",...".len() > MAX_DROPPED_PARAMS_HEADER {
            break;
        }
        value.push_str(name);
        value.push(',');
    }
    value.push_str("...");
    Some(value)
}

/// Reads the next event of `stream`, or notices a closed client or the deadline.
async fn receive_next(
    stream: &mut ProviderStream,
    tx: &Sender<StreamItem>,
    deadline: Instant,
) -> Recv {
    if Instant::now() >= deadline {
        return Recv::TimedOut;
    }
    let sleep = tokio::time::sleep_until(deadline);
    tokio::pin!(sleep);
    tokio::select! {
        biased;
        () = tx.closed() => Recv::Closed,
        item = stream.next() => match item {
            Some(Ok(event)) => Recv::Event(event),
            Some(Err(error)) => Recv::Error(error),
            None => Recv::Ended,
        },
        () = &mut sleep => Recv::TimedOut,
    }
}

enum Recv {
    Event(StreamEvent),
    Error(ProviderError),
    Ended,
    Closed,
    TimedOut,
}

enum SendOutcome {
    Sent,
    Closed,
    TimedOut,
}

/// Sends `item` unless the client closed or the deadline passed first, in which case the item
/// comes back.
async fn send_item(
    tx: &Sender<StreamItem>,
    deadline: Instant,
    item: StreamItem,
) -> (SendOutcome, Option<StreamItem>) {
    if Instant::now() >= deadline {
        return (SendOutcome::TimedOut, Some(item));
    }
    let reserve = tx.reserve();
    tokio::pin!(reserve);
    let sleep = tokio::time::sleep_until(deadline);
    tokio::pin!(sleep);
    tokio::select! {
        biased;
        permitted = &mut reserve => match permitted {
            Ok(permit) => {
                permit.send(item);
                (SendOutcome::Sent, None)
            }
            Err(_) => (SendOutcome::Closed, Some(item)),
        },
        () = tx.closed() => (SendOutcome::Closed, Some(item)),
        () = &mut sleep => (SendOutcome::TimedOut, Some(item)),
    }
}

/// One item of a streamed call's channel: a normalized event, or the end of the stream.
pub(crate) enum StreamItem {
    Event(StreamEvent),
    End(StreamEnd),
}

/// How a streamed call ended, as the format adapter renders it.
pub(crate) enum StreamEnd {
    Done {
        usage: TokenUsage,
        /// A `Finish` the deadline left in the task's hand, which the end carries.
        finish_reason: Option<FinishReason>,
    },
    Failed {
        error: ApiError,
    },
}

/// What the stream task needs to know about the served step.
pub(crate) struct StreamMeta {
    pub provider_id: String,
    pub model_id: String,
    pub ttft: Duration,
    pub estimated_input_tokens: u64,
    pub total_deadline: Instant,
}

/// The receiving end of a streamed call's channel, as a [`Stream`].
pub(crate) struct StreamReceiver {
    rx: Receiver<StreamItem>,
}

impl Stream for StreamReceiver {
    type Item = StreamItem;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<StreamItem>> {
        self.rx.poll_recv(cx)
    }
}

/// Starts the task that owns a streamed call: the provider stream, the admitted call and the
/// counts. Dropping the receiver makes the task drop the provider stream at once.
#[must_use]
pub(crate) fn spawn_stream(
    stream: ProviderStream,
    admitted: AdmittedCall,
    meta: StreamMeta,
) -> StreamReceiver {
    let (tx, rx) = mpsc::channel(2);
    // One of the two places is kept for the end of the stream, so a client that reads on after the
    // limit still gets the matching end. It is taken here, where the channel is empty and open and
    // this cannot fail: in the task, a client that left early would have closed the channel.
    let end_permit = tx.clone().try_reserve_owned().ok();
    tokio::spawn(
        run_stream(stream, admitted, meta, tx, end_permit).instrument(tracing::Span::current()),
    );
    StreamReceiver { rx }
}

enum Ending {
    Finished { carry_finish: Option<FinishReason> },
    Failed(RouteError),
    Canceled,
}

#[expect(
    clippy::too_many_lines,
    reason = "one loop owns the provider stream, the client channel and the deadline"
)]
async fn run_stream(
    mut stream: ProviderStream,
    admitted: AdmittedCall,
    meta: StreamMeta,
    tx: Sender<StreamItem>,
    end_permit: Option<OwnedPermit<StreamItem>>,
) {
    let StreamMeta {
        provider_id,
        model_id,
        ttft,
        estimated_input_tokens,
        total_deadline: deadline,
    } = meta;
    let mut output_bytes: u64 = 0;
    let mut usage: Option<TokenUsage> = None;
    let ending;
    loop {
        match receive_next(&mut stream, &tx, deadline).await {
            Recv::Closed => {
                ending = Ending::Canceled;
                break;
            }
            Recv::TimedOut => {
                ending = Ending::Failed(RouteError::ProviderTimeout);
                break;
            }
            Recv::Ended | Recv::Event(StreamEvent::Error { .. }) => {
                ending = Ending::Failed(RouteError::ProviderFailed);
                break;
            }
            Recv::Error(error) => {
                ending = Ending::Failed(late_route_error(error));
                break;
            }
            Recv::Event(StreamEvent::Usage(value)) => {
                usage = Some(value);
            }
            Recv::Event(event @ StreamEvent::Finish { reason }) => {
                let outcome = send_item(&tx, deadline, StreamItem::Event(event)).await.0;
                ending = match outcome {
                    SendOutcome::Sent => {
                        wait_for_usage(&mut stream, &tx, deadline, &mut usage).await;
                        Ending::Finished { carry_finish: None }
                    }
                    SendOutcome::TimedOut | SendOutcome::Closed => Ending::Finished {
                        carry_finish: Some(reason),
                    },
                };
                break;
            }
            Recv::Event(event) => {
                count_output(&mut output_bytes, &event);
                match send_item(&tx, deadline, StreamItem::Event(event)).await.0 {
                    SendOutcome::Sent => {}
                    SendOutcome::Closed => {
                        ending = Ending::Canceled;
                        break;
                    }
                    SendOutcome::TimedOut => {
                        ending = Ending::Failed(RouteError::ProviderTimeout);
                        break;
                    }
                }
            }
        }
    }
    let estimated = TokenUsage {
        input_tokens: estimated_input_tokens,
        output_tokens: output_bytes.div_ceil(4),
        cached_input_tokens: 0,
        cache_creation_input_tokens: 0,
        reasoning_tokens: None,
        estimated: true,
    };
    let final_usage = usage.unwrap_or(estimated);
    let counts = UsageCounts::from_tokens(&final_usage);
    let (end, outcome, error_code) = match ending {
        Ending::Finished { carry_finish } => (
            Some(StreamEnd::Done {
                usage: final_usage,
                finish_reason: carry_finish,
            }),
            UsageOutcome::Succeeded,
            None,
        ),
        Ending::Failed(error) => {
            let error = ApiError::from(error);
            let code = code_name(error.code());
            (
                Some(StreamEnd::Failed { error }),
                UsageOutcome::Failed,
                Some(code),
            )
        }
        Ending::Canceled => (None, UsageOutcome::Canceled, None),
    };
    // The place is freed first, so a client that calls again at the end of the stream gets it.
    admitted.finish(CallRecord {
        provider_id: Some(provider_id),
        model_id: Some(model_id),
        usage: counts,
        ttft: Some(ttft),
        outcome,
        error_code,
    });
    if let (Some(end), Some(end_permit)) = (end, end_permit) {
        let _ = end_permit.send(StreamItem::End(end));
    }
}

/// Waits for a usage that comes with or after the finish, ignoring errors and silence, up to
/// `TRAILING_USAGE_WAIT` or the deadline.
async fn wait_for_usage(
    stream: &mut ProviderStream,
    tx: &Sender<StreamItem>,
    deadline: Instant,
    usage: &mut Option<TokenUsage>,
) {
    let wait_until = (Instant::now() + TRAILING_USAGE_WAIT).min(deadline);
    loop {
        if Instant::now() >= wait_until {
            break;
        }
        let sleep = tokio::time::sleep_until(wait_until);
        tokio::pin!(sleep);
        let next = tokio::select! {
            biased;
            () = tx.closed() => None,
            item = stream.next() => Some(item),
            () = &mut sleep => None,
        };
        match next {
            Some(Some(Ok(StreamEvent::Usage(value)))) => {
                *usage = Some(value);
                break;
            }
            Some(Some(Ok(_))) => {}
            Some(Some(Err(_)) | None) | None => break,
        }
    }
}

fn count_output(bytes: &mut u64, event: &StreamEvent) {
    let length = match event {
        StreamEvent::TextDelta { text, .. } | StreamEvent::ReasoningDelta { text, .. } => {
            text.len()
        }
        StreamEvent::ToolCallStart { name, .. } => name.len(),
        StreamEvent::ToolCallDelta {
            arguments_delta, ..
        } => arguments_delta.len(),
        _ => 0,
    };
    *bytes = bytes.saturating_add(u64::try_from(length).unwrap_or(u64::MAX));
}

fn late_route_error(error: ProviderError) -> RouteError {
    match error {
        ProviderError::RateLimited { retry_after, .. } => RouteError::RateLimited { retry_after },
        ProviderError::Transient { .. } => RouteError::ProviderFailed,
        ProviderError::Timeout => RouteError::ProviderTimeout,
        ProviderError::AuthFailed { .. } => RouteError::ProviderAuthFailed,
        ProviderError::ModelNotFound => RouteError::ModelNotFound,
        ProviderError::ContextLengthExceeded => RouteError::ContextLengthExceeded,
        ProviderError::Rejected { message } => RouteError::ProviderRejected { message },
        ProviderError::AnswerTooLarge => RouteError::AnswerTooLarge,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::task::{Context, Poll, Wake, Waker};

    use axon_core::SystemIdGenerator;

    use super::*;
    use crate::layers::concurrency::ConcurrencyTracker;

    /// A provider stream that never yields Pending: every poll is an immediate text delta.
    struct AlwaysReady;

    impl Stream for AlwaysReady {
        type Item = Result<StreamEvent, ProviderError>;

        fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            Poll::Ready(Some(Ok(StreamEvent::TextDelta {
                text: axon_core::gateway::Content::new("late"),
                opaque: None,
            })))
        }
    }

    fn late_event() -> StreamItem {
        StreamItem::Event(StreamEvent::TextDelta {
            text: axon_core::gateway::Content::new("late"),
            opaque: None,
        })
    }

    #[tokio::test]
    async fn an_elapsed_deadline_wins_over_always_ready_events_and_reserve() {
        let mut stream = ProviderStream::new(AlwaysReady);
        let (tx, _rx) = mpsc::channel(2);
        let deadline = Instant::now();
        tokio::time::sleep(Duration::from_millis(5)).await;

        assert!(
            matches!(
                receive_next(&mut stream, &tx, deadline).await,
                Recv::TimedOut
            ),
            "a ready stream starved the elapsed deadline"
        );
        let (outcome, item) = send_item(&tx, deadline, late_event()).await;
        assert!(
            matches!(outcome, SendOutcome::TimedOut) && item.is_some(),
            "a ready channel permit starved the elapsed deadline"
        );
    }

    /// A provider stream that the test feeds.
    struct Fed(mpsc::UnboundedReceiver<StreamEvent>);

    impl Stream for Fed {
        type Item = Result<StreamEvent, ProviderError>;

        fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            self.0.poll_recv(cx).map(|event| event.map(Ok))
        }
    }

    /// A waker that notes, each time the client is woken, whether the user's only place is free.
    struct PlaceProbe {
        tracker: ConcurrencyTracker,
        user: UserId,
        free: Mutex<Vec<bool>>,
    }

    impl Wake for PlaceProbe {
        fn wake(self: Arc<Self>) {
            let free = self.tracker.acquire(self.user).is_ok();
            self.free.lock().unwrap().push(free);
        }
    }

    fn admitted(
        tracker: &ConcurrencyTracker,
        user: UserId,
        recorder: UsageRecorder,
    ) -> AdmittedCall {
        AdmittedCall::new(
            tracker.acquire(user).unwrap(),
            recorder,
            RouteProgress::default(),
            Arc::new(SystemIdGenerator),
            CallMeta {
                actor_id: user,
                owner_id: OwnerId::from_uuid(user.as_uuid()),
                front_door: WireFormat::OpenAiChat,
                requested_model: "groq/m1".to_owned(),
                occurred_at: OffsetDateTime::UNIX_EPOCH,
                started: Instant::now(),
            },
        )
    }

    fn meta(timeout: Duration) -> StreamMeta {
        StreamMeta {
            provider_id: "groq".to_owned(),
            model_id: "m1".to_owned(),
            ttft: Duration::from_millis(5),
            estimated_input_tokens: 7,
            total_deadline: Instant::now() + timeout,
        }
    }

    #[tokio::test]
    async fn a_client_that_leaves_before_the_task_starts_still_records_the_served_step() {
        let user = UserId::generate(&SystemIdGenerator);
        let (recorder, mut events) = UsageRecorder::collecting();
        let (_feed, source) = mpsc::unbounded_channel();
        let items = spawn_stream(
            ProviderStream::new(Fed(source)),
            admitted(&ConcurrencyTracker::new(1), user, recorder),
            meta(Duration::from_mins(1)),
        );
        // This runtime has one thread, so the task has not run yet.
        drop(items);

        let event = events.next().await.unwrap();
        assert_eq!(event.outcome, UsageOutcome::Canceled);
        assert_eq!(event.provider_id.as_deref(), Some("groq"));
        assert_eq!(event.model_id.as_deref(), Some("m1"));
        assert_eq!(event.ttft_ms, Some(5));
        assert_eq!(event.input_tokens, 7);
        assert!(event.tokens_estimated);
    }

    #[test]
    fn dropped_params_are_cut_only_when_they_do_not_fit() {
        let format = |names: &[String]| format_dropped_params(names).unwrap();
        let long = |length: usize| "a".repeat(length);
        // Exactly the limit, although the first name leaves no room for an end.
        assert_eq!(
            format(&[long(4093), "bb".to_owned()]),
            format!("{},bb", long(4093))
        );
        assert_eq!(format(&[long(4093), "bbb".to_owned()]), "...");
        assert_eq!(
            format(&[long(4092), "bbbb".to_owned()]),
            format!("{},...", long(4092))
        );
        assert_eq!(format(&[long(4096)]), long(4096));
        assert_eq!(format(&[long(4097)]), "...");
        assert_eq!(format_dropped_params(&[]), None);
    }

    #[tokio::test]
    async fn the_place_is_free_when_the_end_of_a_stream_arrives() {
        let usage = TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
            cached_input_tokens: 0,
            cache_creation_input_tokens: 0,
            reasoning_tokens: None,
            estimated: false,
        };
        for (finishes, timeout) in [
            (true, Duration::from_mins(1)),
            (false, Duration::from_mins(1)),
            (false, Duration::from_millis(20)),
        ] {
            let user = UserId::generate(&SystemIdGenerator);
            let tracker = ConcurrencyTracker::new(1);
            let (feed, events) = mpsc::unbounded_channel();
            let mut items = spawn_stream(
                ProviderStream::new(Fed(events)),
                admitted(&tracker, user, UsageRecorder::discarding()),
                meta(timeout),
            );
            if finishes {
                feed.send(StreamEvent::Finish {
                    reason: FinishReason::Stop,
                })
                .unwrap();
                let item = std::future::poll_fn(|cx| Pin::new(&mut items).poll_next(cx)).await;
                assert!(matches!(item, Some(StreamItem::Event(_))));
            }

            let probe = Arc::new(PlaceProbe {
                tracker,
                user,
                free: Mutex::new(Vec::new()),
            });
            let waker = Waker::from(Arc::clone(&probe));
            let mut cx = Context::from_waker(&waker);
            assert!(Pin::new(&mut items).poll_next(&mut cx).is_pending());
            let open = if finishes {
                feed.send(StreamEvent::Usage(usage.clone())).unwrap();
                Some(feed)
            } else if timeout > Duration::from_secs(1) {
                drop(feed);
                None
            } else {
                Some(feed)
            };
            while probe.free.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            assert_eq!(
                *probe.free.lock().unwrap(),
                [true],
                "finishes: {finishes}, timeout: {timeout:?}"
            );
            assert!(matches!(
                Pin::new(&mut items).poll_next(&mut cx),
                Poll::Ready(Some(StreamItem::End(_)))
            ));
            drop(open);
        }
    }
}
