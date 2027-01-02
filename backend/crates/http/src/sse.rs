//! A bounded WHATWG Server-Sent Events parser and stream.

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures_core::Stream;

use crate::{BodyStream, HttpError};

/// Default per-event byte cap (1 MiB).
pub const DEFAULT_MAX_SSE_EVENT_BYTES: usize = 1024 * 1024;

/// One dispatched SSE event. Its `Debug` prints the event name, `retry` and byte lengths only.
#[derive(Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
    pub retry: Option<u64>,
}

impl fmt::Debug for SseEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SseEvent")
            .field("event", &self.event)
            .field("data_bytes", &self.data.len())
            .field("id_bytes", &self.id.as_ref().map_or(0, String::len))
            .field("retry", &self.retry)
            .finish()
    }
}

/// Why parsing an SSE stream failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SseError {
    #[error("SSE event exceeded {limit} bytes")]
    EventTooLarge { limit: usize },
}

/// A sans-I/O WHATWG `EventSource` parser. Its `Debug` prints buffer sizes only.
pub struct SseParser {
    line: Vec<u8>,
    pending_cr: bool,
    bom_checked: bool,
    bom_buf: [u8; 3],
    bom_len: usize,
    event_type: Option<String>,
    data: String,
    has_data: bool,
    event_id: Option<String>,
    event_retry: Option<u64>,
    event_bytes: usize,
    max_event_bytes: usize,
    last_event_id: Option<String>,
}

impl fmt::Debug for SseParser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SseParser")
            .field("line_bytes", &self.line.len())
            .field("event_bytes", &self.event_bytes)
            .field("max_event_bytes", &self.max_event_bytes)
            .finish_non_exhaustive()
    }
}

impl SseParser {
    #[must_use]
    pub fn new(max_event_bytes: usize) -> Self {
        Self {
            line: Vec::new(),
            pending_cr: false,
            bom_checked: false,
            bom_buf: [0; 3],
            bom_len: 0,
            event_type: None,
            data: String::new(),
            has_data: false,
            event_id: None,
            event_retry: None,
            event_bytes: 0,
            max_event_bytes,
            last_event_id: None,
        }
    }

    /// Appends each completed event to `events`. On an error, `events` keeps those completed
    /// before it.
    ///
    /// # Errors
    ///
    /// Returns `SseError::EventTooLarge` when the in-progress line or event passes the cap.
    pub fn push(&mut self, bytes: &[u8], events: &mut VecDeque<SseEvent>) -> Result<(), SseError> {
        const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];
        for &byte in bytes {
            if !self.bom_checked {
                if self.bom_len < BOM.len() && byte == BOM[self.bom_len] {
                    self.bom_buf[self.bom_len] = byte;
                    self.bom_len += 1;
                    if self.bom_len == BOM.len() {
                        self.bom_checked = true;
                        self.bom_len = 0;
                    }
                    continue;
                }
                self.bom_checked = true;
                let buffered_len = self.bom_len;
                let mut buffered = [0_u8; 4];
                buffered[..buffered_len].copy_from_slice(&self.bom_buf[..buffered_len]);
                buffered[buffered_len] = byte;
                self.bom_len = 0;
                for &buffered_byte in &buffered[..=buffered_len] {
                    self.process_byte(buffered_byte, events)?;
                }
                continue;
            }
            self.process_byte(byte, events)?;
        }
        Ok(())
    }

    pub fn finish(&mut self) {
        self.line.clear();
        self.pending_cr = false;
        self.bom_checked = true;
        self.bom_len = 0;
        self.event_type = None;
        self.data.clear();
        self.has_data = false;
        self.event_id = None;
        self.event_retry = None;
        self.event_bytes = 0;
    }

    /// The id of the last event a blank line ended; the id of an unfinished event is not kept.
    #[must_use]
    pub fn last_event_id(&self) -> Option<&str> {
        self.last_event_id.as_deref()
    }

    fn process_byte(&mut self, byte: u8, events: &mut VecDeque<SseEvent>) -> Result<(), SseError> {
        if self.pending_cr {
            self.pending_cr = false;
            if byte == b'\n' {
                return Ok(());
            }
        }
        match byte {
            b'\r' => {
                self.pending_cr = true;
                self.process_line(events)?;
            }
            b'\n' => self.process_line(events)?,
            _ => {
                self.line.push(byte);
                if self.buffered_bytes() > self.max_event_bytes {
                    return Err(SseError::EventTooLarge {
                        limit: self.max_event_bytes,
                    });
                }
            }
        }
        Ok(())
    }

    fn process_line(&mut self, events: &mut VecDeque<SseEvent>) -> Result<(), SseError> {
        let line = std::mem::take(&mut self.line);
        if line.is_empty() {
            self.dispatch(events);
        } else {
            let text = String::from_utf8_lossy(&line);
            if !text.starts_with(':') {
                let (field, value) = match text.split_once(':') {
                    Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
                    None => (text.as_ref(), ""),
                };
                match field {
                    "event" => {
                        self.event_bytes = self.event_bytes.saturating_add(value.len());
                        self.event_type = (!value.is_empty()).then(|| value.to_owned());
                    }
                    "data" => {
                        if self.has_data {
                            self.data.push('\n');
                            self.event_bytes = self.event_bytes.saturating_add(1);
                        }
                        self.data.push_str(value);
                        self.has_data = true;
                        self.event_bytes = self.event_bytes.saturating_add(value.len());
                    }
                    "id" => {
                        if !value.contains('\0') {
                            self.event_id = Some(value.to_owned());
                            self.event_bytes = self.event_bytes.saturating_add(value.len());
                        }
                    }
                    "retry" => {
                        if !value.is_empty()
                            && value.bytes().all(|byte| byte.is_ascii_digit())
                            && let Ok(milliseconds) = value.parse::<u64>()
                        {
                            self.event_retry = Some(milliseconds);
                        }
                    }
                    _ => {}
                }
            }
        }
        if self.buffered_bytes() > self.max_event_bytes {
            return Err(SseError::EventTooLarge {
                limit: self.max_event_bytes,
            });
        }
        Ok(())
    }

    fn dispatch(&mut self, events: &mut VecDeque<SseEvent>) {
        if let Some(id) = &self.event_id {
            self.last_event_id = (!id.is_empty()).then(|| id.clone());
        }
        let event = SseEvent {
            event: self.event_type.take(),
            data: std::mem::take(&mut self.data),
            id: self.event_id.take(),
            retry: self.event_retry.take(),
        };
        let has_data = self.has_data;
        self.has_data = false;
        self.event_bytes = 0;
        if has_data {
            events.push_back(event);
        }
    }

    fn buffered_bytes(&self) -> usize {
        self.line.len() + self.event_bytes
    }
}

/// An SSE stream over a [`BodyStream`], pulling chunks only when its event queue is empty.
pub struct SseStream {
    body: BodyStream,
    parser: SseParser,
    events: VecDeque<SseEvent>,
    /// The last event id as of the last event handed out, while `events` holds later ones.
    delivered_event_id: Option<String>,
    failed: Option<HttpError>,
    done: bool,
}

impl SseStream {
    #[must_use]
    pub fn new(body: BodyStream, max_event_bytes: usize) -> Self {
        Self {
            body,
            parser: SseParser::new(max_event_bytes),
            events: VecDeque::new(),
            delivered_event_id: None,
            failed: None,
            done: false,
        }
    }

    /// The id to resume the stream from: it never names an event `next_event` has not returned.
    #[must_use]
    pub fn last_event_id(&self) -> Option<&str> {
        if self.events.is_empty() {
            self.parser.last_event_id()
        } else {
            self.delivered_event_id.as_deref()
        }
    }

    pub async fn next_event(&mut self) -> Option<Result<SseEvent, HttpError>> {
        loop {
            if let Some(event) = self.events.pop_front() {
                if let Some(id) = &event.id {
                    self.delivered_event_id = (!id.is_empty()).then(|| id.clone());
                }
                return Some(Ok(event));
            }
            if let Some(error) = self.failed.take() {
                self.done = true;
                return Some(Err(error));
            }
            if self.done {
                return None;
            }
            match self.body.next_chunk().await {
                Some(Ok(chunk)) => {
                    self.delivered_event_id = self.parser.last_event_id().map(str::to_owned);
                    if let Err(SseError::EventTooLarge { limit }) =
                        self.parser.push(&chunk, &mut self.events)
                    {
                        self.failed = Some(HttpError::SseEventTooLarge {
                            url: self.body.url().clone(),
                            limit,
                        });
                    }
                }
                Some(Err(error)) => {
                    self.parser.finish();
                    self.done = true;
                    return Some(Err(error));
                }
                None => {
                    self.parser.finish();
                    self.done = true;
                    return None;
                }
            }
        }
    }
}

/// The events of an [`SseStream`] as a [`Stream`]. It drives the stream from `poll_next`, without
/// a task or a channel; dropping it drops the body and cancels the upstream connection.
pub struct SseEvents {
    state: SseEventsState,
}

type SseNext =
    Pin<Box<dyn Future<Output = (SseStream, Option<Result<SseEvent, HttpError>>)> + Send>>;

enum SseEventsState {
    Idle(Box<SseStream>),
    Waiting(SseNext),
    Done,
}

impl SseStream {
    /// Turns the stream into a [`Stream`] of its events.
    #[must_use]
    pub fn into_stream(self) -> SseEvents {
        SseEvents {
            state: SseEventsState::Idle(Box::new(self)),
        }
    }
}

impl Stream for SseEvents {
    type Item = Result<SseEvent, HttpError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            match &mut this.state {
                SseEventsState::Done => return Poll::Ready(None),
                SseEventsState::Idle(_) => {
                    let SseEventsState::Idle(mut stream) =
                        std::mem::replace(&mut this.state, SseEventsState::Done)
                    else {
                        continue;
                    };
                    let future = Box::pin(async move {
                        let item = stream.next_event().await;
                        (*stream, item)
                    });
                    this.state = SseEventsState::Waiting(future);
                }
                SseEventsState::Waiting(future) => match future.as_mut().poll(cx) {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready((stream, item)) => {
                        return match item {
                            Some(Ok(event)) => {
                                this.state = SseEventsState::Idle(Box::new(stream));
                                Poll::Ready(Some(Ok(event)))
                            }
                            Some(Err(error)) => {
                                this.state = SseEventsState::Done;
                                Poll::Ready(Some(Err(error)))
                            }
                            None => {
                                this.state = SseEventsState::Done;
                                Poll::Ready(None)
                            }
                        };
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::testkit::test_client;
    use crate::{CallTimeouts, ErrorClass, Method, Url};
    use proptest::prelude::*;

    fn events_of(
        bytes: &[u8],
        max: usize,
    ) -> (Vec<SseEvent>, Result<(), SseError>, Option<String>) {
        let mut parser = SseParser::new(max);
        let mut events = VecDeque::new();
        let result = parser.push(bytes, &mut events);
        if result.is_ok() {
            parser.finish();
        }
        (
            events.into_iter().collect(),
            result,
            parser.last_event_id().map(str::to_owned),
        )
    }

    #[test]
    fn parses_openai_and_anthropic_style_events() {
        let bytes = b"data: {\"a\":1}\n\ndata: [DONE]\n\nevent: content_block_delta\ndata: {\"b\":2}\n\ndata: line1\ndata: line2\n\ndata:\n\ndata:  two\n\ndata\n\nunknown: ignored\ndata: x\n\n: keep-alive\n\n";
        let (events, result, _) = events_of(bytes, 1024);
        assert_eq!(result, Ok(()));
        let expected = [
            (None, "{\"a\":1}"),
            (None, "[DONE]"),
            (Some("content_block_delta"), "{\"b\":2}"),
            (None, "line1\nline2"),
            (None, ""),
            (None, " two"),
            (None, ""),
            (None, "x"),
        ];
        assert_eq!(events.len(), expected.len(), "{events:?}");
        for (event, (name, data)) in events.iter().zip(expected) {
            assert_eq!(event.event.as_deref(), name);
            assert_eq!(event.data, data);
        }
    }

    #[test]
    fn handles_bom_line_endings_id_and_retry() {
        let mut parser = SseParser::new(1024);
        let mut events = VecDeque::new();
        parser
            .push(b"\xEF\xBB\xBFdata: a\r\n\r\n", &mut events)
            .unwrap();
        assert_eq!(events.pop_front().unwrap().data, "a");
        // A BOM after the stream start is not stripped: the field name is unknown and no data.
        parser
            .push(b"\xEF\xBB\xBFdata: b\n\n", &mut events)
            .unwrap();
        assert!(events.is_empty(), "{events:?}");
        parser.push(b"data: c\r\r", &mut events).unwrap();
        assert_eq!(events.pop_front().unwrap().data, "c");

        // Split BOM bytes are stripped too.
        let mut parser = SseParser::new(1024);
        let mut events = VecDeque::new();
        for byte in [0xEF_u8, 0xBB, 0xBF] {
            parser.push(&[byte], &mut events).unwrap();
        }
        parser.push(b"data: split\n\n", &mut events).unwrap();
        assert_eq!(events.pop_front().unwrap().data, "split");

        let mut parser = SseParser::new(1024);
        let mut events = VecDeque::new();
        parser.push(b"id: 7\ndata: a\n\n", &mut events).unwrap();
        let event = events.pop_front().unwrap();
        assert_eq!(event.id.as_deref(), Some("7"));
        assert_eq!(parser.last_event_id(), Some("7"));

        parser
            .push(b"id: bad\x00id\ndata: b\n\n", &mut events)
            .unwrap();
        let event = events.pop_front().unwrap();
        assert_eq!(event.id, None);
        assert_eq!(parser.last_event_id(), Some("7"));

        parser.push(b"id:\ndata: c\n\n", &mut events).unwrap();
        let event = events.pop_front().unwrap();
        assert_eq!(event.id.as_deref(), Some(""));
        assert_eq!(parser.last_event_id(), None);

        parser
            .push(b"retry: 3000\ndata: d\n\n", &mut events)
            .unwrap();
        assert_eq!(events.pop_front().unwrap().retry, Some(3000));
        parser.push(b"retry: -1\ndata: e\n\n", &mut events).unwrap();
        assert_eq!(events.pop_front().unwrap().retry, None);
        parser
            .push(b"retry: abc\ndata: f\n\n", &mut events)
            .unwrap();
        assert_eq!(events.pop_front().unwrap().retry, None);

        // An incomplete event at finish is discarded.
        parser.push(b"data: unfinished\n", &mut events).unwrap();
        parser.finish();
        assert!(events.is_empty(), "{events:?}");
    }

    #[test]
    fn split_crlf_and_multibyte_utf8_match_unsplit() {
        let bytes = b"event: delta\r\ndata: \xF0\x9F\xA6\x80 \xE6\xBC\xA2\xE5\xAD\x97\r\n\r\ndata: second\n\ndata: third\r\r: comment \xF0\x9F\xA6\x80\n\ndata: last\n\n";
        let (whole, whole_result, whole_id) = events_of(bytes, 1024);
        assert_eq!(whole_result, Ok(()));
        assert_eq!(whole.len(), 4, "{whole:?}");
        for split in 1..bytes.len() {
            for size in [1, 2] {
                let mut parser = SseParser::new(1024);
                let mut events = VecDeque::new();
                let mut result = Ok(());
                for chunk in bytes.chunks(size) {
                    result = parser.push(chunk, &mut events);
                    if result.is_err() {
                        break;
                    }
                }
                if result.is_ok() {
                    parser.finish();
                }
                let events: Vec<_> = events.into_iter().collect();
                assert_eq!(result, whole_result, "split {split} size {size}");
                assert_eq!(events, whole, "split {split} size {size}");
                assert_eq!(parser.last_event_id().map(str::to_owned), whole_id);
            }
        }
    }

    #[test]
    fn oversized_event_and_oversized_comment_are_rejected() {
        let limit = 16;
        let mut parser = SseParser::new(limit);
        let mut events = VecDeque::new();
        let result = parser.push(
            b"data: aaaaaaaaaaaaaaa\ndata: bbbbbbbbbbbbbbb\n",
            &mut events,
        );
        assert_eq!(result, Err(SseError::EventTooLarge { limit }));

        let mut parser = SseParser::new(limit);
        let result = parser.push(b": aaaaaaaaaaaaaaaaaaaaaaaaaa", &mut events);
        assert_eq!(result, Err(SseError::EventTooLarge { limit }));

        let mut parser = SseParser::new(limit);
        let mut events = VecDeque::new();
        for _ in 0..10 {
            parser.push(b": c\n\n", &mut events).unwrap();
        }
        assert!(events.is_empty());
    }

    #[test]
    fn events_before_an_oversized_one_are_delivered() {
        let limit = 16;
        let slice = b"data: ok\n\ndata: aaaaaaaaaaaaaaaaaaaaaaaaaa\n\n";
        let mut one_shot = SseParser::new(limit);
        let mut one_shot_events = VecDeque::new();
        let one_shot_result = one_shot.push(slice, &mut one_shot_events);

        let mut byte_by_byte = SseParser::new(limit);
        let mut byte_events = VecDeque::new();
        let mut byte_result = Ok(());
        for byte in slice {
            byte_result = byte_by_byte.push(&[*byte], &mut byte_events);
            if byte_result.is_err() {
                break;
            }
        }
        assert_eq!(one_shot_result, Err(SseError::EventTooLarge { limit }));
        assert_eq!(byte_result, one_shot_result);
        let one_shot_events: Vec<_> = one_shot_events.into_iter().collect();
        let byte_events: Vec<_> = byte_events.into_iter().collect();
        assert_eq!(one_shot_events.len(), 1);
        assert_eq!(one_shot_events[0].data, "ok");
        assert_eq!(one_shot_events, byte_events);
    }

    #[test]
    fn empty_data_lines_count_toward_the_cap() {
        let limit = 16;
        // The 12 newlines joined so far and the 4 bytes of the last `data` line fit exactly.
        let (events, result, _) = events_of(&b"data\n".repeat(limit - 2), limit);
        assert_eq!(result, Ok(()));
        assert!(events.is_empty(), "{events:?}");
        for field in ["data\n", "data:\n"] {
            let mut bytes = field.repeat(limit + 2);
            bytes.push('\n');
            let (events, result, _) = events_of(bytes.as_bytes(), limit);
            assert_eq!(result, Err(SseError::EventTooLarge { limit }), "{field:?}");
            assert!(events.is_empty(), "{events:?}");
        }
    }

    #[test]
    fn an_undispatched_event_leaves_the_last_event_id() {
        let (events, result, last_event_id) =
            events_of(b"id: 7\ndata: a\n\nid: 8\ndata: partial\n", 1024);
        assert_eq!(result, Ok(()));
        assert_eq!(events.len(), 1);
        assert_eq!(last_event_id.as_deref(), Some("7"));

        // A blank line commits the id, also without data.
        let (events, _, last_event_id) = events_of(b"id: 9\n\n", 1024);
        assert!(events.is_empty(), "{events:?}");
        assert_eq!(last_event_id.as_deref(), Some("9"));
    }

    /// The bytes the parser holds, counted from its buffers and not from its own counter.
    fn held_bytes(parser: &SseParser) -> usize {
        parser.line.len()
            + parser.data.len()
            + parser.event_type.as_ref().map_or(0, String::len)
            + parser.event_id.as_ref().map_or(0, String::len)
    }

    proptest! {
        #[test]
        fn prop_field_lines_never_pass_the_cap(
            lines in prop::collection::vec("(data|event|id|retry|:)(: ?[a-z]{0,6})?", 0..64),
        ) {
            let max = 16;
            let mut parser = SseParser::new(max);
            let mut events = VecDeque::new();
            for line in lines {
                if parser.push(format!("{line}\n").as_bytes(), &mut events).is_err() {
                    return Ok(());
                }
                prop_assert!(held_bytes(&parser) <= max);
            }
        }

        #[test]
        fn prop_arbitrary_splits_and_bytes_never_panic(bytes: Vec<u8>, splits: Vec<usize>) {
            let max = 64;
            let mut parser = SseParser::new(max);
            let mut events = VecDeque::new();
            let mut start = 0;
            for split in splits {
                let end = split.min(bytes.len()).max(start);
                let result = parser.push(&bytes[start..end], &mut events);
                if result.is_err() {
                    return Ok(());
                }
                prop_assert!(held_bytes(&parser) <= max);
                start = end;
            }
            let result = parser.push(&bytes[start..], &mut events);
            if result.is_ok() {
                prop_assert!(held_bytes(&parser) <= max);
            }
        }

        #[test]
        fn prop_chunked_parsing_matches_single_shot(
            bytes: Vec<u8>,
            cuts: Vec<usize>,
        ) {
            let max = 256;
            let mut whole_parser = SseParser::new(max);
            let mut whole_events = VecDeque::new();
            let whole_result = whole_parser.push(&bytes, &mut whole_events);

            let mut parser = SseParser::new(max);
            let mut events = VecDeque::new();
            let mut result = Ok(());
            let mut start = 0;
            let mut bounds: Vec<usize> = cuts.into_iter().map(|c| c % (bytes.len() + 1)).collect();
            bounds.push(bytes.len());
            bounds.sort_unstable();
            for end in bounds {
                if end < start {
                    continue;
                }
                result = parser.push(&bytes[start..end], &mut events);
                if result.is_err() {
                    break;
                }
                start = end;
            }
            prop_assert_eq!(result, whole_result);
            prop_assert_eq!(
                events.into_iter().collect::<Vec<_>>(),
                whole_events.into_iter().collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn debug_output_holds_no_event_data() {
        let (events, _, _) = events_of(b"id: SENTINEL_ID\ndata: SENTINEL_DATA\n\n", 1024);
        let debug = format!("{:?}", events[0]);
        assert!(!debug.contains("SENTINEL"), "{debug}");

        let mut parser = SseParser::new(1024);
        let mut queue = VecDeque::new();
        parser
            .push(b"data: SENTINEL_PARTIAL_LINE", &mut queue)
            .unwrap();
        let debug = format!("{parser:?}");
        assert!(!debug.contains("SENTINEL"), "{debug}");

        let mut parser = SseParser::new(1024);
        let mut queue = VecDeque::new();
        parser
            .push(
                b"event: SENTINEL_EVENT\ndata: SENTINEL_EVENT_DATA\n",
                &mut queue,
            )
            .unwrap();
        let debug = format!("{parser:?}");
        assert!(!debug.contains("SENTINEL"), "{debug}");
    }

    async fn raw_server<F, Fut>(handler: F) -> Url
    where
        F: FnOnce(tokio::net::TcpStream) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((stream, _)) = listener.accept().await {
                handler(stream).await;
            }
        });
        Url::parse(&format!("http://127.0.0.1:{port}/?token=SENTINEL")).unwrap()
    }

    async fn read_request(stream: &mut tokio::net::TcpStream) {
        let mut request = Vec::new();
        let mut chunk = [0u8; 1024];
        while !request.windows(4).any(|end| end == b"\r\n\r\n") {
            match stream.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(read) => request.extend_from_slice(&chunk[..read]),
            }
        }
    }

    async fn write_response(stream: &mut tokio::net::TcpStream, body: &[u8]) {
        use tokio::io::AsyncWriteExt;
        let header = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\n\r\n",
            body.len()
        );
        stream.write_all(header.as_bytes()).await.unwrap();
        stream.write_all(body).await.unwrap();
        stream.flush().await.unwrap();
    }

    #[tokio::test]
    async fn sse_stream_enforces_event_cap_and_idle_timeout() {
        let client = test_client().unwrap();

        let body = b"data: one\n\ndata: two\n\ndata: three\n\n";
        let url = raw_server(move |mut stream| async move {
            read_request(&mut stream).await;
            write_response(&mut stream, body).await;
        })
        .await;
        let request = client.request(Method::GET, url);
        let response = client
            .send_with_timeouts(request, CallTimeouts::default())
            .await
            .unwrap();
        let mut stream = response.into_sse(1024);
        let mut collected = Vec::new();
        while let Some(event) = stream.next_event().await {
            collected.push(event.unwrap().data);
        }
        assert_eq!(collected, ["one", "two", "three"]);

        let body = b"data: ok\n\ndata: aaaaaaaaaaaaaaaaaaaaaaaaaa\n\n";
        let url = raw_server(move |mut stream| async move {
            read_request(&mut stream).await;
            write_response(&mut stream, body).await;
        })
        .await;
        let request = client.request(Method::GET, url);
        let response = client
            .send_with_timeouts(request, CallTimeouts::default())
            .await
            .unwrap();
        let mut stream = response.into_sse(16);
        let first = stream.next_event().await.unwrap().unwrap();
        assert_eq!(first.data, "ok");
        let error = stream.next_event().await.unwrap().unwrap_err();
        assert!(
            matches!(error, HttpError::SseEventTooLarge { limit: 16, .. }),
            "{error:?}"
        );
        assert_eq!(error.class(), ErrorClass::Permanent);
        let message = error.to_string();
        assert!(message.contains("token=[REDACTED]"), "{message}");
        assert!(!message.contains("SENTINEL"), "{message}");
        assert!(stream.next_event().await.is_none());

        let url = raw_server(|mut stream| async move {
            read_request(&mut stream).await;
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\nd\r\ndata: first\n\n\r\n",
                )
                .await
                .unwrap();
            stream.flush().await.unwrap();
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        })
        .await;
        let request = client.request(Method::GET, url);
        let timeouts = CallTimeouts {
            first_byte: Some(std::time::Duration::from_millis(500)),
            idle: Some(std::time::Duration::from_millis(150)),
            total: None,
        };
        let response = client.send_with_timeouts(request, timeouts).await.unwrap();
        let mut stream = response.into_sse(1024);
        assert_eq!(stream.next_event().await.unwrap().unwrap().data, "first");
        let error = stream.next_event().await.unwrap().unwrap_err();
        assert!(matches!(error, HttpError::Timeout { .. }), "{error:?}");
    }

    async fn next(events: &mut SseEvents) -> Option<Result<SseEvent, HttpError>> {
        std::future::poll_fn(|cx| Pin::new(&mut *events).poll_next(cx)).await
    }

    async fn sse_of(url: Url, max: usize) -> SseStream {
        let client = test_client().unwrap();
        client
            .send_with_timeouts(client.request(Method::GET, url), CallTimeouts::default())
            .await
            .unwrap()
            .into_sse(max)
    }

    #[tokio::test]
    async fn into_stream_gives_the_events_of_next_event() {
        let body = b"id: 1\ndata: one\n\nevent: x\ndata: two\n\n: note\n\ndata: three\n\n";
        let answer = move |mut stream| async move {
            read_request(&mut stream).await;
            write_response(&mut stream, body).await;
        };
        let mut plain = sse_of(raw_server(answer).await, 1024).await;
        let mut expected = Vec::new();
        while let Some(event) = plain.next_event().await {
            expected.push(event.unwrap());
        }
        assert_eq!(expected.len(), 3);

        let mut events = sse_of(raw_server(answer).await, 1024).await.into_stream();
        let mut given = Vec::new();
        while let Some(event) = next(&mut events).await {
            given.push(event.unwrap());
        }
        assert_eq!(given, expected);
        assert!(next(&mut events).await.is_none(), "the end comes once");
    }

    #[tokio::test]
    async fn into_stream_gives_an_error_once_and_ends() {
        let body = b"data: ok\n\ndata: aaaaaaaaaaaaaaaaaaaaaaaaaa\n\ndata: ok\n\n";
        let url = raw_server(move |mut stream| async move {
            read_request(&mut stream).await;
            write_response(&mut stream, body).await;
        })
        .await;
        let mut events = sse_of(url, 16).await.into_stream();
        assert_eq!(next(&mut events).await.unwrap().unwrap().data, "ok");
        let error = next(&mut events).await.unwrap().unwrap_err();
        assert!(
            matches!(error, HttpError::SseEventTooLarge { limit: 16, .. }),
            "{error:?}"
        );
        assert!(next(&mut events).await.is_none());
        assert!(next(&mut events).await.is_none());
    }

    #[tokio::test]
    async fn dropping_a_waiting_stream_cancels_upstream() {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let url = raw_server(move |mut stream| async move {
            read_request(&mut stream).await;
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\nd\r\ndata: first\n\n\r\n",
                )
                .await
                .unwrap();
            let mut buffer = [0_u8; 64];
            while matches!(stream.read(&mut buffer).await, Ok(read) if read > 0) {}
            let _ = tx.send(());
        })
        .await;
        let mut events = sse_of(url, 1024).await.into_stream();
        assert_eq!(next(&mut events).await.unwrap().unwrap().data, "first");
        let waiting =
            tokio::time::timeout(std::time::Duration::from_millis(50), next(&mut events)).await;
        assert!(waiting.is_err(), "no second event was sent");
        drop(events);
        tokio::time::timeout(std::time::Duration::from_secs(2), rx)
            .await
            .expect("the upstream connection stayed open")
            .unwrap();
    }

    #[tokio::test]
    async fn the_last_event_id_of_a_stream_is_that_of_a_delivered_event() {
        let body = b"id: 7\ndata: a\n\nid: 8\ndata: b\n\ndata: c\n\nid: 9\n\nid: 10\ndata: partial";
        let url = raw_server(move |mut stream| async move {
            read_request(&mut stream).await;
            write_response(&mut stream, body).await;
        })
        .await;
        let client = test_client().unwrap();
        let response = client
            .send_with_timeouts(client.request(Method::GET, url), CallTimeouts::default())
            .await
            .unwrap();
        let mut stream = response.into_sse(1024);
        assert_eq!(stream.last_event_id(), None);
        for (data, id) in [("a", "7"), ("b", "8"), ("c", "9")] {
            assert_eq!(stream.next_event().await.unwrap().unwrap().data, data);
            assert_eq!(stream.last_event_id(), Some(id), "{data}");
        }
        assert!(stream.next_event().await.is_none());
        assert_eq!(stream.last_event_id(), Some("9"));
    }
}
